use super::*;
use crate::synthetic::{MODEL, vector};
use origin_index::catalog::Filter;

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Kind {
    Vector,
    Name,
}

#[derive(clap::Args)]
pub struct Args {
    /// Directory from a successful generate command.
    run: PathBuf,
    /// New directory for the result JSON.
    #[arg(long)]
    out: PathBuf,
    #[arg(long,value_enum,default_value_t=Kind::Vector)]
    kind: Kind,
    #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u32).range(1..=100000))]
    queries: u32,
    /// Untimed requests before starting the workers.
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(0..=1000))]
    warmup: u32,
    #[arg(long,default_value_t=12,value_parser=clap::value_parser!(u8).range(1..=100))]
    limit: u8,
    #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u8).range(1..=64))]
    concurrency: u8,
}

struct Catalog {
    db: PathBuf,
    assets: u64,
    vectors: u64,
    seed: u64,
}

fn number(v: &Value, key: &str) -> Result<u64> {
    v[key].as_u64().context("invalid generation metadata")
}

impl Catalog {
    fn open(run: &Path) -> Result<Self> {
        let m: Value = serde_json::from_slice(&fs::read(run.join("generate.json"))?)?;
        ensure!(
            m["mode"] == "synthetic" && m["model"] == MODEL && m["schema"] == 1,
            "expected a generated benchmark"
        );
        let db = run.join("synthetic.db");
        ensure!(
            db.metadata()?.len() == number(&m, "database_bytes")?,
            "database size changed"
        );
        let assets = number(&m, "assets")?;
        let vectors = number(&m, "vectors")?;
        ensure!(
            (1..=50_000_000).contains(&assets) && vectors <= 50_000_000,
            "invalid workload size"
        );
        Ok(Self {
            db,
            assets,
            vectors,
            seed: number(&m, "seed")?,
        })
    }

    fn query(&self, args: &Args, seq: u32) -> Result<f64> {
        // Choose rows deterministically and compute the expected winner independently.
        let pick = |n: u64| self.seed.wrapping_add(u64::from(seq).wrapping_mul(104729)) % n + 1;
        let elapsed = match args.kind {
            Kind::Vector => {
                let index = pick(self.vectors);
                let query = vector(self.seed, index);
                let t = Instant::now();
                let hits =
                    origin_index::visual::search(&self.db, MODEL, &query, args.limit.into())?;
                let elapsed = t.elapsed();
                let best = hits.first().context("no match")?;
                ensure!(
                    best.asset_id as u64 == (index - 1) % self.assets + 1
                        && best.score > 0.999
                        && (self.vectors <= self.assets || best.sample_id == Some(index as i64)),
                    "vector self-match failed"
                );
                elapsed
            }
            Kind::Name => {
                let id = pick(self.assets);
                let input = format!("asset-{id:08}.");
                let t = Instant::now();
                let filter = Filter::parse(&input)?;
                let mut results = Vec::new();
                origin_index::list(&self.db, false, |row| {
                    if filter.matches(&row) {
                        results.push(row["asset_id"].as_u64());
                    }
                    Ok(())
                })?;
                let elapsed = t.elapsed();
                ensure!(results == [Some(id)], "name lookup failed");
                elapsed
            }
        };
        Ok(ms(elapsed))
    }
}

fn summary(samples: &[f64]) -> Value {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let pct = |p: usize| sorted[(sorted.len() * p).div_ceil(100) - 1];
    json!({"min":sorted[0],"p50":pct(50),"p95":pct(95),"p99":pct(99),"max":sorted.last(),
    "mean":sorted.iter().sum::<f64>()/sorted.len() as f64})
}

pub fn run(args: Args) -> Result<()> {
    ensure!(
        args.queries >= u32::from(args.concurrency),
        "each worker needs at least one query"
    );
    let c = Catalog::open(&args.run)?;
    ensure!(
        c.vectors > 0 || matches!(args.kind, Kind::Name),
        "no vectors in this catalog"
    );
    let dir = create_run(&args.out, None)?;
    for i in 0..args.warmup {
        c.query(&args, i)?;
    }
    let threads = usize::from(args.concurrency);
    let start = Instant::now();
    let mut samples = std::thread::scope(|scope| -> Result<Vec<(u32, f64)>> {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(threads));
        let mut workers = Vec::new();
        for worker in 0..threads {
            let barrier = barrier.clone();
            let cat = &c;
            let p = &args;
            workers.push(scope.spawn(move || -> Result<Vec<_>> {
                barrier.wait();
                (worker as u32..p.queries)
                    .step_by(threads)
                    .map(|seq| Ok((seq, cat.query(p, seq + p.warmup)?)))
                    .collect()
            }));
        }
        let mut results = Vec::new();
        for worker in workers {
            results.extend(
                worker
                    .join()
                    .map_err(|_| anyhow::anyhow!("worker panic"))??,
            );
        }
        Ok(results)
    })?;
    let wall = start.elapsed();
    samples.sort_by_key(|x| x.0);
    let times: Vec<_> = samples.into_iter().map(|x| x.1).collect();
    let result = json!({"schema":1,"mode":"synthetic-search","kind":match args.kind{Kind::Vector=>"vector",Kind::Name=>"name"},
        "host":environment(),"assets":c.assets,"vectors":c.vectors,"seed":c.seed,
        "queries":args.queries,"warmup":args.warmup,"workers":threads,"limit":args.limit,
        "latency_ms":summary(&times),"wall_ms":ms(wall),"qps":times.len() as f64/wall.as_secs_f64(),
        "verified":times.len(),"samples_ms":times});
    save(&dir, "search.json", &result)?;
    println!("{}", result["latency_ms"]);
    Ok(())
}

#[test]
fn percentile_nearest_rank() {
    assert_eq!(summary(&[9., 1., 2., 3.])["p50"], 2.);
    assert_eq!(summary(&[1.])["p99"], 1.);
    assert_eq!(
        summary(&(1..=100).map(f64::from).collect::<Vec<_>>())["p95"],
        95.
    );
}
