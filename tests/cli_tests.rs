use rusqlite::Connection;
use tempfile::TempDir;

#[test]
fn test_cli_subprocess_modes() {
    let bin = env!("CARGO_BIN_EXE_blip");
    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("cli_test.db");

    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE results (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                tested_at TEXT NOT NULL,
                ping_ms REAL NOT NULL,
                download_mbps REAL NOT NULL,
                upload_mbps REAL NOT NULL,
                isp TEXT DEFAULT 'Unknown',
                location TEXT DEFAULT 'Unknown',
                ip TEXT DEFAULT '',
                iface TEXT DEFAULT 'Unknown',
                vpn TEXT DEFAULT '',
                down_mb REAL DEFAULT 25.0,
                up_mb REAL DEFAULT 10.0,
                edge TEXT DEFAULT '--'
            );
            INSERT INTO results (tested_at, ping_ms, download_mbps, upload_mbps, isp, location, ip, iface, vpn, down_mb, up_mb, edge)
            VALUES ('2026-12-15 12:00', 15.0, 100.0, 50.0, 'AcmeISP', 'City, CC', '198.51.100.1', 'Wi-Fi (en0)', 'wg0', 25.0, 10.0, 'BLR (Bengaluru, IN)');",
        )
        .unwrap();
    }

    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let ver = String::from_utf8_lossy(&out.stdout);
    assert!(ver.contains("blip"));

    let out = std::process::Command::new(bin)
        .args(["--doctor", "--offline", "--json", "--db"])
        .arg(&db_path)
        .env_remove("BLIP_CONFIG")
        .output()
        .unwrap();
    assert!(out.status.success());
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["ok"], true);

    let out = std::process::Command::new(bin)
        .args(["--history", "0", "--json", "--privacy", "--db"])
        .arg(&db_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let hist: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(hist["ok"], true);
    assert_eq!(hist["total_runs"], 1);
    assert_eq!(hist["privacy_mode"], true);
    assert_eq!(hist["db_path"], serde_json::Value::Null);
    assert_eq!(hist["runs"][0]["ip"], serde_json::Value::Null);
    assert_eq!(hist["runs"][0]["vpn"], serde_json::Value::Null);
    assert_eq!(hist["runs"][0]["server"], serde_json::Value::Null);
    assert_eq!(hist["runs"][0]["isp"], serde_json::Value::Null);
    assert_eq!(hist["runs"][0]["iface"], "Wi-Fi");

    let out = std::process::Command::new(bin)
        .args(["--history", "--no-unicode", "--no-color", "--db"])
        .arg(&db_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.is_ascii(), "expected pure ASCII output, got: {text}");

    // Verify --export (JSON privacy ON) and --history --md
    let json_export = dir.path().join("out.json");
    let out = std::process::Command::new(bin)
        .args(["--export"])
        .arg(&json_export)
        .args(["--privacy", "--db"])
        .arg(&db_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let exported: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&json_export).unwrap()).unwrap();
    assert_eq!(exported["count"], 1);
    assert_eq!(exported["privacy_mode"], true);
    assert_eq!(exported["results"][0]["ip"], serde_json::Value::Null);

    let out = std::process::Command::new(bin)
        .args(["--history", "0", "--md", "--privacy", "--db"])
        .arg(&db_path)
        .output()
        .unwrap();
    assert!(out.status.success());
    let md_text = String::from_utf8_lossy(&out.stdout);
    assert!(md_text.contains("# `blip` Speed Test Export"));
    assert!(md_text.contains("`******`"));

    let out = std::process::Command::new(bin)
        .args(["--list-servers", "--offline", "--country", "DE", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let srvs: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(srvs["count"].as_u64().unwrap() >= 1);

    let out = std::process::Command::new(bin)
        .arg("--install-desktop")
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = std::process::Command::new(bin)
        .args(["--server", "no-such-server-xyz", "--cli"])
        .output()
        .unwrap();
    assert!(!out.status.success());
}
