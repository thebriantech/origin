use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn cli_persists_metadata_reports_failures_and_skips_unchanged_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let run = |args: &[&str], success: bool| {
        let output = Command::new(env!("CARGO_BIN_EXE_origin"))
            .current_dir(root)
            .args(["--db", "catalog/local.db"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            success,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .collect::<Vec<_>>()
    };
    fs::create_dir(root.join("media")).unwrap();
    let png = include_bytes!("../../../assets/brand/origin.png");
    for name in ["a.png", "b.png", "c.png"] {
        fs::write(root.join("media").join(name), png).unwrap();
    }
    fs::write(root.join("media/bad.mp4"), b"bad").unwrap();
    assert!(run(&["index", "media", "--workers", "0"], false).is_empty());
    assert!(!root.join("catalog/local.db").exists());
    let first = run(&["index", "media", "--workers", "2"], false);
    assert_eq!(first[0]["indexed"], 3);
    assert_eq!(first[0]["failed"], 1);
    let status = run(&["status"], true);
    assert_eq!(status[0]["ready"], 3);
    assert_eq!(status[0]["pending"], 0);
    assert_eq!(run(&["list"], true).len(), 4);
    let duplicates = run(&["list", "--duplicates"], true);
    assert_eq!(duplicates.len(), 3);
    assert!(duplicates.iter().all(|v| v["metadata"]["kind"] == "image"));
    fs::rename(root.join("media/bad.mp4"), root.join("bad.tmp")).unwrap();
    let again = run(&["index", "media"], true);
    assert_eq!(again[0]["skipped"], 3);
    assert_eq!(again[0]["missing"], 1);
    assert_eq!(again[0]["bytes_hashed"], 0);
    assert_eq!(run(&["index", "media", "--verify"], true)[0]["indexed"], 3);
}
