//! Eine SSH-Verbindung: Befehle, SFTP, Terminal.
use russh::client::{self, Handle};
use russh::keys::{ssh_key::private::Ed25519Keypair, HashAlg, PrivateKey, PrivateKeyWithHashAlg};
use russh::ChannelMsg;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct Checker {
    expected: String,
    seen: Arc<Mutex<String>>,
}

impl client::Handler for Checker {
    type Error = russh::Error;
    async fn check_server_key(&mut self, key: &russh::keys::PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fp = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        *self.seen.lock().unwrap() = fp.clone();
        Ok(self.expected.is_empty() || self.expected == fp)
    }
}

pub struct Conn {
    pub handle: Handle<Checker>,
    pub fingerprint: String,
}

pub enum Auth<'a> {
    Password(&'a str),
    Key([u8; 32]),
}

pub struct Output {
    pub code: u32,
    pub out: String,
    pub err: String,
}

pub fn key_from_seed(seed: &[u8; 32]) -> PrivateKey {
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(seed));
    key.set_comment("minipc-dashboard");
    key
}

impl Conn {
    pub async fn open(host: &str, port: u16, user: &str, auth: Auth<'_>, expected_fp: &str) -> Result<Conn, String> {
        let mut config = client::Config::default();
        config.keepalive_interval = Some(Duration::from_secs(10));
        config.keepalive_max = 2;
        let config = Arc::new(config);
        let seen = Arc::new(Mutex::new(String::new()));
        let checker = Checker { expected: expected_fp.to_string(), seen: seen.clone() };
        let attempt = client::connect(config, (host, port), checker);
        let mut handle = match tokio::time::timeout(Duration::from_secs(5), attempt).await {
            Err(_) => return Err("OFFLINE".into()),
            Ok(Err(e)) => {
                let fp = seen.lock().unwrap().clone();
                if !expected_fp.is_empty() && !fp.is_empty() && fp != expected_fp {
                    return Err("Der Server-Schlüssel hat sich geändert. Verbindung abgebrochen. Wenn du den Server neu installiert hast, setze die App in den Einstellungen zurück.".into());
                }
                return Err(match e {
                    russh::Error::IO(_) => "OFFLINE".into(),
                    other => format!("SSH-Fehler: {other}"),
                });
            }
            Ok(Ok(h)) => h,
        };
        let login = async {
            Ok::<bool, String>(match auth {
            Auth::Password(p) => handle.authenticate_password(user, p).await.map_err(|e| e.to_string())?.success(),
            Auth::Key(seed) => {
                let key = PrivateKeyWithHashAlg::new(Arc::new(key_from_seed(&seed)), None);
                handle.authenticate_publickey(user, key).await.map_err(|e| e.to_string())?.success()
            }
            })
        };
        let ok = tokio::time::timeout(Duration::from_secs(15), login).await.map_err(|_| "OFFLINE".to_string())??;
        if !ok {
            return Err("Anmeldung am Server abgelehnt (Benutzername oder Passwort/Schlüssel falsch)".into());
        }
        let fingerprint = seen.lock().unwrap().clone();
        Ok(Conn { handle, fingerprint })
    }

    pub async fn exec(&self, cmd: &str, stdin: Option<&[u8]>, secs: u64) -> Result<Output, String> {
        let run = async {
            let mut ch = self.handle.channel_open_session().await.map_err(|_| "OFFLINE".to_string())?;
            ch.exec(true, cmd).await.map_err(|_| "OFFLINE".to_string())?;
            if let Some(input) = stdin {
                ch.data_bytes(input.to_vec()).await.map_err(|e| e.to_string())?;
            }
            ch.eof().await.map_err(|e| e.to_string())?;
            let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => out.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, .. } => err.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                    _ => {}
                }
            }
            let code = code.ok_or_else(|| "OFFLINE".to_string())?;
            Ok::<_, String>(Output {
                code,
                out: String::from_utf8_lossy(&out).into_owned(),
                err: String::from_utf8_lossy(&err).into_owned(),
            })
        };
        tokio::time::timeout(Duration::from_secs(secs), run)
            .await
            .map_err(|_| "Zeitüberschreitung beim Server".to_string())?
    }
}
