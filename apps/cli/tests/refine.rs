#[path = "../examples/corpus/mod.rs"]
mod corpus;
use origin_index::{
    index, sampling,
    visual::{self, Input, Status},
};
use origin_media::sampling::Mode;
use std::{fs, process::Command};
use tempfile::tempdir;

#[test]
fn geometry_promotes_a_lower_ranked_vfr_frame_and_abstains_offline() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let data = tmp.path().join("test");
    corpus::generate(&data)?;
    let root = data.join("gallery");
    let db = tmp.path().join("test.db");
    index(&root, &db, 1, false, |_| {})?;
    sampling::run(&root, &db, Mode::Fixed(3000), 1 << 20, false, |_, e| {
        panic!("{e}")
    })?;
    // A deliberately misleading semantic ranking. The only cached frame
    // for the correct clip is at time zero, before the color change.
    visual::embed(
        &db,
        "test",
        |input| {
            Ok(match input {
                Input::Image(_) => vec![1., 0.],
                Input::Preview(_) => vec![0., 1.],
            })
        },
        |_, e| panic!("{e}"),
    )?;
    let query = |name: &str, n| {
        visual::search_refined(&db, "test", &[1., 0.], n, &data.join("queries").join(name))
    };
    let plain = visual::search(&db, "test", &[1., 0.], 1)?;
    assert!(plain[0].path.ends_with("03.png"));
    assert!(serde_json::to_value(&plain[0])?.get("refinement").is_none());
    let hits = query("frame.png", 1)?;
    let hit = &hits[0];
    assert!(hit.path.ends_with("01.mp4"), "{hit:?}");
    assert_eq!(
        (hit.pts_us, hit.at_ms, hit.sample_id),
        (Some(1_200_000), Some(1200), None)
    );
    let r = hit.refinement.as_ref().unwrap();
    assert_eq!(r.initial_pts_us, Some(0));
    assert!(r.initial_sample_id.is_some());
    assert!(r.initial_rank > 1);
    assert_eq!(r.status, Status::Refined);
    let blank = query("absent.png", 3)?;
    assert!(
        blank
            .iter()
            .all(|hit| hit.refinement.as_ref().unwrap().status == Status::Inconclusive)
    );
    assert_eq!(blank[0].asset_id, plain[0].asset_id);
    fs::rename(&root, data.join("offline"))?;
    let offline = query("frame.png", 3)?;
    assert!(
        offline
            .iter()
            .all(|h| h.refinement.as_ref().unwrap().status == Status::Unavailable)
    );
    assert_eq!(offline[0].asset_id, plain[0].asset_id);
    fs::rename(data.join("offline"), &root)?;
    fs::write(root.join("01.mp4"), b"changed")?;
    let changed = query("frame.png", 3)?;
    let stale = changed.iter().find(|h| h.path.ends_with("01.mp4")).unwrap();
    assert_eq!(
        stale.refinement.as_ref().unwrap().status,
        Status::Unavailable
    );
    Ok(())
}

#[test]
fn duplicate_stills_remain_ambiguous_even_with_limit_one() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("gallery");
    fs::create_dir(&root)?;
    let db = tmp.path().join("catalog.db");
    let path = root.join("a.png");
    assert!(
        Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=256x192",
                "-frames:v",
                "1"
            ])
            .arg(&path)
            .status()?
            .success()
    );
    fs::copy(&path, root.join("b.png"))?;
    index(&root, &db, 1, false, |_| {})?;
    visual::embed(&db, "test", |_| Ok(vec![1.]), |_, e| panic!("{e}"))?;
    let hits = visual::search_refined(&db, "test", &[1.], 1, &path)?;
    assert_eq!(
        hits[0].refinement.as_ref().unwrap().status,
        Status::Ambiguous
    );
    Ok(())
}

#[test]
fn text_queries_cannot_request_pixel_matching() {
    let output = Command::new(env!("CARGO_BIN_EXE_origin"))
        .args(["search", "--text", "a cat", "--refine"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
}
