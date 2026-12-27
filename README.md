# Server Dashboard

Desktop-App für Windows, mit der du einen Ubuntu-Server im Heimnetz steuerst: einschalten (Wake-on-LAN), herunterfahren, neu starten, Programme verwalten, Zeitplan und Minecraft über Crafty.

## Bauen

Benötigt Rust, die Tauri-2-Voraussetzungen und NSIS.

```
cargo build --release -p minipc --features tauri/custom-protocol --target x86_64-pc-windows-gnu
makensis -DSRC=target/x86_64-pc-windows-gnu/release installer.nsi
```

Vorher muss der Ordner `dist` existieren.

## Lizenz

Copyright (C) 2026 D3r-Doener

Dieses Programm ist freie Software unter der GNU General Public License, Version 3 (siehe `LICENSE`). Es wird ohne jede Gewährleistung weitergegeben.

Lizenzen der verwendeten Bibliotheken und Schriften: `LIZENZEN.txt`.
