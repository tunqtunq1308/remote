use std::net::UdpSocket;

pub fn send_wol(mac_str: &str) -> Result<(), String> {
    let hex: String = mac_str
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .collect();

    if hex.len() != 12 {
        return Err("Invalid MAC address".to_string());
    }

    let mut mac = [0u8; 6];
    for i in 0..6 {
        mac[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| "Invalid MAC hex".to_string())?;
    }

    let mut packet = [0xFFu8; 102];
    for i in 0..16 {
        let offset = 6 + i * 6;
        packet[offset..offset + 6].copy_from_slice(&mac);
    }

    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.set_broadcast(true).map_err(|e| e.to_string())?;
    socket
        .send_to(&packet, "255.255.255.255:9")
        .map_err(|e| e.to_string())?;

    Ok(())
}
