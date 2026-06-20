use std::sync::{Arc, Mutex};

use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::{net::TcpListener, sync::broadcast};

use crate::{
    platform::credentials::{CredentialStore, PlatformCredentials},
    sync::{
        auth::{verify, ReplayGuard},
        discovery::run_responder,
        protocol::ProgressDto,
        repository::{
            apply_client_progress, host_snapshot, list_conflicts, resolve_conflict, ApplyResult,
            ConflictChoice, ConflictRecord,
        },
    },
};

use super::protocol::SYNC_PROTOCOL_VERSION;

#[cfg(test)]
fn router_for_tests() -> Router {
    Router::new().route("/v1/info", get(info))
}

async fn info() -> Json<Value> {
    Json(json!({
        "app": "mimo-reader",
        "protocolVersion": SYNC_PROTOCOL_VERSION
    }))
}

#[derive(Clone)]
struct HostState {
    db: Arc<Mutex<Connection>>,
    credentials: PlatformCredentials,
    pairing: Arc<Mutex<Option<PairingWindow>>>,
    replay: Arc<Mutex<ReplayGuard>>,
    host_id: String,
}

struct PairingWindow {
    code: String,
    expires_at: i64,
    failures: u8,
    locked_until: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest {
    code: String,
    device_id: String,
    display_name: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairResponse {
    pub(crate) host_id: String,
    pub(crate) host_name: String,
    pub(crate) secret: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HostStatus {
    pub(crate) enabled: bool,
    pub(crate) port: Option<u16>,
    pub(crate) host_id: String,
    pub(crate) address: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairingCode {
    pub(crate) code: String,
    pub(crate) expires_at: String,
}

struct RunningHost {
    port: u16,
    shutdown: broadcast::Sender<()>,
}

pub(crate) struct SyncHostRuntime {
    running: tokio::sync::Mutex<Option<RunningHost>>,
    state: HostState,
}

impl SyncHostRuntime {
    pub(crate) fn new(db: Arc<Mutex<Connection>>, credentials: PlatformCredentials) -> Self {
        let host_id = {
            let conn = db.lock().unwrap();
            conn.query_row(
                "SELECT value FROM settings WHERE key='sync_host_id'",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .unwrap_or(None)
            .unwrap_or_else(|| {
                let value = uuid::Uuid::new_v4().to_string();
                let _ = conn.execute(
                    "INSERT INTO settings(key,value) VALUES('sync_host_id',?)",
                    [&value],
                );
                value
            })
        };
        Self {
            running: tokio::sync::Mutex::new(None),
            state: HostState {
                db,
                credentials,
                pairing: Arc::new(Mutex::new(None)),
                replay: Arc::new(Mutex::new(ReplayGuard::new(4096, 300))),
                host_id,
            },
        }
    }

    pub(crate) async fn start(&self) -> Result<HostStatus, String> {
        let mut running = self.running.lock().await;
        if let Some(host) = running.as_ref() {
            return Ok(self.status_for(Some(host.port)));
        }
        let listener = TcpListener::bind(("0.0.0.0", 0))
            .await
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let (shutdown, _) = broadcast::channel(2);
        let mut tcp_shutdown = shutdown.subscribe();
        let discovery_shutdown = shutdown.subscribe();
        let app = Router::new()
            .route("/v1/info", get(info))
            .route("/v1/pair", post(pair))
            .route("/v1/progress", post(progress))
            .route("/v1/pull", post(pull))
            .route("/v1/conflicts", post(conflicts))
            .route("/v1/conflicts/resolve", post(resolve))
            .with_state(self.state.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = tcp_shutdown.recv().await;
                })
                .await;
        });
        tokio::spawn(run_responder(
            port,
            self.state.host_id.clone(),
            discovery_shutdown,
        ));
        *running = Some(RunningHost { port, shutdown });
        Ok(self.status_for(Some(port)))
    }

    pub(crate) async fn stop(&self) -> HostStatus {
        if let Some(host) = self.running.lock().await.take() {
            let _ = host.shutdown.send(());
        }
        self.status_for(None)
    }

    pub(crate) async fn status(&self) -> HostStatus {
        let port = self.running.lock().await.as_ref().map(|host| host.port);
        self.status_for(port)
    }

    pub(crate) fn create_pairing_code(&self) -> PairingCode {
        let code = format!("{:06}", rand::rng().random_range(0..1_000_000));
        let expires_at = Utc::now().timestamp() + 300;
        *self.state.pairing.lock().unwrap() = Some(PairingWindow {
            code: code.clone(),
            expires_at,
            failures: 0,
            locked_until: 0,
        });
        PairingCode {
            code,
            expires_at: chrono::DateTime::from_timestamp(expires_at, 0)
                .unwrap()
                .to_rfc3339(),
        }
    }

    fn status_for(&self, port: Option<u16>) -> HostStatus {
        HostStatus {
            enabled: port.is_some(),
            port,
            host_id: self.state.host_id.clone(),
            address: port.and_then(|_| local_ip_address()),
        }
    }
}

fn local_ip_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:80").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

type HttpError = (StatusCode, Json<Value>);

fn http_error(status: StatusCode, code: &str, message: &str) -> HttpError {
    (status, Json(json!({ "code": code, "message": message })))
}

async fn pair(
    State(state): State<HostState>,
    Json(request): Json<PairRequest>,
) -> Result<Json<PairResponse>, HttpError> {
    let now = Utc::now().timestamp();
    {
        let mut pairing = state.pairing.lock().unwrap();
        let window = pairing.as_mut().ok_or_else(|| {
            http_error(
                StatusCode::PRECONDITION_REQUIRED,
                "pairing_closed",
                "请先在 Windows 端生成配对码",
            )
        })?;
        if now > window.expires_at || now < window.locked_until {
            return Err(http_error(
                StatusCode::TOO_MANY_REQUESTS,
                "pairing_unavailable",
                "配对码已过期或暂时锁定",
            ));
        }
        if request.code != window.code {
            window.failures += 1;
            if window.failures >= 5 {
                window.locked_until = now + 60;
                window.failures = 0;
            }
            return Err(http_error(
                StatusCode::UNAUTHORIZED,
                "pairing_code",
                "配对码不正确",
            ));
        }
        *pairing = None;
    }
    let mut secret_bytes = [0u8; 32];
    rand::rng().fill(&mut secret_bytes);
    let secret = hex::encode(secret_bytes);
    state
        .credentials
        .set(&format!("sync-device-{}", request.device_id), &secret)
        .map_err(|_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "credential_store",
                "无法保存设备密钥",
            )
        })?;
    state.db.lock().unwrap().execute(
        "INSERT INTO paired_devices(device_id,display_name,paired_at,revoked_at) VALUES(?,?,?,NULL) ON CONFLICT(device_id) DO UPDATE SET display_name=excluded.display_name,paired_at=excluded.paired_at,revoked_at=NULL",
        params![request.device_id,request.display_name,Utc::now().to_rfc3339()],
    ).map_err(|_| http_error(StatusCode::INTERNAL_SERVER_ERROR, "database", "无法保存配对设备"))?;
    Ok(Json(PairResponse {
        host_id: state.host_id,
        host_name: "Windows 声笺".into(),
        secret,
    }))
}

async fn progress(
    State(state): State<HostState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<ApplyResult>, HttpError> {
    if body.len() > 64 * 1024 {
        return Err(http_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload",
            "同步数据过大",
        ));
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "signature", "缺少签名信息"))
    };
    let device_id = header("x-mimo-device")?;
    let timestamp: i64 = header("x-mimo-timestamp")?
        .parse()
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "timestamp", "时间戳无效"))?;
    let nonce = header("x-mimo-nonce")?;
    let signature = header("x-mimo-signature")?;
    let active = state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT revoked_at IS NULL FROM paired_devices WHERE device_id=?",
            [&device_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map_err(|_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "设备验证失败",
            )
        })?
        .unwrap_or(false);
    if !active {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "device",
            "设备未配对或已撤销",
        ));
    }
    let secret = state
        .credentials
        .get(&format!("sync-device-{device_id}"))
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不可用"))?
        .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不存在"))?;
    if !verify(
        secret.as_bytes(),
        "POST",
        "/v1/progress",
        timestamp,
        &nonce,
        &body,
        &signature,
    ) {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "signature",
            "签名无效",
        ));
    }
    if !state
        .replay
        .lock()
        .unwrap()
        .accept(&device_id, &nonce, timestamp, Utc::now().timestamp())
    {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "replay",
            "请求已过期或重复",
        ));
    }
    let dto: ProgressDto = serde_json::from_slice(&body)
        .map_err(|_| http_error(StatusCode::BAD_REQUEST, "json", "同步数据格式无效"))?;
    let result = apply_client_progress(&mut state.db.lock().unwrap(), &dto).map_err(|_| {
        http_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "database",
            "无法应用阅读进度",
        )
    })?;
    Ok(Json(result))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullRequest {
    book_fingerprint: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SnapshotResponse {
    pub(crate) progress: Option<ProgressDto>,
    pub(crate) revision: i64,
}

async fn pull(
    State(state): State<HostState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<SnapshotResponse>, HttpError> {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "signature", "缺少签名信息"))
    };
    let device_id = get("x-mimo-device")?;
    let timestamp: i64 = get("x-mimo-timestamp")?
        .parse()
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "timestamp", "时间戳无效"))?;
    let nonce = get("x-mimo-nonce")?;
    let signature = get("x-mimo-signature")?;
    let active = state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT revoked_at IS NULL FROM paired_devices WHERE device_id=?",
            [&device_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map_err(|_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "设备验证失败",
            )
        })?
        .unwrap_or(false);
    if !active {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "device",
            "设备未配对或已撤销",
        ));
    }
    let secret = state
        .credentials
        .get(&format!("sync-device-{device_id}"))
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不可用"))?
        .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不存在"))?;
    if !verify(
        secret.as_bytes(),
        "POST",
        "/v1/pull",
        timestamp,
        &nonce,
        &body,
        &signature,
    ) || !state.replay.lock().unwrap().accept(
        &device_id,
        &nonce,
        timestamp,
        Utc::now().timestamp(),
    ) {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "signature",
            "签名无效或请求重复",
        ));
    }
    let request: PullRequest = serde_json::from_slice(&body)
        .map_err(|_| http_error(StatusCode::BAD_REQUEST, "json", "请求格式无效"))?;
    let snapshot = host_snapshot(&mut state.db.lock().unwrap(), &request.book_fingerprint)
        .map_err(|_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "无法读取主机进度",
            )
        })?;
    Ok(Json(match snapshot {
        Some((progress, revision)) => SnapshotResponse {
            progress: Some(progress),
            revision,
        },
        None => SnapshotResponse {
            progress: None,
            revision: 0,
        },
    }))
}

fn authenticate_request(
    state: &HostState,
    headers: &HeaderMap,
    body: &[u8],
    path: &str,
) -> Result<(), HttpError> {
    let get = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned)
            .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "signature", "缺少签名信息"))
    };
    let device_id = get("x-mimo-device")?;
    let timestamp: i64 = get("x-mimo-timestamp")?
        .parse()
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "timestamp", "时间戳无效"))?;
    let nonce = get("x-mimo-nonce")?;
    let signature = get("x-mimo-signature")?;
    let active = state
        .db
        .lock()
        .unwrap()
        .query_row(
            "SELECT revoked_at IS NULL FROM paired_devices WHERE device_id=?",
            [&device_id],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map_err(|_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "设备验证失败",
            )
        })?
        .unwrap_or(false);
    if !active {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "device",
            "设备未配对或已撤销",
        ));
    }
    let secret = state
        .credentials
        .get(&format!("sync-device-{device_id}"))
        .map_err(|_| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不可用"))?
        .ok_or_else(|| http_error(StatusCode::UNAUTHORIZED, "device", "设备密钥不存在"))?;
    if !verify(
        secret.as_bytes(),
        "POST",
        path,
        timestamp,
        &nonce,
        body,
        &signature,
    ) || !state.replay.lock().unwrap().accept(
        &device_id,
        &nonce,
        timestamp,
        Utc::now().timestamp(),
    ) {
        return Err(http_error(
            StatusCode::UNAUTHORIZED,
            "signature",
            "签名无效或请求重复",
        ));
    }
    Ok(())
}

async fn conflicts(
    State(state): State<HostState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Vec<ConflictRecord>>, HttpError> {
    authenticate_request(&state, &headers, &body, "/v1/conflicts")?;
    Ok(Json(list_conflicts(&state.db.lock().unwrap()).map_err(
        |_| {
            http_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "database",
                "无法读取冲突",
            )
        },
    )?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResolveRequest {
    conflict_id: String,
    choice: ConflictChoice,
}

async fn resolve(
    State(state): State<HostState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<SnapshotResponse>, HttpError> {
    authenticate_request(&state, &headers, &body, "/v1/conflicts/resolve")?;
    let request: ResolveRequest = serde_json::from_slice(&body)
        .map_err(|_| http_error(StatusCode::BAD_REQUEST, "json", "请求格式无效"))?;
    let (progress, revision) = resolve_conflict(
        &mut state.db.lock().unwrap(),
        &request.conflict_id,
        request.choice,
    )
    .map_err(|_| http_error(StatusCode::BAD_REQUEST, "conflict", "无法解决冲突"))?;
    Ok(Json(SnapshotResponse {
        progress: Some(progress),
        revision,
    }))
}

#[cfg(test)]
mod tests {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn info_route_reports_the_protocol_without_private_data() {
        let response = router_for_tests()
            .oneshot(
                Request::builder()
                    .uri("/v1/info")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["protocolVersion"], 1);
        assert!(json.get("apiKey").is_none());
        assert!(json.get("pairingCode").is_none());
    }
}
