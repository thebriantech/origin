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
