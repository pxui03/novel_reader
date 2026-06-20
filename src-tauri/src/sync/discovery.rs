use std::{collections::HashMap, net::IpAddr, time::Duration};

use serde::{Deserialize, Serialize};
use tokio::{
    net::UdpSocket,
    sync::broadcast,
    time::{timeout, Instant},
};

use super::protocol::SYNC_PROTOCOL_VERSION;

pub(crate) const DISCOVERY_PORT: u16 = 45_873;
const DISCOVERY_QUERY: &[u8] = b"MIMO_DISCOVER_V1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiscoveredHost {
    pub(crate) host_id: String,
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) protocol_version: u16,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Announcement {
    app: String,
    host_id: String,
    name: String,
    protocol_version: u16,
    port: u16,
}

fn parse_announcement(bytes: &[u8], sender_ip: IpAddr) -> Option<DiscoveredHost> {
    let value: Announcement = serde_json::from_slice(bytes).ok()?;
    if value.app != "mimo-reader"
        || value.protocol_version != SYNC_PROTOCOL_VERSION
        || value.port == 0
    {
        return None;
    }
    Some(DiscoveredHost {
        host_id: value.host_id,
        name: value.name,
        address: format!("{sender_ip}:{}", value.port),
        protocol_version: value.protocol_version,
    })
}

pub(crate) async fn run_responder(
    tcp_port: u16,
    host_id: String,
    mut shutdown: broadcast::Receiver<()>,
) -> std::io::Result<()> {
    let socket = UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).await?;
    let payload = serde_json::to_vec(&Announcement {
        app: "mimo-reader".into(),
        host_id,
        name: "Windows 声笺".into(),
        protocol_version: SYNC_PROTOCOL_VERSION,
        port: tcp_port,
    })
    .expect("announcement is serializable");
    let mut buffer = [0u8; 128];
    loop {
        tokio::select! {
            _ = shutdown.recv() => break,
            received = socket.recv_from(&mut buffer) => {
                let (length, peer) = received?;
                if &buffer[..length] == DISCOVERY_QUERY {
                    let _ = socket.send_to(&payload, peer).await;
                }
            }
        }
    }
    Ok(())
}

pub(crate) async fn discover_hosts() -> std::io::Result<Vec<DiscoveredHost>> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).await?;
    socket.set_broadcast(true)?;
    socket
        .send_to(DISCOVERY_QUERY, ("255.255.255.255", DISCOVERY_PORT))
        .await?;
    let _ = socket
        .send_to(DISCOVERY_QUERY, ("127.0.0.1", DISCOVERY_PORT))
        .await;
    let deadline = Instant::now() + Duration::from_millis(1400);
    let mut found = HashMap::new();
    let mut buffer = [0u8; 2048];
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let Ok(Ok((length, peer))) = timeout(remaining, socket.recv_from(&mut buffer)).await else {
            break;
        };
        if let Some(host) = parse_announcement(&buffer[..length], peer.ip()) {
            found.insert(host.host_id.clone(), host);
        }
    }
    Ok(found.into_values().collect())
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;

    #[test]
    fn discovery_uses_sender_ip_and_rejects_protocol_mismatch() {
        let payload = r#"{"app":"mimo-reader","hostId":"host-1","name":"Windows 声笺","protocolVersion":1,"port":43123}"#;
        let host = parse_announcement(
            payload.as_bytes(),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 9)),
        )
        .unwrap();
        assert_eq!(host.address, "192.168.1.9:43123");
        assert_eq!(host.host_id, "host-1");

        let incompatible = payload.replace("\"protocolVersion\":1", "\"protocolVersion\":2");
        assert!(
            parse_announcement(incompatible.as_bytes(), IpAddr::V4(Ipv4Addr::LOCALHOST)).is_none()
        );
    }
}
