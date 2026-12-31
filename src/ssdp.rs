use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Duration;
use tokio::net::UdpSocket;

#[derive(Clone, Debug)]
pub struct DiscoveredTv {
    pub name: String,
    pub ip: String,
    pub mac: String,
}

pub async fn discover_lg_tvs() -> Vec<DiscoveredTv> {
    let mut results = Vec::new();
    let mut seen_ips = HashSet::new();

    let socket = match UdpSocket::bind("0.0.0.0:0").await {
        Ok(s) => s,
        Err(_) => return results,
    };

    let _ = socket.set_broadcast(true);
    let msearch = concat!(
        "M-SEARCH * HTTP/1.1\r\n",
        "HOST: 239.255.255.250:1900\r\n",
        "MAN: \"ssdp:discover\"\r\n",
        "MX: 3\r\n",
        "ST: urn:lge-com:service:webos-second-screen:1\r\n\r\n"
    );

    let dest: SocketAddr = "239.255.255.250:1900".parse().unwrap();
    let _ = socket.send_to(msearch.as_bytes(), dest).await;

    let mut buf = [0u8; 2048];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);

    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, addr))) => {
                let resp = String::from_utf8_lossy(&buf[..len]);
                let ip = addr.ip().to_string();
                if seen_ips.insert(ip.clone()) {
                    let name = if resp.to_lowercase().contains("webos") {
                        "LG WebOS TV".to_string()
                    } else {
                        "LG Smart TV".to_string()
                    };
                    results.push(DiscoveredTv {
                        name,
                        ip,
                        mac: String::new(),
                    });
                }
            }
            _ => break,
        }
    }

    results
}
