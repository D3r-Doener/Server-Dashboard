//! Apps: Katalog, Suche, Installieren und Deinstallieren. Systemteile sind geschützt.
use crate::server::q;

/// (Kennung, Name, Beschreibung, Gruppe, Paket)
pub const PACKAGES: &[(&str, &str, &str, &str, &str)] = &[
    ("docker", "Docker", "Grundlage für die Web-Apps weiter unten", "System", "docker.io"),
    ("java21", "Java 21", "Für aktuelle Minecraft-Server", "Spiele", "openjdk-21-jre-headless"),
    ("tmux", "tmux", "Programme im Hintergrund weiterlaufen lassen", "Werkzeuge", "tmux"),
    ("btop", "btop", "Schöne Auslastungsanzeige im Terminal", "Werkzeuge", "btop"),
    ("ncdu", "ncdu", "Zeigt, was Speicherplatz belegt", "Werkzeuge", "ncdu"),
    ("git", "Git", "Code herunterladen und verwalten", "Werkzeuge", "git"),
    ("python", "Python venv", "Für eigene Bots und Skripte", "Werkzeuge", "python3-venv"),
    ("node", "Node.js", "Für JavaScript-Bots", "Werkzeuge", "nodejs"),
    ("ffmpeg", "FFmpeg", "Video und Audio umwandeln", "Werkzeuge", "ffmpeg"),
    ("fail2ban", "Fail2ban", "Sperrt wiederholte Fehlanmeldungen", "Sicherheit", "fail2ban"),
    ("updates", "Automatische Updates", "Sicherheitsupdates von selbst", "Sicherheit", "unattended-upgrades"),
    ("samba", "Samba", "Ordner als Netzlaufwerk in Windows (muss noch eingerichtet werden)", "Netzwerk", "samba"),
    ("nginx", "nginx", "Webserver", "Netzwerk", "nginx"),
];

/// (Kennung, Name, Beschreibung, Image, Port, weitere docker-run-Angaben)
pub const CONTAINERS: &[(&str, &str, &str, &str, u16, &str)] = &[
    ("portainer", "Portainer", "Docker im Browser verwalten", "portainer/portainer-ce:lts", 9443, "-p 9443:9443 -v /var/run/docker.sock:/var/run/docker.sock -v portainer_data:/data"),
    ("uptime-kuma", "Uptime Kuma", "Überwacht, ob deine Dienste erreichbar sind", "louislam/uptime-kuma:1", 3001, "-p 3001:3001 -v uptime-kuma:/app/data"),
    ("jellyfin", "Jellyfin", "Eigener Film- und Musik-Server", "jellyfin/jellyfin:latest", 8096, "-p 8096:8096 -v jellyfin_config:/config -v jellyfin_cache:/cache -v jellyfin_media:/media"),
    ("filebrowser", "File Browser", "Dateien im Browser verwalten", "filebrowser/filebrowser:latest", 8085, "-p 8085:80 -v filebrowser_data:/srv"),
];

/// Ohne diese Teile startet der Server nicht oder die App erreicht ihn nicht mehr.
pub fn protected(package: &str) -> bool {
    const EXACT: &[&str] = &["sudo", "apt", "dpkg", "bash", "dash", "coreutils", "util-linux", "mount", "login", "passwd", "cron", "ethtool", "python3", "python3-minimal", "libc6", "init", "grub-pc", "grub-common", "iproute2", "ifupdown", "network-manager", "isc-dhcp-client", "kmod", "udev", "dbus", "perl-base", "tar", "gzip"];
    const PREFIX: &[&str] = &["openssh", "systemd", "netplan", "ubuntu-", "linux-", "grub-", "libsystemd", "cloud-init"];
    let p = package.split(':').next().unwrap_or(package);
    EXACT.contains(&p) || PREFIX.iter().any(|x| p.starts_with(x))
}

pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() < 80 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c))
}

/// Namen aus den "Remv"-Zeilen einer apt-Simulation.
pub fn removed(simulation: &str) -> Vec<String> {
    simulation.lines().filter_map(|l| l.strip_prefix("Remv ")).filter_map(|l| l.split_whitespace().next()).map(String::from).collect()
}

pub fn simulate(install: bool, package: &str) -> String {
    format!("LC_ALL=C apt-get -s {} -- {}", if install { "install" } else { "remove" }, q(package))
}

/// Läuft als eigene Unit, damit apt nicht abbricht, wenn die Verbindung wegfällt.
pub fn apt(install: bool, package: &str) -> String {
    let job = if install {
        format!("apt-get update -qq; apt-get -y -o Dpkg::Options::=--force-confold install -- {}", q(package))
    } else {
        format!("apt-get -y remove -- {}", q(package))
    };
    format!("systemd-run --wait --collect --pipe -E DEBIAN_FRONTEND=noninteractive /bin/sh -c {}", q(&job))
}

pub fn container_install(id: &str) -> Option<String> {
    CONTAINERS.iter().find(|c| c.0 == id).map(|c| format!("docker run -d --name {} --restart unless-stopped {} {}", c.0, c.5, c.3))
}

/// Paket, zu dem ein Dienst gehört (leer, wenn selbst angelegt).
pub fn owner(unit: &str) -> String {
    format!(
        "export LC_ALL=C; f=$(systemctl show -p FragmentPath --value -- {u}); [ -n \"$f\" ] || exit 0; r=$(readlink -f \"$f\"); for p in \"$f\" \"$r\" \"${{r#/usr}}\" \"/usr$f\"; do o=$(dpkg -S \"$p\" 2>/dev/null | head -n1); [ -n \"$o\" ] && {{ echo \"${{o%%:*}}\"; break; }}; done; true",
        u = q(unit)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schutz_und_namen() {
        for p in ["openssh-server", "systemd", "linux-image-generic", "sudo", "python3", "libc6:amd64", "ubuntu-server"] {
            assert!(protected(p), "{p}");
        }
        assert!(!protected("nginx") && !protected("docker.io") && !protected("python3-venv"));
        assert!(valid_name("docker.io") && !valid_name("a;reboot") && !valid_name("-y") && !valid_name(""));
        assert_eq!(removed("Inst x\nRemv nginx [1.0]\nRemv libfoo [2]\n"), ["nginx", "libfoo"]);
        assert!(CONTAINERS.iter().all(|c| container_install(c.0).is_some() && valid_name(c.0)));
        assert!(PACKAGES.iter().all(|p| valid_name(p.4) && !protected(p.4)));
    }
}
