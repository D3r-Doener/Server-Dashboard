//! Crafty Controller, erreicht durch die SSH-Verbindung (127.0.0.1 auf dem Server).
use crate::ssh::Conn;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use tokio_rustls::rustls::crypto::{ring, verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio_rustls::rustls::{ClientConfig, DigitallySignedStruct, Error, SignatureScheme};

/// Crafty hat ein selbst signiertes Zertifikat. Die Gegenstelle ist schon durch
/// den geprüften SSH-Server-Schlüssel gesichert, das Ziel ist dessen localhost.
#[derive(Debug)]
struct Tunnelled(Arc<CryptoProvider>);

impl ServerCertVerifier for Tunnelled {
    fn verify_server_cert(&self, _: &CertificateDer, _: &[CertificateDer], _: &ServerName, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer, d: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, Error> {
        verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

pub async fn request(conn: &Conn, port: u16, method: &str, path: &str, token: Option<&str>, body: Option<&Value>) -> Result<(u16, Value), String> {
    send(conn, port, method, path, token, body.map(|b| ("application/json", b.to_string()))).await
}

/// Konsolenzeile ohne Farbcodes.
pub fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for x in chars.by_ref() {
                if x.is_ascii_alphabetic() {
                    break;
                }
            }
        } else if c == '§' {
            chars.next();
        } else if !c.is_control() {
            out.push(c);
        }
    }
    out
}

pub async fn send(conn: &Conn, port: u16, method: &str, path: &str, token: Option<&str>, body: Option<(&str, String)>) -> Result<(u16, Value), String> {
    let run = async {
        let channel = conn
            .handle
            .channel_open_direct_tcpip("127.0.0.1", port as u32, "127.0.0.1", 0)
            .await
            .map_err(|_| format!("Crafty antwortet nicht auf Port {port}. Läuft es?"))?;
        let provider = Arc::new(ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Tunnelled(provider)))
            .with_no_client_auth();
        let mut tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), channel.into_stream())
            .await
            .map_err(|e| format!("Keine HTTPS-Verbindung zu Crafty: {e}"))?;
        let (kind, body) = body.unwrap_or(("application/json", String::new()));
        // HTTP/1.0: keine Chunked-Antworten, Ende = Verbindungsende
        let mut head = format!("{method} {path} HTTP/1.0\r\nHost: localhost:{port}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n", body.len());
        if let Some(t) = token {
            if t.contains(['\r', '\n']) {
                return Err("Ungültige Antwort von Crafty".into());
            }
            head += &format!("Authorization: Bearer {t}\r\n");
        }
        tls.write_all(format!("{head}\r\n{body}").as_bytes()).await.map_err(|e| e.to_string())?;
        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match tls.read(&mut buf).await {
                Ok(0) => break,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
                Err(_) if !raw.is_empty() => break, // Ende ohne close_notify
                Err(e) => return Err(e.to_string()),
            }
            if raw.len() > 4_000_000 {
                return Err("Antwort von Crafty ist zu groß".into());
            }
        }
        let text = String::from_utf8_lossy(&raw);
        let (head, body) = text.split_once("\r\n\r\n").ok_or("Ungültige Antwort von Crafty")?;
        let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or("Ungültige Antwort von Crafty")?;
        Ok((status, serde_json::from_str(body).unwrap_or(Value::Null)))
    };
    tokio::time::timeout(Duration::from_secs(10), run).await.map_err(|_| "Crafty antwortet nicht".to_string())?
}

pub async fn login(conn: &Conn, port: u16, user: &str, pass: &str) -> Result<String, String> {
    let (status, v) = request(conn, port, "POST", "/api/v2/auth/login", None, Some(&json!({ "username": user, "password": pass }))).await?;
    v["data"]["token"].as_str().map(String::from).ok_or_else(|| {
        let why = v["error_data"].as_str().or(v["error"].as_str()).unwrap_or("Benutzername oder Passwort prüfen");
        format!("Crafty-Anmeldung abgelehnt ({status}): {why}")
    })
}

/// Zahl, auch wenn Crafty sie als Text liefert ("False" bei gestopptem Server).
fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim_end_matches('%').parse().ok())
}

/// `players` kommt als Text wie "['Steve', 'Alex']".
fn players(v: &Value) -> Vec<String> {
    let list: Vec<String> = match v {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
        Value::String(s) => s.trim_matches(|c| c == '[' || c == ']').split(',').map(|p| p.trim().trim_matches(|c| c == '\'' || c == '"').to_string()).collect(),
        _ => vec![],
    };
    list.into_iter().filter(|p| !p.is_empty() && p != "False").collect()
}

/// Wie weit ist der Start? None = fertig. Wertet das Konsolenprotokoll aus.
pub fn boot(lines: &[&str], players_max: f64) -> Option<(u8, &'static str)> {
    let mut stage = None;
    for l in lines {
        let next = if l.contains("Done (") && l.contains("For help") {
            return None;
        } else if let Some((_, rest)) = l.split_once("Preparing spawn area: ") {
            let p: u32 = rest.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
            Some((60 + (p.min(100) * 35 / 100) as u8, "Welt wird geladen"))
        } else if l.contains("Preparing level") || l.contains("Preparing start region") {
            Some((55, "Welt wird vorbereitet"))
        } else if l.contains("Starting Minecraft server on") {
            Some((45, "Netzwerk wird geöffnet"))
        } else if l.contains("Starting minecraft server version") {
            Some((30, "Minecraft startet"))
        } else if l.contains("Loading libraries") || l.contains("ModLauncher") || l.contains("Loading Minecraft") || l.contains("Environment:") {
            Some((15, "Bibliotheken werden geladen"))
        } else {
            None
        };
        if next.map(|n| n.0) > stage.map(|s: (u8, &str)| s.0) {
            stage = next;
        }
    }
    // Ohne Startzeilen: fertig, sobald der Server auf Anfragen antwortet
    stage.or((players_max == 0.0).then_some((5, "Java startet")))
}

#[cfg(test)]
mod tests {
    use super::boot;

    #[test]
    fn startfortschritt() {
        assert_eq!(boot(&[], 0.0).unwrap().0, 5);
        assert_eq!(boot(&["Preparing level \"world\"", "Preparing spawn area: 40%"], 0.0).unwrap().0, 74);
        assert!(boot(&["Starting minecraft server version 1.21", "Done (9.1s)! For help, type \"help\""], 0.0).is_none());
        assert!(boot(&["<Steve> hallo"], 20.0).is_none());
    }
}

pub fn summary(server: &Value, stats: &Value) -> Value {
    // Je nach Crafty-Version liegen die Werte direkt oder unter "data"
    let s = if stats["running"].is_null() { &stats["data"] } else { stats };
    let id = server["server_id"].as_str().map(String::from).unwrap_or_else(|| server["server_id"].to_string());
    json!({
        "id": id,
        "name": server["server_name"],
        "running": s["running"].as_bool().unwrap_or(false),
        "online": num(&s["online"]),
        "max": num(&s["max"]),
        "players": players(&s["players"]),
        "cpu": num(&s["cpu"]),
        "mem": s["mem"].as_str(),
        "version": s["version"].as_str().filter(|v| *v != "False"),
    })
}
