#[path = "../examples/corpus/mod.rs"]
mod corpus;

use origin_media::sampling::{Mode, sample};
use tempfile::tempdir;

#[test]
fn fixed_grid_preserves_vfr_clock_and_rotation() {
    let dir = tempdir().unwrap();
    let root = dir.path().join("fixtures");
    corpus::generate(&root).unwrap();
    let mut times = Vec::new();
    let count = sample(&root.join("gallery/01.mp4"), Mode::Fixed(500), |s| {
        assert!(s.jpeg.starts_with(&[0xff, 0xd8]));
        times.push(s.pts_us);
        Ok(())
    })
    .unwrap();
    assert_eq!(count, 13);
    assert_eq!(times, [0, 500000, 1200000, 1500000]);
    let mut portrait = Vec::new();
    sample(&root.join("gallery/02.mov"), Mode::Adaptive, |s| {
        portrait.push(s);
        Ok(())
    })
    .unwrap();
    assert_eq!(portrait.len(), 1);
    let jpeg = dir.path().join("portrait.jpg");
    std::fs::write(&jpeg, &portrait[0].jpeg).unwrap();
    let video = origin_media::probe(&jpeg).unwrap().video.unwrap();
    assert!(video.height > video.width);
    let err = sample(&root.join("gallery/01.mp4"), Mode::Adaptive, |_| {
        anyhow::bail!("cancelled")
    })
    .unwrap_err();
    assert_eq!(err.to_string(), "cancelled");
}

#[test]
fn catalog_selection_is_incremental_bounded_and_invalidated_on_change() {
    use origin_index::sampling::{list, run, thumbnail};
    use std::fs;
    let dir = tempdir().unwrap();
    let data = dir.path().join("data");
    corpus::generate(&data).unwrap();
    let root = data.join("gallery");
    let db = dir.path().join("origin.db");
    let rows = || {
        let mut out = Vec::new();
        list(&db, None, |r| {
            out.push(r);
            Ok(())
        })
        .unwrap();
        out
    };
    let sample = |mode, budget, refresh| {
        run(&root, &db, mode, budget, refresh, |_, err| {
            panic!("{err:#}")
        })
        .unwrap()
    };
    origin_index::index(&root, &db, 1, false, |_| {}).unwrap();
    let first = sample(Mode::Fixed(500), 1_000_000, false);
    assert_eq!((first.sampled, first.selected, first.decoded), (2, 6, 23));
    let before = rows();
    let id = before[0]["sample_id"].as_i64().unwrap();
    assert_eq!(before.len(), 6);
    assert!(thumbnail(&db, id).unwrap().starts_with(&[255, 216]));
    let second = sample(Mode::Fixed(500), 1_000_000, false);
    assert_eq!((second.skipped, second.decoded), (2, 0));
    assert_eq!(rows(), before);
    let trimmed = sample(Mode::Fixed(500), 0, false);
    assert_eq!(trimmed.cache_bytes, 0);
    assert_eq!(rows().len(), 6);
    assert!(thumbnail(&db, id).is_err());
    let changed = sample(Mode::Adaptive, 8_000, false);
    assert_eq!(changed.sampled, 2);
    assert!(changed.cache_bytes <= 8_000);
    assert_eq!(
        rows()
            .iter()
            .map(|r| r["thumbnail_bytes"].as_u64().unwrap())
            .sum::<u64>(),
        changed.cache_bytes
    );
    assert!(rows().iter().all(|r| r["policy"] == "adaptive-v2"));
    let fixed = sample(Mode::Adaptive, 1_000_000, true);
    assert_eq!(fixed.sampled, 2);
    let ready = rows();
    fs::copy(root.join("02.mov"), root.join("01.mp4")).unwrap();
    // Changing a video between discovery and sampling must not publish stale work.
    let failed = run(&root, &db, Mode::Adaptive, 1_000_000, false, |_, _| {}).unwrap();
    assert_eq!((failed.failed, failed.skipped), (1, 1));
    assert_eq!(rows(), ready);
    origin_index::index(&root, &db, 1, false, |_| {}).unwrap();
    assert!(rows().iter().all(|r| r["relative_path"] == "02.mov"));
    let updated = sample(Mode::Adaptive, 1_000_000, false);
    assert_eq!((updated.sampled, updated.skipped), (1, 1));
    fs::rename(&root, data.join("offline")).unwrap();
    let offline = rows();
    assert_eq!(offline.len(), 2);
    assert!(thumbnail(&db, offline[0]["sample_id"].as_i64().unwrap()).is_ok());
}
