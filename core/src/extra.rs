//! Zusatzfunktionen auf dem Server: Wecken, Spielerwarnung, Verlauf, Backup, playit.
use crate::ssh::Conn;
use russh::ChannelMsg;
use std::path::Path;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

/// Root: Netzwerkkarte bei jedem Start so einstellen, dass sie den Server wecken darf.
pub const WOL_SETUP: &str = r#"set -e
D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i=="dev"){print $(i+1); exit}}')
case "$D" in ''|*[!A-Za-z0-9._-]*) echo 'Keine Netzwerkkarte gefunden' >&2; exit 1;; esac
E=$(command -v ethtool) || { echo 'Auf dem Server fehlt ethtool (sudo apt install ethtool)' >&2; exit 1; }
cat > /etc/systemd/system/minipc-wol.service <<MPCEOF
[Unit]
Description=Server Dashboard: Wake-on-LAN
After=network.target

[Service]
Type=oneshot
ExecStart=/bin/sh -c "$E -s $D wol g; echo enabled > /sys/class/net/$D/device/power/wakeup"

[Install]
WantedBy=multi-user.target
MPCEOF
systemctl daemon-reload
systemctl enable minipc-wol.service
systemctl restart minipc-wol.service
"#;

pub const WOL_STATE: &str = r#"D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i=="dev"){print $(i+1); exit}}'); cat /sys/class/net/$D/device/power/wakeup 2>/dev/null; true"#;

/// Warnt Spieler per Chat und fährt danach herunter. Läuft als root auf dem Server.
/// Aufruf: minipc-off poweroff|reboot|warn [Minuten]
pub const OFF_SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, ssl, subprocess, sys, time, urllib.request

CONF = os.environ.get('MPC_WARN_CONF', '/etc/minipc-crafty.json')
UNIT = float(os.environ.get('MPC_MINUTE', '60'))  # Sekunden je Minute (für Tests kürzer)
mode = sys.argv[1] if len(sys.argv) > 1 else 'poweroff'
ARM = '''D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i=="dev"){print $(i+1); exit}}'); ethtool -s "$D" wol g; echo enabled > "/sys/class/net/$D/device/power/wakeup"'''

def call(cfg, path, token=None, body=None, kind='application/json'):
    ctx = ssl._create_unverified_context()  # selbst signiert, nur 127.0.0.1
    req = urllib.request.Request('https://127.0.0.1:%d%s' % (cfg['port'], path), data=body)
    if body is not None:
        req.add_header('Content-Type', kind)
    if token:
        req.add_header('Authorization', 'Bearer ' + token)
    with urllib.request.urlopen(req, context=ctx, timeout=10) as r:
        return json.loads(r.read() or b'{}')

def busy(cfg):
    """Crafty-Server, auf denen gerade jemand spielt."""
    login = json.dumps({'username': cfg['user'], 'password': cfg['pass']}).encode()
    token = call(cfg, '/api/v2/auth/login', body=login)['data']['token']
    found = []
    for sv in call(cfg, '/api/v2/servers', token)['data']:
        sid = str(sv['server_id'])
        st = call(cfg, '/api/v2/servers/%s/stats' % sid, token)
        st = st.get('data', st)
        try:
            online = int(float(st.get('online') or 0))
        except ValueError:
            online = 0
        if st.get('running') and online > 0:
            found.append(sid)
    return token, found

def send(cfg, token, servers, command):
    for sid in servers:
        try:
            call(cfg, '/api/v2/servers/%s/stdin' % sid, token, command.encode(), 'text/plain')
        except Exception as e:
            print('Befehl fehlgeschlagen:', e)

def text(value, color='red'):
    return json.dumps({'text': value, 'color': color, 'bold': True}, ensure_ascii=False)

def sound(cfg, token, servers, name, pitch):
    send(cfg, token, servers, 'execute as @a at @s run playsound minecraft:%s master @s ~ ~ ~ 1 %s' % (name, pitch))

def announce(cfg, token, servers, big, small, chat):
    """Dezent: Chat und Zeile über der Schnellleiste. Auffällig: zusätzlich großer Titel und Ton."""
    send(cfg, token, servers, 'tellraw @a ' + text('\u26a0 ' + chat + ' \u26a0', 'yellow'))
    if not cfg.get('loud'):
        send(cfg, token, servers, 'title @a actionbar ' + text(chat, 'yellow'))
        return
    send(cfg, token, servers, 'title @a times 5 60 10')
    send(cfg, token, servers, 'title @a subtitle ' + text(small, 'yellow'))
    send(cfg, token, servers, 'title @a title ' + text(big))
    sound(cfg, token, servers, 'block.bell.use', 1)

try:
    with open(CONF) as f:
        cfg = json.load(f)
    token, servers = busy(cfg)
except Exception as e:
    print('Crafty nicht erreichbar:', e)
    servers = []

if servers:
    minutes = int(sys.argv[2]) if len(sys.argv) > 2 else int(cfg.get('minutes', 5))
    what = 'Neustart' if mode == 'reboot' else 'Abschaltung'
    start = time.monotonic()
    end = start + minutes * UNIT
    second = UNIT / 60

    def wait_until(left):
        """Bis `left` Sekunden vor Schluss warten (feste Zeitpunkte, kein Aufsummieren)."""
        time.sleep(max(0, end - left * second - time.monotonic()))

    announce(cfg, token, servers, 'SERVER GEHT AUS' if mode != 'reboot' else 'SERVER STARTET NEU',
             'in %d Minute%s' % (minutes, '' if minutes == 1 else 'n'),
             cfg.get('message', 'Server wird in {min} Minuten abgeschaltet!').replace('{min}', str(minutes)))
    for left in range(minutes - 1, 0, -1):
        wait_until(left * 60)
        word = 'Minute' if left == 1 else 'Minuten'
        announce(cfg, token, servers, '%d %s' % (left, word.upper()), 'bis zur ' + what, 'Noch %d %s bis zur %s!' % (left, word, what))
    wait_until(20)
    loud = cfg.get('loud')
    if loud:
        send(cfg, token, servers, 'title @a times 0 25 5')
        send(cfg, token, servers, 'title @a subtitle ' + text('Sekunden bis zur ' + what, 'yellow'))
    else:
        send(cfg, token, servers, 'tellraw @a ' + text('%s in 20 Sekunden' % what, 'yellow'))
    for left in range(20, 0, -1):
        wait_until(left)
        color = 'dark_red' if left <= 5 else 'red'
        if loud:
            send(cfg, token, servers, 'title @a title ' + text(str(left), color))
            send(cfg, token, servers, 'tellraw @a ' + text('%s in %d \u2026' % (what, left)))
            sound(cfg, token, servers, 'block.note_block.pling', 2 if left <= 5 else 1)
        else:
            send(cfg, token, servers, 'title @a actionbar ' + text('%s in %d' % (what, left), color))
    wait_until(0)
if mode == 'poweroff':
    subprocess.run(['/bin/sh', '-c', os.environ.get('MPC_ARM', ARM)])
if mode in ('poweroff', 'reboot'):
    subprocess.run([os.environ.get('MPC_SYSTEMCTL', 'systemctl'), mode], check=True)
"#;

pub const WARN_REMOVE: &str = "rm -f /usr/local/sbin/minipc-off /etc/minipc-crafty.json; true\n";

pub fn warn_install() -> String {
    format!(
        "set -e\ncommand -v python3 >/dev/null || {{ echo 'Auf dem Server fehlt python3' >&2; exit 1; }}\ncat > /usr/local/sbin/minipc-off <<'MPCEOF'\n{OFF_SCRIPT}MPCEOF\nchmod 755 /usr/local/sbin/minipc-off\n"
    )
}

/// Verlauf: ein Messwert pro Minute per Crontab des Benutzers (ohne root).
const HISTORY_SCRIPT: &str = r#"#!/bin/sh
export LC_ALL=C
D="$HOME/.minipc-dashboard"
read -r _ u n s i w q sq st _ < /proc/stat
total=$((u+n+s+i+w+q+sq+st)); idle=$((i+w))
read -r pt pi < "$D/cpu.prev" 2>/dev/null || { pt=0; pi=0; }
echo "$total $idle" > "$D/cpu.prev"
dt=$((total-pt)); cpu=0
[ "$pt" -gt 0 ] && [ "$dt" -gt 0 ] && cpu=$((100*(dt-(idle-pi))/dt))
mem=$(awk '/^MemTotal:/{t=$2} /^MemAvailable:/{a=$2} END{printf "%d", 100*(t-a)/t}' /proc/meminfo)
temp=$(cat /sys/class/thermal/thermal_zone*/temp /sys/class/hwmon/hwmon*/temp1_input 2>/dev/null | awk '$1>5000 && $1<120000 && $1>m{m=$1} END{printf "%d", m/1000}')
echo "$(date +%s) $cpu $mem $temp" >> "$D/history"
tail -n 1440 "$D/history" > "$D/history.tmp" && mv "$D/history.tmp" "$D/history"
"#;

pub fn history_install() -> String {
    format!(
        "set -e\ncommand -v crontab >/dev/null || {{ echo 'Auf dem Server fehlt cron' >&2; exit 1; }}\nD=\"$HOME/.minipc-dashboard\"; mkdir -p \"$D\"\ncat > \"$D/history.sh\" <<'MPCEOF'\n{HISTORY_SCRIPT}MPCEOF\nsh \"$D/history.sh\"\n{{ crontab -l 2>/dev/null | grep -v '# minipc-history$' || true; echo '* * * * * sh \"$HOME/.minipc-dashboard/history.sh\" # minipc-history'; }} | crontab -\n"
    )
}

pub const HISTORY_REMOVE: &str = "if crontab -l 2>/dev/null | grep -q '# minipc-history$'; then crontab -l | grep -v '# minipc-history$' | crontab -; fi; rm -f \"$HOME/.minipc-dashboard/history.sh\" \"$HOME/.minipc-dashboard/history\" \"$HOME/.minipc-dashboard/cpu.prev\"; true";

pub const HISTORY_READ: &str = "crontab -l 2>/dev/null | grep -q '# minipc-history$' && echo on || echo off; cat \"$HOME/.minipc-dashboard/history\" 2>/dev/null; true";

/// Status und (falls im Protokoll) die öffentliche Adresse von playit.gg.
pub const PLAYIT: &str = r#"export LC_ALL=C
systemctl cat playit.service >/dev/null 2>&1 || exit 0
echo "$(systemctl is-active playit.service)"
journalctl -u playit.service --no-pager -n 3000 2>/dev/null | grep -oE '[A-Za-z0-9-]+(\.[A-Za-z0-9-]+)*\.(joinmc\.link|ply\.gg|playit\.gg)(:[0-9]+)?' | grep -vE '^(api|www|new|control|ping)[.-]' | tail -n 1
true
"#;

/// Führt `cmd` aus und schreibt die Ausgabe in eine Datei. Ok((Exitcode, Fehlertext)).
pub async fn stream_to_file(conn: &Conn, cmd: &str, stdin: Option<Vec<u8>>, file: &Path) -> Result<(u32, String), String> {
    let mut to = tokio::fs::File::create(file).await.map_err(|e| format!("Datei kann nicht angelegt werden: {e}"))?;
    let mut ch = conn.handle.channel_open_session().await.map_err(|_| "OFFLINE")?;
    ch.exec(true, cmd).await.map_err(|_| "OFFLINE")?;
    if let Some(input) = stdin {
        ch.data_bytes(input).await.map_err(|e| e.to_string())?;
    }
    ch.eof().await.map_err(|e| e.to_string())?;
    let (mut err, mut code) = (Vec::new(), None);
    loop {
        // Kein Gesamtlimit (große Welten), aber Abbruch, wenn lange nichts kommt
        let msg = tokio::time::timeout(Duration::from_secs(180), ch.wait()).await.map_err(|_| "Zeitüberschreitung beim Server")?;
        match msg {
            Some(ChannelMsg::Data { data }) => to.write_all(&data).await.map_err(|e| e.to_string())?,
            Some(ChannelMsg::ExtendedData { data, .. }) => {
                if err.len() < 4000 {
                    err.extend_from_slice(&data)
                }
            }
            Some(ChannelMsg::ExitStatus { exit_status }) => code = Some(exit_status),
            Some(_) => {}
            None => break,
        }
    }
    to.flush().await.map_err(|e| e.to_string())?;
    Ok((code.ok_or("OFFLINE")?, String::from_utf8_lossy(&err).into_owned()))
}

/// Lädt eine Datei in die Eingabe von `cmd` hoch.
pub async fn stream_from_file(conn: &Conn, cmd: &str, file: &Path) -> Result<(u32, String), String> {
    let mut from = tokio::fs::File::open(file).await.map_err(|e| format!("Datei kann nicht gelesen werden: {e}"))?;
    let mut ch = conn.handle.channel_open_session().await.map_err(|_| "OFFLINE")?;
    ch.exec(true, cmd).await.map_err(|_| "OFFLINE")?;
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        let n = tokio::io::AsyncReadExt::read(&mut from, &mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        tokio::time::timeout(Duration::from_secs(180), ch.data_bytes(buf[..n].to_vec())).await.map_err(|_| "Zeitüberschreitung beim Server")?.map_err(|e| e.to_string())?;
    }
    ch.eof().await.map_err(|e| e.to_string())?;
    let (mut err, mut code) = (Vec::new(), None);
    while let Some(msg) = tokio::time::timeout(Duration::from_secs(180), ch.wait()).await.map_err(|_| "Zeitüberschreitung beim Server")? {
        match msg {
            ChannelMsg::ExtendedData { data, .. } if err.len() < 4000 => err.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
            _ => {}
        }
    }
    Ok((code.ok_or("OFFLINE")?, String::from_utf8_lossy(&err).into_owned()))
}

/// Nur Dateien mit unserem Namensmuster.
pub fn backup_name(n: &str) -> bool {
    n.strip_prefix("server-backup-").and_then(|r| r.strip_suffix(".tar.gz")).is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '_'))
}

/// Entpackt erst in einen Zwischenordner. Der alte Stand wird umbenannt, nicht gelöscht.
pub fn restore_script(archive: &str, dirs: &[String], stamp: &str) -> String {
    let dirs = dirs.join(" ");
    format!(
        "set -e\nw=$(mktemp -d /var/tmp/minipc-restore.XXXXXX)\ntrap 'rm -rf \"$w\" {archive}' EXIT\ntar -xzf {archive} -C \"$w\"\nfor d in {dirs}; do\n  [ -e \"$w$d\" ] || continue\n  if [ -e \"$d\" ]; then mv -- \"$d\" \"$d.vor-{stamp}\"; fi\n  mkdir -p \"$(dirname \"$d\")\"\n  mv -- \"$w$d\" \"$d\"\n  echo \"OK $d\"\ndone\n"
    )
}

/// Behält die neuesten Backups; löscht nur Dateien mit unserem Namensmuster.
pub fn prune(dir: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut ours: Vec<_> = entries
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with("server-backup-") && n.ends_with(".tar.gz")
        })
        .map(|e| e.path())
        .collect();
    ours.sort();
    for old in ours.iter().take(ours.len().saturating_sub(keep.max(1))) {
        let _ = std::fs::remove_file(old);
    }
}

/// Hardware als "Name=Wert"-Zeilen. Platzhalter der Hersteller werden ausgelassen.
pub const HARDWARE: &str = r#"export LC_ALL=C
d=/sys/class/dmi/id
m=$(cat $d/sys_vendor $d/product_name 2>/dev/null | grep -viE 'default string|to be filled|system (manufacturer|product)' | tr '\n' ' ')
echo "Gerät=$m"
echo "Prozessor=$(lscpu | sed -n 's/^Model name:[[:space:]]*//p' | head -n1)"
mhz=$(lscpu | sed -n 's/^CPU max MHz:[[:space:]]*//p' | head -n1)
echo "Kerne / Takt=$(nproc) Threads${mhz:+, bis ${mhz%.*} MHz}"
echo "Arbeitsspeicher=$(awk '/^MemTotal/{printf "%.1f GB", $2/1048576}' /proc/meminfo)"
lsblk -dn -P -o NAME,SIZE,ROTA,TYPE,MODEL 2>/dev/null | while read -r line; do
  eval "$line"; [ "$TYPE" = disk ] || continue
  case "$NAME" in zram*|ram*) continue;; esac
  k=SSD; [ "$ROTA" = 1 ] && k=HDD
  echo "Laufwerk $NAME=$SIZE $k $MODEL"
done
lspci 2>/dev/null | sed -n -E 's/^.*(VGA compatible controller|3D controller|Display controller): /Grafik=/p'
i=$(ip route show default | awk '{for(n=1;n<NF;n++) if($n=="dev"){print $(n+1); exit}}')
s=$(cat /sys/class/net/$i/speed 2>/dev/null)
[ -n "$i" ] && echo "Netzwerk=$i${s:+, $s Mbit/s}"
echo "Betriebssystem=$(. /etc/os-release; echo "$PRETTY_NAME")"
echo "Kernel=$(uname -r) ($(uname -m))"
echo "BIOS=$(cat $d/bios_version 2>/dev/null)"
true"#;

#[cfg(all(test, unix))]
mod restore_tests {
    #[test]
    fn wiederherstellen_behaelt_alten_stand() {
        let t = std::env::temp_dir().join(format!("mpc-restore-{}", std::process::id()));
        let world = t.join("srv/world");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(world.join("a"), "alt").unwrap();
        let archive = t.join("b.tar.gz");
        let ok = std::process::Command::new("tar").args(["-czf"]).arg(&archive).arg(&world).output().unwrap();
        assert!(ok.status.success());
        std::fs::write(world.join("a"), "neu").unwrap();
        let script = super::restore_script(archive.to_str().unwrap(), &[crate::server::q(world.to_str().unwrap())], "stamp");
        let out = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read_to_string(world.join("a")).unwrap(), "alt");
        assert_eq!(std::fs::read_to_string(t.join("srv/world.vor-stamp/a")).unwrap(), "neu");
        assert!(super::backup_name("server-backup-2026-12-26_10-00-00.tar.gz") && !super::backup_name("server-backup-../x.tar.gz"));
        std::fs::remove_dir_all(t).unwrap();
    }
}

/// Netzwerkkarte zum Wecken scharf schalten. Fehler stören das Herunterfahren nicht.
pub const ARM: &str = r#"D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i=="dev"){print $(i+1); exit}}'); case "$D" in ''|*[!A-Za-z0-9._-]*) ;; *) ethtool -s "$D" wol g 2>/dev/null; echo enabled > "/sys/class/net/$D/device/power/wakeup" 2>/dev/null;; esac; true"#;
