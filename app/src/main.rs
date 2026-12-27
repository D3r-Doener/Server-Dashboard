#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use minicore::russh::{client::Msg, ChannelMsg, ChannelWriteHalf};
use minicore::Core;
use serde_json::{json, Value};
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::Mutex;

struct Term(Mutex<Option<ChannelWriteHalf<Msg>>>);

/// Lokale Pfade kommen nur aus dem Dateidialog, nie aus der Oberfläche.
#[tauri::command]
async fn api(window: WebviewWindow, core: State<'_, Core>, term: State<'_, Term>, cmd: String, mut args: Value) -> Result<Value, String> {
    only_main(&window)?;
    match cmd.as_str() {
        "download" => {
            let name = args["name"].as_str().unwrap_or("datei").to_string();
            let Some(file) = rfd::AsyncFileDialog::new().set_file_name(name).save_file().await else {
                return Ok(json!(false));
            };
            args["local"] = json!(file.path().to_string_lossy());
            core.call("download", args).await?;
            Ok(json!(true))
        }
        "upload" => {
            let local = match args["retry"].as_str() {
                // Nach "Überschreiben?" dieselbe Datei verwenden
                Some(_) => core_last_upload().lock().await.clone(),
                None => {
                    let Some(file) = rfd::AsyncFileDialog::new().pick_file().await else {
                        return Ok(json!(false));
                    };
                    let p = file.path().to_path_buf();
                    *core_last_upload().lock().await = p.clone();
                    p
                }
            };
            let name = local.file_name().ok_or("Keine Datei gewählt")?.to_string_lossy().into_owned();
            args["path"] = json!(format!("{}/{}", args["dir"].as_str().unwrap_or(".").trim_end_matches('/'), name));
            args["local"] = json!(local.to_string_lossy());
            core.call("upload", args).await?;
            Ok(json!(true))
        }
        "backup_target" => {
            let Some(dir) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return Ok(json!(false));
            };
            core.call("backup_target", json!({ "local": dir.path().to_string_lossy() })).await?;
            Ok(json!(true))
        }
        "lock" | "forget" | "reset" => {
            *term.0.lock().await = None;
            close_web_windows(&window);
            core.call(&cmd, args).await
        }
        _ => core.call(&cmd, args).await,
    }
}

fn core_last_upload() -> &'static Mutex<std::path::PathBuf> {
    static LAST: std::sync::OnceLock<Mutex<std::path::PathBuf>> = std::sync::OnceLock::new();
    LAST.get_or_init(Default::default)
}

#[tauri::command]
async fn term_start(window: WebviewWindow, core: State<'_, Core>, term: State<'_, Term>, id: u32, cols: u32, rows: u32) -> Result<(), String> {
    only_main(&window)?;
    let conn = core.conn().await?;
    let ch = conn.handle.channel_open_session().await.map_err(|_| "OFFLINE")?;
    ch.request_pty(false, "xterm-256color", cols, rows, 0, 0, &[]).await.map_err(|e| e.to_string())?;
    ch.request_shell(false).await.map_err(|e| e.to_string())?;
    let (mut read, write) = ch.split();
    if let Some(old) = term.0.lock().await.replace(write) {
        let _ = old.close().await;
    }
    tauri::async_runtime::spawn(async move {
        while let Some(msg) = read.wait().await {
            match msg {
                ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                    let _ = window.emit("term", json!({ "id": id, "data": data.to_vec() }));
                }
                _ => {}
            }
        }
        let _ = window.emit("term-end", id);
    });
    Ok(())
}

#[tauri::command]
async fn term_stop(window: WebviewWindow, term: State<'_, Term>) -> Result<(), String> {
    only_main(&window)?;
    if let Some(w) = term.0.lock().await.take() {
        let _ = w.close().await;
    }
    Ok(())
}

#[tauri::command]
async fn term_input(window: WebviewWindow, term: State<'_, Term>, data: String) -> Result<(), String> {
    only_main(&window)?;
    if let Some(w) = term.0.lock().await.as_ref() {
        w.data_bytes(data.into_bytes()).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
async fn term_resize(window: WebviewWindow, term: State<'_, Term>, cols: u32, rows: u32) -> Result<(), String> {
    only_main(&window)?;
    if let Some(w) = term.0.lock().await.as_ref() {
        w.window_change(cols, rows, 0, 0).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Öffnet eine gespeicherte Weboberfläche. Die Adresse kommt aus der verschlüsselten Konfiguration.
#[tauri::command]
async fn open_link(window: WebviewWindow, core: State<'_, Core>, index: usize, browser: bool) -> Result<(), String> {
    only_main(&window)?;
    let config = core.call("config", json!({})).await?;
    let link = &config["settings"]["links"][index];
    let url = link["url"].as_str().filter(|u| minicore::web_url(u)).ok_or("Adresse ungültig")?;
    if browser {
        // Chrome, falls installiert; sonst der Standardbrowser
        let chrome = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|d| std::path::PathBuf::from(d).join(r"Google\Chrome\Application\chrome.exe"))
            .find(|p| p.exists());
        if let Some(chrome) = chrome {
            std::process::Command::new(chrome).arg(url).spawn().map_err(|e| e.to_string())?;
            return Ok(());
        }
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok(());
    }
    let app = window.app_handle();
    let label = format!("web-{index}");
    if let Some(open) = app.get_webview_window(&label) {
        // Adresse kann sich geändert haben
        open.close().map_err(|e| e.to_string())?;
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    let parsed: tauri::Url = url.parse().map_err(|_| "Adresse ungültig")?;
    WebviewWindowBuilder::new(app, label, WebviewUrl::External(parsed))
        .title(link["name"].as_str().unwrap_or("Weboberfläche"))
        .inner_size(1200.0, 800.0)
        .on_navigation(|u| matches!(u.scheme(), "http" | "https"))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Fremde Webseiten dürfen keine App-Befehle aufrufen.
fn only_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" { Ok(()) } else { Err("Nicht erlaubt".into()) }
}

fn close_web_windows(window: &WebviewWindow) {
    for (label, w) in window.app_handle().webview_windows() {
        if label.starts_with("web-") {
            let _ = w.close();
        }
    }
}

/// Windows-Benachrichtigung. Der Text geht über Umgebungsvariablen, nicht in den Befehl.
#[tauri::command]
fn notify(window: WebviewWindow, title: String, body: String) -> Result<(), String> {
    only_main(&window)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const SCRIPT: &str = "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; $n = New-Object System.Windows.Forms.NotifyIcon; $n.Icon = [System.Drawing.SystemIcons]::Warning; $n.Visible = $true; $n.ShowBalloonTip(8000, $env:MPC_TITLE, $env:MPC_BODY, 'Warning'); Start-Sleep -Seconds 9; $n.Dispose()";
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
            .env("MPC_TITLE", title.chars().take(60).collect::<String>())
            .env("MPC_BODY", body.chars().take(200).collect::<String>())
            .creation_flags(0x0800_0000) // ohne Konsolenfenster
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    let _ = (title, body);
    Ok(())
}

/// Name der Bildschirm-Übertragung (spacedesk, RDP …), auf der das Fenster liegt.
#[cfg(windows)]
fn virtual_screen(window: &WebviewWindow) -> Option<String> {
    #[repr(C)]
    struct Device { cb: u32, name: [u16; 32], string: [u16; 128], flags: u32, id: [u16; 128], key: [u16; 128] }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayDevicesW(device: *const u16, index: u32, out: *mut Device, flags: u32) -> i32;
        fn GetSystemMetrics(index: i32) -> i32;
    }
    const KNOWN: &[&str] = &["spacedesk", "superdisplay", "duet", "splashtop", "xdisplay", "parsec", "deskreen", "twomon", "virtual display", "idd", "usb mobile monitor"];
    if unsafe { GetSystemMetrics(0x1000) } != 0 {
        return Some("Remotedesktop".into());
    }
    let text = |w: &[u16]| String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())]);
    let monitor = window.current_monitor().ok().flatten().and_then(|m| m.name().cloned()).unwrap_or_default();
    // Gespiegelt gibt es nur einen Bildschirm: dann zählt jede aktive Übertragung
    let single = window.available_monitors().map(|m| m.len() <= 1).unwrap_or(false);
    for index in 0..32 {
        let mut d: Device = unsafe { std::mem::zeroed() };
        d.cb = std::mem::size_of::<Device>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), index, &mut d, 0) } == 0 {
            break;
        }
        let string = text(&d.string);
        let low = string.to_lowercase();
        if d.flags & 1 != 0 && KNOWN.iter().any(|k| low.contains(k)) && (single || text(&d.name) == monitor) {
            return Some(string);
        }
    }
    None
}

#[cfg(not(windows))]
fn virtual_screen(_: &WebviewWindow) -> Option<String> {
    None
}

#[tauri::command]
fn screen(window: WebviewWindow) -> Option<String> {
    only_main(&window).ok()?;
    virtual_screen(&window)
}

/// Vergrößert die Oberfläche; bei kleinen Fenstern weniger, damit alles passt.
#[tauri::command]
fn set_big(window: WebviewWindow, big: bool) -> Result<(), String> {
    only_main(&window)?;
    let width = window.inner_size().map_err(|e| e.to_string())?.width as f64 / window.scale_factor().map_err(|e| e.to_string())?;
    let zoom = if big { (width / 820.0).clamp(1.1, 1.35) } else { 1.0 };
    window.set_zoom(zoom).map_err(|e| e.to_string())
}

/// Neue Version aus einer selbst gewählten Datei installieren. Der Pfad kommt nur aus dem Dateidialog.
#[tauri::command]
async fn update_app(window: WebviewWindow) -> Result<bool, String> {
    only_main(&window)?;
    let Some(file) = rfd::AsyncFileDialog::new().add_filter("Installationsdatei", &["zip", "exe"]).pick_file().await else {
        return Ok(false);
    };
    let path = file.path().to_path_buf();
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !name.starts_with("server-dashboard-setup") {
        return Err("Das ist keine Server-Dashboard-Installationsdatei".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Kurz warten, bis die App beendet ist; ZIP vorher in einen frischen Ordner entpacken
        const SCRIPT: &str = "$ErrorActionPreference='Stop'; Start-Sleep -Seconds 2; $f=$env:MPC_FILE; if ($f -like '*.zip') { $d=Join-Path $env:TEMP ('mpc-update-' + [guid]::NewGuid()); Expand-Archive -LiteralPath $f -DestinationPath $d; $f=Join-Path $d 'Server-Dashboard-Setup.exe' }; Start-Process -FilePath $f";
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", SCRIPT])
            .env("MPC_FILE", &path)
            .creation_flags(0x0800_0000)
            .spawn()
            .map_err(|e| e.to_string())?;
        window.app_handle().exit(0);
    }
    Ok(true)
}

#[tauri::command]
fn minimized(window: WebviewWindow) -> bool {
    window.is_minimized().unwrap_or(false)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_config_dir()?;
            app.manage(Core::new(dir.join("config.bin")));
            app.manage(Term(Mutex::new(None)));
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.app_handle().exit(0);
            }
        })
        .invoke_handler(tauri::generate_handler![api, term_start, term_stop, term_input, term_resize, minimized, open_link, notify, screen, set_big, update_app])
        .run(tauri::generate_context!())
        .expect("App konnte nicht gestartet werden");
}
