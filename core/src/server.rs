//! Befehle und Auswertung für den Ubuntu-Server.
use crate::vault::Script;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// Sicheres Quoting für sh.
pub fn q(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

pub fn slug(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("_{b:02x}") }).collect()
}

pub const STATUS: &str = r#"export LC_ALL=C
echo @host; hostname
echo @up; cat /proc/uptime
echo @cpu; head -n1 /proc/stat
echo @cores; nproc
echo @mem; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo
echo @disk; df -B1 --output=size,used,avail / | tail -n1
echo @temp; cat /sys/class/thermal/thermal_zone*/temp /sys/class/hwmon/hwmon*/temp1_input 2>/dev/null
echo @net; cat /proc/net/dev
echo @sched; cat /run/systemd/shutdown/scheduled 2>/dev/null
echo @now; date +%s
"#;

#[derive(Serialize, Default)]
pub struct Stats {
    pub host: String,
    pub uptime: f64,
    pub cpu_total: u64,
    pub cpu_idle: u64,
    pub cores: u32,
    pub mem_total: u64,
    pub mem_avail: u64,
    pub disk_total: u64,
    pub disk_used: u64,
    pub disk_avail: u64,
    pub temp: Option<f64>,
    pub rx: u64,
    pub tx: u64,
    /// Sekunden bis zum geplanten Herunterfahren
    pub shutdown_in: Option<u64>,
}

fn sections(text: &str) -> HashMap<&str, Vec<&str>> {
    let mut map: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut cur = "";
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('@') {
            cur = name;
            map.entry(cur).or_default();
        } else {
            map.entry(cur).or_default().push(line);
        }
    }
    map
}

pub fn parse_status(text: &str) -> Stats {
    let s = sections(text);
    let lines = |k: &str| s.get(k).cloned().unwrap_or_default();
    let first = |k: &str| lines(k).first().copied().unwrap_or("").to_string();
    let nums = |l: &str| l.split_whitespace().filter_map(|x| x.parse::<u64>().ok()).collect::<Vec<_>>();
    let mut st = Stats { host: first("host"), ..Default::default() };
    st.uptime = first("up").split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let cpu = nums(&first("cpu"));
    // user nice system idle iowait irq softirq steal (guest ist in user enthalten)
    st.cpu_total = cpu.iter().take(8).sum();
    st.cpu_idle = cpu.iter().skip(3).take(2).sum();
    st.cores = first("cores").trim().parse().unwrap_or(0);
    for l in lines("mem") {
        let kb = nums(l).first().copied().unwrap_or(0) * 1024;
        if l.starts_with("MemTotal") { st.mem_total = kb } else { st.mem_avail = kb }
    }
    let d = nums(&first("disk"));
    if d.len() >= 3 {
        (st.disk_total, st.disk_used, st.disk_avail) = (d[0], d[1], d[2]);
    }
    st.temp = lines("temp")
        .iter()
        .filter_map(|l| l.trim().parse::<f64>().ok())
        .map(|t| t / 1000.0)
        .filter(|t| *t > 5.0 && *t < 120.0)
        .fold(None, |m: Option<f64>, t| Some(m.map_or(t, |m| m.max(t))));
    for l in lines("net") {
        if let Some((dev, rest)) = l.split_once(':') {
            let dev = dev.trim();
            if ["lo", "docker", "veth", "br-", "virbr", "tailscale"].iter().any(|p| dev.starts_with(p)) {
                continue;
            }
            let n = nums(rest);
            if n.len() >= 9 {
                st.rx += n[0];
                st.tx += n[8];
            }
        }
    }
    let sched = lines("sched");
    let off = sched.iter().any(|l| *l == "MODE=poweroff" || *l == "MODE=halt");
    let at = sched.iter().find_map(|l| l.strip_prefix("USEC=")?.parse::<u64>().ok());
    let now: Option<u64> = first("now").trim().parse().ok();
    st.shutdown_in = match (off, at, now) {
        (true, Some(at), Some(now)) => Some((at / 1_000_000).saturating_sub(now)),
        _ => None,
    };
    st
}

pub fn programs_script(scripts: &[Script]) -> String {
    let mut s = String::from(
        r#"export LC_ALL=C
echo @units; systemctl list-units --type=service --all --no-legend --plain --full 2>/dev/null
echo @files; systemctl list-unit-files --type=service --no-legend --full 2>/dev/null
echo @mem; R=$(systemctl list-units --type=service --state=running --no-legend --plain --full 2>/dev/null | awk '{print $1}'); [ -n "$R" ] && systemctl show -p Id -p MemoryCurrent -- $R 2>/dev/null
echo @ps; ps -eo pid=,pgid=,pcpu=,rss=,cgroup:300=,args=
echo @tmux; command -v tmux >/dev/null && tmux ls -F '#{session_name}' 2>/dev/null
echo @screen; command -v screen >/dev/null && screen -ls 2>/dev/null
echo @custom
D="$HOME/.minipc-dashboard"
"#,
    );
    for sc in scripts {
        let id = slug(&sc.name);
        s.push_str(&format!(
            "P=$(cat \"$D/{id}.pid\" 2>/dev/null); if [ -n \"$P\" ] && kill -0 -- -$P 2>/dev/null; then echo \"{id} $P\"; else echo \"{id} -\"; fi\n"
        ));
    }
    s.push_str("true\n");
    s
}

pub const DOCKER: &str = r#"command -v docker >/dev/null || exit 0
echo @list; docker ps -a --format '{{.Names}}|{{.State}}|{{.Image}}' || exit 3
echo @stats; docker stats --no-stream --format '{{.Name}}|{{.CPUPerc}}|{{.MemUsage}}'
"#;

#[derive(Serialize, Clone)]
pub struct Program {
    pub kind: &'static str,
    pub id: String,
    pub name: String,
    pub detail: String,
    pub running: bool,
    pub cpu: Option<f64>,
    pub mem: Option<u64>,
}

fn is_system(name: &str) -> bool {
    const P: &[&str] = &[
        "systemd-", "dbus", "getty@", "serial-getty@", "user@", "user-runtime-dir@", "modprobe@", "apparmor", "apport",
        "apt-", "blk-", "cloud-", "console-", "cryptdisks", "dm-", "dpkg-", "e2scrub", "finalrd", "fsck", "fstrim",
        "fwupd", "grub-", "initrd-", "keyboard-", "kmod", "logrotate", "lvm2", "man-db", "modules", "motd-", "multipath",
        "netplan", "networkd-", "open-iscsi", "iscsid", "open-vm", "packagekit", "plymouth", "polkit", "pollinate",
        "rc-local", "rescue", "emergency", "setvtrgb", "snapd", "sysstat", "thermald", "ua-", "ubuntu-", "udisks",
        "unattended-", "update-notifier", "upower", "uuidd", "vgauth", "secureboot", "sudo", "ldconfig", "mdadm", "mdmon",
        "mdcheck", "mdmonitor", "nvmf-", "quotaon", "xfs_", "dmesg", "irqbalance", "multipathd", "rsyslog", "udev",
    ];
    P.iter().any(|p| name.starts_with(p))
}

/// Nur selbst gestartete Skripte, keine Dienste und keine Container.
fn script_name(args: &str) -> Option<String> {
    let mut it = args.split_whitespace();
    let exe = it.next()?.rsplit('/').next()?;
    let interp = ["python", "node", "java", "ruby", "perl", "php", "deno", "bun"].iter().any(|p| exe.starts_with(p));
    if !interp && !["bash", "sh", "zsh"].contains(&exe) {
        return None;
    }
    let rest: Vec<&str> = it.collect();
    if !interp && rest.first().map_or(true, |a| a.starts_with('-')) {
        return None;
    }
    let target = rest.iter().find(|a| !a.starts_with('-'))?;
    Some(format!("{} {}", exe, target.rsplit('/').next()?))
}

pub fn parse_programs(text: &str, scripts: &[Script], system_services: bool) -> Vec<Program> {
    let s = sections(text);
    let lines = |k: &str| s.get(k).cloned().unwrap_or_default();
    let mut out = Vec::new();

    let mut mem = HashMap::new();
    let mut id = "";
    let mut pending = None;
    for l in lines("mem") {
        // systemctl gibt die Eigenschaften nicht in fester Reihenfolge aus
        if let Some(v) = l.strip_prefix("Id=") { id = v; }
        if let Some(v) = l.strip_prefix("MemoryCurrent=") { pending = v.parse::<u64>().ok().filter(|v| *v < u64::MAX / 2); }
        if l.is_empty() { if let Some(m) = pending.take() { mem.insert(id, m); } id = ""; }
    }
    if let Some(m) = pending { mem.insert(id, m); }

    let mut units: HashMap<&str, (bool, String)> = HashMap::new();
    for l in lines("units") {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() >= 4 && p[0].ends_with(".service") && p[1] != "not-found" && p[1] != "masked" {
            units.insert(p[0], (p[2] == "active" && p[3] == "running", p[4..].join(" ")));
        }
    }
    for l in lines("files") {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() >= 2 && p[0].ends_with(".service") && !p[0].contains("@.") && (p[1] == "enabled" || p[1] == "disabled") {
            units.entry(p[0]).or_insert((false, String::new()));
        }
    }
    let mut names: Vec<&str> = units.keys().copied().collect();
    names.sort();
    for n in names {
        let short = n.trim_end_matches(".service");
        if !system_services && is_system(short) {
            continue;
        }
        let (running, desc) = units[n].clone();
        out.push(Program { kind: "Dienst", id: n.into(), name: short.into(), detail: desc, running, cpu: None, mem: mem.get(n).copied() });
    }

    let custom: HashMap<&str, &str> = lines("custom").iter().filter_map(|l| l.split_once(' ')).collect();
    let mut own_groups = HashSet::new();
    let mut usage: HashMap<String, (f64, u64)> = HashMap::new();
    let mut found = Vec::new();
    for l in lines("ps") {
        let p: Vec<&str> = l.split_whitespace().collect();
        if p.len() < 6 {
            continue;
        }
        let (pid, pgid, cgroup) = (p[0], p[1], p[4]);
        let cpu: f64 = p[2].parse().unwrap_or(0.0);
        let rss: u64 = p[3].parse::<u64>().unwrap_or(0) * 1024;
        let u = usage.entry(pgid.to_string()).or_default();
        u.0 += cpu;
        u.1 += rss;
        let manual = (cgroup.contains("session-") || cgroup.contains("user@")) && !cgroup.contains("docker");
        if manual {
            if let Some(name) = script_name(&p[5..].join(" ")) {
                found.push((pid.to_string(), pgid.to_string(), name, p[5..].join(" "), cpu, rss));
            }
        }
    }
    for sc in scripts {
        let sid = slug(&sc.name);
        let pg = custom.get(sid.as_str()).copied().filter(|p| *p != "-");
        if let Some(pg) = pg {
            own_groups.insert(pg.to_string());
        }
        let u = pg.and_then(|p| usage.get(p));
        out.push(Program {
            kind: "Skript", id: format!("custom:{}", sc.name), name: sc.name.clone(), detail: sc.cmd.clone(),
            running: pg.is_some(), cpu: u.map(|u| u.0), mem: u.map(|u| u.1),
        });
    }
    for (pid, pgid, name, args, cpu, rss) in found {
        if !own_groups.contains(&pgid) {
            out.push(Program { kind: "Skript", id: format!("pid:{pid}"), name, detail: args, running: true, cpu: Some(cpu), mem: Some(rss) });
        }
    }
    for n in lines("tmux").into_iter().filter(|l| !l.is_empty()) {
        out.push(Program { kind: "Skript", id: format!("tmux:{n}"), name: n.into(), detail: "tmux-Sitzung".into(), running: true, cpu: None, mem: None });
    }
    for l in lines("screen") {
        if l.starts_with('\t') {
            if let Some(full) = l.split_whitespace().next() {
                let name = full.split_once('.').map_or(full, |x| x.1);
                out.push(Program { kind: "Skript", id: format!("screen:{full}"), name: name.into(), detail: "screen-Sitzung".into(), running: true, cpu: None, mem: None });
            }
        }
    }
    out
}

fn bytes(s: &str) -> Option<u64> {
    let i = s.find(|c: char| c.is_ascii_alphabetic())?;
    let n: f64 = s[..i].trim().parse().ok()?;
    let f: f64 = match &s[i..].trim()[..] {
        "B" => 1.0, "KiB" | "kB" => 1024.0, "MiB" | "MB" => 1048576.0, "GiB" | "GB" => 1073741824.0, _ => return None,
    };
    Some((n * f) as u64)
}

pub fn parse_docker(text: &str) -> Vec<Program> {
    let s = sections(text);
    let lines = |k: &str| s.get(k).cloned().unwrap_or_default();
    let stats: HashMap<&str, (Option<f64>, Option<u64>)> = lines("stats")
        .iter()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('|').collect();
            (p.len() == 3).then(|| (p[0], (p[1].trim_end_matches('%').parse().ok(), bytes(p[2].split('/').next().unwrap_or("").trim()))))
        })
        .collect();
    lines("list")
        .iter()
        .filter_map(|l| {
            let p: Vec<&str> = l.split('|').collect();
            (p.len() == 3).then(|| {
                let running = p[1] == "running";
                let (cpu, mem) = if running { stats.get(p[0]).copied().unwrap_or((None, None)) } else { (None, None) };
                Program { kind: "Docker", id: p[0].into(), name: p[0].into(), detail: p[2].into(), running, cpu, mem }
            })
        })
        .collect()
}

/// Pfad für die Shell; "~" meint das Home des angemeldeten Benutzers.
pub fn sh_path(path: &str) -> String {
    match path.trim() {
        "" | "~" => "\"$HOME\"".to_string(),
        d => match d.strip_prefix("~/") {
            Some(rest) => format!("\"$HOME\"/{}", q(rest)),
            None => q(d),
        },
    }
}

pub fn start_script(sc: &Script) -> String {
    let id = slug(&sc.name);
    let dir = sh_path(&sc.dir);
    format!(
        "D=\"$HOME/.minipc-dashboard\"; mkdir -p \"$D\"; cd {dir} || exit 1; \
         P=$(cat \"$D/{id}.pid\" 2>/dev/null); [ -n \"$P\" ] && kill -0 -- -$P 2>/dev/null && exit 0; \
         setsid nohup bash -c {cmd} >\"$D/{id}.log\" 2>&1 </dev/null & echo $! >\"$D/{id}.pid\"",
        cmd = q(&sc.cmd)
    )
}

pub fn stop_script(name: &str) -> String {
    let id = slug(name);
    format!(
        "F=\"$HOME/.minipc-dashboard/{id}.pid\"; P=$(cat \"$F\" 2>/dev/null); [ -n \"$P\" ] || exit 0; \
         kill -TERM -- -$P 2>/dev/null; for i in 1 2 3 4 5 6 7 8 9 10; do kill -0 -- -$P 2>/dev/null || break; sleep 0.3; done; \
         kill -KILL -- -$P 2>/dev/null; rm -f \"$F\""
    )
}
