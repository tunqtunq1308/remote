mod ssdp;
mod webos;
mod wol;

use serde_json::json;
use slint::{ModelRc, SharedString, VecModel};
use std::rc::Rc;
use webos::{load_config, WebOsClient, WebOsCmd};

slint::include_modules!();

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: slint::android::AndroidApp) {
    slint::android::init(app).unwrap();
    run_app();
}

pub fn run_app() {
    let rt = tokio::runtime::Runtime::new().expect("Failed to create Tokio runtime");
    let _guard = rt.enter();

    let ui = AppWindow::new().expect("Failed to create UI");
    let cfg = load_config();
    ui.set_ip_input(SharedString::from(cfg.ip));
    ui.set_mac_input(SharedString::from(cfg.mac));

    let client = WebOsClient::new();

    // Scan SSDP
    {
        let ui_weak = ui.as_weak();
        let handle = rt.handle().clone();
        ui.on_scan_tvs(move || {
            let ui_weak = ui_weak.clone();
            handle.spawn(async move {
                let tvs = ssdp::discover_lg_tvs().await;
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = ui_weak.upgrade() {
                        let model: Vec<TvDevice> = tvs
                            .into_iter()
                            .map(|t| TvDevice {
                                name: SharedString::from(t.name),
                                ip: SharedString::from(t.ip),
                                mac: SharedString::from(t.mac),
                            })
                            .collect();
                        ui.set_discovered_tvs(ModelRc::from(Rc::new(VecModel::from(model))));
                    }
                });
            });
        });
    }

    // Connect
    {
        let ui_weak = ui.as_weak();
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_connect_tv(move |ip, mac| {
            let ui_weak = ui_weak.clone();
            let client = client.clone();
            let ip_str = ip.to_string();
            let mac_str = mac.to_string();
            handle.spawn(async move {
                client
                    .connect(ip_str, mac_str, move |status, connected| {
                        let ui_weak = ui_weak.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = ui_weak.upgrade() {
                                ui.set_status_text(SharedString::from(status));
                                ui.set_is_connected(connected);
                            }
                        });
                    })
                    .await;
            });
        });
    }

    // Wake-on-LAN
    {
        let ui_weak = ui.as_weak();
        ui.on_wake_tv(move |mac| {
            let res = wol::send_wol(&mac);
            if let Some(ui) = ui_weak.upgrade() {
                match res {
                    Ok(_) => ui.set_status_text(SharedString::from("WoL packet sent")),
                    Err(e) => ui.set_status_text(SharedString::from(format!("WoL error: {}", e))),
                }
            }
        });
    }

    // Power Off
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_power_off(move || {
            let client = client.clone();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://system/turnOff".to_string(),
                        json!({}),
                    ))
                    .await;
            });
        });
    }

    // D-Pad / Nav Keys
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_send_key(move |key| {
            let client = client.clone();
            let k = key.to_string();
            handle.spawn(async move {
                client.send(WebOsCmd::PointerKey(k)).await;
            });
        });
    }

    // Touchpad
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_move_cursor(move |dx, dy| {
            let client = client.clone();
            handle.spawn(async move {
                client.send(WebOsCmd::PointerMove(dx, dy)).await;
            });
        });
    }
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_click_cursor(move || {
            let client = client.clone();
            handle.spawn(async move {
                client.send(WebOsCmd::PointerClick).await;
            });
        });
    }

    // Volume & Channel
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_volume_up(move || {
            let client = client.clone();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://audio/volumeUp".to_string(),
                        json!({}),
                    ))
                    .await;
            });
        });
    }
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_volume_down(move || {
            let client = client.clone();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://audio/volumeDown".to_string(),
                        json!({}),
                    ))
                    .await;
            });
        });
    }
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        let muted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        ui.on_mute_toggle(move || {
            let client = client.clone();
            let m = !muted.load(std::sync::atomic::Ordering::Relaxed);
            muted.store(m, std::sync::atomic::Ordering::Relaxed);
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://audio/setMute".to_string(),
                        json!({ "mute": m }),
                    ))
                    .await;
            });
        });
    }
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_channel_up(move || {
            let client = client.clone();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://tv/channelUp".to_string(),
                        json!({}),
                    ))
                    .await;
            });
        });
    }
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_channel_down(move || {
            let client = client.clone();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://tv/channelDown".to_string(),
                        json!({}),
                    ))
                    .await;
            });
        });
    }

    // Launch App
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_launch_app(move |app_id| {
            let client = client.clone();
            let id = app_id.to_string();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://system.launcher/launch".to_string(),
                        json!({ "id": id }),
                    ))
                    .await;
            });
        });
    }

    // Text Input
    {
        let client = client.clone();
        let handle = rt.handle().clone();
        ui.on_send_text(move |txt| {
            let client = client.clone();
            let t = txt.to_string();
            handle.spawn(async move {
                client
                    .send(WebOsCmd::Request(
                        "ssap://com.webos.service.ime/insertText".to_string(),
                        json!({ "text": t, "replace": 0 }),
                    ))
                    .await;
            });
        });
    }

    ui.run().expect("UI run failed");
}
