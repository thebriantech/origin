use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::tempdir;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_origin"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn success(dir: &Path, args: &[&str]) -> String {
    let output = run(dir, args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn jpeg_with_a_sequence_pattern_is_one_still() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let encoded = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:s=32x24",
            "-frames:v",
            "1",
            "-c:v",
            "mjpeg",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()
        .unwrap();
    assert!(encoded.status.success());
    fs::write(root.join("photo%03d.jpg"), encoded.stdout).unwrap();
    let info: Value = serde_json::from_str(&success(root, &["probe", "photo%03d.jpg"])).unwrap();
    assert_eq!(info["video"]["width"], 32);
    assert_eq!(info["video"]["height"], 24);
}

#[test]
fn scan_reports_corruption_and_continues() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join("bad.mp4"), b"not a movie").unwrap();
    fs::create_dir(root.join("nested")).unwrap();
    fs::write(
        root.join("nested/ảnh.PNG"),
        include_bytes!("../../../assets/brand/origin.png"),
    )
    .unwrap();
    fs::write(root.join("ignore.txt"), b"").unwrap();
    let output = run(root, &["scan", "."]);
    assert!(!output.status.success());
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(err.contains("bad.mp4") && err.contains("1 error"), "{err}");
    let valid: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(valid["kind"], "image");
    assert!(valid["source_id"].as_str().unwrap().ends_with("ảnh.PNG"));
}
