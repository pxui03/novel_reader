use std::{
    collections::HashMap,
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use encoding_rs::{Encoding, GB18030, UTF_8};
use futures_util::StreamExt;
use regex::Regex;
use reqwest::StatusCode;
use rusqlite::{params, Connection, OptionalExtension};
use scraper::{Html, Selector};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{ipc::Channel, Manager, State};
use uuid::Uuid;
use zip::ZipArchive;

use crate::{
    fingerprint,
    models::{
        AudioEvent, Book, Bookmark, CacheStats, Chapter, ParsedBook, PlaybackState, TtsSegment,
    },
    platform::credentials::{CredentialStore, PlatformCredentials},
    sync::{
        client::{
            list_remote_conflicts, pair_with_host, resolve_remote_conflict, sync_now,
            ClientSyncResult,
        },
        discovery::{discover_hosts, DiscoveredHost},
        host::{HostStatus, PairingCode, SyncHostRuntime},
        repository::{list_devices, revoke_device, ConflictChoice, ConflictRecord, PairedDevice},
    },
};

#[cfg(target_os = "windows")]
pub(crate) const SERVICE_NAME: &str = "mimo-novel-reader";
const KEY_ACCOUNT: &str = "mimo-api-key";
const TTS_MODEL: &str = "mimo-v2.5-tts";
const SEGMENT_VERSION: &str = "v2-sentence-aligned";
const MAX_BOOK_BYTES: usize = 200 * 1024 * 1024;

#[derive(thiserror::Error, Debug)]
pub(crate) enum AppError {
    #[error("文件错误：{0}")]
    Io(#[from] std::io::Error),
    #[error("数据库错误：{0}")]
    Db(#[from] rusqlite::Error),
    #[error("EPUB 格式错误：{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("网络错误：{0}")]
    Http(#[from] reqwest::Error),
    #[error("凭据库错误：{0}")]
    #[cfg(target_os = "windows")]
    Keyring(#[from] keyring::Error),
    #[error("{0}")]
    Message(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub(crate) type AppResult<T> = Result<T, AppError>;

pub(crate) struct AppState {
    pub(crate) db: Arc<Mutex<Connection>>,
    library_dir: PathBuf,
    cache_dir: PathBuf,
}

pub(crate) fn init_db(conn: &Connection) -> AppResult<()> {
    conn.execute_batch(
        r#"
        PRAGMA journal_mode=WAL;
        PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS books (
            id INTEGER PRIMARY KEY, title TEXT NOT NULL, author TEXT, cover_data TEXT,
            format TEXT NOT NULL, source_path TEXT NOT NULL, updated_at TEXT NOT NULL,
            fingerprint TEXT
        );
        CREATE TABLE IF NOT EXISTS chapters (
            id INTEGER PRIMARY KEY, book_id INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            title TEXT NOT NULL, position INTEGER NOT NULL, content TEXT NOT NULL,
            narration_instruction TEXT, fingerprint TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_chapters_book ON chapters(book_id, position);
        CREATE TABLE IF NOT EXISTS bookmarks (
            id INTEGER PRIMARY KEY, book_id INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
            chapter_id INTEGER NOT NULL REFERENCES chapters(id) ON DELETE CASCADE,
            offset INTEGER NOT NULL, label TEXT NOT NULL, created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS playback_state (
            book_id INTEGER PRIMARY KEY REFERENCES books(id) ON DELETE CASCADE,
            chapter_id INTEGER NOT NULL, segment_index INTEGER NOT NULL DEFAULT 0,
            segment_time REAL NOT NULL DEFAULT 0, speed REAL NOT NULL DEFAULT 1,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS tts_cache (
            cache_key TEXT PRIMARY KEY, file_path TEXT NOT NULL, bytes INTEGER NOT NULL,
            last_accessed TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS paired_devices (
            device_id TEXT PRIMARY KEY, display_name TEXT NOT NULL,
            paired_at TEXT NOT NULL, last_seen_at TEXT, revoked_at TEXT
        );
        CREATE TABLE IF NOT EXISTS sync_progress (
            book_fingerprint TEXT PRIMARY KEY, revision INTEGER NOT NULL DEFAULT 0,
            progress_json TEXT NOT NULL, updated_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS sync_conflicts (
            id TEXT PRIMARY KEY, book_fingerprint TEXT NOT NULL,
            host_progress_json TEXT NOT NULL, client_progress_json TEXT NOT NULL,
            created_at TEXT NOT NULL, resolved_at TEXT, resolution TEXT
        );
        CREATE TABLE IF NOT EXISTS sync_mutations (
            mutation_id TEXT PRIMARY KEY, book_fingerprint TEXT NOT NULL,
            revision INTEGER NOT NULL, applied_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS paired_hosts (
            host_id TEXT PRIMARY KEY, display_name TEXT NOT NULL,
            address TEXT NOT NULL, paired_at TEXT NOT NULL, last_sync_at TEXT
        );
    "#,
    )?;
    // Forward-compatible local migration for databases created by early builds.
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN paragraph_index INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN chapter_progress REAL NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN reading_mode TEXT NOT NULL DEFAULT 'scroll'",
        [],
    );
    let _ = conn.execute("ALTER TABLE books ADD COLUMN fingerprint TEXT", []);
    let _ = conn.execute("ALTER TABLE chapters ADD COLUMN fingerprint TEXT", []);
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN sync_dirty INTEGER NOT NULL DEFAULT 1",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN sync_base_revision INTEGER NOT NULL DEFAULT 0",
        [],
    );
    let _ = conn.execute(
        "ALTER TABLE playback_state ADD COLUMN sync_mutation_id TEXT",
        [],
    );
    conn.execute("CREATE UNIQUE INDEX IF NOT EXISTS idx_books_fingerprint ON books(fingerprint) WHERE fingerprint IS NOT NULL", [])?;
    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_chapters_fingerprint ON chapters(book_id,fingerprint)",
        [],
    )?;
    Ok(())
}

fn insert_parsed_book(
    conn: &mut Connection,
    source_path: &Path,
    format: &str,
    bytes: &[u8],
    parsed: ParsedBook,
) -> AppResult<Book> {
    let fingerprint = fingerprint::book_fingerprint(bytes);
    let now = Utc::now().to_rfc3339();
    let ParsedBook {
        title,
        author,
        cover_data,
        chapters,
    } = parsed;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO books(title,author,cover_data,format,source_path,updated_at,fingerprint) VALUES(?,?,?,?,?,?,?)",
        params![title,author,cover_data,format,source_path.to_string_lossy(),now,fingerprint],
    )?;
    let id = tx.last_insert_rowid();
    for (position, (chapter_title, content)) in chapters.into_iter().enumerate() {
        let chapter_fingerprint =
            fingerprint::chapter_fingerprint(position as i64, &chapter_title, &content);
        tx.execute(
            "INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,?,?,?,?)",
            params![
                id,
                chapter_title,
                position as i64,
                content,
                chapter_fingerprint
            ],
        )?;
    }
    let chapter_count: i64 =
        tx.query_row("SELECT COUNT(*) FROM chapters WHERE book_id=?", [id], |r| {
            r.get(0)
        })?;
    tx.commit()?;
    Ok(Book {
        id,
        title,
        author,
        cover_data,
        format: format.to_string(),
        fingerprint: Some(fingerprint),
        chapter_count,
        progress: 0.0,
        updated_at: now,
    })
}

fn refresh_chapter_fingerprint(conn: &Connection, chapter_id: i64) -> AppResult<()> {
    let (position, title, content): (i64, String, String) = conn.query_row(
        "SELECT position,title,content FROM chapters WHERE id=?",
        [chapter_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let value = fingerprint::chapter_fingerprint(position, &title, &content);
    conn.execute(
        "UPDATE chapters SET fingerprint=? WHERE id=?",
        params![value, chapter_id],
    )?;
    Ok(())
}

fn refresh_book_chapter_fingerprints(conn: &Connection, book_id: i64) -> AppResult<()> {
    let mut statement =
        conn.prepare("SELECT id FROM chapters WHERE book_id=? ORDER BY position")?;
    let ids = statement
        .query_map([book_id], |r| r.get::<_, i64>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for chapter_id in ids {
        refresh_chapter_fingerprint(conn, chapter_id)?;
    }
    Ok(())
}

fn backfill_book_fingerprints(conn: &Connection) -> AppResult<()> {
    let mut statement =
        conn.prepare("SELECT id,source_path FROM books WHERE fingerprint IS NULL")?;
    let rows = statement
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    drop(statement);
    for (book_id, source_path) in rows {
        let Ok(bytes) = fs::read(source_path) else {
            continue;
        };
        let value = fingerprint::book_fingerprint(&bytes);
        conn.execute(
            "UPDATE books SET fingerprint=? WHERE id=? AND NOT EXISTS (SELECT 1 FROM books WHERE fingerprint=?)",
            params![value, book_id, value],
        )?;
    }
    Ok(())
}

#[tauri::command]
fn list_books(state: State<AppState>) -> AppResult<Vec<Book>> {
    let conn = state.db.lock().unwrap();
    backfill_book_fingerprints(&conn)?;
    let mut stmt = conn.prepare(r#"
        SELECT b.id,b.title,b.author,b.cover_data,b.format,b.fingerprint,COUNT(c.id),b.updated_at,
          CASE WHEN ps.chapter_id IS NULL OR COUNT(c.id)=0 THEN 0.0
               ELSE (CAST((SELECT position FROM chapters WHERE id=ps.chapter_id) AS REAL) + ps.chapter_progress) / COUNT(c.id) END
        FROM books b LEFT JOIN chapters c ON c.book_id=b.id
        LEFT JOIN playback_state ps ON ps.book_id=b.id
        GROUP BY b.id ORDER BY b.updated_at DESC
    "#)?;
    let rows = stmt.query_map([], |r| {
        Ok(Book {
            id: r.get(0)?,
            title: r.get(1)?,
            author: r.get(2)?,
            cover_data: r.get(3)?,
            format: r.get(4)?,
            fingerprint: r.get(5)?,
            chapter_count: r.get(6)?,
            updated_at: r.get(7)?,
            progress: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[tauri::command]
fn import_book(path: String, state: State<AppState>) -> AppResult<Book> {
    let source = PathBuf::from(&path);
    if !source.is_file() {
        return Err(AppError::Message("找不到所选文件".into()));
    }
    let bytes = fs::read(&source)?;
    let mut conn = state.db.lock().unwrap();
    import_book_bytes(
        &mut conn,
        &state.library_dir,
        source
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(""),
        &bytes,
    )
}

#[tauri::command]
fn platform_name() -> &'static str {
    if cfg!(target_os = "android") {
        "android"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "other"
    }
}

#[tauri::command]
async fn start_sync_host(host: State<'_, SyncHostRuntime>) -> AppResult<HostStatus> {
    if !cfg!(target_os = "windows") {
        return Err(AppError::Message("同步主机只能在 Windows 端开启".into()));
    }
    host.start().await.map_err(AppError::Message)
}

#[tauri::command]
async fn stop_sync_host(host: State<'_, SyncHostRuntime>) -> AppResult<HostStatus> {
    Ok(host.stop().await)
}

#[tauri::command]
async fn sync_host_status(host: State<'_, SyncHostRuntime>) -> AppResult<HostStatus> {
    Ok(host.status().await)
}

#[tauri::command]
fn create_sync_pairing_code(host: State<'_, SyncHostRuntime>) -> AppResult<PairingCode> {
    Ok(host.create_pairing_code())
}

#[tauri::command]
async fn pair_sync_host(
    address: String,
    code: String,
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<()> {
    pair_with_host(state.db.clone(), credentials.inner().clone(), address, code).await
}

#[tauri::command]
async fn sync_progress_now(
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<ClientSyncResult> {
    sync_now(state.db.clone(), credentials.inner().clone()).await
}

#[tauri::command]
async fn discover_sync_hosts() -> AppResult<Vec<DiscoveredHost>> {
    discover_hosts()
        .await
        .map_err(|error| AppError::Message(format!("局域网发现失败：{error}")))
}

#[tauri::command]
async fn list_sync_conflicts(
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<Vec<ConflictRecord>> {
    list_remote_conflicts(state.db.clone(), credentials.inner().clone()).await
}

#[tauri::command]
async fn resolve_sync_conflict(
    conflict_id: String,
    choice: ConflictChoice,
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<()> {
    resolve_remote_conflict(
        state.db.clone(),
        credentials.inner().clone(),
        conflict_id,
        choice,
    )
    .await
}

#[tauri::command]
fn list_sync_devices(state: State<'_, AppState>) -> AppResult<Vec<PairedDevice>> {
    list_devices(&state.db.lock().unwrap())
}

#[tauri::command]
fn revoke_sync_device(
    device_id: String,
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<()> {
    revoke_device(&state.db.lock().unwrap(), &device_id)?;
    credentials.delete(&format!("sync-device-{device_id}"))?;
    Ok(())
}

#[tauri::command]
async fn pick_android_book(
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<Option<String>> {
    credentials.pick_book().await
}

fn import_book_bytes(
    conn: &mut Connection,
    library_dir: &Path,
    display_name: &str,
    bytes: &[u8],
) -> AppResult<Book> {
    if bytes.len() > MAX_BOOK_BYTES {
        return Err(AppError::Message("书籍文件不能超过 200 MiB".into()));
    }
    let display_path = Path::new(display_name);
    let mut extension = display_path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if extension.is_empty() {
        extension = if bytes.starts_with(b"PK\x03\x04") { "epub" } else { "txt" }.into();
    }
    if extension != "txt" && extension != "epub" {
        return Err(AppError::Message("仅支持 TXT 和 EPUB".into()));
    }
    let parsed = if extension == "txt" {
        parse_txt(display_path, bytes)?
    } else {
        parse_epub(bytes)?
    };
    if parsed.chapters.is_empty() {
        return Err(AppError::Message("没有在文件中找到可阅读的正文".into()));
    }

    let copied_path = library_dir.join(format!("{}.{}", Uuid::new_v4(), extension));
    fs::write(&copied_path, bytes)?;
    match insert_parsed_book(conn, &copied_path, &extension, bytes, parsed) {
        Ok(book) => Ok(book),
        Err(error) => {
            let _ = fs::remove_file(copied_path);
            Err(error)
        }
    }
}

#[tauri::command]
fn delete_book(book_id: i64, state: State<AppState>) -> AppResult<()> {
    let conn = state.db.lock().unwrap();
    let path: Option<String> = conn
        .query_row("SELECT source_path FROM books WHERE id=?", [book_id], |r| {
            r.get(0)
        })
        .optional()?;
    conn.execute("DELETE FROM books WHERE id=?", [book_id])?;
    if let Some(path) = path {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

#[tauri::command]
fn reparse_book(book_id: i64, state: State<AppState>) -> AppResult<()> {
    let (source_path, format): (String, String) = {
        let conn = state.db.lock().unwrap();
        conn.query_row(
            "SELECT source_path,format FROM books WHERE id=?",
            [book_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?
    };
    let path = PathBuf::from(&source_path);
    let bytes = fs::read(&path)?;
    let parsed = if format == "epub" {
        parse_epub(&bytes)?
    } else {
        parse_txt(&path, &bytes)?
    };
    let mut conn = state.db.lock().unwrap();
    let tx = conn.transaction()?;
    for (position, (title, content)) in parsed.chapters.iter().enumerate() {
        let chapter_fingerprint = fingerprint::chapter_fingerprint(position as i64, title, content);
        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM chapters WHERE book_id=? AND position=?",
                params![book_id, position as i64],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            tx.execute(
                "UPDATE chapters SET title=?,content=?,fingerprint=? WHERE id=?",
                params![title, content, chapter_fingerprint, id],
            )?;
        } else {
            tx.execute("INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,?,?,?,?)",params![book_id,title,position as i64,content,chapter_fingerprint])?;
        }
    }
    tx.execute(
        "DELETE FROM chapters WHERE book_id=? AND position>=?",
        params![book_id, parsed.chapters.len() as i64],
    )?;
    tx.execute(
        "UPDATE books SET author=?,cover_data=?,updated_at=? WHERE id=?",
        params![
            parsed.author,
            parsed.cover_data,
            Utc::now().to_rfc3339(),
            book_id
        ],
    )?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
fn get_chapters(book_id: i64, state: State<AppState>) -> AppResult<Vec<Chapter>> {
    let conn = state.db.lock().unwrap();
    let mut stmt = conn.prepare("SELECT id,book_id,title,position,content,narration_instruction,fingerprint FROM chapters WHERE book_id=? ORDER BY position")?;
    let rows = stmt.query_map([book_id], |r| {
        Ok(Chapter {
            id: r.get(0)?,
            book_id: r.get(1)?,
            title: r.get(2)?,
            position: r.get(3)?,
            content: r.get(4)?,
            narration_instruction: r.get(5)?,
            fingerprint: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[tauri::command]
fn rename_chapter(chapter_id: i64, title: String, state: State<AppState>) -> AppResult<()> {
    if title.trim().is_empty() {
        return Err(AppError::Message("章节名不能为空".into()));
    }
    let conn = state.db.lock().unwrap();
    conn.execute(
        "UPDATE chapters SET title=? WHERE id=?",
        params![title.trim(), chapter_id],
    )?;
    refresh_chapter_fingerprint(&conn, chapter_id)?;
    Ok(())
}

#[tauri::command]
fn set_chapter_instruction(
    chapter_id: i64,
    instruction: Option<String>,
    state: State<AppState>,
) -> AppResult<()> {
    let cleaned = instruction
        .map(|x| x.trim().to_string())
        .filter(|x| !x.is_empty());
    state.db.lock().unwrap().execute(
        "UPDATE chapters SET narration_instruction=? WHERE id=?",
        params![cleaned, chapter_id],
    )?;
    Ok(())
}

#[tauri::command]
fn merge_chapter_with_next(chapter_id: i64, state: State<AppState>) -> AppResult<()> {
    let mut conn = state.db.lock().unwrap();
    let tx = conn.transaction()?;
    let (book_id, position, content): (i64, i64, String) = tx.query_row(
        "SELECT book_id,position,content FROM chapters WHERE id=?",
        [chapter_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let next: Option<(i64,String)> = tx.query_row("SELECT id,content FROM chapters WHERE book_id=? AND position>? ORDER BY position LIMIT 1", params![book_id,position], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    let Some((next_id, next_content)) = next else {
        return Err(AppError::Message("已经是最后一章".into()));
    };
    tx.execute(
        "UPDATE chapters SET content=? WHERE id=?",
        params![
            format!("{}\n\n{}", content.trim(), next_content.trim()),
            chapter_id
        ],
    )?;
    tx.execute("DELETE FROM chapters WHERE id=?", [next_id])?;
    tx.execute(
        "UPDATE chapters SET position=position-1 WHERE book_id=? AND position>?",
        params![book_id, position],
    )?;
    refresh_book_chapter_fingerprints(&tx, book_id)?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
fn split_chapter(
    chapter_id: i64,
    paragraph_index: usize,
    title: String,
    state: State<AppState>,
) -> AppResult<()> {
    let mut conn = state.db.lock().unwrap();
    let tx = conn.transaction()?;
    let (book_id, position, content): (i64, i64, String) = tx.query_row(
        "SELECT book_id,position,content FROM chapters WHERE id=?",
        [chapter_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let paragraphs: Vec<&str> = content.split("\n\n").collect();
    if paragraph_index == 0 || paragraph_index >= paragraphs.len() {
        return Err(AppError::Message(
            "请输入从 2 开始、且不超过本章段落数的序号".into(),
        ));
    }
    let first = paragraphs[..paragraph_index]
        .join("\n\n")
        .trim()
        .to_string();
    let second = paragraphs[paragraph_index..]
        .join("\n\n")
        .trim()
        .to_string();
    if first.is_empty() || second.is_empty() {
        return Err(AppError::Message("拆分后章节不能为空".into()));
    }
    tx.execute(
        "UPDATE chapters SET position=position+1 WHERE book_id=? AND position>?",
        params![book_id, position],
    )?;
    tx.execute(
        "UPDATE chapters SET content=? WHERE id=?",
        params![first, chapter_id],
    )?;
    tx.execute(
        "INSERT INTO chapters(book_id,title,position,content) VALUES(?,?,?,?)",
        params![book_id, title, position + 1, second],
    )?;
    refresh_book_chapter_fingerprints(&tx, book_id)?;
    tx.commit()?;
    Ok(())
}

#[tauri::command]
fn segment_chapter(
    chapter_id: i64,
    voice: String,
    instruction: String,
    state: State<AppState>,
) -> AppResult<Vec<TtsSegment>> {
    let conn = state.db.lock().unwrap();
    let content: String = conn.query_row(
        "SELECT content FROM chapters WHERE id=?",
        [chapter_id],
        |r| r.get(0),
    )?;
    Ok(split_tts_text_with_paragraphs(&content)
        .into_iter()
        .enumerate()
        .map(
            |(index, (text, start_paragraph, end_paragraph, start_char, end_char))| {
                let cache_key = make_cache_key(&text, &voice, &instruction);
                let cached = state.cache_dir.join(format!("{cache_key}.wav")).exists();
                TtsSegment {
                    index,
                    text,
                    start_paragraph,
                    end_paragraph,
                    start_char,
                    end_char,
                    cache_key,
                    cached,
                }
            },
        )
        .collect())
}

#[tauri::command]
fn add_bookmark(
    book_id: i64,
    chapter_id: i64,
    offset: i64,
    label: String,
    state: State<AppState>,
) -> AppResult<Bookmark> {
    let now = Utc::now().to_rfc3339();
    let conn = state.db.lock().unwrap();
    conn.execute(
        "INSERT INTO bookmarks(book_id,chapter_id,offset,label,created_at) VALUES(?,?,?,?,?)",
        params![book_id, chapter_id, offset, label, now],
    )?;
    Ok(Bookmark {
        id: conn.last_insert_rowid(),
        book_id,
        chapter_id,
        offset,
        label,
        created_at: now,
    })
}

#[tauri::command]
fn list_bookmarks(book_id: i64, state: State<AppState>) -> AppResult<Vec<Bookmark>> {
    let conn = state.db.lock().unwrap();
    let mut stmt=conn.prepare("SELECT id,book_id,chapter_id,offset,label,created_at FROM bookmarks WHERE book_id=? ORDER BY created_at DESC")?;
    let rows = stmt.query_map([book_id], |r| {
        Ok(Bookmark {
            id: r.get(0)?,
            book_id: r.get(1)?,
            chapter_id: r.get(2)?,
            offset: r.get(3)?,
            label: r.get(4)?,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[tauri::command]
fn remove_bookmark(bookmark_id: i64, state: State<AppState>) -> AppResult<()> {
    state
        .db
        .lock()
        .unwrap()
        .execute("DELETE FROM bookmarks WHERE id=?", [bookmark_id])?;
    Ok(())
}

#[tauri::command]
fn save_playback_state(playback: PlaybackState, state: State<AppState>) -> AppResult<()> {
    state.db.lock().unwrap().execute(r#"INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_mutation_id) VALUES(?,?,?,?,?,?,?,?,?,1,?)
      ON CONFLICT(book_id) DO UPDATE SET chapter_id=excluded.chapter_id,paragraph_index=excluded.paragraph_index,chapter_progress=excluded.chapter_progress,reading_mode=excluded.reading_mode,segment_index=excluded.segment_index,segment_time=excluded.segment_time,speed=excluded.speed,updated_at=excluded.updated_at,sync_dirty=1,sync_mutation_id=excluded.sync_mutation_id"#,
      params![playback.book_id,playback.chapter_id,playback.paragraph_index,playback.chapter_progress.clamp(0.0,1.0),playback.reading_mode,playback.segment_index,playback.segment_time,playback.speed,Utc::now().to_rfc3339(),Uuid::new_v4().to_string()])?;
    Ok(())
}

#[tauri::command]
fn load_playback_state(book_id: i64, state: State<AppState>) -> AppResult<Option<PlaybackState>> {
    Ok(state.db.lock().unwrap().query_row("SELECT book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed FROM playback_state WHERE book_id=?",[book_id],|r|Ok(PlaybackState{book_id:r.get(0)?,chapter_id:r.get(1)?,paragraph_index:r.get(2)?,chapter_progress:r.get(3)?,reading_mode:r.get(4)?,segment_index:r.get(5)?,segment_time:r.get(6)?,speed:r.get(7)?})).optional()?)
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> AppResult<Value> {
    let conn = state.db.lock().unwrap();
    let value: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key='app'", [], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(value
        .and_then(|x| serde_json::from_str(&x).ok())
        .unwrap_or_else(|| json!({})))
}

#[tauri::command]
fn save_settings(settings: Value, state: State<AppState>) -> AppResult<()> {
    let encoded = serde_json::to_string(&settings).map_err(|e| AppError::Message(e.to_string()))?;
    state.db.lock().unwrap().execute("INSERT INTO settings(key,value) VALUES('app',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",[encoded])?;
    Ok(())
}

#[tauri::command]
fn has_api_key(credentials: State<PlatformCredentials>) -> AppResult<bool> {
    Ok(credentials
        .get(KEY_ACCOUNT)?
        .map(|x| !x.is_empty())
        .unwrap_or(false))
}

#[tauri::command]
fn save_api_key(api_key: String, credentials: State<PlatformCredentials>) -> AppResult<()> {
    if api_key.trim().len() < 10 {
        return Err(AppError::Message("API Key 格式不正确".into()));
    }
    credentials.set(KEY_ACCOUNT, api_key.trim())?;
    Ok(())
}

#[tauri::command]
async fn validate_api_key(
    api_key: Option<String>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<()> {
    let key = match api_key {
        Some(k) if !k.trim().is_empty() => k,
        _ => credentials
            .get(KEY_ACCOUNT)?
            .ok_or_else(|| AppError::Message("请先设置 MiMo API Key".into()))?,
    };
    let response = reqwest::Client::new()
        .get("https://api.xiaomimimo.com/v1/models")
        .header("api-key", key.trim())
        .send()
        .await?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err(AppError::Message("API Key 无效或没有权限".into()));
    }
    if !response.status().is_success() {
        return Err(AppError::Message(format!(
            "MiMo 返回 {}",
            response.status()
        )));
    }
    Ok(())
}

#[tauri::command]
fn cache_stats(state: State<AppState>) -> AppResult<CacheStats> {
    let mut bytes = 0;
    let mut files = 0;
    if state.cache_dir.exists() {
        for entry in fs::read_dir(&state.cache_dir)? {
            let e = entry?;
            if e.path().extension().and_then(|x| x.to_str()) == Some("wav") {
                bytes += e.metadata()?.len();
                files += 1;
            }
        }
    }
    Ok(CacheStats { bytes, files })
}

#[tauri::command]
fn clear_cache(state: State<AppState>) -> AppResult<()> {
    for entry in fs::read_dir(&state.cache_dir)? {
        let path = entry?.path();
        if path.extension().and_then(|x| x.to_str()) == Some("wav")
            || path.extension().and_then(|x| x.to_str()) == Some("tmp")
        {
            let _ = fs::remove_file(path);
        }
    }
    state
        .db
        .lock()
        .unwrap()
        .execute("DELETE FROM tts_cache", [])?;
    Ok(())
}

#[tauri::command]
async fn synthesize_segment(
    text: String,
    cache_key: String,
    voice: String,
    instruction: String,
    channel: Channel<AudioEvent>,
    state: State<'_, AppState>,
    credentials: State<'_, PlatformCredentials>,
) -> AppResult<()> {
    if make_cache_key(&text, &voice, &instruction) != cache_key {
        return Err(AppError::Message("缓存标识不匹配".into()));
    }
    let wav_path = state.cache_dir.join(format!("{cache_key}.wav"));
    let _ = channel.send(AudioEvent {
        kind: "start".into(),
        data: None,
        cached: Some(wav_path.exists()),
        message: None,
    });
    if wav_path.exists() {
        let bytes = fs::read(&wav_path)?;
        for chunk in bytes.get(44..).unwrap_or(&[]).chunks(12_000) {
            let _ = channel.send(AudioEvent {
                kind: "audio".into(),
                data: Some(BASE64.encode(chunk)),
                cached: Some(true),
                message: None,
            });
        }
        state.db.lock().unwrap().execute(
            "UPDATE tts_cache SET last_accessed=? WHERE cache_key=?",
            params![Utc::now().to_rfc3339(), cache_key],
        )?;
        let _ = channel.send(AudioEvent {
            kind: "done".into(),
            data: None,
            cached: Some(true),
            message: None,
        });
        return Ok(());
    }
    let key = credentials
        .get(KEY_ACCOUNT)?
        .ok_or_else(|| AppError::Message("请先设置 MiMo API Key".into()))?;
    let tmp_path = state.cache_dir.join(format!("{cache_key}.tmp"));
    let mut last_error = "语音生成失败".to_string();
    for attempt in 0..3 {
        let result = stream_mimo(&key, &text, &voice, &instruction, &tmp_path, &channel).await;
        match result {
            Ok(pcm_bytes) => {
                let wav = wrap_wav(&pcm_bytes);
                fs::write(&wav_path, &wav)?;
                let _ = fs::remove_file(&tmp_path);
                state.db.lock().unwrap().execute("INSERT INTO tts_cache(cache_key,file_path,bytes,last_accessed) VALUES(?,?,?,?) ON CONFLICT(cache_key) DO UPDATE SET bytes=excluded.bytes,last_accessed=excluded.last_accessed",params![cache_key,wav_path.to_string_lossy(),wav.len() as i64,Utc::now().to_rfc3339()])?;
                trim_cache(&state)?;
                let _ = channel.send(AudioEvent {
                    kind: "done".into(),
                    data: None,
                    cached: Some(false),
                    message: None,
                });
                return Ok(());
            }
            Err(e) => {
                last_error = e.to_string();
                let _ = fs::remove_file(&tmp_path);
                if last_error.contains("API Key") || last_error.contains("权限") {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(1 << attempt)).await;
            }
        }
    }
    let _ = channel.send(AudioEvent {
        kind: "error".into(),
        data: None,
        cached: None,
        message: Some(last_error.clone()),
    });
    Err(AppError::Message(last_error))
}

async fn stream_mimo(
    key: &str,
    text: &str,
    voice: &str,
    instruction: &str,
    tmp_path: &Path,
    channel: &Channel<AudioEvent>,
) -> AppResult<Vec<u8>> {
    let body = json!({"model":TTS_MODEL,"messages":[{"role":"user","content":instruction},{"role":"assistant","content":text}],"audio":{"format":"pcm16","voice":voice},"stream":true});
    let response = reqwest::Client::new()
        .post("https://api.xiaomimimo.com/v1/chat/completions")
        .header("api-key", key)
        .json(&body)
        .send()
        .await?;
    if response.status() == StatusCode::UNAUTHORIZED || response.status() == StatusCode::FORBIDDEN {
        return Err(AppError::Message("API Key 无效或没有 MiMo TTS 权限".into()));
    }
    if !response.status().is_success() {
        let status = response.status();
        let detail = response.text().await.unwrap_or_default();
        return Err(AppError::Message(format!(
            "MiMo 返回 {status}: {}",
            detail.chars().take(180).collect::<String>()
        )));
    }
    let mut stream = response.bytes_stream();
    let mut pending = String::new();
    let mut pcm = Vec::new();
    let mut tmp = fs::File::create(tmp_path)?;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk?;
        pending.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(pos) = pending.find('\n') {
            let line = pending[..pos].trim_end_matches('\r').to_string();
            pending.drain(..=pos);
            if let Some(data) = line.strip_prefix("data:").map(str::trim) {
                if data == "[DONE]" {
                    continue;
                }
                if let Ok(value) = serde_json::from_str::<Value>(data) {
                    if let Some(encoded) = value
                        .pointer("/choices/0/delta/audio/data")
                        .and_then(Value::as_str)
                    {
                        let decoded = BASE64
                            .decode(encoded)
                            .map_err(|e| AppError::Message(format!("音频解码失败：{e}")))?;
                        tmp.write_all(&decoded)?;
                        pcm.extend_from_slice(&decoded);
                        let _ = channel.send(AudioEvent {
                            kind: "audio".into(),
                            data: Some(encoded.to_owned()),
                            cached: Some(false),
                            message: None,
                        });
                    }
                }
            }
        }
    }
    if pcm.is_empty() {
        return Err(AppError::Message("MiMo 没有返回音频，请稍后重试".into()));
    }
    Ok(pcm)
}

fn trim_cache(state: &AppState) -> AppResult<()> {
    let conn = state.db.lock().unwrap();
    let settings: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key='app'", [], |r| {
            r.get(0)
        })
        .optional()?;
    let limit_mb = settings
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("cacheLimitMb").and_then(Value::as_u64))
        .unwrap_or(2048);
    let mut total: i64 =
        conn.query_row("SELECT COALESCE(SUM(bytes),0) FROM tts_cache", [], |r| {
            r.get(0)
        })?;
    let limit = (limit_mb * 1024 * 1024) as i64;
    while total > limit {
        let oldest: Option<(String, String, i64)> = conn
            .query_row(
                "SELECT cache_key,file_path,bytes FROM tts_cache ORDER BY last_accessed LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((key, path, size)) = oldest else {
            break;
        };
        let _ = fs::remove_file(path);
        conn.execute("DELETE FROM tts_cache WHERE cache_key=?", [key])?;
        total -= size;
    }
    Ok(())
}

fn parse_txt(path: &Path, bytes: &[u8]) -> AppResult<ParsedBook> {
    let text = decode_text(bytes);
    let title = path
        .file_stem()
        .and_then(|x| x.to_str())
        .unwrap_or("未命名小说")
        .to_string();
    Ok(ParsedBook {
        title,
        author: None,
        cover_data: None,
        chapters: detect_txt_chapters(&text),
    })
}

fn decode_text(bytes: &[u8]) -> String {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (text, _, _) = encoding.decode(&bytes[bom_len..]);
        return normalize_text(&text);
    }
    if std::str::from_utf8(bytes).is_ok() {
        let (text, _, _) = UTF_8.decode(bytes);
        return normalize_text(&text);
    }
    let mut detector = chardetng::EncodingDetector::new();
    detector.feed(bytes, true);
    let encoding = detector.guess(None, true);
    let encoding = if encoding == UTF_8 { GB18030 } else { encoding };
    let (text, _, _) = encoding.decode(bytes);
    normalize_text(&text)
}

fn normalize_text(input: &str) -> String {
    let text = input.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::new();
    let mut blanks = 0;
    for line in text.lines() {
        let clean = line.trim().trim_matches('\u{feff}');
        if clean.is_empty() {
            blanks += 1;
            if blanks == 1 {
                out.push_str("\n\n");
            }
        } else {
            blanks = 0;
            out.push_str(clean);
            out.push('\n');
        }
    }
    out.trim().to_string()
}

fn detect_txt_chapters(text: &str) -> Vec<(String, String)> {
    let pattern=Regex::new(r"(?m)^(?:第[0-9０-９一二三四五六七八九十百千万零〇两]+[章节卷回部篇集][^\n]{0,40}|序章|楔子|引子|前言|后记|尾声|终章|番外[^\n]{0,30})\s*$").unwrap();
    let matches: Vec<_> = pattern.find_iter(text).collect();
    if matches.is_empty() {
        return vec![("正文".into(), text.trim().into())];
    }
    let mut chapters = Vec::new();
    if matches[0].start() > 0 {
        let pre = text[..matches[0].start()].trim();
        if !pre.is_empty() {
            chapters.push(("前言".into(), pre.into()));
        }
    }
    for (i, m) in matches.iter().enumerate() {
        let end = matches.get(i + 1).map(|x| x.start()).unwrap_or(text.len());
        let body = text[m.end()..end].trim();
        if !body.is_empty() {
            chapters.push((m.as_str().trim().into(), body.into()));
        }
    }
    if chapters.is_empty() {
        vec![("正文".into(), text.trim().into())]
    } else {
        chapters
    }
}

fn parse_epub(bytes: &[u8]) -> AppResult<ParsedBook> {
    let cursor = Cursor::new(bytes.to_vec());
    let mut zip = ZipArchive::new(cursor)?;
    let container = read_zip_text(&mut zip, "META-INF/container.xml")?;
    let root_re = Regex::new(r#"full-path\s*=\s*["']([^"']+)["']"#).unwrap();
    let opf_path = root_re
        .captures(&container)
        .and_then(|c| c.get(1))
        .map(|x| x.as_str().to_string())
        .ok_or_else(|| AppError::Message("EPUB 缺少 OPF 路径".into()))?;
    let opf = read_zip_text(&mut zip, &opf_path)?;
    let base = Path::new(&opf_path).parent().unwrap_or(Path::new(""));
    let title = xml_value(&opf, "title").unwrap_or_else(|| "未命名 EPUB".into());
    let author = xml_value(&opf, "creator");
    let item_re = Regex::new(r#"(?is)<item\s+([^>]*?)/?>"#).unwrap();
    let attr_re = Regex::new(r#"([\w:-]+)\s*=\s*["']([^"']*)["']"#).unwrap();
    let mut manifest: HashMap<String, (String, String, String)> = HashMap::new();
    for cap in item_re.captures_iter(&opf) {
        let attrs: HashMap<String, String> = attr_re
            .captures_iter(&cap[1])
            .filter_map(|a| Some((a.get(1)?.as_str().into(), a.get(2)?.as_str().into())))
            .collect();
        if let (Some(id), Some(href)) = (attrs.get("id"), attrs.get("href")) {
            manifest.insert(
                id.clone(),
                (
                    href.clone(),
                    attrs.get("media-type").cloned().unwrap_or_default(),
                    attrs.get("properties").cloned().unwrap_or_default(),
                ),
            );
        }
    }
    let spine_re = Regex::new(r#"(?is)<itemref[^>]+idref\s*=\s*["']([^"']+)["'][^>]*/?>"#).unwrap();
    let mut chapters = Vec::new();
    for cap in spine_re.captures_iter(&opf) {
        if let Some((href, _, _)) = manifest.get(&cap[1]) {
            let full = resolve_epub_path(base, href)?;
            if let Ok(html) = read_zip_text(&mut zip, &full) {
                let (heading, body) = html_to_text(&html);
                if !body.trim().is_empty() {
                    chapters.push((
                        heading.unwrap_or_else(|| format!("第 {} 章", chapters.len() + 1)),
                        body,
                    ));
                }
            }
        }
    }
    let cover_data = manifest
        .values()
        .find(|(_, _, props)| props.split_whitespace().any(|p| p == "cover-image"))
        .and_then(|(href, mime, _)| {
            let full = resolve_epub_path(base, href).ok()?;
            let data = read_zip_bytes(&mut zip, &full).ok()?;
            Some(format!(
                "data:{};base64,{}",
                if mime.is_empty() { "image/jpeg" } else { mime },
                BASE64.encode(data)
            ))
        });
    Ok(ParsedBook {
        title,
        author,
        cover_data,
        chapters,
    })
}

fn read_zip_bytes(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> AppResult<Vec<u8>> {
    if name.contains("..") || Path::new(name).is_absolute() {
        return Err(AppError::Message("EPUB 包含不安全路径".into()));
    }
    let mut f = zip.by_name(&name.replace('\\', "/"))?;
    if f.size() > 20 * 1024 * 1024 {
        return Err(AppError::Message("EPUB 单个资源过大".into()));
    }
    let mut out = Vec::new();
    f.read_to_end(&mut out)?;
    Ok(out)
}
fn read_zip_text(zip: &mut ZipArchive<Cursor<Vec<u8>>>, name: &str) -> AppResult<String> {
    Ok(decode_text(&read_zip_bytes(zip, name)?))
}
fn resolve_epub_path(base: &Path, href: &str) -> AppResult<String> {
    let clean = href.split('#').next().unwrap_or("").replace("%20", " ");
    let joined = base.join(clean);
    if joined
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(AppError::Message("EPUB 引用了不安全路径".into()));
    }
    Ok(joined.to_string_lossy().replace('\\', "/"))
}
fn xml_value(xml: &str, name: &str) -> Option<String> {
    Regex::new(&format!(
        r"(?is)<(?:\w+:)?{}(?:\s[^>]*)?>(.*?)</(?:\w+:)?{}>",
        regex::escape(name),
        regex::escape(name)
    ))
    .ok()?
    .captures(xml)
    .map(|c| strip_tags(&c[1]).trim().to_string())
    .filter(|x| !x.is_empty())
}
fn strip_tags(s: &str) -> String {
    Regex::new(r"(?is)<[^>]+>")
        .unwrap()
        .replace_all(s, "")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}
fn normalize_ruby(html: &str) -> String {
    let ruby_re = Regex::new(r"(?is)<ruby[^>]*>(.*?)</ruby>").unwrap();
    let rt_re = Regex::new(r"(?is)<rt[^>]*>(.*?)</rt>").unwrap();
    let rp_re = Regex::new(r"(?is)<rp[^>]*>.*?</rp>").unwrap();
    ruby_re
        .replace_all(html, |caps: &regex::Captures| {
            let inner = &caps[1];
            let reading = rt_re
                .captures(inner)
                .map(|c| strip_tags(&c[1]))
                .unwrap_or_default();
            let base = strip_tags(&rp_re.replace_all(&rt_re.replace_all(inner, ""), ""));
            if reading.trim().is_empty() {
                base
            } else {
                format!("{}（{}）", base.trim(), reading.trim())
            }
        })
        .to_string()
}
fn html_to_text(html: &str) -> (Option<String>, String) {
    let normalized = normalize_ruby(html);
    let doc = Html::parse_document(&normalized);
    let heading_sel = Selector::parse("h1,h2,h3,title").unwrap();
    let block_sel = Selector::parse("p,blockquote,li,h1,h2,h3,h4").unwrap();
    let heading = doc
        .select(&heading_sel)
        .next()
        .map(|x| x.text().collect::<String>().trim().to_string())
        .filter(|x| !x.is_empty());
    let blocks: Vec<String> = doc
        .select(&block_sel)
        .map(|x| {
            x.text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|x| !x.is_empty())
        .collect();
    let mut body = if blocks.is_empty() {
        Selector::parse("body")
            .ok()
            .and_then(|s| doc.select(&s).next())
            .map(|x| x.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default()
    } else {
        blocks.join("\n\n")
    };
    if let Ok(note_sel) =
        Selector::parse("[role='doc-footnote'], aside, li[id*='foot'], li[id*='note']")
    {
        let notes: Vec<String> = doc
            .select(&note_sel)
            .map(|x| {
                x.text()
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|x| !x.is_empty() && !body.ends_with(x))
            .collect();
        if !notes.is_empty() {
            body.push_str("\n\n");
            for note in notes {
                body.push_str("【注释】");
                body.push_str(&note);
                body.push_str("\n\n");
            }
        }
    }
    (heading, normalize_text(&body))
}

fn split_tts_text_with_paragraphs(text: &str) -> Vec<(String, usize, usize, usize, usize)> {
    let mut result = Vec::new();
    for (paragraph_index, para) in text
        .split("\n\n")
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .enumerate()
    {
        let mut char_cursor = 0;
        for sentence in split_sentences(para) {
            let chars: Vec<char> = sentence.chars().collect();
            for chunk in chars.chunks(500) {
                let value: String = chunk.iter().collect();
                let start_char = char_cursor;
                char_cursor += chunk.len();
                if !value.trim().is_empty() {
                    result.push((
                        value,
                        paragraph_index,
                        paragraph_index,
                        start_char,
                        char_cursor,
                    ));
                }
            }
        }
    }
    result
}
#[cfg(test)]
fn split_tts_text(text: &str) -> Vec<String> {
    split_tts_text_with_paragraphs(text)
        .into_iter()
        .map(|x| x.0)
        .collect()
}
fn split_sentences(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        current.push(c);
        let boundary = "。！？!?；;".contains(c) || (c == '…' && current.ends_with("……"));
        if boundary {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.trim().is_empty() {
        out.push(current);
    }
    out
}
fn make_cache_key(text: &str, voice: &str, instruction: &str) -> String {
    let mut h = Sha256::new();
    for part in [TTS_MODEL, SEGMENT_VERSION, voice, instruction, text] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    hex::encode(h.finalize())
}
fn wrap_wav(pcm: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + pcm.len());
    let data_len = pcm.len() as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24000u32.to_le_bytes());
    out.extend_from_slice(&(24000u32 * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_chinese_chapters() {
        let c = detect_txt_chapters(
            "前言文字\n\n第一章 初见\n\n这是第一章。\n\n第二章 重逢\n\n这是第二章。",
        );
        assert_eq!(c.len(), 3);
        assert_eq!(c[1].0, "第一章 初见");
    }
    #[test]
    fn segments_on_sentences() {
        let text = "这是一个很长的句子。".repeat(90);
        let parts = split_tts_text(&text);
        assert!(parts.len() > 1);
        assert!(parts.iter().all(|p| p.chars().count() <= 510));
    }
    #[test]
    fn cache_key_changes_with_voice() {
        assert_ne!(
            make_cache_key("你好", "冰糖", "自然"),
            make_cache_key("你好", "茉莉", "自然")
        );
    }
    #[test]
    fn wav_header_is_valid() {
        let wav = wrap_wav(&[0; 480]);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
    }
    #[test]
    fn decodes_gb18030_txt() {
        let (source, _, _) = GB18030.encode("第一章 开始\r\n\r\n中文正文。");
        let decoded = decode_text(&source);
        assert!(decoded.contains("中文正文"));
        assert_eq!(detect_txt_chapters(&decoded).len(), 1);
    }
    #[test]
    fn parses_minimal_epub_in_spine_order() {
        use zip::write::SimpleFileOptions;
        let cursor = Cursor::new(Vec::<u8>::new());
        let mut writer = zip::ZipWriter::new(cursor);
        let options = SimpleFileOptions::default();
        writer
            .start_file("META-INF/container.xml", options)
            .unwrap();
        writer.write_all(br#"<container><rootfiles><rootfile full-path="OEBPS/content.opf"/></rootfiles></container>"#).unwrap();
        writer.start_file("OEBPS/content.opf", options).unwrap();
        writer.write_all(br#"<package><metadata><dc:title>Test Book</dc:title><dc:creator>Author</dc:creator></metadata><manifest><item id="c1" href="one.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="two.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c2"/><itemref idref="c1"/></spine></package>"#).unwrap();
        writer.start_file("OEBPS/one.xhtml", options).unwrap();
        writer
            .write_all(br#"<html><body><h1>One</h1><p>First body.</p></body></html>"#)
            .unwrap();
        writer.start_file("OEBPS/two.xhtml", options).unwrap();
        writer
            .write_all(br#"<html><body><h1>Two</h1><p>Second body.</p></body></html>"#)
            .unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let book = parse_epub(&bytes).unwrap();
        assert_eq!(book.title, "Test Book");
        assert_eq!(book.author.as_deref(), Some("Author"));
        assert_eq!(book.chapters.len(), 2);
        assert_eq!(book.chapters[0].0, "Two");
    }
    #[test]
    fn preserves_ruby_and_footnotes() {
        let (_, text) = html_to_text(
            r##"<html><body><p><ruby>漢<rt>hàn</rt></ruby>字<sup><a href="#n1">1</a></sup></p><aside id="n1" role="doc-footnote">1. 这是注释</aside></body></html>"##,
        );
        assert!(text.contains("漢（hàn）字"));
        assert!(text.contains("【注释】1. 这是注释"));
    }
    #[test]
    fn tts_segments_keep_paragraph_coordinates() {
        let text = format!(
            "{}\n\n{}",
            "第一段很长。".repeat(70),
            "第二段继续。".repeat(70)
        );
        let parts = split_tts_text_with_paragraphs(&text);
        assert_eq!(parts.first().unwrap().1, 0);
        assert_eq!(parts.last().unwrap().2, 1);
        assert!(parts.iter().all(|(_, start, end, _, _)| start <= end));
    }
    #[test]
    fn tts_segments_have_exact_sentence_offsets() {
        let parts = split_tts_text_with_paragraphs("重复一句。重复一句。结尾");
        assert_eq!(parts.len(), 3);
        assert_eq!((parts[0].3, parts[0].4), (0, 5));
        assert_eq!((parts[1].3, parts[1].4), (5, 10));
        assert_eq!((parts[2].3, parts[2].4), (10, 12));
    }
    #[test]
    fn playback_migration_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        init_db(&conn).unwrap();
        let mut stmt = conn.prepare("PRAGMA table_info(playback_state)").unwrap();
        let names: Vec<String> = stmt
            .query_map([], |r| r.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(names.contains(&"paragraph_index".into()));
        assert!(names.contains(&"chapter_progress".into()));
        assert!(names.contains(&"reading_mode".into()));
    }
    #[test]
    fn fingerprint_migration_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        init_db(&conn).unwrap();
        let book_columns: Vec<String> = conn
            .prepare("PRAGMA table_info(books)")
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let chapter_columns: Vec<String> = conn
            .prepare("PRAGMA table_info(chapters)")
            .unwrap()
            .query_map([], |r| r.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(book_columns.contains(&"fingerprint".into()));
        assert!(chapter_columns.contains(&"fingerprint".into()));
    }

    #[test]
    fn sync_migration_is_idempotent() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        init_db(&conn).unwrap();

        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table'")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let playback_columns: Vec<String> = conn
            .prepare("PRAGMA table_info(playback_state)")
            .unwrap()
            .query_map([], |row| row.get(1))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();

        assert!(tables.contains(&"paired_devices".into()));
        assert!(tables.contains(&"sync_progress".into()));
        assert!(tables.contains(&"sync_conflicts".into()));
        assert!(playback_columns.contains(&"sync_dirty".into()));
        assert!(playback_columns.contains(&"sync_base_revision".into()));
        assert!(playback_columns.contains(&"sync_mutation_id".into()));
    }
    #[test]
    fn imported_rows_receive_stable_fingerprints() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let bytes = b"chapter bytes";
        let parsed = ParsedBook {
            title: "Book".into(),
            author: None,
            cover_data: None,
            chapters: vec![("Chapter".into(), "Body".into())],
        };
        let book = insert_parsed_book(
            &mut conn,
            Path::new("private/book.txt"),
            "txt",
            bytes,
            parsed,
        )
        .unwrap();
        assert_eq!(
            book.fingerprint.as_deref(),
            Some(fingerprint::book_fingerprint(bytes).as_str())
        );
        let chapter_fingerprint: String = conn
            .query_row(
                "SELECT fingerprint FROM chapters WHERE book_id=?",
                [book.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            chapter_fingerprint,
            fingerprint::chapter_fingerprint(0, "Chapter", "Body")
        );
    }

    #[test]
    fn extensionless_text_imports_as_txt() {
        let root = tempfile::tempdir().unwrap();
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let book = import_book_bytes(
            &mut conn,
            root.path(),
            "无后缀小说",
            "第一章\n\n正文".as_bytes(),
        )
        .unwrap();
        assert_eq!(book.format, "txt");
    }

    #[test]
    fn imports_book_from_bytes_into_private_library() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join("library");
        fs::create_dir_all(&library).unwrap();
        let mut conn = Connection::open(root.path().join("reader.sqlite3")).unwrap();
        init_db(&conn).unwrap();

        let book = import_book_bytes(
            &mut conn,
            &library,
            "novel.txt",
            "这是一段可以阅读的正文。".as_bytes(),
        )
        .unwrap();

        assert_eq!(book.format, "txt");
        assert_eq!(book.fingerprint.as_deref().unwrap().len(), 64);
        assert_eq!(book.chapter_count, 1);
        assert_eq!(fs::read_dir(&library).unwrap().count(), 1);
    }

    #[test]
    fn legacy_books_backfill_fingerprints_from_private_copies() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("legacy.txt");
        fs::write(&source, b"legacy bytes").unwrap();
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        conn.execute(
            "INSERT INTO books(title,format,source_path,updated_at) VALUES('Legacy','txt',?,'now')",
            [source.to_string_lossy().to_string()],
        )
        .unwrap();
        backfill_book_fingerprints(&conn).unwrap();
        let value: String = conn
            .query_row("SELECT fingerprint FROM books", [], |r| r.get(0))
            .unwrap();
        assert_eq!(value, fingerprint::book_fingerprint(b"legacy bytes"));
    }
    #[test]
    fn edited_chapter_refreshes_its_fingerprint() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let parsed = ParsedBook {
            title: "Book".into(),
            author: None,
            cover_data: None,
            chapters: vec![("Old".into(), "Body".into())],
        };
        let book = insert_parsed_book(
            &mut conn,
            Path::new("private/book.txt"),
            "txt",
            b"bytes",
            parsed,
        )
        .unwrap();
        let chapter_id: i64 = conn
            .query_row("SELECT id FROM chapters WHERE book_id=?", [book.id], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute("UPDATE chapters SET title='New' WHERE id=?", [chapter_id])
            .unwrap();
        refresh_chapter_fingerprint(&conn, chapter_id).unwrap();
        let value: String = conn
            .query_row(
                "SELECT fingerprint FROM chapters WHERE id=?",
                [chapter_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value, fingerprint::chapter_fingerprint(0, "New", "Body"));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(crate::platform::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let root = app.path().app_data_dir()?;
            let library_dir = root.join("library");
            let cache_dir = root.join("audio-cache");
            fs::create_dir_all(&library_dir)?;
            fs::create_dir_all(&cache_dir)?;
            let conn = Connection::open(root.join("reader.sqlite3"))?;
            init_db(&conn).map_err(|e| Box::<dyn std::error::Error>::from(e))?;
            let db = Arc::new(Mutex::new(conn));
            app.manage(AppState {
                db: db.clone(),
                library_dir,
                cache_dir,
            });
            let credentials = app.state::<PlatformCredentials>().inner().clone();
            app.manage(SyncHostRuntime::new(db, credentials));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_books,
            import_book,
            platform_name,
            pick_android_book,
            start_sync_host,
            stop_sync_host,
            sync_host_status,
            create_sync_pairing_code,
            pair_sync_host,
            sync_progress_now,
            discover_sync_hosts,
            list_sync_conflicts,
            resolve_sync_conflict,
            list_sync_devices,
            revoke_sync_device,
            reparse_book,
            delete_book,
            get_chapters,
            rename_chapter,
            set_chapter_instruction,
            merge_chapter_with_next,
            split_chapter,
            segment_chapter,
            add_bookmark,
            list_bookmarks,
            remove_bookmark,
            save_playback_state,
            load_playback_state,
            get_settings,
            save_settings,
            has_api_key,
            save_api_key,
            validate_api_key,
            cache_stats,
            clear_cache,
            synthesize_segment
        ])
        .run(tauri::generate_context!())
        .expect("failed to run 声笺");
}
