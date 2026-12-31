use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::{connect_async, tungstenite::Message};

#[derive(Serialize, Deserialize, Default)]
pub struct SavedConfig {
    pub ip: String,
    pub mac: String,
    pub client_key: Option<String>,
}

fn config_path() -> PathBuf {
    let base = dirs::config_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("lg-webos-remote").join("config.json")
}

pub fn load_config() -> SavedConfig {
    let path = config_path();
    if let Ok(data) = std::fs::read_to_string(path) {
        if let Ok(cfg) = serde_json::from_str(&data) {
            return cfg;
        }
    }
    SavedConfig::default()
}

pub fn save_config(cfg: &SavedConfig) {
    let path = config_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(data) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(path, data);
    }
}

pub enum WebOsCmd {
    Request(String, Value),
    PointerKey(String),
    PointerMove(f32, f32),
    PointerClick,
}

#[derive(Clone)]
pub struct WebOsClient {
    tx: Arc<Mutex<Option<mpsc::UnboundedSender<WebOsCmd>>>>,
}

impl WebOsClient {
    pub fn new() -> Self {
        Self {
            tx: Arc::new(Mutex::new(None)),
        }
    }

    pub async fn connect(
        &self,
        ip: String,
        mac: String,
        status_cb: impl Fn(String, bool) + Send + Sync + 'static,
    ) {
        let mut cfg = load_config();
        cfg.ip = ip.clone();
        if !mac.is_empty() {
            cfg.mac = mac;
        }
        save_config(&cfg);

        let url_ws = format!("ws://{}:3000", ip);
        let url_wss = format!("wss://{}:3001", ip);

        let ws_stream = match connect_async(&url_ws).await {
            Ok((stream, _)) => stream,
            Err(_) => match connect_async(&url_wss).await {
                Ok((stream, _)) => stream,
                Err(e) => {
                    status_cb(format!("Connect failed: {}", e), false);
                    return;
                }
            },
        };

        status_cb("Pairing with TV...".to_string(), false);

        let (mut write, mut read) = ws_stream.split();
        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<WebOsCmd>();
        *self.tx.lock().await = Some(cmd_tx.clone());

        let mut register_payload = json!({
            "forcePairing": false,
            "pairingType": "PROMPT",
            "manifest": {
                "manifestVersion": 1,
                "appVersion": "1.0.0",
                "signed": {
                    "created": "20240101",
                    "appId": "com.tunqtunq.lgremote",
                    "vendorId": "com.tunqtunq",
                    "localizedAppNames": { "": "LG WebOS Remote" },
                    "localizedVendorNames": { "": "tunqtunq" },
                    "permissions": [
                        "LAUNCH", "LAUNCH_WEBAPP", "APP_TO_APP", "CLOSE",
                        "CONTROL_AUDIO", "CONTROL_DISPLAY", "CONTROL_INPUT_JOYSTICK",
                        "CONTROL_INPUT_MEDIA_RECORDING", "CONTROL_INPUT_MEDIA_PLAYBACK",
                        "CONTROL_INPUT_TV", "CONTROL_POWER", "CONTROL_INPUT_TEXT",
                        "CONTROL_MOUSE_AND_KEYBOARD", "READ_INSTALLED_APPS",
                        "READ_LGE_SDX", "READ_NOTIFICATIONS", "READ_POWER_STATE",
                        "READ_CURRENT_CHANNEL", "READ_RUNNING_APPS", "WRITE_NOTIFICATION_TOAST"
                    ],
                    "serial": "20240101"
                }
            }
        });

        if let Some(key) = &cfg.client_key {
            register_payload["client-key"] = json!(key);
        }

        let reg_msg = json!({
            "type": "register",
            "id": "register_0",
            "payload": register_payload
        });

        if write
            .send(Message::Text(reg_msg.to_string().into()))
            .await
            .is_err()
        {
            status_cb("Failed to send register".to_string(), false);
            return;
        }

        let pointer_tx = Arc::new(Mutex::new(None::<mpsc::UnboundedSender<String>>));
        let pointer_tx_read = pointer_tx.clone();
        let req_id = Arc::new(AtomicU64::new(1));
        let status_cb = Arc::new(status_cb);
        let status_cb_read = status_cb.clone();

        tokio::spawn(async move {
            while let Some(Ok(msg)) = read.next().await {
                if let Message::Text(txt) = msg {
                    if let Ok(val) = serde_json::from_str::<Value>(&txt) {
                        let msg_type = val["type"].as_str().unwrap_or("");
                        let id = val["id"].as_str().unwrap_or("");

                        if msg_type == "registered" {
                            if let Some(key) = val["payload"]["client-key"].as_str() {
                                let mut c = load_config();
                                c.client_key = Some(key.to_string());
                                save_config(&c);
                            }
                            status_cb_read("Connected".to_string(), true);
                            let _ = cmd_tx.send(WebOsCmd::Request(
                                "ssap://com.webos.service.networkinput/getPointerInputSocket"
                                    .to_string(),
                                json!({}),
                            ));
                        } else if id.starts_with("ptr_") || val["payload"]["socketPath"].is_string()
                        {
                            if let Some(sock_path) = val["payload"]["socketPath"].as_str() {
                                if let Ok((p_stream, _)) = connect_async(sock_path).await {
                                    let (mut p_write, _) = p_stream.split();
                                    let (ptx, mut prx) = mpsc::unbounded_channel::<String>();
                                    *pointer_tx_read.lock().await = Some(ptx);
                                    tokio::spawn(async move {
                                        while let Some(p_msg) = prx.recv().await {
                                            if p_write
                                                .send(Message::Text(p_msg.into()))
                                                .await
                                                .is_err()
                                            {
                                                break;
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    }
                }
            }
            status_cb_read("Disconnected".to_string(), false);
        });

        tokio::spawn(async move {
            while let Some(cmd) = cmd_rx.recv().await {
                match cmd {
                    WebOsCmd::Request(uri, payload) => {
                        let id_num = req_id.fetch_add(1, Ordering::Relaxed);
                        let id = if uri.contains("getPointerInputSocket") {
                            format!("ptr_{}", id_num)
                        } else {
                            format!("req_{}", id_num)
                        };
                        let msg = json!({
                            "type": "request",
                            "id": id,
                            "uri": uri,
                            "payload": payload
                        });
                        if write
                            .send(Message::Text(msg.to_string().into()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    WebOsCmd::PointerKey(key) => {
                        if let Some(ptx) = pointer_tx.lock().await.as_ref() {
                            let _ = ptx.send(format!("type:button\nname:{}\n\n", key));
                        }
                    }
                    WebOsCmd::PointerMove(dx, dy) => {
                        if let Some(ptx) = pointer_tx.lock().await.as_ref() {
                            let _ = ptx.send(format!(
                                "type:move\ndx:{}\ndy:{}\ndown:0\n\n",
                                dx.round() as i32,
                                dy.round() as i32
                            ));
                        }
                    }
                    WebOsCmd::PointerClick => {
                        if let Some(ptx) = pointer_tx.lock().await.as_ref() {
                            let _ = ptx.send("type:click\n\n".to_string());
                        }
                    }
                }
            }
        });
    }

    pub async fn send(&self, cmd: WebOsCmd) {
        if let Some(tx) = self.tx.lock().await.as_ref() {
            let _ = tx.send(cmd);
        }
    }
}
