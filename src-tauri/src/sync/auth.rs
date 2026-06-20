use std::collections::{HashSet, VecDeque};

use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use super::protocol::SYNC_PROTOCOL_VERSION;

type HmacSha256 = Hmac<Sha256>;

pub(crate) fn sign(
    secret: &[u8],
    method: &str,
    path: &str,
    timestamp: i64,
    nonce: &str,
    body: &[u8],
) -> String {
    let body_hash = hex::encode(Sha256::digest(body));
    let canonical = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        SYNC_PROTOCOL_VERSION,
        method.to_ascii_uppercase(),
        path,
        timestamp,
        nonce,
        body_hash
    );
    let mut mac = HmacSha256::new_from_slice(secret).expect("HMAC accepts any key size");
    mac.update(canonical.as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub(crate) fn verify(
    secret: &[u8],
    method: &str,
    path: &str,
    timestamp: i64,
    nonce: &str,
    body: &[u8],
    signature: &str,
) -> bool {
    let Ok(expected) = hex::decode(signature) else {
        return false;
    };
    let body_hash = hex::encode(Sha256::digest(body));
    let canonical = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        SYNC_PROTOCOL_VERSION,
        method.to_ascii_uppercase(),
        path,
        timestamp,
        nonce,
        body_hash
    );
    let Ok(mut mac) = HmacSha256::new_from_slice(secret) else {
        return false;
    };
    mac.update(canonical.as_bytes());
    mac.verify_slice(&expected).is_ok()
}

pub(crate) struct ReplayGuard {
    capacity: usize,
    clock_window_seconds: i64,
    seen: HashSet<String>,
    order: VecDeque<String>,
}

impl ReplayGuard {
    pub(crate) fn new(capacity: usize, clock_window_seconds: i64) -> Self {
        Self {
            capacity: capacity.max(1),
            clock_window_seconds,
            seen: HashSet::new(),
            order: VecDeque::new(),
        }
    }

    pub(crate) fn accept(
        &mut self,
        device_id: &str,
        nonce: &str,
        timestamp: i64,
        now: i64,
    ) -> bool {
        if (now - timestamp).abs() > self.clock_window_seconds {
            return false;
        }
        let key = format!("{device_id}:{nonce}");
        if !self.seen.insert(key.clone()) {
            return false;
        }
        self.order.push_back(key);
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.pop_front() {
                self.seen.remove(&oldest);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_covers_method_path_body_and_nonce() {
        let secret = b"paired secret";
        let base = sign(
            secret,
            "POST",
            "/v1/progress",
            100,
            "nonce-a",
            br#"{"x":1}"#,
        );
        assert_ne!(
            base,
            sign(secret, "GET", "/v1/progress", 100, "nonce-a", br#"{"x":1}"#)
        );
        assert_ne!(
            base,
            sign(secret, "POST", "/v1/info", 100, "nonce-a", br#"{"x":1}"#)
        );
        assert_ne!(
            base,
            sign(
                secret,
                "POST",
                "/v1/progress",
                100,
                "nonce-b",
                br#"{"x":1}"#
            )
        );
        assert!(!verify(
            secret,
            "POST",
            "/v1/progress",
            100,
            "nonce-a",
            br#"{"x":2}"#,
            &base
        ));
    }

    #[test]
    fn replay_guard_accepts_nonce_once_and_rejects_expired_requests() {
        let mut guard = ReplayGuard::new(8, 300);
        assert!(guard.accept("device-a", "nonce-a", 1_000, 1_100));
        assert!(!guard.accept("device-a", "nonce-a", 1_000, 1_101));
        assert!(!guard.accept("device-a", "nonce-b", 500, 1_100));
    }
}
