//! Läuft nur mit MPC_TEST_PORT (echter sshd, Testbenutzer mpc/testpass).
use minicore::Core;
use serde_json::json;

#[tokio::test]
async fn gegen_echten_sshd() {
    let Ok(port) = std::env::var("MPC_TEST_PORT") else { return };
    let port: u16 = port.parse().unwrap();
    let dir = std::env::temp_dir().join("mpc-test");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = dir.join("config.bin");
    let c = Core::new(cfg.clone());

    let bad = c.call("setup", json!({"host":"127.0.0.1","port":port,"user":"mpc","pass":"falsch","app_pw":"geheim","nopass_power":false})).await;
    assert!(bad.unwrap_err().contains("abgelehnt"));
    let r = c.call("setup", json!({"host":"127.0.0.1","port":port,"user":"mpc","pass":"testpass","app_pw":"geheim","nopass_power":true})).await.unwrap();
    println!("setup {r}");

    // Passwort bei jedem Start
    let c = Core::new(cfg.clone());
    assert_eq!(c.call("status", json!({})).await.unwrap_err(), "LOCKED");
    assert_eq!(c.call("unlock", json!({"password":"nein"})).await.unwrap_err(), "Falsches Passwort");
    c.call("unlock", json!({"password":"geheim"})).await.unwrap();
    let raw = std::fs::read(&cfg).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("127.0.0.1"), "Konfiguration ist nicht verschlüsselt");

    let st = c.call("status", json!({})).await.unwrap();
    println!("status {st}");
    assert!(st["mem_total"].as_u64().unwrap() > 0 && st["disk_total"].as_u64().unwrap() > 0 && st["cpu_total"].as_u64().unwrap() > 0);

    // Eigenes Skript: anlegen, starten, Log, stoppen
    let conf = c.call("config", json!({})).await.unwrap();
    let mut settings = conf["settings"].clone();
    settings["scripts"] = json!([{"name":"Test Bot's","dir":"","cmd":"echo hallo welt; sleep 60"}]);
    c.call("save", json!({"settings":settings,"host":"127.0.0.1","port":port,"mac":"aa:bb:cc:dd:ee:ff","broadcast":""})).await.unwrap();
    let id = "custom:Test Bot's";
    let find = |v: &serde_json::Value| v["list"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["running"].as_bool().unwrap();
    c.call("action", json!({"kind":"Skript","id":id,"op":"start"})).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let p = c.call("programs", json!({})).await.unwrap();
    println!("programs {p}");
    assert!(find(&p), "Skript läuft nicht");
    let log = c.call("logs", json!({"kind":"Skript","id":id})).await.unwrap();
    assert!(log.as_str().unwrap().contains("hallo welt"), "{log}");
    c.call("action", json!({"kind":"Skript","id":id,"op":"stop"})).await.unwrap();
    assert!(!find(&c.call("programs", json!({})).await.unwrap()));

    // Weboberflächen speichern
    let conf = c.call("config", json!({})).await.unwrap();
    let mut settings = conf["settings"].clone();
    let save = |s: &serde_json::Value| json!({"settings":s,"host":"127.0.0.1","port":port,"mac":"","broadcast":""});
    settings["links"] = json!([{"name":"x","url":"file:///etc/passwd"}]);
    assert!(c.call("save", save(&settings)).await.is_err());
    settings["links"] = json!([{"name":"Portainer","url":"http://127.0.0.1:9000"}]);
    c.call("save", save(&settings)).await.unwrap();
    assert_eq!(c.call("config", json!({})).await.unwrap()["settings"]["links"][0]["name"], "Portainer");

    // Timer (ohne sudo abgelehnt; mit systemd auf dem echten Server)
    assert_eq!(c.call("timer", json!({"minutes":30})).await.unwrap_err(), "NEED_SUDO");
    assert!(c.call("timer", json!({"minutes":999999})).await.is_err());
    let p = minicore::server::parse_status("@sched\nUSEC=2000000000\nMODE=poweroff\n@now\n200\n");
    assert_eq!(p.shutdown_in, Some(1800));

    // Crafty über den SSH-Tunnel (Attrappe mit selbst signiertem Zertifikat)
    if let Ok(p) = std::env::var("MPC_CRAFTY_PORT") {
        let p: u16 = p.parse().unwrap();
        assert_eq!(c.call("crafty", json!({})).await.unwrap()["connected"], false);
        assert!(c.call("crafty_login", json!({"user":"admin","pass":"falsch","port":p})).await.unwrap_err().contains("abgelehnt"));
        c.call("crafty_login", json!({"user":"admin","pass":"crafty","port":p})).await.unwrap();
        let v = c.call("crafty", json!({})).await.unwrap();
        println!("crafty {v}");
        assert_eq!(v["servers"][0]["online"], 2.0);
        assert_eq!(v["servers"][0]["players"], json!(["Steve","Alex"]));
        assert_eq!(v["servers"][1]["running"], false);
        c.call("crafty_action", json!({"id":"abc-1","op":"stop_server"})).await.unwrap();
    }

    // sudo
    let e = c.call("action", json!({"kind":"Dienst","id":"cron.service","op":"stop"})).await.unwrap_err();
    assert_eq!(e, "NEED_SUDO");
    assert!(c.call("sudo", json!({"password":"x"})).await.is_err());
    c.call("sudo", json!({"password":"testpass"})).await.unwrap();

    // Dateien
    let ls = c.call("ls", json!({"path":""})).await.unwrap();
    let home = ls["path"].as_str().unwrap().to_string();
    let local = dir.join("up.bin");
    let blob: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&local, &blob).unwrap();
    let remote = format!("{home}/up.bin");
    let _ = c.call("delete", json!({"path":remote})).await;
    c.call("upload", json!({"path":remote,"local":local})).await.unwrap();
    assert_eq!(c.call("upload", json!({"path":remote,"local":local})).await.unwrap_err(), "EXISTS");
    let back = dir.join("down.bin");
    c.call("download", json!({"path":remote,"local":back})).await.unwrap();
    assert!(std::fs::read(&back).unwrap() == blob, "Datei verändert");
    c.call("delete", json!({"path":remote})).await.unwrap();
    c.call("mkdir", json!({"path":format!("{home}/neu")})).await.unwrap();
    c.call("delete", json!({"path":format!("{home}/neu"),"dir":true})).await.unwrap();
    let u = c.call("updates", json!({})).await.unwrap();
    println!("updates: {} Pakete", u["list"].as_array().unwrap().len());
    c.call("wake", json!({})).await.ok();

    // Backup: nur mit Ziel und Ordnern, alte werden entfernt
    assert!(c.call("backup", json!({})).await.is_err());
    let target = dir.join("backups");
    std::fs::create_dir_all(&target).unwrap();
    for i in 0..3 {
        std::fs::write(target.join(format!("server-backup-2000-01-0{i}.tar.gz")), "alt").unwrap();
    }
    std::fs::write(target.join("meins.tar.gz"), "behalten").unwrap();
    c.call("mkdir", json!({"path":format!("{home}/welt mit leerzeichen")})).await.ok();
    c.call("upload", json!({"path":format!("{home}/welt mit leerzeichen/level.dat"),"local":local,"overwrite":true})).await.unwrap();
    c.call("backup_target", json!({"local":target})).await.unwrap();
    let mut cfgv = c.call("config", json!({})).await.unwrap();
    cfgv["settings"]["backup_dirs"] = json!(["~/welt mit leerzeichen"]);
    cfgv["settings"]["backup_keep"] = json!(2);
    c.call("save", json!({"settings":cfgv["settings"],"host":cfgv["host"],"port":cfgv["port"],"mac":cfgv["mac"],"broadcast":cfgv["broadcast"]})).await.unwrap();
    let b = c.call("backup", json!({})).await.unwrap();
    println!("backup {b}");
    let file = target.join(b["name"].as_str().unwrap());
    let list = std::process::Command::new("tar").arg("-tzf").arg(&file).output().unwrap();
    assert!(String::from_utf8_lossy(&list.stdout).contains("level.dat"));
    let mut names: Vec<_> = std::fs::read_dir(&target).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.contains(&"meins.tar.gz".to_string()));

    // Verlauf (nur wenn cron vorhanden ist) und playit
    match c.call("history_enable", json!({})).await {
        Ok(_) => {
            let v = c.call("history", json!({})).await.unwrap();
            println!("history {v}");
            assert_eq!(v["on"], true);
            assert!(!v["rows"].as_array().unwrap().is_empty());
            c.call("history_disable", json!({})).await.unwrap();
        }
        Err(e) => println!("history übersprungen: {e}"),
    }
    println!("playit {}", c.call("playit", json!({})).await.unwrap());
    let scan = c.call("clean_scan", json!({})).await.unwrap();
    println!("clean {scan}");
    assert_eq!(scan["items"].as_array().unwrap().len(), 7);
    assert!(!scan["memory"].as_array().unwrap().is_empty());
    assert!(c.call("clean_run", json!({"ids":["x"]})).await.is_err());
    let done = c.call("clean_run", json!({"ids":["cache"]})).await.unwrap();
    assert_eq!(done["failed"], json!([]));
    let apps = c.call("apps_list", json!({})).await.unwrap();
    assert_eq!(apps["list"].as_array().unwrap().len(), 17);
    let found = c.call("apps_search", json!({"term":"nginx"})).await.unwrap();
    println!("search {}", found[0]);
    assert_eq!(found[0]["package"], "nginx");
    let plan = c.call("apps_plan", json!({"op":"remove","kind":"paket","target":"openssh-server"})).await.unwrap_err();
    assert!(plan.contains("geschützt"), "{plan}");
    assert!(c.call("apps_run", json!({"op":"remove","kind":"dienst","target":"ssh.service"})).await.is_err());
    assert!(c.call("apps_plan", json!({"op":"install","kind":"paket","target":"a;id"})).await.is_err());
    println!("plan {}", c.call("apps_plan", json!({"op":"install","kind":"paket","target":"btop"})).await.unwrap());
    let hw = c.call("hardware", json!({})).await.unwrap();
    println!("hardware {hw}");
    assert!(hw.as_array().unwrap().iter().any(|x| x[0] == "Prozessor"));
    let log = c.call("mc_log", json!({"id":"abc-1"})).await.unwrap();
    assert!(!log.as_array().unwrap().is_empty());
    c.call("mc_command", json!({"id":"abc-1","command":"/say hallo"})).await.unwrap();
    assert!(std::fs::read_to_string("/tmp/fake/said").unwrap().contains("text/plain /api/v2/servers/abc-1/stdin say hallo"));
    assert!(c.call("mc_command", json!({"id":"abc-1","command":"a\nstop"})).await.is_err());
    assert!(c.call("mc_command", json!({"id":"../x","command":"stop"})).await.is_err());
    assert!(c.call("restore", json!({"name":"../../etc/passwd"})).await.is_err());
    let p = c.call("plan", json!({})).await.unwrap();
    assert_eq!(p["offline"], false);
    assert_eq!(p["days"].as_array().unwrap().len(), 7);
    // Server nicht erreichbar: Plan sichtbar, Änderung wird gemerkt
    let conf = c.call("config", json!({})).await.unwrap();
    let save = |port: u64| json!({"settings": conf["settings"], "host": conf["host"], "port": port, "mac": conf["mac"], "broadcast": conf["broadcast"]});
    c.call("save", save(1)).await.unwrap();
    let mut days = vec![json!({"on":"","off":""}); 7];
    days[0] = json!({"on":"07:00","off":"23:00"});
    let r = c.call("set_plan", json!({"tz":"Europe/Berlin","days":days})).await.unwrap();
    assert_eq!(r["pending"], true);
    let p = c.call("plan", json!({})).await.unwrap();
    assert!(p["offline"] == true && p["pending"] == true && p["days"][0]["on"] == "07:00", "{p}");
    assert_eq!(c.call("plan_pending", json!({})).await.unwrap(), true);
    c.call("save", save(conf["port"].as_u64().unwrap())).await.unwrap();
    let p = c.call("plan", json!({})).await.unwrap();
    assert!(p["offline"] == false && p["days"][0]["on"] == "07:00", "{p}");
    println!("wol {}", c.call("wol_state", json!({})).await.unwrap());

    // App-Passwort ändern, falscher Server-Schlüssel, Zurücksetzen
    c.call("password", json!({"old":"geheim","new":"neu12"})).await.unwrap();
    c.call("lock", json!({})).await.unwrap();
    c.call("unlock", json!({"password":"neu12"})).await.unwrap();
    let mut data = minicore::vault::load(&cfg, "neu12").unwrap();
    data.host_fp = "SHA256:falsch".into();
    minicore::vault::save(&cfg, "neu12", &data).unwrap();
    let e2 = Core::new(cfg.clone());
    e2.call("unlock", json!({"password":"neu12"})).await.unwrap();
    assert!(e2.call("status", json!({})).await.unwrap_err().contains("Server-Schlüssel"));
    // ohne Adminpasswort darf noch nichts entfernt sein
    assert_eq!(c.call("reset", json!({"remove_key":true})).await.unwrap_err(), "NEED_SUDO");
    assert!(cfg.exists());
    c.call("sudo", json!({"password":"testpass"})).await.unwrap();
    let r = c.call("reset", json!({"remove_key":true})).await.unwrap();
    assert_eq!(r["removed"], true);
    assert!(!cfg.exists());
}
