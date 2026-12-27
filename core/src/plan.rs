//! Wochenplan: Ausschalten per systemd-Timer, Einschalten per Weckuhr (RTC) des Servers.
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Day {
    pub on: String,
    pub off: String,
    /// Minecraft starten / stoppen
    #[serde(default)]
    pub mc_on: String,
    #[serde(default)]
    pub mc_off: String,
}

/// Setzt vor jedem Herunterfahren die Weckuhr auf die nächste Einschaltzeit.
pub const ARM: &str = r#"#!/bin/sh
CONF=${MPC_CONF:-/etc/minipc-plan.conf}
ALARM=${MPC_ALARM:-/sys/class/rtc/rtc0/wakealarm}
# Netzwerkkarte zum Wecken scharf schalten (nicht im Test)
if [ -z "$MPC_ALARM" ]; then
  D=$(ip -4 route show default | awk '{for(i=1;i<NF;i++) if($i=="dev"){print $(i+1); exit}}')
  ethtool -s "$D" wol g 2>/dev/null
  echo enabled > "/sys/class/net/$D/device/power/wakeup" 2>/dev/null
fi
Z=$(sed -n 's/^TZ=//p' "$CONF")
now=$(date +%s)
echo 0 > "$ALARM"
for i in 0 1 2 3 4 5 6 7; do
  d=$(TZ="$Z" date -d "$i day" +%F)
  wd=$(TZ="$Z" date -d "$d 12:00" +%u)
  on=$(awk -v w="$wd" '$1==w{print $2}' "$CONF")
  [ -n "$on" ] && [ "$on" != "-" ] || continue
  t=$(TZ="$Z" date -d "$d $on" +%s) || continue
  if [ "$t" -gt $((now + 90)) ]; then echo "$t" > "$ALARM"; exit 0; fi
done
"#;

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn valid_time(t: &str) -> bool {
    t.is_empty()
        || t.split_once(':').is_some_and(|(h, m)| {
            h.len() == 2 && m.len() == 2 && h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) && h < "24" && m < "60"
        })
}

pub fn validate(tz: &str, days: &[Day]) -> Result<(), String> {
    if tz.is_empty() || !tz.chars().all(|c| c.is_ascii_alphanumeric() || "_+-/".contains(c)) {
        return Err("Unbekannte Zeitzone".into());
    }
    if days.len() != 7 || days.iter().any(|d| [&d.on, &d.off, &d.mc_on, &d.mc_off].iter().any(|t| !valid_time(t))) {
        return Err("Ungültige Uhrzeit im Zeitplan".into());
    }
    Ok(())
}

pub fn conf(tz: &str, days: &[Day]) -> String {
    let dash = |s: &str| if s.is_empty() { "-".to_string() } else { s.to_string() };
    let mut out = format!("TZ={tz}\n");
    for (i, d) in days.iter().enumerate() {
        out.push_str(&format!("{} {} {} {} {}\n", i + 1, dash(&d.on), dash(&d.off), dash(&d.mc_on), dash(&d.mc_off)));
    }
    out
}

pub fn parse(text: &str) -> Vec<Day> {
    let mut days = vec![Day::default(); 7];
    for line in text.lines() {
        let p: Vec<&str> = line.split_whitespace().collect();
        if p.len() == 3 || p.len() == 5 {
            if let Some(d) = p[0].parse::<usize>().ok().and_then(|n| days.get_mut(n.wrapping_sub(1))) {
                let val = |s: &str| if s == "-" { String::new() } else { s.to_string() };
                *d = Day { on: val(p[1]), off: val(p[2]), mc_on: p.get(3).map_or_else(String::new, |s| val(s)), mc_off: p.get(4).map_or_else(String::new, |s| val(s)) };
            }
        }
    }
    days
}

pub fn calendar(tz: &str, days: &[Day], time: fn(&Day) -> &str) -> Vec<String> {
    days.iter()
        .zip(DAYS)
        .filter(|(d, _)| !time(d).is_empty())
        .map(|(d, name)| format!("{name} *-*-* {}:00 {tz}", time(d)))
        .collect()
}

/// Startet oder stoppt Minecraft über Crafty. Aufruf: minipc-mc start|stop|boot
pub const MC_SCRIPT: &str = r#"#!/usr/bin/env python3
import datetime, json, os, ssl, sys, time, urllib.request
from zoneinfo import ZoneInfo

CONF = os.environ.get('MPC_CONF', '/etc/minipc-plan.conf')
SECRET = os.environ.get('MPC_MC_CONF', '/etc/minipc-mc.json')
mode = sys.argv[1]
lines = open(CONF).read().split('\n')
options = dict(l.split('=', 1) for l in lines if '=' in l)

if mode == 'boot':
    # Verpasste Startzeit: der Server fuhr gerade erst hoch
    now = datetime.datetime.now(ZoneInfo(options['TZ']))
    due = False
    for line in lines:
        p = line.split()
        if len(p) == 5 and p[0] == str(now.isoweekday()) and p[3] != '-':
            h, m = map(int, p[3].split(':'))
            late = (now - now.replace(hour=h, minute=m, second=0, microsecond=0)).total_seconds()
            due = 0 <= late <= 900
    if not due:
        sys.exit(0)
    mode = 'start'

cfg = json.load(open(SECRET))

def call(path, token=None, body=None, method=None):
    ctx = ssl._create_unverified_context()  # selbst signiert, nur 127.0.0.1
    req = urllib.request.Request('https://127.0.0.1:%d%s' % (cfg['port'], path), data=body, method=method)
    if body is not None:
        req.add_header('Content-Type', 'application/json')
    if token:
        req.add_header('Authorization', 'Bearer ' + token)
    with urllib.request.urlopen(req, context=ctx, timeout=15) as r:
        return json.loads(r.read() or b'{}')

# Nach dem Hochfahren braucht Crafty eine Weile
for attempt in range(60):
    try:
        login = json.dumps({'username': cfg['user'], 'password': cfg['pass']}).encode()
        token = call('/api/v2/auth/login', body=login)['data']['token']
        servers = call('/api/v2/servers', token)['data']
        break
    except Exception as e:
        print('Crafty noch nicht bereit:', e)
        time.sleep(float(os.environ.get('MPC_WAIT', '10')))
else:
    sys.exit('Crafty nicht erreichbar')

wanted = options.get('MC', '')
for sv in servers:
    sid = str(sv['server_id'])
    if wanted and sid != wanted:
        continue
    st = call('/api/v2/servers/%s/stats' % sid, token)
    running = bool(st.get('data', st).get('running'))
    if running != (mode == 'start'):
        call('/api/v2/servers/%s/action/%s_server' % (sid, mode), token, method='POST')
        print(mode, sid)
"#;

pub const REMOVE: &str = "systemctl disable --now minipc-off.timer 2>/dev/null
systemctl disable minipc-arm.service 2>/dev/null
systemctl disable --now minipc-mc-start.timer minipc-mc-stop.timer 2>/dev/null
systemctl disable minipc-mc-boot.service 2>/dev/null
rm -f /etc/systemd/system/minipc-mc-* /usr/local/sbin/minipc-mc /etc/minipc-mc.json
rm -f /etc/systemd/system/minipc-off.timer /etc/systemd/system/minipc-off.service /etc/systemd/system/minipc-arm.service /usr/local/sbin/minipc-arm /etc/minipc-plan.conf
systemctl daemon-reload
if [ -w /sys/class/rtc/rtc0/wakealarm ]; then echo 0 > /sys/class/rtc/rtc0/wakealarm; fi
true
";

fn file(path: &str, body: &str) -> String {
    format!("cat > {path} <<'MPCEOF'\n{body}MPCEOF\n")
}

/// Das Root-Skript, das den Plan auf dem Server einrichtet.
pub fn install(tz: &str, days: &[Day], mc_server: &str) -> String {
    if days.iter().all(|d| d.on.is_empty() && d.off.is_empty() && !uses_mc(d)) {
        return REMOVE.to_string();
    }
    let mut s = String::from("set -e\n");
    if days.iter().any(|d| !d.on.is_empty()) {
        s.push_str("[ -e /sys/class/rtc/rtc0/wakealarm ] || { echo 'Dieser Server hat keine Weckuhr, automatisches Einschalten geht nicht.' >&2; exit 1; }\n");
    }
    s += &file("/etc/minipc-plan.conf", &format!("{}MC={mc_server}\n", conf(tz, days)));
    s += &file("/usr/local/sbin/minipc-arm", ARM);
    s.push_str("chmod 755 /usr/local/sbin/minipc-arm\nchmod 644 /etc/minipc-plan.conf\n");
    s += &file(
        "/etc/systemd/system/minipc-arm.service",
        "[Unit]\nDescription=Server Dashboard: Weckzeit setzen\n\n[Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart=/bin/true\nExecStop=/usr/local/sbin/minipc-arm\n\n[Install]\nWantedBy=multi-user.target\n",
    );
    s += &file(
        "/etc/systemd/system/minipc-off.service",
        "[Unit]\nDescription=Server Dashboard: geplantes Herunterfahren\n\n[Service]\nType=oneshot\nTimeoutStartSec=infinity\nExecStart=/bin/sh -c 'if [ -x /usr/local/sbin/minipc-off ]; then exec /usr/local/sbin/minipc-off poweroff; else exec /usr/bin/systemctl poweroff; fi'\n",
    );
    let cal = calendar(tz, days, |d| &d.off);
    let timers: String = cal.iter().map(|c| format!("OnCalendar={c}\n")).collect();
    s.push_str("systemctl disable --now minipc-off.timer 2>/dev/null || true\nrm -f /etc/systemd/system/minipc-off.timer\n");
    if !cal.is_empty() {
        s += &file(
            "/etc/systemd/system/minipc-off.timer",
            &format!("[Unit]\nDescription=Server Dashboard: Ausschaltzeiten\n\n[Timer]\n{timers}\n[Install]\nWantedBy=timers.target\n"),
        );
    }
    s.push_str("systemctl daemon-reload\nsystemctl enable --now minipc-arm.service\n");
    if !cal.is_empty() {
        s.push_str("systemctl enable --now minipc-off.timer\n");
    }
    s.push_str("/usr/local/sbin/minipc-arm\n");
    s += &mc_units(tz, days);
    s
}

pub fn uses_mc(d: &Day) -> bool {
    !d.mc_on.is_empty() || !d.mc_off.is_empty()
}

fn mc_units(tz: &str, days: &[Day]) -> String {
    let mut s = String::from("systemctl disable --now minipc-mc-start.timer minipc-mc-stop.timer 2>/dev/null || true\nsystemctl disable minipc-mc-boot.service 2>/dev/null || true\nrm -f /etc/systemd/system/minipc-mc-*\n");
    if !days.iter().any(uses_mc) {
        s.push_str("systemctl daemon-reload\n");
        return s;
    }
    s.push_str("command -v python3 >/dev/null || { echo 'Auf dem Server fehlt python3' >&2; exit 1; }\n");
    s += &file("/usr/local/sbin/minipc-mc", MC_SCRIPT);
    s.push_str("chmod 755 /usr/local/sbin/minipc-mc\n");
    let service = |mode: &str| format!("[Unit]\nDescription=Server Dashboard: Minecraft {mode}\nAfter=network-online.target\n\n[Service]\nType=oneshot\nTimeoutStartSec=infinity\nExecStart=/usr/local/sbin/minipc-mc {mode}\n");
    let mut enable = Vec::new();
    for (mode, cal) in [("start", calendar(tz, days, |d| &d.mc_on)), ("stop", calendar(tz, days, |d| &d.mc_off))] {
        if cal.is_empty() {
            continue;
        }
        let timers: String = cal.iter().map(|c| format!("OnCalendar={c}\n")).collect();
        s += &file(&format!("/etc/systemd/system/minipc-mc-{mode}.service"), &service(mode));
        s += &file(&format!("/etc/systemd/system/minipc-mc-{mode}.timer"), &format!("[Unit]\nDescription=Server Dashboard: Minecraft-Zeiten\n\n[Timer]\n{timers}\n[Install]\nWantedBy=timers.target\n"));
        enable.push(format!("systemctl enable --now minipc-mc-{mode}.timer\n"));
        if mode == "start" {
            s += &file("/etc/systemd/system/minipc-mc-boot.service", &format!("{}\n[Install]\nWantedBy=multi-user.target\n", service("boot")));
            enable.push("systemctl enable minipc-mc-boot.service\n".into());
        }
    }
    s.push_str("systemctl daemon-reload\n");
    s += &enable.concat();
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weckzeit_und_kalender() {
        let mut days = vec![Day { on: "07:30".into(), off: "23:00".into(), mc_on: "07:35".into(), mc_off: String::new() }; 7];
        validate("Europe/Berlin", &days).unwrap();
        assert_eq!(parse(&conf("Europe/Berlin", &days))[6].off, "23:00");
        assert_eq!(parse(&conf("Europe/Berlin", &days))[0].mc_on, "07:35");
        assert_eq!(calendar("Europe/Berlin", &days, |d| &d.off)[0], "Mon *-*-* 23:00:00 Europe/Berlin");

        let dir = std::env::temp_dir().join("mpc-plan");
        std::fs::create_dir_all(&dir).unwrap();
        let (c, a, sh) = (dir.join("conf"), dir.join("alarm"), dir.join("arm"));
        std::fs::write(&c, conf("Europe/Berlin", &days)).unwrap();
        std::fs::write(&sh, ARM).unwrap();
        let run = || {
            assert!(std::process::Command::new("sh").arg(&sh).env("MPC_CONF", &c).env("MPC_ALARM", &a).status().unwrap().success());
            std::fs::read_to_string(&a).unwrap().trim().parse::<i64>().unwrap()
        };
        let t = run();
        let local = std::process::Command::new("date").env("TZ", "Europe/Berlin").args(["-d", &format!("@{t}"), "+%H:%M"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&local.stdout).trim(), "07:30");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
        assert!(t > now && t <= now + 25 * 3600);

        // ohne Einschaltzeit wird die Weckuhr gelöscht
        days.iter_mut().for_each(|d| d.on.clear());
        std::fs::write(&c, conf("Europe/Berlin", &days)).unwrap();
        assert_eq!(run(), 0);
        days[0].off = "25:00".into();
        assert!(validate("Europe/Berlin", &days).is_err());
        assert!(validate("x';reboot", &vec![Day::default(); 7]).is_err());
    }
}
