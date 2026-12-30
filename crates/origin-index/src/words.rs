//! Optional local OCR and speech transcripts. Preserve original text and timing.
use crate::{
    Stop,
    store::{Writer, identity, reader, stamp},
};
use anyhow::{Context, Result, ensure};
use rusqlite::params;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn command(path: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new(path);
        c.creation_flags(0x08000000);
        c
    }
    #[cfg(not(windows))]
    Command::new(path)
}

#[cfg(windows)]
fn ocr(file: &Path) -> Result<String> {
    use windows::{
        Graphics::Imaging::BitmapDecoder,
        Media::Ocr::OcrEngine,
        Storage::{FileAccessMode, StorageFile},
        core::HSTRING,
    };
    let path = file.to_str().context("invalid OCR path")?;
    let name = if let Some(share) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{share}")
    } else {
        path.trim_start_matches(r"\\?\").into()
    };
    let f = StorageFile::GetFileFromPathAsync(&HSTRING::from(name))?.get()?;
    let stream = f.OpenAsync(FileAccessMode::Read)?.get()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
    let bitmap = decoder.GetSoftwareBitmapAsync()?.get()?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    Ok(engine.RecognizeAsync(&bitmap)?.get()?.Text()?.to_string())
}

#[cfg(not(windows))]
fn ocr(file: &Path) -> Result<String> {
    let result = command("tesseract")
        .arg(file)
        .args(["stdout", "-l"])
        .arg(std::env::var("ORIGIN_OCR_LANG").unwrap_or_else(|_| "eng".into()))
        .output()?;
    ensure!(result.status.success(), "Tesseract failed");
    Ok(String::from_utf8(result.stdout)?)
}

fn cues(s: &str) -> Result<Vec<(u64, String)>> {
    let mut out = Vec::new();
    for block in s
        .replace("\r\n", "\n")
        .split("\n\n")
        .filter(|b| !b.trim().is_empty())
    {
        let mut lines = block.trim().lines();
        lines.next().context("missing cue number")?;
        let start = lines
            .next()
            .and_then(|v| v.split_once(" --> "))
            .context("invalid SRT timestamp")?
            .0;
        let fields = start
            .split([':', ','])
            .map(str::parse::<u64>)
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let [h, m, s, ms] = fields.as_slice() else {
            anyhow::bail!("invalid SRT time")
        };
        ensure!(
            *h < 1000000 && *m < 60 && *s < 60 && *ms < 1000,
            "out-of-range SRT time"
        );
        out.push((
            ((h * 60 + m) * 60 + s) * 1000 + ms,
            lines.collect::<Vec<_>>().join(" "),
        ));
    }
    Ok(out)
}

fn transcribe(path: &Path, dir: &Path) -> Result<Vec<(u64, String)>> {
    let bundle = std::env::current_exe()?
        .parent()
        .context("missing application folder")?
        .join("whisper");
    let cli = std::env::var_os("ORIGIN_WHISPER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            bundle.join(if cfg!(windows) {
                "whisper-cli.exe"
            } else {
                "whisper-cli"
            })
        });
    let model = std::env::var_os("ORIGIN_WHISPER_MODEL")
        .map(PathBuf::from)
        .unwrap_or_else(|| bundle.join("ggml-tiny.bin"));
    ensure!(
        cli.is_file() && model.is_file(),
        "install the local Whisper pack first"
    );
    ensure!(
        Path::new(&cli).is_absolute() && Path::new(&model).is_absolute(),
        "use absolute Whisper paths"
    );
    let wav = dir.join("track.wav");
    let result = command("ffmpeg")
        .args([
            "-v",
            "error",
            "-nostdin",
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,mp4,m4a,3gp,3g2,mj2,wav,mp3,flac",
            "-i",
        ])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-ar",
            "16000",
            "-ac",
            "1",
            "-c:a",
            "pcm_s16le",
        ])
        .arg(&wav)
        .status()?;
    ensure!(result.success(), "speech audio decode failed");
    let status = command(cli)
        .arg("-m")
        .arg(model)
        .arg("-f")
        .arg(&wav)
        .args(["-t", "2", "-l", "auto", "-osrt", "-of"])
        .arg(dir.join("words"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    ensure!(status.success(), "whisper-cli failed");
    cues(&fs::read_to_string(dir.join("words.srt"))?)
}

#[derive(Default, Serialize)]
pub struct Summary {
    pub completed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub lines: usize,
}

pub fn index(
    catalog: &Path,
    root: &Path,
    speech: bool,
    stop: &Stop,
    mut progress: impl FnMut(usize, usize),
) -> Result<Summary> {
    let root = root.canonicalize()?;
    let key = identity(&root)?;
    let mut writer = Writer::open(catalog)?;
    let db = &mut writer.db;
    let source: i64 = db.query_row(
        "SELECT id FROM roots WHERE path=?1 AND identity=?2",
        params![root.to_str(), key],
        |r| r.get(0),
    )?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS words(asset INTEGER REFERENCES assets(id) ON DELETE CASCADE,source TEXT,digest TEXT,at_ms INTEGER,body TEXT);
    CREATE INDEX IF NOT EXISTS words_lookup ON words(asset,source,digest);
    CREATE TRIGGER IF NOT EXISTS invalidate_words AFTER UPDATE OF sha256 ON assets WHEN NEW.state='ready'
    BEGIN DELETE FROM words WHERE asset=NEW.id AND digest<>NEW.sha256; END;
    CREATE TRIGGER IF NOT EXISTS invalidate_frame_text AFTER DELETE ON sample_runs
    BEGIN DELETE FROM words WHERE asset=OLD.asset_id AND source='ocr'; END;")?;
    let source_name = if speech { "speech" } else { "ocr" };
    let tasks=db.prepare("SELECT id,relative_path,bytes,modified_ns,sha256,json_extract(metadata,'$.kind')
        FROM assets WHERE root_id=?1 AND state='ready' AND
        CASE WHEN ?2 THEN json_extract(metadata,'$.audio_codec') IS NOT NULL
        ELSE json_extract(metadata,'$.kind')='image' OR EXISTS(SELECT 1 FROM samples WHERE asset_id=assets.id) END")?
        .query_map(params![source,speech],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,u64>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let total = tasks.len();
    let mut summary = Summary::default();
    progress(0, total);
    for (i, (id, name, size, changed, digest, kind)) in tasks.into_iter().enumerate() {
        stop.check()?;
        if db
            .prepare_cached("SELECT 1 FROM words WHERE asset=?1 AND source=?2 AND digest=?3")?
            .exists(params![id, source_name, digest])?
        {
            summary.skipped += 1;
        } else {
            let path = root.join(name);
            let expected = (size, changed);
            ensure!(
                identity(&root)? == key && stamp(&path)? == expected,
                "changed source, refresh index"
            );
            let result = (|| -> Result<Vec<(u64, String)>> {
                let temp = tempfile::tempdir()?;
                if speech {
                    return transcribe(&path, temp.path());
                }
                if kind == "image" {
                    return Ok(vec![(0, ocr(&path)?)]);
                }
                let mut rows = Vec::new();
                let mut stmt = db
                    .prepare("SELECT pts_us,jpeg FROM samples WHERE asset_id=?1 ORDER BY pts_us")?;
                let mut samples = stmt.query([id])?;
                while let Some(row) = samples.next()? {
                    stop.check()?;
                    let time = (row.get::<_, u64>(0)? + 500) / 1000;
                    let file = if let Some(bytes) = row.get::<_, Option<Vec<u8>>>(1)? {
                        let p = temp.path().join("frame.jpg");
                        fs::write(&p, bytes)?;
                        p
                    } else {
                        let p = temp.path().join("frame.png");
                        fs::write(
                            &p,
                            origin_media::frame(&origin_media::probe(&path)?, time)?.png,
                        )?;
                        p
                    };
                    rows.push((time, ocr(&file)?));
                }
                Ok(rows)
            })();
            stop.check()?;
            match result {
                Ok(mut lines) => {
                    ensure!(stamp(&path)? == expected, "file changed during recognition");
                    lines.retain(|(_, s)| !s.trim().is_empty());
                    summary.lines += lines.len();
                    if lines.is_empty() {
                        lines.push((0, String::new()));
                    }
                    let tx = db.transaction()?;
                    for (time, text) in lines {
                        tx.prepare_cached("INSERT INTO words VALUES(?1,?2,?3,?4,?5)")?
                            .execute(params![id, source_name, digest, time, text])?;
                    }
                    tx.commit()?;
                    summary.completed += 1;
                }
                Err(e) => {
                    eprintln!("Recognition failed for asset {id}: {e:#}");
                    summary.failed += 1;
                }
            }
        }
        progress(i + 1, total);
    }
    Ok(summary)
}

#[derive(Serialize)]
pub struct Hit {
    pub asset_id: i64,
    pub path: PathBuf,
    pub kind: String,
    pub source: String,
    pub at_ms: u64,
    pub text: String,
}

pub fn search(catalog: &Path, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let key = query.trim().to_lowercase();
    ensure!(
        !key.is_empty() && (1..=100).contains(&limit),
        "enter some words first"
    );
    let db = reader(catalog)?;
    ensure!(
        db.table_exists(None, "words")?,
        "Enable OCR or speech indexing and refresh a source."
    );
    let mut stmt=db.prepare("SELECT a.id,r.path,a.relative_path,json_extract(a.metadata,'$.kind'),w.source,w.at_ms,w.body
        FROM words w JOIN assets a ON a.id=w.asset AND a.sha256=w.digest JOIN roots r ON a.root_id=r.id
        WHERE a.state='ready' AND w.body<>'' ORDER BY w.asset,w.at_ms")?;
    let mut rows = stmt.query([])?;
    let mut hits = Vec::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(6)?;
        if text.to_lowercase().contains(&key) {
            hits.push(Hit {
                asset_id: row.get(0)?,
                path: Path::new(&row.get::<_, String>(1)?).join(row.get::<_, String>(2)?),
                kind: row.get(3)?,
                source: row.get(4)?,
                at_ms: row.get(5)?,
                text,
            });
            if hits.len() == limit {
                break;
            }
        }
    }
    Ok(hits)
}

#[test]
fn preserve_multilingual_subtitle_times() -> Result<()> {
    let rows = cues("1\r\n00:01:02,345 --> 00:01:03,000\r\nTiếng Việt\r\nHello\r\n\r\n")?;
    assert_eq!(rows, vec![(62345, "Tiếng Việt Hello".to_owned())]);
    assert!(cues("1\nbad --> bad\nbad").is_err());
    Ok(())
}
