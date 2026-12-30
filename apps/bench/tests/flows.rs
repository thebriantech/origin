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
    let page = dir.path().join("report.html");
    assert!(
        Command::new(BIN)
            .arg("report")
            .arg(out)
            .args(["--vi", "--out"])
            .arg(&page)
            .status()
            .unwrap()
            .success()
    );
    let html = fs::read_to_string(page).unwrap();
    assert!(html.contains("Lập chỉ mục thật"));
    assert!(!html.contains("private-name"));
}
#[test]
fn generated_catalog_searches_frames_and_names_with_multiple_readers() {
    let dir = tempfile::tempdir().unwrap();
    let run = dir.path().join("run");
    let gen_out = Command::new(BIN)
        .args(["generate", "--assets", "7", "--vectors", "23", "--out"])
        .arg(&run)
        .output()
        .unwrap();
    assert!(gen_out.status.success(), "{gen_out:?}");
    for kind in ["name", "vector"] {
        let out = dir.path().join(kind);
        let result = Command::new(BIN)
            .arg("search")
            .arg(&run)
            .args([
                "--queries",
                "11",
                "--concurrency",
                "3",
                "--kind",
                kind,
                "--out",
            ])
            .arg(&out)
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let data: Value =
            serde_json::from_slice(&fs::read(out.join("search.json")).unwrap()).unwrap();
        assert_eq!(data["verified"], 11);
        assert_eq!(data["samples_ms"].as_array().unwrap().len(), 11);
        assert_eq!(data["workers"], 3);
    }
}

#[test]
fn generated_files_exercise_real_decoder() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("source");
    let out = tmp.path().join("results");
    let result = Command::new(BIN)
        .args([
            "corpus",
            "--height",
            "360",
            "--seconds",
            "1",
            "--fps",
            "6",
            "--out",
        ])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let result = Command::new(BIN)
        .arg("index")
        .arg(dir.join("media"))
        .args(["--generated", "--scenes", "--passes", "1", "--out"])
        .arg(&out)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    let data: Value = serde_json::from_slice(&fs::read(out.join("index.json")).unwrap()).unwrap();
    assert_eq!(data["mode"], "generated-index");
    assert_eq!(data["passes"][0]["ready"]["video"]["duration_ms"], 3000);
    assert_eq!(data["passes"][0]["sampling"]["counts"]["decoded"], 18);
}
