use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use chrono::Utc;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

use crate::{
    app::{AppError, AppResult},
    platform::credentials::{CredentialStore, PlatformCredentials},
};

use super::{
    auth::sign,
    host::{PairResponse, SnapshotResponse},
    protocol::ProgressDto,
    repository::{ApplyResult, ConflictChoice, ConflictRecord},
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ClientSyncResult {
    pub(crate) sent: usize,
    pub(crate) applied: usize,
    pub(crate) conflicts: usize,
    pub(crate) skipped: usize,
    pub(crate) synced_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest<'a> {
    code: &'a str,
    device_id: &'a str,
    display_name: &'a str,
}

fn normalized_address(address: &str) -> AppResult<String> {
    let value = address.trim().trim_end_matches('/');
    let url = if value.starts_with("http://") {
        value.to_owned()
    } else {
        format!("http://{value}")
    };
    let parsed = reqwest::Url::parse(&url)
        .map_err(|_| AppError::Message("请输入 IP 地址和端口，例如 192.168.1.8:49152".into()))?;
    if parsed.host_str().is_none() || parsed.port().is_none() {
        return Err(AppError::Message("地址必须包含端口".into()));
    }
    Ok(url)
}

fn device_id(conn: &Connection) -> AppResult<String> {
    if let Some(value) = conn
        .query_row(
            "SELECT value FROM settings WHERE key='sync_device_id'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(value);
    }
    let value = uuid::Uuid::new_v4().to_string();
    conn.execute(
        "INSERT INTO settings(key,value) VALUES('sync_device_id',?)",
        [&value],
    )?;
    Ok(value)
}

pub(crate) async fn pair_with_host(
    db: Arc<Mutex<Connection>>,
    credentials: PlatformCredentials,
    address: String,
    code: String,
) -> AppResult<()> {
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(AppError::Message("配对码应为 6 位数字".into()));
    }
    let address = normalized_address(&address)?;
    let device_id = device_id(&db.lock().unwrap())?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let response = client
        .post(format!("{address}/v1/pair"))
        .json(&PairRequest {
            code: &code,
            device_id: &device_id,
            display_name: "Android 声笺",
        })
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(AppError::Message(format!(
            "配对失败：{}",
            response.text().await.unwrap_or_default()
        )));
    }
    let paired: PairResponse = response.json().await?;
    credentials.set(&format!("sync-host-{}", paired.host_id), &paired.secret)?;
    db.lock().unwrap().execute(
        "INSERT INTO paired_hosts(host_id,display_name,address,paired_at) VALUES(?,?,?,?) ON CONFLICT(host_id) DO UPDATE SET display_name=excluded.display_name,address=excluded.address,paired_at=excluded.paired_at",
        params![paired.host_id,paired.host_name,address,Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

pub(crate) async fn sync_now(
    db: Arc<Mutex<Connection>>,
    credentials: PlatformCredentials,
) -> AppResult<ClientSyncResult> {
    let (host_id, address, device_id, pending, book_fingerprints) = {
        let conn = db.lock().unwrap();
        let (host_id, address): (String, String) = conn
            .query_row(
                "SELECT host_id,address FROM paired_hosts ORDER BY paired_at DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or_else(|| AppError::Message("尚未配对 Windows 主机".into()))?;
        let device_id = device_id(&conn)?;
        let mut statement = conn.prepare(r#"SELECT b.fingerprint,c.fingerprint,ps.paragraph_index,ps.chapter_progress,ps.reading_mode,ps.segment_index,ps.segment_time,ps.speed,ps.sync_base_revision,ps.sync_mutation_id,ps.updated_at
            FROM playback_state ps JOIN books b ON b.id=ps.book_id JOIN chapters c ON c.id=ps.chapter_id
            WHERE ps.sync_dirty=1 AND b.fingerprint IS NOT NULL AND c.fingerprint IS NOT NULL"#)?;
        let values = statement
            .query_map([], |row| {
                Ok(ProgressDto {
                    book_fingerprint: row.get(0)?,
                    chapter_fingerprint: row.get(1)?,
                    paragraph_index: row.get(2)?,
                    chapter_progress: row.get(3)?,
                    reading_mode: row.get(4)?,
                    segment_index: row.get(5)?,
                    segment_time: row.get(6)?,
                    speed: row.get(7)?,
                    base_revision: row.get(8)?,
                    mutation_id: row
                        .get::<_, Option<String>>(9)?
                        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    updated_at: row.get(10)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let books = conn
            .prepare("SELECT fingerprint FROM books WHERE fingerprint IS NOT NULL")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        (host_id, address, device_id, values, books)
    };
    let secret = credentials
        .get(&format!("sync-host-{host_id}"))?
        .ok_or_else(|| AppError::Message("主机密钥已丢失，请重新配对".into()))?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?;
    let mut result = ClientSyncResult {
        sent: pending.len(),
        applied: 0,
        conflicts: 0,
        skipped: 0,
        synced_at: Utc::now().to_rfc3339(),
    };
    for dto in pending {
        let body =
            serde_json::to_vec(&dto).map_err(|error| AppError::Message(error.to_string()))?;
        let timestamp = Utc::now().timestamp();
        let mut nonce_bytes = [0u8; 16];
        rand::rng().fill(&mut nonce_bytes);
        let nonce = hex::encode(nonce_bytes);
        let signature = sign(
            secret.as_bytes(),
            "POST",
            "/v1/progress",
            timestamp,
            &nonce,
            &body,
        );
        let response = client
            .post(format!("{address}/v1/progress"))
            .header("content-type", "application/json")
            .header("x-mimo-device", &device_id)
            .header("x-mimo-timestamp", timestamp.to_string())
            .header("x-mimo-nonce", &nonce)
            .header("x-mimo-signature", signature)
            .body(body)
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(AppError::Message(format!(
                "同步失败：{}",
                response.text().await.unwrap_or_default()
            )));
        }
        match response.json::<ApplyResult>().await? {
            ApplyResult::Applied { revision } => {
                db.lock().unwrap().execute(
                    "UPDATE playback_state SET sync_dirty=0,sync_base_revision=? WHERE sync_mutation_id=?",
                    params![revision,dto.mutation_id],
                )?;
                result.applied += 1;
            }
            ApplyResult::Conflict { .. } => result.conflicts += 1,
            _ => result.skipped += 1,
        }
    }
    for book_fingerprint in book_fingerprints {
        let body = serde_json::to_vec(&serde_json::json!({"bookFingerprint":book_fingerprint}))
            .map_err(|error| AppError::Message(error.to_string()))?;
        let timestamp = Utc::now().timestamp();
        let mut nonce_bytes = [0u8; 16];
        rand::rng().fill(&mut nonce_bytes);
        let nonce = hex::encode(nonce_bytes);
        let signature = sign(
            secret.as_bytes(),
            "POST",
            "/v1/pull",
            timestamp,
            &nonce,
            &body,
        );
        let response = client
            .post(format!("{address}/v1/pull"))
            .header("content-type", "application/json")
            .header("x-mimo-device", &device_id)
            .header("x-mimo-timestamp", timestamp.to_string())
            .header("x-mimo-nonce", &nonce)
            .header("x-mimo-signature", signature)
            .body(body)
            .send()
            .await?;
        if !response.status().is_success() {
            continue;
        }
        let snapshot = response.json::<SnapshotResponse>().await?;
        let Some(remote) = snapshot.progress else {
            continue;
        };
        let conn = db.lock().unwrap();
        let local: Option<(i64,bool,i64)> = conn.query_row(
            "SELECT ps.book_id,ps.sync_dirty != 0,ps.sync_base_revision FROM playback_state ps JOIN books b ON b.id=ps.book_id WHERE b.fingerprint=?",
            [&remote.book_fingerprint], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
        ).optional()?;
        let Some((book_id, dirty, base_revision)) = local else {
            continue;
        };
        if dirty || snapshot.revision <= base_revision {
            continue;
        }
        let chapter_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM chapters WHERE book_id=? AND fingerprint=?",
                params![book_id, remote.chapter_fingerprint],
                |row| row.get(0),
            )
            .optional()?;
        let Some(chapter_id) = chapter_id else {
            result.skipped += 1;
            continue;
        };
        conn.execute(
            "UPDATE playback_state SET chapter_id=?,paragraph_index=?,chapter_progress=?,reading_mode=?,segment_index=?,segment_time=?,speed=?,updated_at=?,sync_dirty=0,sync_base_revision=? WHERE book_id=?",
            params![chapter_id,remote.paragraph_index,remote.chapter_progress,remote.reading_mode,remote.segment_index,remote.segment_time,remote.speed,remote.updated_at,snapshot.revision,book_id],
        )?;
        result.applied += 1;
    }
    db.lock().unwrap().execute(
        "UPDATE paired_hosts SET last_sync_at=? WHERE host_id=?",
        params![result.synced_at, host_id],
    )?;
    Ok(result)
}

fn paired_context(conn: &Connection) -> AppResult<(String, String, String)> {
    let (host_id, address): (String, String) = conn
        .query_row(
            "SELECT host_id,address FROM paired_hosts ORDER BY paired_at DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| AppError::Message("尚未配对 Windows 主机".into()))?;
    Ok((host_id, address, device_id(conn)?))
}

async fn signed_post<T: Serialize, R: DeserializeOwned>(
    address: &str,
    path: &str,
    device_id: &str,
    secret: &str,
    payload: &T,
) -> AppResult<R> {
    let body = serde_json::to_vec(payload).map_err(|error| AppError::Message(error.to_string()))?;
    let timestamp = Utc::now().timestamp();
    let mut nonce_bytes = [0u8; 16];
    rand::rng().fill(&mut nonce_bytes);
    let nonce = hex::encode(nonce_bytes);
    let signature = sign(secret.as_bytes(), "POST", path, timestamp, &nonce, &body);
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()?
        .post(format!("{address}{path}"))
        .header("content-type", "application/json")
        .header("x-mimo-device", device_id)
        .header("x-mimo-timestamp", timestamp.to_string())
        .header("x-mimo-nonce", nonce)
        .header("x-mimo-signature", signature)
        .body(body)
        .send()
        .await?;
    if !response.status().is_success() {
        return Err(AppError::Message(format!(
            "同步请求失败：{}",
            response.text().await.unwrap_or_default()
        )));
    }
    Ok(response.json().await?)
}

pub(crate) async fn list_remote_conflicts(
    db: Arc<Mutex<Connection>>,
    credentials: PlatformCredentials,
) -> AppResult<Vec<ConflictRecord>> {
    let (host_id, address, device_id) = paired_context(&db.lock().unwrap())?;
    let secret = credentials
        .get(&format!("sync-host-{host_id}"))?
        .ok_or_else(|| AppError::Message("主机密钥已丢失，请重新配对".into()))?;
    signed_post(
        &address,
        "/v1/conflicts",
        &device_id,
        &secret,
        &serde_json::json!({}),
    )
    .await
}

pub(crate) async fn resolve_remote_conflict(
    db: Arc<Mutex<Connection>>,
    credentials: PlatformCredentials,
    conflict_id: String,
    choice: ConflictChoice,
) -> AppResult<()> {
    let (host_id, address, device_id) = paired_context(&db.lock().unwrap())?;
    let secret = credentials
        .get(&format!("sync-host-{host_id}"))?
        .ok_or_else(|| AppError::Message("主机密钥已丢失，请重新配对".into()))?;
    let snapshot: SnapshotResponse = signed_post(
        &address,
        "/v1/conflicts/resolve",
        &device_id,
        &secret,
        &serde_json::json!({"conflictId":conflict_id,"choice":choice}),
    )
    .await?;
    let remote = snapshot
        .progress
        .ok_or_else(|| AppError::Message("主机没有返回最终阅读位置".into()))?;
    let conn = db.lock().unwrap();
    let (book_id,chapter_id):(i64,i64)=conn.query_row("SELECT b.id,c.id FROM books b JOIN chapters c ON c.book_id=b.id WHERE b.fingerprint=? AND c.fingerprint=?",params![remote.book_fingerprint,remote.chapter_fingerprint],|row|Ok((row.get(0)?,row.get(1)?)))?;
    conn.execute(r#"INSERT INTO playback_state(book_id,chapter_id,paragraph_index,chapter_progress,reading_mode,segment_index,segment_time,speed,updated_at,sync_dirty,sync_base_revision)
      VALUES(?,?,?,?,?,?,?,?,?,0,?) ON CONFLICT(book_id) DO UPDATE SET chapter_id=excluded.chapter_id,paragraph_index=excluded.paragraph_index,chapter_progress=excluded.chapter_progress,reading_mode=excluded.reading_mode,segment_index=excluded.segment_index,segment_time=excluded.segment_time,speed=excluded.speed,updated_at=excluded.updated_at,sync_dirty=0,sync_base_revision=excluded.sync_base_revision"#,
      params![book_id,chapter_id,remote.paragraph_index,remote.chapter_progress,remote.reading_mode,remote.segment_index,remote.segment_time,remote.speed,remote.updated_at,snapshot.revision])?;
    Ok(())
}
