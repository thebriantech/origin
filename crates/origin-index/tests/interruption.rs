use origin_index::{Stop, index, index_until, list, visual};
use std::{fs, process::Command};
#[test]
fn pause_resume_and_read_while_indexing() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("test.db");
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    fs::create_dir(&a)?;
    fs::create_dir(&b)?;
    let first = a.join("one.png");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=s=64x64",
                "-frames:v",
                "1"
            ])
            .arg(&first)
            .status()?
            .success()
    );
    fs::copy(&first, a.join("two.png"))?;
    fs::copy(&first, b.join("three.png"))?;
    let stop = Stop::default();
    let mut seen = 0;
    assert!(
        index_until(&a, &db, 1, false, &stop, |p| {
            if p.indexed == 1 {
                list(&db, false, |row| {
                    if row["state"] == "ready" {
                        seen += 1;
                    }
                    Ok(())
                })
                .unwrap();
                stop.request();
            }
        })
        .is_err()
    );
    assert_eq!(seen, 1);
    let p = index(&a, &db, 1, false, |_| {})?;
    assert_eq!((p.skipped, p.indexed, p.failed), (1, 1, 0));
    index(&b, &db, 1, false, |_| {})?;
    let stop = Stop::default();
    assert!(
        visual::embed_until(
            &db,
            "t",
            Some(&a),
            &stop,
            |_| Ok(vec![1.]),
            |_, e| panic!("{e}"),
            |n, total| {
                assert_eq!(total, 2);
                if n == 1 {
                    stop.request();
                }
            }
        )
        .is_err()
    );
    let s = visual::embed_until(
        &db,
        "t",
        Some(&a),
        &Stop::default(),
        |_| panic!("the first copy was encoded before pausing"),
        |_, e| panic!("{e}"),
        |_, _| {},
    )?;
    assert_eq!((s.encoded, s.reused, s.skipped), (0, 1, 1));
    assert_eq!(visual::search(&db, "t", &[1.], 10)?.len(), 2);
    let canonical = a.canonicalize()?;
    let offline = tmp.path().join("offline");
    fs::rename(&a, &offline)?;
    origin_index::catalog::forget(&db, &canonical)?;
    assert!(offline.join("one.png").exists());
    assert!(visual::search(&db, "t", &[1.], 10)?.is_empty());
    let mut count = 0;
    list(&db, false, |_| {
        count += 1;
        Ok(())
    })?;
    assert_eq!(count, 1);
    Ok(())
}
