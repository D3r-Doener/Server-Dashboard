//! Verschlüsselte Konfiguration: Argon2id + ChaCha20-Poly1305.
use argon2::Argon2;
use chacha20poly1305::{aead::Aead, ChaCha20Poly1305, KeyInit};
use serde::{Deserialize, Serialize};
use std::path::Path;

const MAGIC: &[u8] = b"MPC1";

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Script {
    pub name: String,
    pub dir: String,
    pub cmd: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Link {
    pub name: String,
    pub url: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Settings {
    pub interval: u64,
    pub accent: String,
    pub system_services: bool,
    pub scripts: Vec<Script>,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default = "yes")]
    pub alerts: bool,
    #[serde(default)]
    pub backup_dirs: Vec<String>,
    /// 0 = nur von Hand
    #[serde(default)]
    pub backup_hours: u32,
    #[serde(default)]
    pub playit_addr: String,
    /// Vorwarnzeit für Minecraft-Spieler in Minuten
    #[serde(default = "five")]
    pub warn_minutes: u32,
    #[serde(default = "warn_text")]
    pub warn_text: String,
    /// Großer Titel und Töne; sonst nur Chat und kleine Zeile über der Leiste
    #[serde(default)]
    pub warn_loud: bool,
    /// Warnschwellen, 0 = aus
    #[serde(default = "ninety")]
    pub alert_disk: u32,
    #[serde(default = "eighty")]
    pub alert_temp: u32,
    #[serde(default = "yes")]
    pub alert_crash: bool,
    #[serde(default = "ten")]
    pub backup_keep: u32,
}

fn five() -> u32 { 5 }
fn ten() -> u32 { 10 }
fn eighty() -> u32 { 80 }
fn ninety() -> u32 { 90 }
fn warn_text() -> String {
    "Achtung: Der Server wird in {min} Minuten abgeschaltet!".into()
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { interval: 3, accent: "#4fd8ab".into(), system_services: false, scripts: vec![], links: vec![], alerts: true, backup_dirs: vec![], backup_hours: 0, playit_addr: String::new(),
            warn_minutes: five(), warn_text: warn_text(), warn_loud: false, alert_disk: ninety(), alert_temp: eighty(), alert_crash: true, backup_keep: ten() }
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Data {
    /// Letzter bekannter Zeitplan, auch ohne laufenden Server sichtbar
    #[serde(default)]
    pub plan: Option<CachedPlan>,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub key_seed: String,
    pub host_fp: String,
    pub mac: String,
    pub broadcast: String,
    pub settings: Settings,
    #[serde(default)]
    pub crafty: Option<Crafty>,
    /// Backup-Ordner auf diesem PC; kommt nur aus dem Ordnerdialog
    #[serde(default)]
    pub backup_target: String,
    #[serde(default)]
    pub backup_last: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct CachedPlan {
    pub tz: String,
    pub days: Vec<crate::plan::Day>,
    /// Crafty-Server für den Zeitplan, leer = alle
    #[serde(default)]
    pub mc_server: String,
    /// Geändert, aber noch nicht auf dem Server
    pub pending: bool,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Crafty {
    pub user: String,
    pub pass: String,
    pub port: u16,
}

fn derive(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let mut key = [0u8; 32];
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|e| e.to_string())?;
    Ok(key)
}

pub fn save(path: &Path, password: &str, data: &Data) -> Result<(), String> {
    let salt: [u8; 16] = rand::random();
    let nonce: [u8; 12] = rand::random();
    let key = derive(password, &salt)?;
    let cipher = ChaCha20Poly1305::new(&key.into());
    let plain = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    let sealed = cipher.encrypt(&nonce.into(), plain.as_slice()).map_err(|e| e.to_string())?;
    let out = [MAGIC, &salt, &nonce, &sealed].concat();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, out).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load(path: &Path, password: &str) -> Result<Data, String> {
    let raw = std::fs::read(path).map_err(|e| e.to_string())?;
    if raw.len() < 32 || &raw[..4] != MAGIC {
        return Err("Konfigurationsdatei ist beschädigt".into());
    }
    let key = derive(password, &raw[4..20])?;
    let cipher = ChaCha20Poly1305::new(&key.into());
    let nonce: [u8; 12] = raw[20..32].try_into().unwrap();
    let plain = cipher.decrypt(&nonce.into(), &raw[32..]).map_err(|_| "Falsches Passwort".to_string())?;
    serde_json::from_slice(&plain).map_err(|e| e.to_string())
}
