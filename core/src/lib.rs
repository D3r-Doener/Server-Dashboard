//! Kern der App: ein `call(cmd, args)` für die Oberfläche.
pub use russh;
pub mod apps;
pub mod clean;
pub mod crafty;
pub mod extra;
pub mod plan;
pub mod server;
pub mod ssh;
pub mod vault;

use server::{q, Program};
use serde_json::{json, Value};
use ssh::{Auth, Conn, Output};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use vault::{Data, Settings};

pub struct Core {
    path: PathBuf,
    session: Mutex<Option<(Data, String)>>,
    conn: Mutex<Option<Arc<Conn>>>,
    sudo: Mutex<Option<String>>,
    token: Mutex<Option<String>>,
    backing_up: Mutex<()>,
}

fn s(a: &Value, k: &str) -> String {
    a[k].as_str().unwrap_or("").to_string()
}

fn server_id(id: &str) -> Result<String, String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("Unbekannter Server".into());
    }
    Ok(id.into())
}

fn check(o: Output) -> Result<String, String> {
    if o.code == 0 {
        Ok(o.out)
    } else {
        let msg = if o.err.trim().is_empty() { o.out } else { o.err };
        Err(msg.trim().chars().take(600).collect())
    }
}

fn seed(data: &Data) -> Result<[u8; 32], String> {
    hex::decode(&data.key_seed).ok().and_then(|v| v.try_into().ok()).ok_or_else(|| "Schlüssel beschädigt".into())
}

/// Nur normale Webadressen, ohne Leer- oder Steuerzeichen.
pub fn web_url(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() < 2000
        && !url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"')
}

pub fn magic_packet(mac: &str) -> Result<Vec<u8>, String> {
    let bytes = hex::decode(mac.replace([':', '-'], "").trim()).map_err(|_| "MAC-Adresse ungültig")?;
    if bytes.len() != 6 {
        return Err("MAC-Adresse ungültig".into());
    }
    let mut p = vec![0xff; 6];
    for _ in 0..16 {
        p.extend_from_slice(&bytes);
    }
    Ok(p)
}

/// Unter Windows geht 255.255.255.255 nur über eine Netzwerkkarte (oft die falsche,
/// z. B. VPN), deshalb zusätzlich die Broadcast-Adressen des Servernetzes.
pub fn wake_targets(host: &str, broadcast: &str) -> Vec<String> {
    let mut targets = vec!["255.255.255.255".to_string()];
    if !broadcast.is_empty() {
        targets.push(broadcast.to_string());
    }
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let [a, b, c, _] = ip.octets();
        targets.push(format!("{a}.{b}.{c}.255"));
    }
    targets.dedup();
    targets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wecken_und_skriptordner() {
        assert_eq!(wake_targets("192.168.178.20", "192.168.178.255"), ["255.255.255.255", "192.168.178.255"]);
        assert_eq!(wake_targets("server.local", ""), ["255.255.255.255"]);
        let sc = vault::Script { name: "a".into(), dir: "~/mein bot".into(), cmd: "true".into() };
        assert!(server::start_script(&sc).contains("cd \"$HOME\"/'mein bot'"));
    }
}

impl Core {
    pub fn new(path: PathBuf) -> Self {
        Core { path, session: Mutex::new(None), conn: Mutex::new(None), sudo: Mutex::new(None), token: Mutex::new(None), backing_up: Mutex::new(()) }
    }

    async fn data(&self) -> Result<Data, String> {
        self.session.lock().await.as_ref().map(|x| x.0.clone()).ok_or_else(|| "LOCKED".into())
    }

    async fn store(&self, f: impl FnOnce(&mut Data)) -> Result<(), String> {
        let mut g = self.session.lock().await;
        let (data, pw) = g.as_mut().ok_or("LOCKED")?;
        let mut next = data.clone();
        f(&mut next);
        vault::save(&self.path, pw, &next)?;
        *data = next;
        Ok(())
    }

    pub async fn conn(&self) -> Result<Arc<Conn>, String> {
        let d = self.data().await?;
        let mut g = self.conn.lock().await;
        if let Some(c) = g.as_ref() {
            if !c.handle.is_closed() {
                return Ok(c.clone());
            }
        }
        *g = None;
        let c = Arc::new(Conn::open(&d.host, d.port, &d.user, Auth::Key(seed(&d)?), &d.host_fp).await?);
        *g = Some(c.clone());
        Ok(c)
    }

    /// Anfrage an Crafty; bei abgelaufenem Token einmal neu anmelden.
    async fn crafty_req(&self, method: &str, path: &str) -> Result<Value, String> {
        self.crafty_send(method, path, None).await
    }

    async fn crafty_send(&self, method: &str, path: &str, text: Option<&str>) -> Result<Value, String> {
        let cr = self.data().await?.crafty.ok_or("Crafty ist nicht verbunden")?;
        let conn = self.conn().await?;
        for fresh in [false, true] {
            let cached = self.token.lock().await.clone();
            let token = match cached {
                Some(t) if !fresh => t,
                _ => {
                    let t = crafty::login(&conn, cr.port, &cr.user, &cr.pass).await?;
                    *self.token.lock().await = Some(t.clone());
                    t
                }
            };
            let (status, v) = crafty::send(&conn, cr.port, method, path, Some(&token), text.map(|t| ("text/plain", t.to_string()))).await?;
            if status == 200 {
                return Ok(v);
            }
            if fresh || (status != 401 && status != 403) {
                return Err(format!("Crafty meldet Fehler {status}"));
            }
        }
        unreachable!()
    }

    async fn drop_conn(&self) {
        *self.conn.lock().await = None;
    }

    async fn run(&self, cmd: &str, secs: u64) -> Result<Output, String> {
        let r = self.conn().await?.exec(cmd, None, secs).await;
        if matches!(&r, Err(e) if e == "OFFLINE" || (secs <= 12 && e.starts_with("Zeitüberschreitung"))) {
            self.drop_conn().await;
        }
        r
    }

    /// Befehl als root. Ohne hinterlegtes Passwort: NEED_SUDO.
    async fn root(&self, cmd: &str, secs: u64) -> Result<Output, String> {
        let pw = self.sudo.lock().await.clone();
        let c = self.conn().await?;
        match pw {
            Some(pw) => c.exec(&format!("LC_ALL=C sudo -S -k -p '' sh -c {}", q(cmd)), Some(format!("{pw}\n").as_bytes()), secs).await,
            None => {
                let o = c.exec(&format!("LC_ALL=C sudo -n sh -c {}", q(cmd)), None, secs).await?;
                if o.code != 0 && (o.err.contains("password is required") || o.err.contains("authentication is required")) {
                    return Err("NEED_SUDO".into());
                }
                Ok(o)
            }
        }
    }

    /// Befehl als root mit Daten auf der Eingabe.
    async fn root_input(&self, cmd: &str, input: &str, secs: u64) -> Result<Output, String> {
        let pw = self.sudo.lock().await.clone();
        let c = self.conn().await?;
        let (sudo, data) = match pw {
            Some(pw) => ("sudo -S -k -p ''", format!("{pw}\n{input}")),
            None => ("sudo -n", input.to_string()),
        };
        let o = c.exec(&format!("LC_ALL=C {sudo} sh -c {}", q(cmd)), Some(data.as_bytes()), secs).await?;
        if o.code != 0 && (o.err.contains("password is required") || o.err.contains("authentication is required")) {
            return Err("NEED_SUDO".into());
        }
        Ok(o)
    }

    async fn apps_list(&self) -> Result<Value, String> {
        let names: Vec<&str> = apps::PACKAGES.iter().map(|p| p.4).collect();
        let cmd = format!("dpkg-query -W -f='${{Package}} ${{db:Status-Status}}\\n' {} 2>/dev/null | awk '$2==\"installed\"{{print $1}}'; true", names.join(" "));
        let out = self.run(&cmd, 30).await?.out;
        let installed: std::collections::HashSet<&str> = out.lines().collect();
        let docker = self.run("command -v docker >/dev/null", 20).await?.code == 0;
        let mut containers = std::collections::HashSet::new();
        if docker {
            if let Ok(t) = self.maybe_root("docker ps -a --format '{{.Names}}'", 30).await {
                containers = t.lines().map(String::from).collect();
            }
        }
        let mut list: Vec<Value> = apps::PACKAGES.iter().map(|p| json!({ "id": p.0, "name": p.1, "text": p.2, "group": p.3, "kind": "paket", "package": p.4, "installed": installed.contains(p.4) })).collect();
        list.extend(apps::CONTAINERS.iter().map(|c| json!({ "id": c.0, "name": c.1, "text": c.2, "group": "Web-Apps", "kind": "docker", "port": c.4, "installed": containers.contains(c.0) })));
        Ok(json!({ "list": list, "docker": docker }))
    }

    /// Was würde passieren? Liefert Befehl und alles, was dabei entfernt wird.
    async fn apps_plan(&self, a: &Value) -> Result<Value, String> {
        let install = match s(a, "op").as_str() {
            "install" => true,
            "remove" => false,
            _ => return Err("Unbekannte Aktion".into()),
        };
        let (kind, target) = (s(a, "kind"), s(a, "target"));
        match kind.as_str() {
            "docker" => {
                let command = if install {
                    apps::container_install(&target).ok_or("Unbekannte App")?
                } else {
                    format!("docker rm -f -- {}", q(&target))
                };
                Ok(json!({ "kind": "docker", "target": target, "command": command, "removes": if install { vec![] } else { vec![target.clone()] } }))
            }
            "paket" | "dienst" => {
                let package = if kind == "dienst" {
                    let found = self.run(&apps::owner(&target), 30).await?.out.trim().to_string();
                    if found.is_empty() {
                        return Err("Dieser Dienst wurde nicht über apt installiert, die App kann ihn nicht sicher entfernen.".into());
                    }
                    found
                } else {
                    target
                };
                if !apps::valid_name(&package) {
                    return Err("Ungültiger Paketname".into());
                }
                if !install && apps::protected(&package) {
                    return Err(format!("„{package}“ gehört zum System und ist geschützt."));
                }
                let sim = self.run(&apps::simulate(install, &package), 90).await?;
                // Vor dem ersten "apt update" kennt apt ein Paket evtl. noch nicht
                let removes = apps::removed(&sim.out);
                if let Some(p) = removes.iter().find(|p| apps::protected(p)) {
                    return Err(format!("Abgebrochen: dabei würde „{p}“ entfernt, das gehört zum System."));
                }
                let command = format!("sudo apt {} {package}", if install { "install" } else { "remove" });
                Ok(json!({ "kind": "paket", "target": package, "command": command, "removes": removes }))
            }
            _ => Err("Unbekannte App".into()),
        }
    }

    async fn apps_run(&self, a: &Value) -> Result<Value, String> {
        // Plan neu berechnen: die Schutzprüfung gilt immer
        let plan = Box::pin(self.apps_plan(a)).await?;
        let install = s(a, "op") == "install";
        let target = plan["target"].as_str().unwrap_or("").to_string();
        if plan["kind"] == "docker" {
            let command = plan["command"].as_str().unwrap_or("");
            self.maybe_root(command, 900).await?;
        } else {
            check(self.root(&apps::apt(install, &target), 900).await?)?;
        }
        Ok(Value::Null)
    }

    async fn clean_run(&self, a: &Value) -> Result<Value, String> {
        let ids: Vec<&str> = a["ids"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
        let mut jobs = Vec::new();
        for id in &ids {
            jobs.push((*id, clean::command(id).ok_or("Unbekannter Punkt")?));
        }
        if jobs.is_empty() {
            return Err("Nichts ausgewählt".into());
        }
        // Passwort vorab klären, damit nicht mitten drin abgebrochen wird
        if jobs.iter().any(|j| j.1 .0) {
            check(self.root("true", 20).await?)?;
        }
        let free = "df -B1 --output=avail / | tail -n1";
        let before: u64 = self.run(free, 20).await?.out.trim().parse().unwrap_or(0);
        let mut failed = Vec::new();
        for (id, (root, cmd)) in jobs {
            let r = if root { self.root(cmd, 900).await } else { self.run(cmd, 300).await };
            match r.and_then(check) {
                Ok(_) => {}
                Err(e) => failed.push(json!({ "id": id, "error": e })),
            }
        }
        let after: u64 = self.run(free, 20).await?.out.trim().parse().unwrap_or(0);
        Ok(json!({ "freed": after.saturating_sub(before), "failed": failed }))
    }

    async fn backup(&self) -> Result<Value, String> {
        let _one = self.backing_up.try_lock().map_err(|_| "Es läuft schon ein Backup")?;
        let d = self.data().await?;
        if d.backup_target.is_empty() {
            return Err("Kein Zielordner gewählt".into());
        }
        if d.settings.backup_dirs.is_empty() {
            return Err("Keine Ordner für das Backup eingetragen".into());
        }
        let target = PathBuf::from(&d.backup_target);
        if !target.is_dir() {
            return Err("Der Zielordner auf diesem PC ist nicht erreichbar".into());
        }
        // Pfade als angemeldeter Benutzer auflösen (unter root wäre ~ ein anderes)
        let mut paths = Vec::new();
        for dir in &d.settings.backup_dirs {
            // Unlesbare Elternordner: absoluten Pfad unverändert übernehmen, tar meldet Fehler selbst
            let sh = server::sh_path(dir);
            let out = self.run(&format!("readlink -f -- {sh} 2>/dev/null || printf '%s\\n' {sh}"), 20).await?.out;
            let p = out.trim();
            if !p.starts_with('/') || p == "/" {
                return Err(format!("Ungültiger Ordner: {dir}"));
            }
            paths.push(q(p));
        }
        let paths = paths.join(" ");
        let locked = self.run(&format!("LC_ALL=C; for p in {paths}; do [ -r \"$p\" ] && [ -z \"$(find \"$p\" ! -readable -print -quit 2>&1)\" ] || {{ echo x; break; }}; done"), 120).await?.out.contains('x');
        let stamp = self.run("date +%F_%H-%M-%S", 20).await?.out.trim().to_string();
        if stamp.is_empty() || !stamp.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_') {
            return Err("Unerwartete Antwort vom Server".into());
        }
        let mut cmd = format!("LC_ALL=C tar -czf - --warning=no-file-changed -- {paths}");
        let mut stdin = None;
        if locked {
            match self.sudo.lock().await.clone() {
                Some(pw) => {
                    cmd = format!("LC_ALL=C sudo -S -k -p '' {}", cmd.trim_start_matches("LC_ALL=C "));
                    stdin = Some(format!("{pw}\n").into_bytes());
                }
                None => {
                    if self.run("sudo -n true", 20).await?.code != 0 {
                        return Err("NEED_SUDO".into());
                    }
                    cmd = format!("sudo -n {}", cmd.trim_start_matches("LC_ALL=C "));
                }
            }
        }
        let name = format!("server-backup-{stamp}.tar.gz");
        let part = target.join(format!("{name}.part"));
        let done = match Box::pin(extra::stream_to_file(self.conn().await?.as_ref(), &cmd, stdin, &part)).await {
            // tar: 1 = Dateien haben sich während des Lesens geändert
            Ok((0 | 1, _)) => std::fs::rename(&part, target.join(&name)).map_err(|e| e.to_string()),
            Ok((_, err)) => Err(match err.lines().find_map(|l| l.strip_prefix("tar: ")?.strip_suffix(": Cannot stat: No such file or directory")) {
                Some(missing) => format!("Diesen Ordner gibt es nicht auf dem Server: {missing}. Klick auf „Minecraft-Ordner suchen“ und speichere."),
                None => err.trim().chars().take(600).collect(),
            }),
            Err(e) => Err(e),
        };
        if let Err(e) = done {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        extra::prune(&target, d.settings.backup_keep as usize);
        let size = std::fs::metadata(target.join(&name)).map(|m| m.len()).unwrap_or(0);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.store(|d| d.backup_last = now).await?;
        Ok(json!({ "name": name, "size": size }))
    }

    /// Spielt ein Backup vom PC auf den Server zurück.
    async fn restore(&self, name: &str) -> Result<Value, String> {
        let _one = self.backing_up.try_lock().map_err(|_| "Es läuft schon ein Backup")?;
        let d = self.data().await?;
        let file = PathBuf::from(&d.backup_target).join(name);
        if !extra::backup_name(name) || !file.is_file() {
            return Err("Backup nicht gefunden".into());
        }
        // Laufende Welten dürfen nicht überschrieben werden
        if d.crafty.is_some() {
            let list = self.crafty_req("GET", "/api/v2/servers").await.map_err(|e| format!("Crafty ist nicht erreichbar, deshalb ist unklar, ob Minecraft läuft: {e}"))?;
            for sv in list["data"].as_array().into_iter().flatten() {
                let id = server_id(crafty::summary(sv, &Value::Null)["id"].as_str().unwrap_or(""))?;
                let st = self.crafty_req("GET", &format!("/api/v2/servers/{id}/stats")).await?;
                let st = if st["running"].is_null() { st["data"].clone() } else { st };
                if st["running"] == true {
                    return Err("Erst alle Minecraft-Server stoppen, dann wiederherstellen.".into());
                }
            }
        }
        // Ohne Adminrechte gar nicht erst hochladen
        check(self.root("true", 20).await?)?;
        let mut paths = Vec::new();
        for dir in &d.settings.backup_dirs {
            let sh = server::sh_path(dir);
            let out = self.run(&format!("readlink -f -- {sh} 2>/dev/null || printf '%s\\n' {sh}"), 20).await?.out;
            let p = out.trim();
            if !p.starts_with('/') || p.matches('/').count() < 2 {
                return Err(format!("Dieser Ordner ist zu weit oben zum Wiederherstellen: {dir}"));
            }
            paths.push(q(p));
        }
        let stamp = self.run("date +%F_%H-%M-%S", 20).await?.out.trim().to_string();
        if stamp.is_empty() || !stamp.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_') {
            return Err("Unerwartete Antwort vom Server".into());
        }
        let archive = format!("/var/tmp/minipc-upload-{stamp}.tar.gz");
        let (code, err) = Box::pin(extra::stream_from_file(self.conn().await?.as_ref(), &format!("umask 077; cat > {archive}"), &file)).await?;
        if code != 0 {
            let _ = self.run(&format!("rm -f {archive}"), 20).await;
            return Err(format!("Hochladen fehlgeschlagen: {}", err.trim()));
        }
        let out = check(self.root(&extra::restore_script(&archive, &paths, &stamp), 1800).await?)?;
        let done: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("OK ")).collect();
        if done.is_empty() {
            return Err("Dieses Backup enthält keinen der eingetragenen Ordner. Nichts geändert.".into());
        }
        Ok(json!({ "folders": done, "old": format!(".vor-{stamp}") }))
    }

    async fn sync_plan(&self) -> Result<(), String> {
        let Some(p) = self.data().await?.plan.filter(|p| p.pending) else { return Ok(()) };
        let mc = p.days.iter().any(plan::uses_mc);
        let cr = self.data().await?.crafty;
        if mc && cr.is_none() {
            return Err("Für Minecraft-Zeiten erst Crafty verbinden (unter Minecraft)".into());
        }
        check(self.root(&plan::install(&p.tz, &p.days, &p.mc_server), 60).await?)?;
        if let (true, Some(cr)) = (mc, cr) {
            // Zugangsdaten über die Eingabe; nur root liest sie
            let secret = json!({ "user": cr.user, "pass": cr.pass, "port": cr.port }).to_string();
            self.root_input("umask 077; cat > /etc/minipc-mc.json", &secret, 30).await.and_then(check)?;
        }
        self.store(|d| {
            if let Some(c) = d.plan.as_mut() {
                c.pending = false;
            }
        })
        .await
    }

    /// Erst normal, bei fehlenden Rechten als root.
    async fn maybe_root(&self, cmd: &str, secs: u64) -> Result<String, String> {
        let o = self.run(&format!("export LC_ALL=C; {cmd}"), secs).await?;
        if o.code == 0 {
            return Ok(o.out);
        }
        let e = format!("{}{}", o.err, o.out).to_lowercase();
        if e.contains("permission denied") || e.contains("not permitted") {
            return check(self.root(cmd, secs).await?);
        }
        check(o)
    }

    async fn setup(&self, a: &Value) -> Result<Value, String> {
        let (host, user, pass, app_pw) = (s(a, "host").trim().to_string(), s(a, "user").trim().to_string(), s(a, "pass"), s(a, "app_pw"));
        let port = a["port"].as_u64().unwrap_or(22) as u16;
        if app_pw.chars().count() < 4 {
            return Err("Das App-Passwort braucht mindestens 4 Zeichen".into());
        }
        if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c)) || user.starts_with('-') {
            return Err("Ungültiger Benutzername".into());
        }
        let c = Conn::open(&host, port, &user, Auth::Password(&pass), "").await.map_err(|e| {
            if e == "OFFLINE" { "Server nicht erreichbar. Stimmen IP-Adresse und Port, und läuft SSH?".to_string() } else { e }
        })?;
        let key_seed: [u8; 32] = rand::random();
        let public = ssh::key_from_seed(&key_seed).public_key().to_openssh().map_err(|e| e.to_string())?;
        check(c.exec(&format!(
            "umask 077; mkdir -p ~/.ssh && touch ~/.ssh/authorized_keys && sed -i '$a\\' ~/.ssh/authorized_keys && printf '%s\\n' {} >> ~/.ssh/authorized_keys",
            q(&public)
        ), None, 20).await?)?;
        let net = check(c.exec(
            "D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i==\"dev\"){print $(i+1); exit}}'); cat /sys/class/net/$D/address 2>/dev/null || echo -; ip -4 -o addr show dev \"$D\" 2>/dev/null | awk '{for(i=1;i<NF;i++) if($i==\"brd\"){print $(i+1); exit}}'",
            None, 20).await?)?;
        let mut lines = net.lines();
        let mac = lines.next().unwrap_or("").trim().trim_matches('-').to_string();
        let broadcast = lines.next().unwrap_or("").trim().to_string();

        let mut warning = Value::Null;
        if a["nopass_power"].as_bool().unwrap_or(false) {
            let rule = format!("{user} ALL=(root) NOPASSWD: /usr/bin/systemctl poweroff, /usr/bin/systemctl reboot");
            let script = format!(
                "T=$(mktemp) && printf '%s\\n' {} > \"$T\" && visudo -cf \"$T\" >/dev/null && install -m 0440 -o root -g root \"$T\" /etc/sudoers.d/minipc-dashboard; R=$?; rm -f \"$T\"; exit $R",
                q(&rule)
            );
            let o = c.exec(&format!("sudo -S -k -p '' sh -c {}", q(&script)), Some(format!("{pass}\n").as_bytes()), 30).await?;
            if o.code != 0 {
                warning = json!("Neustart/Herunterfahren ohne Passwort konnte nicht eingerichtet werden. Die App fragt dann nach dem Passwort.");
            }
        }
        if a["wol"].as_bool().unwrap_or(false) {
            let o = c.exec(&format!("LC_ALL=C sudo -S -k -p '' sh -c {}", q(extra::WOL_SETUP)), Some(format!("{pass}\n").as_bytes()), 30).await?;
            if o.code != 0 {
                warning = json!("Wecken per Netzwerk konnte nicht eingerichtet werden. Du kannst es in den Einstellungen nachholen.");
            }
        }
        // Gegenprobe: funktioniert der neue Schlüssel?
        let fp = c.fingerprint.clone();
        let keyed = Conn::open(&host, port, &user, Auth::Key(key_seed), &fp).await?;
        let data = Data { host, port, user, key_seed: hex::encode(key_seed), host_fp: fp, mac, broadcast, settings: Settings::default(), crafty: None, plan: None, backup_target: String::new(), backup_last: 0 };
        vault::save(&self.path, &app_pw, &data)?;
        *self.session.lock().await = Some((data, app_pw));
        *self.conn.lock().await = Some(Arc::new(keyed));
        Ok(json!({ "warning": warning }))
    }

    async fn programs(&self) -> Result<Value, String> {
        let d = self.data().await?;
        let sc = &d.settings.scripts;
        let base = self.run(&server::programs_script(sc), 30).await?;
        let mut list: Vec<Program> = server::parse_programs(&base.out, sc, d.settings.system_services);
        let mut docker_locked = false;
        let o = self.run(server::DOCKER, 30).await?;
        let text = if o.code == 0 {
            o.out
        } else {
            match self.root(server::DOCKER, 30).await {
                Ok(r) if r.code == 0 => r.out,
                _ => {
                    docker_locked = o.err.to_lowercase().contains("permission denied");
                    String::new()
                }
            }
        };
        let mut all = server::parse_docker(&text);
        all.append(&mut list);
        Ok(json!({ "list": all, "docker_locked": docker_locked }))
    }

    async fn action(&self, a: &Value) -> Result<Value, String> {
        let (kind, id, op) = (s(a, "kind"), s(a, "id"), s(a, "op"));
        if !["start", "stop", "restart"].contains(&op.as_str()) {
            return Err("Unbekannte Aktion".into());
        }
        match kind.as_str() {
            "Docker" => {
                self.maybe_root(&format!("docker {op} -- {}", q(&id)), 60).await?;
            }
            "Dienst" => {
                if op == "stop" && (id == "ssh.service" || id == "sshd.service") {
                    return Err("SSH kann nicht gestoppt werden, sonst verliert die App die Verbindung.".into());
                }
                check(self.root(&format!("systemctl {op} -- {}", q(&id)), 60).await?)?;
            }
            "Skript" => {
                let (t, v) = id.split_once(':').ok_or("Unbekanntes Programm")?;
                match t {
                    "custom" => {
                        let d = self.data().await?;
                        let sc = d.settings.scripts.iter().find(|x| x.name == v).ok_or("Skript nicht gefunden")?;
                        if op != "start" {
                            check(self.run(&server::stop_script(v), 30).await?)?;
                        }
                        if op != "stop" {
                            check(self.run(&server::start_script(sc), 30).await?)?;
                        }
                    }
                    "pid" if op == "stop" => {
                        let pid: u32 = v.parse().map_err(|_| "Ungültige Prozessnummer")?;
                        if pid < 2 {
                            return Err("Ungültige Prozessnummer".into());
                        }
                        self.maybe_root(&format!("kill {pid}"), 20).await?;
                    }
                    "tmux" if op == "stop" => {
                        check(self.run(&format!("tmux kill-session -t {}", q(&format!("={v}"))), 20).await?)?;
                    }
                    "screen" if op == "stop" => {
                        check(self.run(&format!("screen -S {} -X quit", q(v)), 20).await?)?;
                    }
                    _ => return Err("Dieses Programm kann nur gestoppt werden".into()),
                }
            }
            _ => return Err("Unbekanntes Programm".into()),
        }
        Ok(Value::Null)
    }

    async fn files(&self, cmd: &str, a: &Value) -> Result<Value, String> {
        let c = self.conn().await?;
        let ch = c.handle.channel_open_session().await.map_err(|_| "OFFLINE")?;
        ch.request_subsystem(true, "sftp").await.map_err(|e| e.to_string())?;
        let sftp = russh_sftp::client::SftpSession::new(ch.into_stream()).await.map_err(|e| e.to_string())?;
        let e = |e: russh_sftp::client::error::Error| e.to_string();
        let path = s(a, "path");
        let local = s(a, "local");
        let out = match cmd {
            "ls" => {
                let dir = sftp.canonicalize(if path.is_empty() { ".".to_string() } else { path }).await.map_err(e)?.to_string();
                let mut items = Vec::new();
                for entry in sftp.read_dir(dir.clone()).await.map_err(e)? {
                    let m = entry.metadata();
                    let name = entry.file_name().to_string();
                    let full = format!("{}/{}", dir.trim_end_matches('/'), name);
                    let is_dir = m.is_dir() || (m.is_symlink() && sftp.metadata(full).await.map(|m| m.is_dir()).unwrap_or(false));
                    items.push(json!({ "name": name, "dir": is_dir, "link": m.is_symlink(), "size": m.size.unwrap_or(0), "mtime": m.mtime.unwrap_or(0) }));
                }
                json!({ "path": dir, "items": items })
            }
            "download" => {
                let mut from = sftp.open(path).await.map_err(e)?;
                let part = format!("{local}.part");
                let mut to = tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?;
                let copied = match tokio::io::copy(&mut from, &mut to).await {
                    Ok(_) => to.flush().await,
                    Err(e) => Err(e),
                };
                drop(to);
                if let Err(e) = copied {
                    let _ = tokio::fs::remove_file(&part).await;
                    return Err(e.to_string());
                }
                tokio::fs::rename(part, local).await.map_err(|e| e.to_string())?;
                Value::Null
            }
            "upload" => {
                let mut from = tokio::fs::File::open(&local).await.map_err(|e| e.to_string())?;
                if a["overwrite"].as_bool() != Some(true) && sftp.try_exists(path.clone()).await.map_err(e)? {
                    return Err("EXISTS".into());
                }
                let mut to = sftp.create(path).await.map_err(e)?;
                tokio::io::copy(&mut from, &mut to).await.map_err(|e| e.to_string())?;
                to.shutdown().await.map_err(|e| e.to_string())?;
                Value::Null
            }
            "mkdir" => {
                sftp.create_dir(path).await.map_err(e)?;
                Value::Null
            }
            "delete" => {
                if a["dir"].as_bool() == Some(true) {
                    sftp.remove_dir(path).await.map_err(|_| "Ordner konnte nicht gelöscht werden (nur leere Ordner)".to_string())?;
                } else {
                    sftp.remove_file(path).await.map_err(e)?;
                }
                Value::Null
            }
            _ => return Err("Unbekannter Befehl".into()),
        };
        Ok(out)
    }

    pub async fn call(&self, cmd: &str, a: Value) -> Result<Value, String> {
        match cmd {
            "state" => Ok(json!({ "configured": self.path.exists(), "unlocked": self.session.lock().await.is_some() })),
            "setup" => {
                if self.path.exists() {
                    return Err("Die App ist schon eingerichtet".into());
                }
                Box::pin(self.setup(&a)).await
            }
            "unlock" => {
                let data = vault::load(&self.path, &s(&a, "password"))?;
                *self.session.lock().await = Some((data, s(&a, "password")));
                Ok(Value::Null)
            }
            "lock" => {
                *self.session.lock().await = None;
                *self.sudo.lock().await = None;
                *self.token.lock().await = None;
                self.drop_conn().await;
                Ok(Value::Null)
            }
            "forget" => {
                // Passwort vergessen: nur lokale Daten löschen
                let _ = std::fs::remove_file(&self.path);
                *self.session.lock().await = None;
                *self.sudo.lock().await = None;
                *self.token.lock().await = None;
                self.drop_conn().await;
                Ok(Value::Null)
            }
            "reset" => {
                self.data().await?;
                let mut removed = false;
                if a["remove_key"].as_bool() == Some(true) {
                    let cleanup = format!("rm -f /etc/sudoers.d/minipc-dashboard\nsystemctl disable minipc-wol.service 2>/dev/null; rm -f /etc/systemd/system/minipc-wol.service\n{}{}", extra::WARN_REMOVE, plan::REMOVE);
                    check(self.root(&cleanup, 30).await?)?;
                    check(self.run(extra::HISTORY_REMOVE, 20).await?)?;
                    check(self.run("sed -i '/ minipc-dashboard$/d' ~/.ssh/authorized_keys", 20).await?)?;
                    removed = true;
                }
                Box::pin(self.call("forget", Value::Null)).await?;
                Ok(json!({ "removed": removed }))
            }
            "config" => {
                let d = self.data().await?;
                Ok(json!({ "host": d.host, "port": d.port, "user": d.user, "mac": d.mac, "broadcast": d.broadcast, "settings": d.settings,
                    "backup_target": d.backup_target, "backup_last": d.backup_last }))
            }
            "save" => {
                let settings: Settings = serde_json::from_value(a["settings"].clone()).map_err(|e| e.to_string())?;
                let mut names = std::collections::HashSet::new();
                if settings.scripts.iter().any(|x| x.name.trim().is_empty() || x.cmd.trim().is_empty() || !names.insert(x.name.clone())) {
                    return Err("Jedes eigene Skript braucht einen eindeutigen Namen und einen Befehl".into());
                }
                if settings.links.iter().any(|x| x.name.trim().is_empty() || !web_url(&x.url)) {
                    return Err("Jede Weboberfläche braucht einen Namen und eine Adresse mit http:// oder https://".into());
                }
                let (host, mac, broadcast) = (s(&a, "host"), s(&a, "mac"), s(&a, "broadcast"));
                let port = a["port"].as_u64().filter(|p| (1..65536).contains(p)).ok_or("Ungültiger Port")? as u16;
                if !mac.trim().is_empty() {
                    magic_packet(&mac)?;
                }
                if host.trim().is_empty() {
                    return Err("Die IP-Adresse fehlt".into());
                }
                let before = self.data().await?;
                self.store(|d| {
                    d.settings = settings;
                    d.host = host.trim().into();
                    d.port = port;
                    d.mac = mac.trim().into();
                    d.broadcast = broadcast.trim().into();
                })
                .await?;
                let now = self.data().await?;
                if before.host != now.host || before.port != now.port {
                    self.drop_conn().await;
                }
                Ok(Value::Null)
            }
            "password" => {
                let (old, new) = (s(&a, "old"), s(&a, "new"));
                if new.chars().count() < 4 {
                    return Err("Das App-Passwort braucht mindestens 4 Zeichen".into());
                }
                let mut g = self.session.lock().await;
                let (data, pw) = g.as_mut().ok_or("LOCKED")?;
                if *pw != old {
                    return Err("Das alte Passwort ist falsch".into());
                }
                vault::save(&self.path, &new, data)?;
                *pw = new;
                Ok(Value::Null)
            }
            "sudo" => {
                let pw = s(&a, "password");
                let o = self.conn().await?.exec("sudo -S -k -p '' true", Some(format!("{pw}\n").as_bytes()), 20).await?;
                if o.code != 0 {
                    return Err("Falsches Passwort (oder keine Adminrechte)".into());
                }
                *self.sudo.lock().await = Some(pw);
                Ok(Value::Null)
            }
            "status" => {
                let o = self.run(server::STATUS, 12).await?;
                Ok(serde_json::to_value(server::parse_status(&o.out)).unwrap())
            }
            "programs" => Box::pin(self.programs()).await,
            "action" => Box::pin(self.action(&a)).await,
            "power" => {
                let verb = match s(&a, "op").as_str() {
                    "off" => "poweroff",
                    "reboot" => "reboot",
                    _ => return Err("Unbekannte Aktion".into()),
                };
                // Wenn Adminrechte da sind: Wecken vorher scharf schalten
                if verb == "poweroff" {
                    let _ = self.root(extra::ARM, 15).await;
                }
                let cmd = format!("LC_ALL=C sudo -n /usr/bin/systemctl {verb}");
                match self.run(&cmd, 20).await {
                    Ok(o) if o.code == 0 => {}
                    Err(e) if e == "OFFLINE" => {} // Verbindung endet beim Herunterfahren
                    Ok(o) if o.err.contains("password") || o.err.contains("authentication") => match self.root(&format!("systemctl {verb}"), 20).await {
                        Ok(o) => {
                            check(o)?;
                        }
                        Err(e) if e == "OFFLINE" => {}
                        Err(e) => return Err(e),
                    },
                    Ok(o) => {
                        check(o)?;
                    }
                    Err(e) => return Err(e),
                }
                self.drop_conn().await;
                Ok(Value::Null)
            }
            "timer" => {
                // Läuft auf dem Server, also auch bei geschlossener App
                let warn = self.data().await?.settings.warn_minutes.clamp(1, 60) as u64;
                // auch einen schon laufenden Countdown beenden
                let stop = "systemctl stop minipc-warn.timer minipc-warn.service 2>/dev/null; true";
                let cmd = match a["minutes"].as_u64() {
                    Some(0) => format!("shutdown -c; {stop}"),
                    Some(m) if m <= 7 * 24 * 60 => {
                        let after = m.saturating_sub(warn);
                        let early = m.min(warn);
                        format!(
                            "shutdown -h +{m} || exit 1; {stop}; if [ -x /usr/local/sbin/minipc-off ]; then systemd-run --unit=minipc-warn --collect --on-active={}s /usr/local/sbin/minipc-off warn {early}; fi",
                            (after * 60).max(1)
                        )
                    }
                    _ => return Err("Ungültige Zeit".into()),
                };
                check(self.root(&cmd, 20).await?)?;
                Ok(Value::Null)
            }
            "plan" => {
                let cached = self.data().await?.plan;
                let pending = cached.as_ref().is_some_and(|p| p.pending);
                // Weiß die Oberfläche, dass der Server aus ist, gar nicht erst verbinden
                let read = if a["offline"] == true { Err("OFFLINE".to_string()) } else { self.run("cat /etc/minipc-plan.conf 2>/dev/null; true", 10).await };
                match read {
                    Ok(o) => {
                        let server = plan::parse(&o.out);
                        let mc_cached = cached.as_ref().map(|p| p.mc_server.clone()).unwrap_or_default();
                        let mc_server = if pending { mc_cached } else { o.out.lines().find_map(|l| l.strip_prefix("MC=")).map(String::from).unwrap_or(mc_cached) };
                        let kept = mc_server.clone();
                        let days = match cached {
                            Some(p) if pending => p.days,
                            _ => {
                                let tz = o.out.lines().find_map(|l| l.strip_prefix("TZ=")).unwrap_or_default().to_string();
                                let days = server.clone();
                                self.store(|d| d.plan = Some(vault::CachedPlan { tz, days, mc_server: kept, pending: false })).await?;
                                server
                            }
                        };
                        Ok(json!({ "days": days, "mc_server": mc_server, "pending": pending, "offline": false }))
                    }
                    Err(e) if e == "OFFLINE" || cached.is_some() => Ok(json!({ "mc_server": cached.as_ref().map(|p| p.mc_server.clone()).unwrap_or_default(), "days": cached.map(|p| p.days).unwrap_or_else(|| plan::parse("")), "pending": pending, "offline": true })),
                    Err(e) => Err(e),
                }
            }
            "set_plan" => {
                let tz = s(&a, "tz");
                let days: Vec<plan::Day> = serde_json::from_value(a["days"].clone()).map_err(|e| e.to_string())?;
                plan::validate(&tz, &days)?;
                let mc_server = s(&a, "mc_server");
                if !mc_server.is_empty() {
                    server_id(&mc_server)?;
                }
                // Erst merken: so geht nichts verloren, wenn der Server aus ist
                self.store(|d| d.plan = Some(vault::CachedPlan { tz, days, mc_server, pending: true })).await?;
                match Box::pin(self.sync_plan()).await {
                    Ok(()) => Ok(json!({ "pending": false })),
                    Err(e) if e == "OFFLINE" => Ok(json!({ "pending": true })),
                    Err(e) => Err(e),
                }
            }
            "rtc_state" => {
                let out = self.run("cat /sys/class/rtc/rtc0/wakealarm 2>/dev/null; true", 10).await?.out;
                Ok(json!(out.trim().parse::<u64>().ok()))
            }
            "rtc_test" => {
                let script = format!("set -e\nA=/sys/class/rtc/rtc0/wakealarm\n[ -e $A ] || {{ echo 'Dieser Server hat keine Weckuhr.' >&2; exit 1; }}\n# sonst überschreibt der Zeitplan beim Ausschalten die Testzeit\nsystemctl stop minipc-arm.service 2>/dev/null || true\n{}\necho 0 > $A\necho $(($(date +%s)+240)) > $A\n[ -n \"$(cat $A)\" ] || {{ echo 'Die Weckuhr nimmt keine Zeit an.' >&2; exit 1; }}\nsystemctl poweroff\n", extra::ARM.trim_end().trim_end_matches("; true"));
                match self.root(&script, 30).await {
                    Ok(o) => {
                        check(o)?;
                    }
                    Err(e) if e == "OFFLINE" => {} // Verbindung endet beim Herunterfahren
                    Err(e) => return Err(e),
                }
                self.drop_conn().await;
                Ok(Value::Null)
            }
            "plan_pending" => Ok(json!(self.data().await?.plan.is_some_and(|p| p.pending))),
            "plan_sync" => {
                Box::pin(self.sync_plan()).await?;
                Ok(Value::Null)
            }
            "find_worlds" => {
                let cmd = "find / -xdev \\( -path /proc -o -path /sys \\) -prune -o -type f -name server.properties -print 2>/dev/null | head -n 20; true";
                // Als root, weil Crafty-Ordner oft nicht für jeden lesbar sind
                let out = check(self.root(cmd, 120).await?)?;
                Ok(json!(out.lines().filter_map(|l| l.strip_suffix("/server.properties")).filter(|d| d.matches('/').count() >= 2).collect::<Vec<_>>()))
            }
            "crafty_login" => {
                let port = a["port"].as_u64().filter(|p| (1..65536).contains(p)).ok_or("Ungültiger Port")? as u16;
                let (user, pass) = (s(&a, "user"), s(&a, "pass"));
                let token = crafty::login(self.conn().await?.as_ref(), port, &user, &pass).await?;
                self.store(|d| d.crafty = Some(vault::Crafty { user, pass, port })).await?;
                *self.token.lock().await = Some(token);
                Ok(Value::Null)
            }
            "wol_state" => Ok(json!(self.run(extra::WOL_STATE, 20).await?.out.trim() == "enabled")),
            "wol_setup" => {
                check(self.root(extra::WOL_SETUP, 30).await?)?;
                Ok(Value::Null)
            }
            "warn_state" => Ok(json!(self.run("test -x /usr/local/sbin/minipc-off", 20).await?.code == 0)),
            "warn_enable" => {
                let d = self.data().await?;
                let cr = d.crafty.ok_or("Erst Crafty verbinden (unter Minecraft)")?;
                check(self.root(&extra::warn_install(), 30).await?)?;
                // Zugangsdaten über die Eingabe, damit sie in keiner Prozessliste stehen; nur root liest sie
                let secret = json!({ "user": cr.user, "pass": cr.pass, "port": cr.port,
                    "minutes": d.settings.warn_minutes.clamp(1, 60), "loud": d.settings.warn_loud, "message": d.settings.warn_text.replace(['\r', '\n'], " ") }).to_string();
                self.root_input("umask 077; cat > /etc/minipc-crafty.json", &secret, 30).await.and_then(check)?;
                Ok(Value::Null)
            }
            "warn_disable" => {
                check(self.root(extra::WARN_REMOVE, 30).await?)?;
                Ok(Value::Null)
            }
            // Herunterfahren/Neustart mit 5 Minuten Vorwarnung; läuft auch ohne die App weiter
            "graceful" => {
                let mode = match s(&a, "op").as_str() {
                    "off" => "poweroff",
                    "reboot" => "reboot",
                    _ => return Err("Unbekannte Aktion".into()),
                };
                let minutes = a["minutes"].as_u64().unwrap_or(5).clamp(1, 60);
                check(self.root(&format!("systemd-run --unit=minipc-graceful --collect /usr/local/sbin/minipc-off {mode} {minutes}"), 30).await?)?;
                Ok(Value::Null)
            }
            "graceful_state" => Ok(json!(self.run("systemctl is-active --quiet minipc-graceful.service", 12).await?.code == 0)),
            "graceful_cancel" => {
                check(self.root("systemctl stop minipc-graceful.service", 30).await?)?;
                Ok(Value::Null)
            }
            "history" => {
                let o = self.run(extra::HISTORY_READ, 20).await?;
                let mut lines = o.out.lines();
                let on = lines.next() == Some("on");
                let rows: Vec<Vec<u64>> = lines.map(|l| l.split_whitespace().filter_map(|x| x.parse().ok()).collect()).filter(|r: &Vec<u64>| r.len() >= 3).collect();
                Ok(json!({ "on": on, "rows": rows }))
            }
            "history_enable" => {
                check(self.run(&extra::history_install(), 30).await?)?;
                Ok(Value::Null)
            }
            "history_disable" => {
                check(self.run(extra::HISTORY_REMOVE, 20).await?)?;
                Ok(Value::Null)
            }
            "playit" => {
                let o = self.run(extra::PLAYIT, 30).await?;
                let mut lines = o.out.lines();
                let state = lines.next().unwrap_or("");
                Ok(json!({ "installed": !state.is_empty(), "active": state == "active", "address": lines.next().unwrap_or("") }))
            }
            "backup_target" => {
                let path = s(&a, "local");
                self.store(|d| d.backup_target = path).await?;
                Ok(Value::Null)
            }
            "backup" => Box::pin(self.backup()).await,
            "backups" => {
                let d = self.data().await?;
                let mut list: Vec<(String, u64)> = std::fs::read_dir(&d.backup_target).into_iter().flatten().flatten()
                    .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0)))
                    .filter(|(n, _)| extra::backup_name(n))
                    .collect();
                list.sort_by(|a, b| b.0.cmp(&a.0));
                Ok(json!(list.into_iter().map(|(name, size)| json!({ "name": name, "size": size })).collect::<Vec<_>>()))
            }
            "restore" => Box::pin(self.restore(&s(&a, "name"))).await,
            "mc_log" => {
                let id = server_id(&s(&a, "id"))?;
                let log = self.crafty_req("GET", &format!("/api/v2/servers/{id}/logs")).await?;
                Ok(json!(log["data"].as_array().into_iter().flatten().filter_map(Value::as_str).map(crafty::plain).collect::<Vec<_>>()))
            }
            "mc_command" => {
                let id = server_id(&s(&a, "id"))?;
                let command = s(&a, "command").trim().trim_start_matches('/').to_string();
                if command.is_empty() || command.len() > 250 || command.chars().any(char::is_control) {
                    return Err("Ungültiger Befehl".into());
                }
                self.crafty_send("POST", &format!("/api/v2/servers/{id}/stdin"), Some(&command)).await?;
                Ok(Value::Null)
            }
            "apps_list" => Box::pin(self.apps_list()).await,
            "apps_search" => {
                let term = s(&a, "term").trim().to_lowercase();
                if term.len() < 2 || !apps::valid_name(&term) {
                    return Err("Gib mindestens 2 Zeichen ein (nur Buchstaben, Zahlen, + - .)".into());
                }
                // Treffer im Namen zuerst, der genaue Name ganz oben
                let cmd = format!("LC_ALL=C apt-cache search --names-only -- {t} | awk -v t={t} '{{print ($1==t?0:index($1,t)==1?1:2) \" \" $0}}' | sort -k1,1n -k2,2 | head -n 25 | cut -d' ' -f2-; echo @installed; dpkg-query -W -f='${{Package}} ${{db:Status-Status}}\\n' 2>/dev/null | awk '$2==\"installed\"{{print $1}}'", t = q(&term));
                let out = self.run(&cmd, 40).await?.out;
                let (found, installed) = out.split_once("@installed\n").unwrap_or((out.as_str(), ""));
                let installed: std::collections::HashSet<&str> = installed.lines().collect();
                Ok(json!(found.lines().filter_map(|l| l.split_once(" - ")).map(|(n, d)| json!({ "package": n, "text": d, "installed": installed.contains(n), "protected": apps::protected(n) })).collect::<Vec<_>>()))
            }
            "apps_plan" => Box::pin(self.apps_plan(&a)).await,
            "apps_run" => Box::pin(self.apps_run(&a)).await,
            "hardware" => {
                let out = self.run(extra::HARDWARE, 30).await?.out;
                Ok(json!(out.lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k, v.trim())).filter(|(_, v)| !v.is_empty()).collect::<Vec<_>>()))
            }
            "clean_scan" => Ok(clean::parse(&self.run(clean::SCAN, 120).await?.out)),
            "clean_run" => Box::pin(self.clean_run(&a)).await,
            "crafty_logout" => {
                self.store(|d| d.crafty = None).await?;
                *self.token.lock().await = None;
                Ok(Value::Null)
            }
            "crafty" => {
                if self.data().await?.crafty.is_none() {
                    return Ok(json!({ "connected": false }));
                }
                let list = self.crafty_req("GET", "/api/v2/servers").await?;
                let mut servers = Vec::new();
                for sv in list["data"].as_array().into_iter().flatten().take(20) {
                    let v = crafty::summary(sv, &Value::Null);
                    let id = v["id"].as_str().unwrap_or("").to_string();
                    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                        continue;
                    }
                    let st = self.crafty_req("GET", &format!("/api/v2/servers/{id}/stats")).await?;
                    let st = if st["running"].is_null() { st["data"].clone() } else { st };
                    let mut v = crafty::summary(sv, &st);
                    if v["running"] == true {
                        // Ohne Protokoll bleibt es bei "läuft"
                        if let Ok(log) = self.crafty_req("GET", &format!("/api/v2/servers/{id}/logs")).await {
                            if let Some(lines) = log["data"].as_array() {
                                let lines: Vec<&str> = lines.iter().filter_map(Value::as_str).collect();
                                if let Some((percent, label)) = crafty::boot(&lines, v["max"].as_f64().unwrap_or(0.0)) {
                                    v["boot"] = json!({ "percent": percent, "label": label });
                                }
                            }
                        }
                    }
                    servers.push(v);
                }
                Ok(json!({ "connected": true, "servers": servers }))
            }
            "crafty_action" => {
                let (id, op) = (s(&a, "id"), s(&a, "op"));
                if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') || !["start_server", "stop_server", "restart_server"].contains(&op.as_str()) {
                    return Err("Unbekannte Aktion".into());
                }
                self.crafty_req("POST", &format!("/api/v2/servers/{id}/action/{op}")).await?;
                Ok(Value::Null)
            }
            "wake" => {
                let d = self.data().await?;
                if d.mac.is_empty() {
                    return Err("Keine MAC-Adresse hinterlegt (Einstellungen)".into());
                }
                let packet = magic_packet(&d.mac)?;
                let sock = tokio::net::UdpSocket::bind("0.0.0.0:0").await.map_err(|e| e.to_string())?;
                sock.set_broadcast(true).map_err(|e| e.to_string())?;
                let mut sent = 0;
                let targets = wake_targets(&d.host, &d.broadcast);
                // Zweiter Socket fest auf der Netzwerkkarte zum Server (virtuelle Adapter stören sonst)
                let mut socks = vec![sock];
                if let Ok(probe) = std::net::UdpSocket::bind("0.0.0.0:0") {
                    if let Ok(local) = probe.connect((d.host.as_str(), 9)).and_then(|()| probe.local_addr()) {
                        if let Ok(s) = tokio::net::UdpSocket::bind((local.ip(), 0)).await {
                            if s.set_broadcast(true).is_ok() {
                                socks.push(s);
                            }
                        }
                    }
                }
                for _ in 0..3 {
                    for target in &targets {
                        for port in [9, 7] {
                            for sock in &socks {
                                if sock.send_to(&packet, (target.as_str(), port)).await.is_ok() {
                                    sent += 1;
                                }
                            }
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
                if sent == 0 {
                    return Err("Wecksignal konnte nicht gesendet werden".into());
                }
                Ok(Value::Null)
            }
            "logs" => {
                let (kind, id) = (s(&a, "kind"), s(&a, "id"));
                let text = match kind.as_str() {
                    "Docker" => self.maybe_root(&format!("docker logs --tail 300 -- {} 2>&1", q(&id)), 30).await?,
                    "Dienst" => self.run(&format!("journalctl --no-pager -o short-iso -n 300 -u {} 2>&1", q(&id)), 30).await?.out,
                    "Skript" => match id.strip_prefix("custom:") {
                        Some(n) => self.run(&format!("tail -n 300 \"$HOME/.minipc-dashboard/{}.log\" 2>&1", server::slug(n)), 30).await?.out,
                        None => "Für dieses Programm gibt es kein Log. Logs gibt es für Skripte, die du in den Einstellungen anlegst.".into(),
                    },
                    _ => self.run("journalctl --no-pager -o short-iso -n 300 2>&1", 30).await?.out,
                };
                Ok(json!(text))
            }
            "updates" => {
                let o = check(self.run("LC_ALL=C apt list --upgradable 2>/dev/null | tail -n +2", 60).await?)?;
                let running = self.run("systemctl is-active --quiet minipc-upgrade.service", 20).await?.code == 0;
                let log = self.run("tail -n 200 /var/log/minipc-upgrade.log 2>/dev/null", 20).await?.out;
                let reboot = self.run("test -f /var/run/reboot-required", 20).await?.code == 0;
                Ok(json!({ "list": o.lines().collect::<Vec<_>>(), "running": running, "log": log, "reboot": reboot }))
            }
            "refresh" => {
                check(self.root("apt-get update", 600).await?)?;
                Ok(Value::Null)
            }
            "upgrade" => {
                // Läuft als eigene Unit weiter, auch wenn die App geschlossen wird.
                let job = "DEBIAN_FRONTEND=noninteractive apt-get -y -o Dpkg::Options::=--force-confold upgrade > /var/log/minipc-upgrade.log 2>&1; echo \"--- fertig (Code $?) ---\" >> /var/log/minipc-upgrade.log";
                check(self.root(&format!("systemd-run --unit=minipc-upgrade --collect /bin/sh -c {}", q(job)), 30).await?)?;
                Ok(Value::Null)
            }
            "ls" | "download" | "upload" | "mkdir" | "delete" => Box::pin(self.files(cmd, &a)).await,
            _ => Err("Unbekannter Befehl".into()),
        }
    }
}
