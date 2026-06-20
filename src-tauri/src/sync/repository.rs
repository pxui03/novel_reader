use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::app::{AppError, AppResult};

use super::{
    domain::{resolve, Resolution},
    protocol::ProgressDto,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ApplyResult {
    Applied { revision: i64 },
    HostWins { revision: i64 },
    Conflict { conflict_id: String },
    UnmatchedBook,
    UnmatchedChapter,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ConflictChoice {
    Host,
    Client,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConflictRecord {
    pub(crate) id: String,
    pub(crate) book_fingerprint: String,
    pub(crate) host: Option<ProgressDto>,
    pub(crate) client: ProgressDto,
    pub(crate) created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairedDevice {
    pub(crate) device_id: String,
    pub(crate) display_name: String,
    pub(crate) paired_at: String,
    pub(crate) last_seen_at: Option<String>,
    pub(crate) revoked_at: Option<String>,
}

pub(crate) fn list_devices(conn: &Connection) -> AppResult<Vec<PairedDevice>> {
    let mut statement=conn.prepare("SELECT device_id,display_name,paired_at,last_seen_at,revoked_at FROM paired_devices ORDER BY paired_at DESC")?;
    let devices = statement
        .query_map([], |row| {
            Ok(PairedDevice {
                device_id: row.get(0)?,
                display_name: row.get(1)?,
                paired_at: row.get(2)?,
                last_seen_at: row.get(3)?,
                revoked_at: row.get(4)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(devices)
}

pub(crate) fn revoke_device(conn: &Connection, device_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE paired_devices SET revoked_at=COALESCE(revoked_at,?) WHERE device_id=?",
        params![Utc::now().to_rfc3339(), device_id],
    )?;
    Ok(())
}

pub(crate) fn list_conflicts(conn: &Connection) -> AppResult<Vec<ConflictRecord>> {
    let mut statement = conn.prepare("SELECT id,book_fingerprint,host_progress_json,client_progress_json,created_at FROM sync_conflicts WHERE resolved_at IS NULL ORDER BY created_at")?;
    let rows = statement
        .query_map([], |row| {
            let host_json: String = row.get(2)?;
            let client_json: String = row.get(3)?;
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                host_json,
                client_json,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(
            |(id, book_fingerprint, host_json, client_json, created_at)| {
                Ok(ConflictRecord {
                    id,
                    book_fingerprint,
                    host: serde_json::from_str(&host_json)
                        .map_err(|error| AppError::Message(error.to_string()))?,
                    client: serde_json::from_str(&client_json)
                        .map_err(|error| AppError::Message(error.to_string()))?,
                    created_at,
                })
            },
        )
        .collect()
}

pub(crate) fn resolve_conflict(
    conn: &mut Connection,
    conflict_id: &str,
    choice: ConflictChoice,
) -> AppResult<(ProgressDto, i64)> {
    let row: Option<(String,String,String,Option<String>)> = conn.query_row(
        "SELECT book_fingerprint,host_progress_json,client_progress_json,resolved_at FROM sync_conflicts WHERE id=?",
        [conflict_id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    ).optional()?;
    let (book_fingerprint, host_json, client_json, resolved_at) =
        row.ok_or_else(|| AppError::Message("同步冲突不存在".into()))?;
    if resolved_at.is_some() {
        return host_snapshot(conn, &book_fingerprint)?
            .ok_or_else(|| AppError::Message("冲突已解决，但找不到最终进度".into()));
    }
    let selected: ProgressDto = match choice {
        ConflictChoice::Host => serde_json::from_str::<Option<ProgressDto>>(&host_json)
            .map_err(|error| AppError::Message(error.to_string()))?
            .ok_or_else(|| AppError::Message("Windows 端没有可保留的阅读位置".into()))?,
        ConflictChoice::Client => serde_json::from_str(&client_json)
            .map_err(|error| AppError::Message(error.to_string()))?,
    };
    let (book_id,chapter_id): (i64,i64) = conn.query_row(
        "SELECT b.id,c.id FROM books b JOIN chapters c ON c.book_id=b.id WHERE b.fingerprint=? AND c.fingerprint=?",
        params![selected.book_fingerprint,selected.chapter_fingerprint], |row| Ok((row.get(0)?,row.get(1)?)),
    )?;
    let revision = conn
        .query_row(
            "SELECT revision FROM sync_progress WHERE book_fingerprint=?",
            [&book_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0)
        + 1;
    let mut canonical = selected.clone();
    canonical.base_revision = revision;
    let encoded =
        serde_json::to_string(&canonical).map_err(|error| AppError::Message(error.to_string()))?;
    let now = Utc::now().to_rfc3339();
    let tx = conn.transaction()?;
    tx.execute(r#"INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_base_revision)
      VALUES(?,?,?,?,?,?,?,?,?,0,?) ON CONFLICT(book_id) DO UPDATE SET chapter_id=excluded.chapter_id,paragraph_index=excluded.paragraph_index,chapter_progress=excluded.chapter_progress,reading_mode=excluded.reading_mode,segment_index=excluded.segment_index,segment_time=excluded.segment_time,speed=excluded.speed,updated_at=excluded.updated_at,sync_dirty=0,sync_base_revision=excluded.sync_base_revision"#,
      params![book_id,chapter_id,canonical.paragraph_index,canonical.chapter_progress,canonical.reading_mode,canonical.segment_index,canonical.segment_time,canonical.speed,canonical.updated_at,revision])?;
    tx.execute("INSERT INTO sync_progress(book_fingerprint,revision,progress_json,updated_at) VALUES(?,?,?,?) ON CONFLICT(book_fingerprint) DO UPDATE SET revision=excluded.revision,progress_json=excluded.progress_json,updated_at=excluded.updated_at", params![book_fingerprint,revision,encoded,now])?;
    tx.execute(
        "UPDATE sync_conflicts SET resolved_at=?,resolution=? WHERE id=?",
        params![
            now,
            match choice {
                ConflictChoice::Host => "host",
                ConflictChoice::Client => "client",
            },
            conflict_id
        ],
    )?;
    tx.commit()?;
    Ok((canonical, revision))
}

pub(crate) fn apply_client_progress(
    conn: &mut Connection,
    progress: &ProgressDto,
) -> AppResult<ApplyResult> {
    if let Some(revision) = conn
        .query_row(
            "SELECT revision FROM sync_mutations WHERE mutation_id=?",
            [&progress.mutation_id],
            |row| row.get(0),
        )
        .optional()?
    {
        return Ok(ApplyResult::Applied { revision });
    }

    let Some(book_id) = conn
        .query_row(
            "SELECT id FROM books WHERE fingerprint=?",
            [&progress.book_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(ApplyResult::UnmatchedBook);
    };
    let Some(chapter_id) = conn
        .query_row(
            "SELECT id FROM chapters WHERE book_id=? AND fingerprint=?",
            params![book_id, progress.chapter_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(ApplyResult::UnmatchedChapter);
    };
    let revision = conn
        .query_row(
            "SELECT revision FROM sync_progress WHERE book_fingerprint=?",
            [&progress.book_fingerprint],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .unwrap_or(0);
    let host_dirty = conn
        .query_row(
            "SELECT sync_dirty != 0 FROM playback_state WHERE book_id=?",
            [book_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()?
        .unwrap_or(false);

    match resolve(host_dirty, true, revision, progress.base_revision) {
        Resolution::UseClient => {
            let next_revision = revision + 1;
            let encoded = serde_json::to_string(progress)
                .map_err(|error| AppError::Message(error.to_string()))?;
            let tx = conn.transaction()?;
            tx.execute(
                r#"INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_base_revision)
                   VALUES(?,?,?,?,?,?,?,?,?,0,?)
                   ON CONFLICT(book_id) DO UPDATE SET chapter_id=excluded.chapter_id,paragraph_index=excluded.paragraph_index,chapter_progress=excluded.chapter_progress,reading_mode=excluded.reading_mode,segment_index=excluded.segment_index,segment_time=excluded.segment_time,speed=excluded.speed,updated_at=excluded.updated_at,sync_dirty=0,sync_base_revision=excluded.sync_base_revision"#,
                params![book_id,chapter_id,progress.paragraph_index,progress.chapter_progress.clamp(0.0,1.0),progress.reading_mode,progress.segment_index,progress.segment_time,progress.speed,progress.updated_at,next_revision],
            )?;
            tx.execute(
                "INSERT INTO sync_progress(book_fingerprint,revision,progress_json,updated_at) VALUES(?,?,?,?) ON CONFLICT(book_fingerprint) DO UPDATE SET revision=excluded.revision,progress_json=excluded.progress_json,updated_at=excluded.updated_at",
                params![progress.book_fingerprint,next_revision,encoded,progress.updated_at],
            )?;
            tx.execute(
                "INSERT INTO sync_mutations(mutation_id,book_fingerprint,revision,applied_at) VALUES(?,?,?,?)",
                params![progress.mutation_id,progress.book_fingerprint,next_revision,Utc::now().to_rfc3339()],
            )?;
            tx.commit()?;
            Ok(ApplyResult::Applied {
                revision: next_revision,
            })
        }
        Resolution::UseHost | Resolution::NoChange => Ok(ApplyResult::HostWins { revision }),
        Resolution::Conflict => {
            let conflict_id = Uuid::new_v4().to_string();
            let client = serde_json::to_string(progress)
                .map_err(|error| AppError::Message(error.to_string()))?;
            let host = local_progress(conn, &progress.book_fingerprint, revision)?
                .map(|value| serde_json::to_string(&value))
                .transpose()
                .map_err(|error| AppError::Message(error.to_string()))?
                .unwrap_or_else(|| "null".into());
            conn.execute(
                "INSERT INTO sync_conflicts(id,book_fingerprint,host_progress_json,client_progress_json,created_at) VALUES(?,?,?,?,?)",
                params![conflict_id,progress.book_fingerprint,host,client,Utc::now().to_rfc3339()],
            )?;
            Ok(ApplyResult::Conflict { conflict_id })
        }
    }
}

fn local_progress(
    conn: &Connection,
    book_fingerprint: &str,
    base_revision: i64,
) -> AppResult<Option<ProgressDto>> {
    conn.query_row(
        r#"SELECT c.fingerprint,ps.paragraph_index,ps.chapter_progress,ps.reading_mode,ps.segment_index,ps.segment_time,ps.speed,ps.sync_mutation_id,ps.updated_at
           FROM books b JOIN playback_state ps ON ps.book_id=b.id JOIN chapters c ON c.id=ps.chapter_id
           WHERE b.fingerprint=? AND c.fingerprint IS NOT NULL"#,
        [book_fingerprint],
        |row| Ok(ProgressDto {
            book_fingerprint: book_fingerprint.to_owned(), chapter_fingerprint: row.get(0)?,
            paragraph_index: row.get(1)?, chapter_progress: row.get(2)?, reading_mode: row.get(3)?,
            segment_index: row.get(4)?, segment_time: row.get(5)?, speed: row.get(6)?, base_revision,
            mutation_id: row.get::<_,Option<String>>(7)?.unwrap_or_else(|| Uuid::new_v4().to_string()), updated_at: row.get(8)?,
        }),
    ).optional().map_err(Into::into)
}

pub(crate) fn host_snapshot(
    conn: &mut Connection,
    book_fingerprint: &str,
) -> AppResult<Option<(ProgressDto, i64)>> {
    let row = conn.query_row(
        r#"SELECT c.fingerprint,ps.paragraph_index,ps.chapter_progress,ps.reading_mode,ps.segment_index,ps.segment_time,ps.speed,ps.updated_at,ps.sync_dirty,
                  COALESCE((SELECT revision FROM sync_progress WHERE book_fingerprint=b.fingerprint),0)
           FROM books b JOIN playback_state ps ON ps.book_id=b.id JOIN chapters c ON c.id=ps.chapter_id
           WHERE b.fingerprint=? AND c.fingerprint IS NOT NULL"#,
        [book_fingerprint],
        |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,f64>(2)?,row.get::<_,String>(3)?,row.get::<_,i64>(4)?,row.get::<_,f64>(5)?,row.get::<_,f64>(6)?,row.get::<_,String>(7)?,row.get::<_,bool>(8)?,row.get::<_,i64>(9)?)),
    ).optional()?;
    let Some((
        chapter_fingerprint,
        paragraph_index,
        chapter_progress,
        reading_mode,
        segment_index,
        segment_time,
        speed,
        updated_at,
        dirty,
        revision,
    )) = row
    else {
        return Ok(None);
    };
    if !dirty {
        if let Some((encoded, stored_revision)) = conn
            .query_row(
                "SELECT progress_json,revision FROM sync_progress WHERE book_fingerprint=?",
                [book_fingerprint],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?
        {
            let dto = serde_json::from_str(&encoded)
                .map_err(|error| AppError::Message(error.to_string()))?;
            return Ok(Some((dto, stored_revision)));
        }
    }
    let next_revision = revision + 1;
    let dto = ProgressDto {
        book_fingerprint: book_fingerprint.to_owned(),
        chapter_fingerprint,
        paragraph_index,
        chapter_progress,
        reading_mode,
        segment_index,
        segment_time,
        speed,
        base_revision: next_revision,
        mutation_id: Uuid::new_v4().to_string(),
        updated_at,
    };
    let encoded =
        serde_json::to_string(&dto).map_err(|error| AppError::Message(error.to_string()))?;
    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO sync_progress(book_fingerprint,revision,progress_json,updated_at) VALUES(?,?,?,?) ON CONFLICT(book_fingerprint) DO UPDATE SET revision=excluded.revision,progress_json=excluded.progress_json,updated_at=excluded.updated_at",
        params![book_fingerprint,next_revision,encoded,dto.updated_at],
    )?;
    tx.execute(
        "UPDATE playback_state SET sync_dirty=0,sync_base_revision=? WHERE book_id=(SELECT id FROM books WHERE fingerprint=?)",
        params![next_revision,book_fingerprint],
    )?;
    tx.commit()?;
    Ok(Some((dto, next_revision)))
}

#[cfg(test)]
mod tests {
    use rusqlite::{params, Connection};

    use super::*;
    use crate::{app::init_db, fingerprint, sync::protocol::ProgressDto};

    #[test]
    fn retrying_a_client_mutation_does_not_create_another_revision() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let book_fingerprint = fingerprint::book_fingerprint(b"same book");
        let chapter_fingerprint = fingerprint::chapter_fingerprint(0, "Chapter", "Body");
        conn.execute(
            "INSERT INTO books(title,format,source_path,updated_at,fingerprint) VALUES('Book','txt','book.txt','now',?)",
            [&book_fingerprint],
        ).unwrap();
        let book_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,'Chapter',0,'Body',?)",
            params![book_id, chapter_fingerprint],
        ).unwrap();
        let progress = ProgressDto {
            book_fingerprint,
            chapter_fingerprint,
            paragraph_index: 2,
            chapter_progress: 0.4,
            reading_mode: "scroll".into(),
            segment_index: 3,
            segment_time: 0.0,
            speed: 1.0,
            base_revision: 0,
            mutation_id: "mutation-1".into(),
            updated_at: "2026-06-20T00:00:00Z".into(),
        };

        let first = apply_client_progress(&mut conn, &progress).unwrap();
        let retry = apply_client_progress(&mut conn, &progress).unwrap();

        assert_eq!(first, ApplyResult::Applied { revision: 1 });
        assert_eq!(retry, ApplyResult::Applied { revision: 1 });
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM sync_mutations", [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn resolving_the_same_conflict_twice_is_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let book_fingerprint = fingerprint::book_fingerprint(b"same book");
        let chapter_fingerprint = fingerprint::chapter_fingerprint(0, "Chapter", "Body");
        conn.execute("INSERT INTO books(title,format,source_path,updated_at,fingerprint) VALUES('Book','txt','book.txt','now',?)", [&book_fingerprint]).unwrap();
        let book_id = conn.last_insert_rowid();
        conn.execute("INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,'Chapter',0,'Body',?)", params![book_id,chapter_fingerprint]).unwrap();
        let progress = ProgressDto {
            book_fingerprint: book_fingerprint.clone(),
            chapter_fingerprint,
            paragraph_index: 8,
            chapter_progress: 0.8,
            reading_mode: "scroll".into(),
            segment_index: 4,
            segment_time: 0.0,
            speed: 1.0,
            base_revision: 2,
            mutation_id: "client-choice".into(),
            updated_at: "2026-06-20T00:00:00Z".into(),
        };
        let encoded = serde_json::to_string(&progress).unwrap();
        conn.execute("INSERT INTO sync_conflicts(id,book_fingerprint,host_progress_json,client_progress_json,created_at) VALUES('conflict-1',?,'null',?,'now')", params![book_fingerprint,encoded]).unwrap();

        let first = resolve_conflict(&mut conn, "conflict-1", ConflictChoice::Client).unwrap();
        let retry = resolve_conflict(&mut conn, "conflict-1", ConflictChoice::Client).unwrap();

        assert_eq!(first.1, retry.1);
        assert_eq!(
            conn.query_row(
                "SELECT paragraph_index FROM playback_state WHERE book_id=?",
                [book_id],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            8
        );
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM sync_conflicts WHERE resolved_at IS NOT NULL",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
    }

    #[test]
    fn conflict_keeps_both_reading_positions() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        let book = fingerprint::book_fingerprint(b"book");
        let chapter = fingerprint::chapter_fingerprint(0, "Chapter", "Body");
        conn.execute("INSERT INTO books(title,format,source_path,updated_at,fingerprint) VALUES('Book','txt','x','now',?)",[&book]).unwrap();
        let book_id = conn.last_insert_rowid();
        conn.execute("INSERT INTO chapters(book_id,title,position,content,fingerprint) VALUES(?,'Chapter',0,'Body',?)",params![book_id,chapter]).unwrap();
        let chapter_id = conn.last_insert_rowid();
        conn.execute("INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_base_revision) VALUES(?,?,2,.2,'scroll',0,0,1,'host-time',1,0)",params![book_id,chapter_id]).unwrap();
        let client = ProgressDto {
            book_fingerprint: book,
            chapter_fingerprint: chapter,
            paragraph_index: 9,
            chapter_progress: 0.9,
            reading_mode: "page".into(),
            segment_index: 1,
            segment_time: 0.0,
            speed: 1.25,
            base_revision: 0,
            mutation_id: "m".into(),
            updated_at: "client-time".into(),
        };
        assert!(matches!(
            apply_client_progress(&mut conn, &client).unwrap(),
            ApplyResult::Conflict { .. }
        ));
        let conflicts = list_conflicts(&conn).unwrap();
        assert_eq!(conflicts[0].host.as_ref().unwrap().paragraph_index, 2);
        assert_eq!(conflicts[0].client.paragraph_index, 9);
    }

    #[test]
    fn revoking_a_device_twice_remains_revoked() {
        let conn = Connection::open_in_memory().unwrap();
        init_db(&conn).unwrap();
        conn.execute("INSERT INTO paired_devices(device_id,display_name,paired_at) VALUES('phone','My phone','now')",[]).unwrap();
        revoke_device(&conn, "phone").unwrap();
        revoke_device(&conn, "phone").unwrap();
        let devices = list_devices(&conn).unwrap();
        assert!(devices[0].revoked_at.is_some());
    }
}
