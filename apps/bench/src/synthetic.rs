use super::*;
use rusqlite::{Connection, params};

pub const MODEL: &str = "origin-bench-768-v1";
const DIM: usize = origin_vision::DIM;

#[derive(clap::Args)]
pub struct Generate {
    #[arg(long)]
    out: PathBuf,
    /// Defaults to one asset per vector. Fewer assets simulate multiple frames per video.
    #[arg(long)]
    assets: Option<u64>,
    /// Defaults to zero for a filename-only workload.
    #[arg(long, default_value_t = 0)]
    vectors: u64,
    #[arg(long, default_value_t = 42)]
    seed: u64,
}

pub fn vector(seed: u64, id: u64) -> Vec<f32> {
    // SplitMix64 yields a repeatable dense direction for each row.
    let mut state = seed.wrapping_add(id.wrapping_mul(0xd1342543de82ef95));
    let mut v = Vec::with_capacity(DIM);
    for _ in 0..DIM {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        let n = ((z ^ (z >> 31)) >> 32) as i32;
        v.push(n as f32 / 2147483648.);
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    for x in &mut v {
        *x /= norm
    }
    v
}

pub fn generate(args: Generate) -> Result<()> {
    let n = args.assets.unwrap_or(args.vectors);
    ensure!(
        (1..=50_000_000).contains(&n) && args.vectors <= 50_000_000,
        "choose 1 to 50 million assets and at most 50 million vectors"
    );
    let dir = create_run(&args.out, None)?;
    let db = dir.join("synthetic.db");
    let mut conn = Connection::open(&db)?;
    let start = Instant::now();
    conn.execute_batch(
        "PRAGMA journal_mode=DELETE; PRAGMA foreign_keys=ON; PRAGMA cache_size=-16384;",
    )?;
    let tx = conn.transaction()?;
    tx.execute_batch(include_str!("../../../crates/origin-index/src/schema.sql"))?;
    tx.execute_batch(include_str!("../../../crates/origin-index/src/samples.sql"))?;
    tx.execute_batch(include_str!("../../../crates/origin-index/src/visual.sql"))?;
    tx.execute(
        "INSERT INTO roots(id,path,identity) VALUES (1,'origin-bench-synthetic','synthetic')",
        [],
    )?;
    let video = args.vectors > n;
    let ext = if video { "mp4" } else { "jpg" };
    let meta = if video {
        r#"{"kind":"video","duration_ms":60000}"#
    } else {
        r#"{"kind":"image"}"#
    };
    {
        let mut asset=tx.prepare("INSERT INTO assets(id,root_id,relative_path,bytes,modified_ns,state,sha256,metadata) VALUES(?1,1,?2,0,'0','ready',?3,?4)")?;
        let mut run = tx.prepare(
            "INSERT INTO sample_runs(asset_id,digest,policy,decoded) VALUES(?1,?2,'synthetic',?3)",
        )?;
        let mut frame = tx.prepare(
            "INSERT INTO samples(id,asset_id,pts_us,reason,dhash) VALUES(?1,?2,?3,'synthetic','0')",
        )?;
        let mut insert=tx.prepare("INSERT INTO visual_vectors(asset_id,sample_id,digest,model,vector) VALUES(?1,?2,?3,?4,?5)")?;
        let mut buf = Vec::with_capacity(DIM * 4);
        for id in 1..=n {
            let digest = format!("{id:064x}");
            asset.execute(params![
                id,
                format!("batch-{:06}/asset-{id:08}.{ext}", id / 1000),
                digest,
                meta
            ])?;
            let count = args.vectors / n + u64::from(id <= args.vectors % n);
            if video {
                run.execute(params![id, digest, count])?;
            }
            for frame_no in 0..count {
                let index = id + frame_no * n;
                if video {
                    frame.execute(params![index, id, frame_no * 60_000_000 / count])?;
                }
                buf.clear();
                for value in vector(args.seed, index) {
                    buf.extend_from_slice(&value.to_le_bytes());
                }
                insert.execute(params![id, video.then_some(index), digest, MODEL, buf])?;
            }
            if id % 100000 == 0 {
                eprintln!("{id}/{n} assets");
            }
        }
    }
    tx.commit()?;
    drop(conn);
    let report = json!({"schema":1,"mode":"synthetic","assets":n,"vectors":args.vectors,"seed":args.seed,
        "model":MODEL,"dimensions":DIM,"elapsed_ms":ms(start.elapsed()),"database_bytes":fs::metadata(db)?.len(),
        "host":environment()});
    save(&dir, "generate.json", &report)?;
    println!("{report}");
    Ok(())
}
