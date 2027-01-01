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

static MANAGED: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_speech_fallback(path: PathBuf) {
    if path.is_absolute() {
        let _ = MANAGED.set(path);
    }
}

#[cfg(windows)]
pub fn ocr_available() -> bool {
    windows::Media::Ocr::OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
}

#[cfg(not(windows))]
pub fn ocr_available() -> bool {
    let language = std::env::var("ORIGIN_OCR_LANG").unwrap_or_else(|_| "eng".into());
    command("tesseract")
        .arg("--list-langs")
        .output()
        .is_ok_and(|out| {
            let available = String::from_utf8_lossy(&out.stdout);
            out.status.success()
                && language
                    .split('+')
                    .all(|lang| available.lines().any(|s| s.trim() == lang))
        })
}

pub fn speech_paths() -> Result<(PathBuf, PathBuf)> {
    let mut bundle = std::env::current_exe()?
        .parent()
        .context("missing application folder")?
        .join("whisper");
    if !bundle.is_dir()
        && let Some(dir) = MANAGED.get()
    {
        bundle = dir.clone();
    }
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
    Ok((cli, model))
}

fn transcribe(path: &Path, dir: &Path) -> Result<Vec<(u64, String)>> {
    let (cli, model) = speech_paths()?;
    let wav = dir.join("track.wav");
    let result = origin_media::media_command("ffmpeg")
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
                        tx.prepare_cached("INSERT INTO words(asset,source,digest,at_ms,body) VALUES(?1,?2,?3,?4,?5)")?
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

/// Store independent, resumable language vectors on the recognized rows.
pub fn embed(
    catalog: &Path,
    root: &Path,
    model: &str,
    stop: &Stop,
    mut encode: impl FnMut(&str) -> Result<Vec<f32>>,
    mut progress: impl FnMut(usize, usize),
) -> Result<usize> {
    let root = root.canonicalize()?;
    let mut writer = Writer::open(catalog)?;
    let db = &mut writer.db;
    let source: i64 = db.query_row(
        "SELECT id FROM roots WHERE path=?1 AND identity=?2",
        params![root.to_str(), identity(&root)?],
        |r| r.get(0),
    )?;
    if !db
        .prepare("SELECT 1 FROM pragma_table_info('words') WHERE name='embedding'")?
        .exists([])?
    {
        let tx = db.transaction()?;
        tx.execute_batch("ALTER TABLE words ADD COLUMN embedding BLOB; ALTER TABLE words ADD COLUMN encoder TEXT;")?;
        tx.commit()?;
    }
    let pending = "FROM words w JOIN assets a ON a.id=w.asset AND a.sha256=w.digest
        WHERE a.root_id=?1 AND a.state='ready' AND w.body<>'' AND w.encoder IS NOT ?2";
    let total = db.query_row(
        &format!("SELECT count(*) {pending}"),
        params![source, model],
        |r| r.get(0),
    )?;
    let mut count = 0;
    let mut last = 0i64;
    progress(count, total);
    let mut select = db.prepare(&format!(
        "SELECT w.rowid,w.body {pending} AND w.rowid>?3 ORDER BY w.rowid LIMIT 128"
    ))?;
    let mut save = db.prepare("UPDATE words SET embedding=?1,encoder=?2 WHERE rowid=?3")?;
    loop {
        stop.check()?;
        let rows = select
            .query_map(params![source, model, last], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.is_empty() {
            break;
        }
        for (id, body) in rows {
            stop.check()?;
            let vector = encode(&body)?;
            crate::visual::check(&vector)?;
            let blob: Vec<u8> = vector.into_iter().flat_map(f32::to_le_bytes).collect();
            save.execute(params![blob, model, id])?;
            last = id;
            count += 1;
            progress(count, total);
        }
    }
    Ok(count)
}

#[derive(Serialize)]
pub struct Hit {
    pub asset_id: i64,
    pub path: PathBuf,
    pub kind: String,
    pub source: String,
    pub at_ms: u64,
    pub text: String,
    pub score: Option<f32>,
}

pub fn search(
    catalog: &Path,
    query: &str,
    limit: usize,
    model: &str,
    mut encode: impl FnMut(&str) -> Result<Vec<f32>>,
) -> Result<Vec<Hit>> {
    let raw = query.trim();
    let meaning = raw.strip_prefix('~').map(str::trim);
    let literal = raw
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .unwrap_or(raw);
    let key = meaning.unwrap_or(literal).to_lowercase();
    ensure!(
        !key.is_empty() && (1..=100).contains(&limit),
        "enter some words first"
    );
    let db = reader(catalog)?;
    ensure!(
        db.table_exists(None, "words")?,
        "Enable OCR or speech indexing and refresh a source."
    );
    let (columns, vector) = if let Some(line) = meaning {
        ensure!(
            db.prepare("SELECT 1 FROM pragma_table_info('words') WHERE name='embedding'")?
                .exists([])?
                && db
                    .prepare("SELECT 1 FROM words WHERE encoder=?1")?
                    .exists([model])?,
            "Refresh OCR or speech with the multilingual pack enabled."
        );
        let v = encode(line)?;
        crate::visual::check(&v)?;
        (",w.encoder,w.embedding", Some(v))
    } else {
        ("", None)
    };
    let mut stmt=db.prepare(&format!("SELECT a.id,r.path,a.relative_path,json_extract(a.metadata,'$.kind'),w.source,w.at_ms,w.body{columns}
        FROM words w JOIN assets a ON a.id=w.asset AND a.sha256=w.digest JOIN roots r ON a.root_id=r.id
        WHERE a.state='ready' AND w.body<>'' ORDER BY w.asset,w.at_ms"))?;
    let mut rows = stmt.query([])?;
    let mut hits = Vec::<Hit>::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(6)?;
        let (pos, score) = if let Some(q) = &vector {
            if row.get::<_, Option<String>>(7)?.as_deref() != Some(model) {
                continue;
            }
            let blob = row
                .get_ref(8)?
                .as_blob()
                .context("missing language vector")?;
            ensure!(blob.len() == q.len() * 4, "invalid language vector");
            let score = blob
                .as_chunks::<4>()
                .0
                .iter()
                .zip(q)
                .map(|(a, b)| f32::from_le_bytes(*a) * b)
                .sum::<f32>();
            (
                hits.partition_point(|h| h.score.unwrap_or_default() >= score),
                Some(score),
            )
        } else if text.to_lowercase().contains(&key) {
            (hits.len(), None)
        } else {
            continue;
        };
        if pos < limit {
            hits.insert(
                pos,
                Hit {
                    score,
                    asset_id: row.get(0)?,
                    path: Path::new(&row.get::<_, String>(1)?).join(row.get::<_, String>(2)?),
                    kind: row.get(3)?,
                    source: row.get(4)?,
                    at_ms: row.get(5)?,
                    text,
                },
            );
            hits.truncate(limit);
            if vector.is_none() && hits.len() == limit {
                break;
            }
        }
    }
    Ok(hits)
}

#[test]
fn exact_search_remains_independent_of_model_vectors() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("catalog.db");
    let conn = rusqlite::Connection::open(&db)?;
    conn.execute_batch(
        r#"PRAGMA application_id=0x4f524947;
    PRAGMA user_version=3;
    CREATE TABLE words(asset,source,digest,at_ms,body,encoder,embedding);
    CREATE TABLE roots(id,path);
    CREATE TABLE assets(id,root_id,relative_path,metadata,sha256,state);
    INSERT INTO roots VALUES(1,'media');
    INSERT INTO assets VALUES(1,1,'test.wav','{"kind":"audio"}','abc','ready');
    INSERT INTO words VALUES(1,'speech','abc',123,'Tiếng Việt','v1',X'0000803f00000000');
    INSERT INTO words VALUES(1,'speech','abc',345,'Cat','v1',X'000000000000803f');"#,
    )?;
    let exact = search(&db, "\"TIẾNG Việt\"", 1, "none", |_| unreachable!())?;
    assert_eq!(exact[0].at_ms, 123);
    assert!(exact[0].score.is_none());
    let ranked = search(&db, "~mèo", 1, "v1", |_| Ok(vec![0., 1.]))?;
    assert_eq!(ranked[0].text, "Cat");
    assert!(search(&db, "~mèo", 1, "other", |_| unreachable!()).is_err());
    Ok(())
}

#[test]
fn preserve_multilingual_subtitle_times() -> Result<()> {
    let rows = cues("1\r\n00:01:02,345 --> 00:01:03,000\r\nTiếng Việt\r\nHello\r\n\r\n")?;
    assert_eq!(rows, vec![(62345, "Tiếng Việt Hello".to_owned())]);
    assert!(cues("1\nbad --> bad\nbad").is_err());
    Ok(())
}
