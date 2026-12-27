//! Aufräumen: erst prüfen, dann nur die angekreuzten Punkte. Feste Befehlsliste.
use serde_json::{json, Value};

/// Läuft ohne root; Werte, die nicht lesbar sind, fehlen einfach.
pub const SCAN: &str = r#"export LC_ALL=C
size() { du -sxb "$@" 2>/dev/null | awk '{s+=$1} END{print s+0}'; }
echo @apt; size /var/cache/apt/archives
echo @autoremove; apt-get -s autoremove 2>/dev/null | awk '$1=="Remv"{print $2}'
echo @journal; journalctl --disk-usage 2>/dev/null | grep -oE '[0-9.]+[BKMGT]' | head -n1
echo @snap; command -v snap >/dev/null && snap list --all 2>/dev/null | awk '/disabled/{print $1, $3}' | while read -r n r; do echo "$n $(stat -c %s /var/lib/snapd/snaps/${n}_$r.snap 2>/dev/null || echo 0)"; done
echo @docker; command -v docker >/dev/null && docker images -f dangling=true -q 2>/dev/null | wc -l
echo @cache; size "$HOME/.cache"
echo @crash; find /var/crash -type f -printf '%s\n' 2>/dev/null | awk '{s+=$1} END{print s+0}'
echo @mem; ps -eo rss=,comm= --sort=-rss | head -n 6
echo @failed; systemctl --failed --no-legend --plain 2>/dev/null | awk '{print $1}'
echo @big; timeout 60 du -xsb /home/* /var/* /opt/* 2>/dev/null | sort -rn | head -n 8
true
"#;

/// "1.2G" aus journalctl in Bytes.
fn human(s: &str) -> u64 {
    let s = s.trim();
    if s.len() < 2 {
        return 0;
    }
    let (n, unit) = s.split_at(s.len() - 1);
    let factor: u64 = match unit { "K" => 1 << 10, "M" => 1 << 20, "G" => 1 << 30, "T" => 1 << 40, _ => 1 };
    (n.parse::<f64>().unwrap_or(0.0) * factor as f64) as u64
}

pub fn parse(text: &str) -> Value {
    let mut map: std::collections::HashMap<&str, Vec<&str>> = Default::default();
    let mut cur = "";
    for line in text.lines() {
        match line.strip_prefix('@') {
            Some(name) => cur = name,
            None if !line.trim().is_empty() => map.entry(cur).or_default().push(line.trim()),
            None => {}
        }
    }
    let lines = |k: &str| map.get(k).cloned().unwrap_or_default();
    let num = |k: &str| lines(k).first().and_then(|l| l.parse::<u64>().ok()).unwrap_or(0);
    let pair = |l: &&str| l.split_once(char::is_whitespace).map(|(a, b)| (a.to_string(), b.trim().to_string()));
    let packages = lines("autoremove");
    let snaps = lines("snap");
    let snap_size: u64 = snaps.iter().filter_map(pair).filter_map(|(_, s)| s.parse::<u64>().ok()).sum();
    let journal = lines("journal").first().map_or(0, |l| human(l));
    let dangling = num("docker");
    let items = json!([
        { "id": "apt", "size": num("apt"), "found": num("apt") > 1_000_000 },
        { "id": "autoremove", "count": packages.len(), "names": packages, "found": !packages.is_empty() },
        { "id": "journal", "size": journal, "found": journal > 100 << 20 },
        { "id": "snap", "size": snap_size, "count": snaps.len(), "found": !snaps.is_empty() },
        { "id": "docker", "count": dangling, "found": dangling > 0 },
        { "id": "cache", "size": num("cache"), "found": num("cache") > 1_000_000 },
        { "id": "crash", "size": num("crash"), "found": num("crash") > 0 },
    ]);
    json!({
        "items": items,
        "memory": lines("mem").iter().filter_map(pair).filter_map(|(kb, name)| Some(json!({ "name": name, "size": kb.parse::<u64>().ok()? * 1024 }))).collect::<Vec<_>>(),
        "failed": lines("failed"),
        "big": lines("big").iter().filter_map(pair).filter_map(|(n, path)| Some(json!({ "name": path, "size": n.parse::<u64>().ok()? }))).collect::<Vec<_>>(),
    })
}

/// Befehl zu einem Punkt: (braucht root, Befehl). Docker: keine Container, keine Volumes.
pub fn command(id: &str) -> Option<(bool, &'static str)> {
    Some(match id {
        "apt" => (true, "apt-get clean"),
        // als eigene Unit, damit apt nicht abbricht, wenn die Verbindung wegfällt
        "autoremove" => (true, "systemd-run --wait --collect --pipe -E DEBIAN_FRONTEND=noninteractive apt-get -y autoremove"),
        "journal" => (true, "journalctl --vacuum-time=7d"),
        "snap" => (true, "LC_ALL=C snap list --all | awk '/disabled/{print $1, $3}' | while read -r n r; do snap remove \"$n\" --revision=\"$r\" || exit 1; done"),
        "docker" => (true, "docker image prune -f && docker builder prune -f"),
        "cache" => (false, "if [ -d \"$HOME/.cache\" ]; then find \"$HOME/.cache\" -mindepth 1 -delete; fi"),
        "crash" => (true, "find /var/crash -type f -delete"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auswertung_und_befehle() {
        let v = parse("@apt\n5000000\n@autoremove\nlinux-old\nfoo\n@journal\n1.5G\n@snap\ncore22 100\ncore22 50\n@docker\n@cache\n0\n@big\n10\t/var/lib\n@mem\n 2048 java\n");
        assert_eq!(v["items"][1]["count"], 2);
        assert_eq!(v["items"][2]["size"], 1_610_612_736u64);
        assert_eq!(v["items"][3]["size"], 150);
        assert_eq!(v["items"][4]["found"], false);
        assert_eq!(v["big"][0]["name"], "/var/lib");
        assert_eq!(v["memory"][0]["size"], 2048 * 1024);
        assert!(command("rm -rf /").is_none());
    }
}
