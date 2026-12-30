use serde_json::Value;
use std::{fs, process::Command};
const BIN: &str = env!("CARGO_BIN_EXE_origin-bench");

#[test]
fn real_rescan_reuses_catalog_and_frame_samples() {
    let dir = tempfile::tempdir().unwrap();
    let media = dir.path().join("media");
    fs::create_dir(&media).unwrap();
    let source = media.join("private-name.mp4");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=128x72:rate=5:duration=1",
                "-c:v",
                "mpeg4"
            ])
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let original = fs::read(&source).unwrap();
    let out = dir.path().join("benchmark");
    let output = Command::new(BIN)
        .arg("index")
        .arg(&media)
        .args(["--scenes", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    let report = fs::read_to_string(out.join("index.json")).unwrap();
    assert!(!report.contains("private-name"));
    let data: Value = serde_json::from_str(&report).unwrap();
    let passes = &data["passes"];
    assert_eq!(
        passes[0]["catalog"]["counts"]["bytes_hashed"],
        original.len()
    );
    assert_eq!(passes[0]["sampling"]["counts"]["sampled"], 1);
    assert_eq!(passes[1]["catalog"]["counts"]["bytes_hashed"], 0);
    assert_eq!(passes[1]["sampling"]["counts"]["skipped"], 1);
    assert_eq!(fs::read(source).unwrap(), original);
    assert_eq!(fs::read_dir(&media).unwrap().count(), 1);
}
