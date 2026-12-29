#[path = "../examples/corpus/mod.rs"]
mod corpus;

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
fn mixed_media_and_playback_timestamps() {
    let temp = tempdir().unwrap();
    let root = temp.path().join("thư viện");
    corpus::generate(&root).unwrap();
    let scan = success(&root, &["scan", "gallery"]);
    let rows: Vec<Value> = scan
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["start_ms"], 5000);
    assert_eq!(rows[1]["video"]["rotation_deg"], 90);
    assert_eq!(rows[2]["kind"], "image");
    assert_eq!(rows[2]["video"]["width"], 200);
    assert_eq!(rows[3]["kind"], "audio");
    assert_eq!(rows[3]["duration_ms"], 250);
    for (index, file, offset, expected, width, height) in [
        (0, "gallery/01.mp4", "900", 900, 320u32, 180u32),
        (0, "gallery/01.mp4", "1050", 1200, 320, 180),
        (0, "gallery/01.mp4", "1200", 1200, 320, 180),
        (1, "gallery/02.mov", "0", 0, 180, 320),
    ] {
        let name = format!("frame-{offset}.png");
        let info: Value = serde_json::from_str(&success(
            &root,
            &["frame", file, "--at-ms", offset, "--output", &name],
        ))
        .unwrap();
        assert_eq!(info["source_id"], rows[index]["source_id"]);
        assert_eq!(info["at_ms"], expected);
        let image = fs::read(root.join(name)).unwrap();
        assert_eq!(&image[16..20], &width.to_be_bytes());
        assert_eq!(&image[20..24], &height.to_be_bytes());
    }
    for line in fs::read_to_string(root.join("queries.jsonl"))
        .unwrap()
        .lines()
    {
        let row: Value = serde_json::from_str(line).unwrap();
        if row.get("lang").is_none() {
            assert!(root.join(row["query"].as_str().unwrap()).is_file());
        }
        for target in row["expected"].as_array().unwrap() {
            assert!(
                root.join("gallery")
                    .join(target["group"].as_str().unwrap())
                    .is_file()
            );
        }
    }
    let args = [
        "frame",
        "gallery/01.mp4",
        "--at-ms",
        "5000",
        "--output",
        "missing.png",
    ];
    assert!(!run(&root, &args).status.success());
    assert!(!root.join("missing.png").exists());
    fs::write(root.join("taken.png"), b"keep").unwrap();
    assert!(
        !run(
            &root,
            &[
                "frame",
                "gallery/01.mp4",
                "--at-ms",
                "0",
                "--output",
                "taken.png"
            ]
        )
        .status
        .success()
    );
    assert_eq!(fs::read(root.join("taken.png")).unwrap(), b"keep");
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
