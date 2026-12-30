use origin_index::{
    index, sampling,
    visual::{Input, embed, search},
};
use origin_media::sampling::Mode;
use std::{fs, process::Command};
use tempfile::tempdir;

#[test]
fn rank_once_per_source_resume_and_invalidate() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("gốc");
    fs::create_dir(&root)?;
    let db = tmp.path().join("library.db");
    let photo = root.join("mèo.png");
    let movie = root.join("scene.mp4");
    for (out, opts) in [(&photo, vec!["-frames:v", "1"]), (&movie, vec!["-t", "2"])] {
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=160x96:rate=10"
                ])
                .args(opts)
                .arg(out)
                .status()?
                .success()
        );
    }
    index(&root, &db, 1, false, |_| {})?;
    let mut id = 0;
    origin_index::list(&db, false, |r| {
        if r["metadata"]["kind"] == "video" {
            id = r["asset_id"].as_i64().unwrap();
        }
        Ok(())
    })?;
    let stop = origin_index::Stop::default();
    assert!(origin_index::posters::get(&db, id)?.is_none());
    assert_eq!(
        origin_index::posters::generate(&root, &db, &stop, |_, _| {})?,
        0
    );
    assert!(
        origin_index::posters::get(&db, id)?
            .unwrap()
            .starts_with(b"\x89PNG")
    );
    origin_index::posters::generate(&root, &db, &stop, |_, n| assert_eq!(n, 0))?;
    let query = || search(&db, "test", &[1., 0.], 5);
    let initial = embed(
        &db,
        "test",
        |i| {
            Ok(if matches!(i, Input::Image(_)) {
                vec![0.6, 0.8]
            } else {
                vec![1., 0.]
            })
        },
        |_, e| panic!("{e}"),
    )?;
    assert_eq!((initial.encoded, initial.unsampled_videos), (2, 1));
    let initial_top = query()?.remove(0);
    assert_eq!(
        (
            initial_top.asset_id,
            initial_top.at_ms,
            initial_top.sample_id
        ),
        (id, Some(0), None)
    );
    let sample = |budget| {
        sampling::run(&root, &db, Mode::Fixed(500), budget, true, |_, e| {
            panic!("{e}")
        })
    };
    assert_eq!(sample(0)?.selected, 4);
    let mut video_id = None;
    sampling::list(&db, None, |row| {
        video_id = row["asset_id"].as_i64();
        Ok(())
    })?;
    let mut events = Vec::new();
    let mut selected = |id| {
        sampling::run_selected(
            &root,
            &db,
            sampling::Options {
                mode: Mode::Fixed(500),
                budget: 0,
                refresh: false,
                asset_id: Some(id),
            },
            |_, e| panic!("{e}"),
            |done, total| events.push((done, total)),
        )
    };
    assert_eq!(selected(video_id.unwrap())?.skipped, 1);
    assert!(selected(i64::MAX).is_err());
    assert_eq!(events, [(0, 1), (1, 1)]);
    events.clear();
    let mut calls = 0;
    let result = origin_index::visual::embed_with_progress(
        &db,
        "test",
        |i| {
            assert!(matches!(i, Input::Preview(bytes) if !bytes.is_empty()));
            calls += 1;
            if calls == 3 {
                anyhow::bail!("interruption")
            }
            Ok(if calls == 2 {
                vec![1., 0.]
            } else {
                vec![0., 1.]
            })
        },
        |_, _| {},
        |done, total| events.push((done, total)),
    )?;
    assert_eq!(events, [(0, 2), (1, 2), (2, 2)]);
    assert_eq!((result.encoded, result.failed_assets), (2, 1));
    let resumed = embed(&db, "test", |_| Ok(vec![-1., 0.]), |_, e| panic!("{e}"))?;
    assert_eq!((resumed.encoded, resumed.skipped), (2, 3));
    let hits = query()?;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].at_ms, Some(500));
    assert_eq!(hits[0].pts_us, Some(500_000));
    assert_eq!(hits[1].score, 0.6);
    assert_eq!(hits[1].sample_id, None);
    assert!(search(&db, "other", &[1., 0.], 1)?.is_empty());
    assert!(search(&db, "test", &[1.], 1).is_err());
    assert!(search(&db, "test", &[f32::NAN, 0.], 1).is_err());
    assert_eq!(search(&db, "test", &[0., 1.], 1)?.len(), 1);
    fs::rename(&root, tmp.path().join("offline"))?;
    assert_eq!(query()?.len(), 2);
    assert_eq!(
        embed(&db, "test", |_| panic!(), |_, _| panic!())?.skipped,
        5
    );
    fs::rename(tmp.path().join("offline"), &root)?;
    let cached = |limit| sampling::storyboard(&db, id, &hits[0].path, limit);
    assert!(cached(12)?.is_empty());
    sample(1 << 20)?;
    assert!(sampling::storyboard(&db, id, &photo, 12)?.is_empty());
    assert!(cached(1).is_err());
    assert_eq!(
        cached(2)?.iter().map(|(ms, _)| *ms).collect::<Vec<_>>(),
        [0, 1500]
    );
    assert_eq!(cached(12)?.len(), 4);
    assert_eq!(query()?.len(), 1);
    fs::remove_file(&movie)?;
    assert!(
        cached(12)?
            .iter()
            .all(|(_, jpeg)| jpeg.starts_with(&[0xff, 0xd8]))
    );
    assert_eq!(
        embed(&db, "test", |_| Ok(vec![1., 0.]), |_, e| panic!("{e}"))?.encoded,
        4
    );
    // Change the file digest without changing its pixels.
    let mut bytes = fs::read(&photo)?;
    bytes.push(0);
    fs::write(&photo, bytes)?;
    index(&root, &db, 1, true, |_| {})?;
    assert!(query()?.is_empty());
    assert_eq!(
        embed(&db, "test", |_| Ok(vec![1., 0.]), |_, e| panic!("{e}"))?.encoded,
        1
    );
    Ok(())
}

#[test]
fn identical_sources_keep_independent_results_but_share_inference() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("media");
    fs::create_dir(&root)?;
    let db = tmp.path().join("library.db");
    for (ext, opts) in [("png", ["-frames:v", "1"]), ("mp4", ["-t", "2"])] {
        let out = root.join(format!("a.{ext}"));
        assert!(
            Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=160x96:rate=10"
                ])
                .args(opts)
                .arg(&out)
                .status()?
                .success()
        );
        fs::copy(&out, root.join(format!("b.{ext}")))?;
    }
    index(&root, &db, 1, false, |_| {})?;
    assert_eq!(
        origin_index::posters::generate(&root, &db, &Default::default(), |_, _| {})?,
        0
    );
    let run = |model| {
        let mut calls = 0;
        let stats = embed(
            &db,
            model,
            |_| {
                calls += 1;
                Ok(vec![1., 0.])
            },
            |_, e| panic!("{e}"),
        )?;
        assert_eq!(calls, stats.encoded);
        anyhow::Ok((stats.encoded, stats.reused, stats.skipped))
    };
    assert_eq!(run("test")?, (2, 2, 0));
    assert_eq!(search(&db, "test", &[1., 0.], 10)?.len(), 4);
    let sample = |interval, budget, refresh| {
        sampling::run(
            &root,
            &db,
            Mode::Fixed(interval),
            budget,
            refresh,
            |_, e| panic!("{e}"),
        )
    };
    let copies = sample(500, 1 << 20, false)?;
    assert_eq!(
        (
            copies.sampled,
            copies.reused,
            copies.selected,
            copies.decoded
        ),
        (2, 1, 8, 20)
    );
    assert!(copies.cache_bytes > 0);
    assert_eq!(sample(500, 1 << 20, false)?.skipped, 2);
    let forced = sample(500, 1 << 20, true)?;
    assert_eq!(
        (forced.reused, forced.decoded, forced.cache_bytes),
        (0, 40, copies.cache_bytes)
    );
    let evicted = sample(250, 1, false)?;
    assert_eq!(
        (evicted.reused, evicted.selected, evicted.cache_bytes),
        (0, 16, 0)
    );
    let samples = sample(500, 0, false)?;
    assert_eq!(
        (samples.reused, samples.selected, samples.cache_bytes),
        (1, 8, 0)
    );
    assert_eq!(run("test")?, (4, 4, 2));
    let hits = search(&db, "test", &[1., 0.], 10)?;
    assert_eq!(hits.len(), 4);
    assert_eq!(hits.iter().filter(|h| h.sample_id.is_some()).count(), 2);
    assert_eq!(run("test")?, (0, 0, 10));
    assert_eq!(run("another-model")?, (5, 5, 0));
    fs::remove_file(root.join("a.mp4"))?;
    index(&root, &db, 1, false, |_| {})?;
    assert_eq!(search(&db, "test", &[1., 0.], 10)?.len(), 3);
    Ok(())
}

#[test]
fn upgrade_v2_without_reindexing() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let db = tmp.path().join("v2.db");
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch(include_str!("../src/schema.sql"))?;
    conn.execute_batch(include_str!("../src/samples.sql"))?;
    conn.execute_batch(
        "INSERT INTO roots VALUES(1,'offline','original');
        INSERT INTO assets VALUES(42,1,'film.mov',1,'0','ready','abc','{\"kind\":\"video\"}',NULL);
        INSERT INTO sample_runs VALUES(42,'abc','adaptive-v2',10);
        INSERT INTO samples VALUES(8,42,1234567,'cut','0',x'01');",
    )?;
    drop(conn);
    assert!(search(&db, "v", &[1.], 5).is_err());
    embed(&db, "v", |_| Ok(vec![1.]), |_, e| panic!("{e}"))?;
    let hits = search(&db, "v", &[1.], 5)?;
    assert_eq!(
        (hits[0].asset_id, hits[0].sample_id, hits[0].at_ms),
        (42, Some(8), Some(1235))
    );
    Ok(())
}
