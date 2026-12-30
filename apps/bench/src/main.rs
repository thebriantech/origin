mod corpus;
mod ingest;
mod report;
mod search;
mod synthetic;
use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(about = "Measure Origin with private, isolated catalogs")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    /// Read real media into a new benchmark catalog and repeat the scan.
    Index(ingest::Args),
    /// Encode controlled video files with FFmpeg for real pipeline tests.
    Corpus(corpus::Args),
    /// Create a synthetic SQLite catalog without touching any media files.
    Generate(synthetic::Generate),
    /// Benchmark exact search or filename filters with verified queries.
    Search(search::Args),
    /// Build an offline HTML comparison of index and search runs.
    Report(report::Args),
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Index(opts) => ingest::run(opts),
        Command::Corpus(opts) => corpus::run(opts),
        Command::Report(opts) => report::run(opts),
        Command::Generate(opts) => synthetic::generate(opts),
        Command::Search(opts) => search::run(opts),
    }
}

fn create_run(out: &Path, root: Option<&Path>) -> Result<PathBuf> {
    let out = std::path::absolute(out)?;
    let parent = out
        .parent()
        .context("choose a new output directory")?
        .canonicalize()?;
    if let Some(source) = root {
        ensure!(
            !parent.starts_with(source),
            "keep output outside the media tree"
        );
    }
    let dir = parent.join(out.file_name().context("missing output directory name")?);
    fs::create_dir(&dir).context("choose a new output directory under an existing parent")?;
    Ok(dir)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}
fn save(dir: &Path, name: &str, body: &Value) -> Result<()> {
    use std::io::Write;
    let data = serde_json::to_vec_pretty(body)?;
    let mut f = fs::File::create_new(dir.join(name))?;
    f.write_all(&data)?;
    f.write_all(b"\n")?;
    f.sync_all()?;
    Ok(())
}

#[cfg(windows)]
fn peak_bytes() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let mut metrics = PROCESS_MEMORY_COUNTERS::default();
    // SAFETY: the pseudo-handle belongs to this process and the output buffer
    // is a valid, exclusively borrowed PROCESS_MEMORY_COUNTERS.
    let ok = unsafe {
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut metrics,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    (ok != 0).then_some(metrics.PeakWorkingSetSize as u64)
}
#[cfg(target_os = "linux")]
fn peak_bytes() -> Option<u64> {
    let s = fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find_map(|l| l.strip_prefix("VmHWM:"))?
        .split_whitespace()
        .next()?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}
#[cfg(not(any(windows, target_os = "linux")))]
fn peak_bytes() -> Option<u64> {
    None
}

fn environment() -> Value {
    json!({"os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "logical_threads":std::thread::available_parallelism().map(usize::from).ok(),
        "debug_assertions":cfg!(debug_assertions),"peak_process_rss_bytes":peak_bytes(),
        "unix_seconds":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok().map(|x|x.as_secs())})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn protects_existing_directories_and_sources() -> Result<()> {
        let t = tempfile::tempdir()?;
        let source = t.path().canonicalize()?;
        assert!(create_run(&source.join("child"), Some(&source)).is_err());
        let dir = create_run(&source.join("test"), None)?;
        assert!(create_run(&dir, None).is_err());
        save(&dir, "metrics.json", &json!({}))?;
        assert!(save(&dir, "metrics.json", &json!({})).is_err());
        Ok(())
    }
}
