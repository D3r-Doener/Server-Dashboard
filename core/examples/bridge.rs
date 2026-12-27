//! Nur zum Testen der Oberfläche: JSON-Zeilen rein, Antworten raus.
use std::io::{BufRead, Write};
#[tokio::main]
async fn main() {
    let core = minicore::Core::new(std::env::temp_dir().join("mpc-ui/config.bin"));
    for line in std::io::stdin().lock().lines() {
        let v: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
        let out = match core.call(v["cmd"].as_str().unwrap(), v["args"].clone()).await {
            Ok(r) => serde_json::json!({"ok": r}),
            Err(e) => serde_json::json!({"err": e}),
        };
        println!("{out}");
        std::io::stdout().flush().unwrap();
    }
}
