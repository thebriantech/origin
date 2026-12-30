use anyhow::{Context, Result, ensure};
use iced::widget::image::Handle;
use origin_index::{
    sampling,
    visual::{self, Input},
};
use origin_media::sampling::Mode;
use origin_vision::{MODEL, Vision};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub enum Visual {
    #[cfg(windows)]
    Clipboard,
    Text(String),
    Image(PathBuf),
}

#[derive(Debug, Clone)]
pub enum SoundQuery {
    Text(String),
    File(PathBuf),
}
pub const PAGE: usize = 12;
#[derive(Debug, Clone)]
pub enum Job {
    Locate(PathBuf, PathBuf),
    SoundSearch(SoundQuery),
    Words(String),
    Visual(Visual),
    Add(PathBuf),
    Forget(PathBuf),
    Browse(String, usize),
}

#[derive(Clone, Debug)]
pub struct Card {
    pub asset: Option<i64>,
    pub path: PathBuf,
    pub time: Option<u64>,
    pub duration: Option<String>,
    pub preview: Option<Handle>,
    pub kind: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub error: Option<String>,
    pub cards: Vec<Card>,
    pub weak: Vec<Card>,
    pub roots: Vec<(PathBuf, String)>,
    pub count: usize,
    pub offset: usize,
    pub title: String,
    pub note: String,
    pub filter: Option<String>,
}

// Empirical display cutoff for the bundled SigLIP 2 text encoder only.
// Image comparisons have a different distribution. Keep the raw CLI ranking.
fn weak_match(text_query: bool, score: f32) -> bool {
    text_query && score < 0.070
}

#[test]
fn filter_only_weak_text_results() {
    assert!(weak_match(true, 0.016));
    assert!(!weak_match(true, 0.070));
    assert!(!weak_match(true, 0.112));
    assert!(!weak_match(false, 0.016));
}

impl Page {
    pub fn begin(&mut self, job: &Job, query: &mut String) {
        let title = match job {
            Job::Words(_) => "Recognized words",
            Job::SoundSearch(_) => "Sound search",
            Job::Locate(..) => "Find sound",
            #[cfg(windows)]
            Job::Visual(Visual::Clipboard) => {
                query.clear();
                "Clipboard image"
            }
            Job::Visual(Visual::Image(_)) => "Image search",
            Job::Visual(Visual::Text(_)) => "Scene search",
            Job::Add(_) | Job::Forget(_) => "Updating library",
            Job::Browse(..) => "Your library",
        };
        if matches!(
            job,
            Job::Locate(..)
                | Job::SoundSearch(SoundQuery::File(_))
                | Job::Visual(Visual::Image(_))
                | Job::Add(_)
        ) {
            query.clear();
        }
        *self = Self {
            roots: std::mem::take(&mut self.roots),
            title: title.into(),
            ..Self::default()
        };
    }
}

fn clap_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("ORIGIN_CLAP_DIR") {
        return Ok(dir.into());
    }
    Ok(std::env::current_exe()?
        .parent()
        .context("Missing app folder")?
        .join("clap"))
}

pub(crate) fn waveform(wave: &[u8]) -> Option<Handle> {
    if wave.is_empty() {
        return None;
    }
    let mut img = image::RgbImage::from_pixel(wave.len() as u32 * 4, 144, image::Rgb([28, 30, 39]));
    let peak = u32::from(*wave.iter().max()?).max(1);
    for (i, v) in wave.iter().enumerate() {
        let h = (u32::from(*v) * 66 / peak).max(1);
        for y in 72 - h..72 + h {
            for x in 0..3 {
                img.put_pixel(i as u32 * 4 + x, y, image::Rgb([188, 169, 255]));
            }
        }
    }
    Some(handle(img.into()))
}

fn models() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("ORIGIN_MODEL_DIR") {
        return Ok(path.into());
    }
    Ok(std::env::current_exe()?
        .parent()
        .context("Missing app folder")?
        .join("siglip2"))
}

#[derive(Debug, Clone)]
pub struct Progress {
    pub label: String,
    pub percent: Option<u8>,
}

impl From<&str> for Progress {
    fn from(label: &str) -> Self {
        Self {
            label: label.into(),
            percent: None,
        }
    }
}

fn stage(name: &str, done: usize, total: usize) -> Progress {
    let percent = if total == 0 {
        100
    } else {
        (done.min(total) as u128 * 100 / total as u128) as u8
    };
    Progress {
        label: format!("{name}   ·   {done} / {total}   ·   {percent}%"),
        percent: Some(percent),
    }
}

#[test]
fn stage_counts_completed_files() {
    assert_eq!(stage("test", 0, 0).percent, Some(100));
    assert_eq!(stage("test", 0, 1).percent, Some(0));
    assert_eq!(stage("test", 2, 3).percent, Some(66));
    assert_eq!(stage("test", 2239, 2239).percent, Some(100));
}

fn embed(
    encoder: &mut std::cell::OnceCell<Result<Vision>>,
    stage_name: &str,
    db: &Path,
    root: &Path,
    stop: &origin_index::Stop,
    report: &mut impl FnMut(Progress),
) -> Result<visual::Summary> {
    let dir = models()?;
    let result = visual::embed_until(
        db,
        MODEL,
        Some(root),
        stop,
        |input| {
            encoder.get_or_init(|| Vision::load(&dir));
            let vision = encoder
                .get_mut()
                .unwrap()
                .as_mut()
                .map_err(|_| anyhow::anyhow!("Visual model unavailable"))?;
            match input {
                Input::Image(p) => vision.image(p),
                Input::Preview(bytes) => vision.preview(bytes),
            }
        },
        |_, _| {},
        |done, total| report(stage(stage_name, done, total)),
    );
    if let Some(Err(err)) = encoder.get() {
        anyhow::bail!("{err:#}");
    }
    result
}

pub fn database() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("ORIGIN_DESKTOP_DB") {
        let path = PathBuf::from(path);
        ensure!(
            path.is_absolute(),
            "Use an absolute path for ORIGIN_DESKTOP_DB"
        );
        return Ok(path);
    }
    Ok(dirs::data_local_dir()
        .context("Cannot locate app data")?
        .join("Origin")
        .join("desktop.sqlite3"))
}

pub fn handle(image: image::DynamicImage) -> Handle {
    let img = image.thumbnail(480, 270).into_rgba8();
    Handle::from_rgba(img.width(), img.height(), img.into_raw())
}

pub fn run(
    job: Job,
    stop: &origin_index::Stop,
    settings: origin_index::queue::Settings,
    mut report: impl FnMut(Progress),
) -> Result<Page> {
    let db = database()?;
    let mut page = Page::default();
    match job {
        Job::Words(q) => {
            page.title = format!("Words matching “{q}”");
            for h in origin_index::words::search(
                &db,
                &q,
                PAGE,
                origin_vision::language::MODEL,
                origin_vision::language::lazy(),
            )? {
                let preview = match h.kind.as_str() {
                    "image" => photo(&h.path),
                    "video" => frame(&h.path, h.at_ms),
                    _ => None,
                };
                page.cards.push(Card {
                    asset: Some(h.asset_id),
                    path: h.path,
                    duration: None,
                    time: (h.kind != "image").then_some(h.at_ms),
                    kind: h.kind,
                    preview,
                    detail: format!(
                        "{} · {}",
                        h.score
                            .map(|s| format!("{} {s:.2}", h.source))
                            .unwrap_or(h.source),
                        h.text.chars().take(100).collect::<String>()
                    ),
                });
            }
            page.count = page.cards.len();
            page.note = if q.trim().starts_with('~') {
                "Ranked by meaning. Check the original wording.".into()
            } else {
                "Literal OCR and speech matches. Prefix with ~ for multilingual search.".into()
            };
        }
        Job::SoundSearch(input) => {
            let dir = clap_dir()?;
            ensure!(
                dir.is_dir(),
                "Add the CLAP model folder and refresh your sources."
            );
            report("Searching indexed sounds…".into());
            let v = match &input {
                SoundQuery::Text(q) => {
                    page.title = format!("Sounds for “{q}”");
                    origin_vision::clap::text(&dir, q)?
                }
                SoundQuery::File(path) => {
                    page.title = format!(
                        "Sounds like {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    );
                    origin_vision::clap::Audio::load(&dir)?
                        .encode(&origin_media::audio::excerpt(path, 0)?)?
                }
            };
            let mut hits = origin_index::sounds::search(&db, origin_vision::clap::MODEL, &v, PAGE)?;
            if let SoundQuery::File(path) = input {
                report("Checking waveform offsets…".into());
                origin_index::sounds::refine(&db, origin_vision::clap::MODEL, &path, &mut hits)?;
            }
            for hit in hits {
                let video = matches!(
                    origin_media::kind(&hit.path),
                    Some(origin_media::Kind::Video)
                );
                page.cards.push(Card {
                    asset: Some(hit.asset_id),
                    path: hit.path,
                    kind: if video { "video" } else { "audio" }.into(),
                    duration: None,
                    time: Some(hit.at_ms),
                    detail: if let Some(s) = hit.correlation {
                        let copies = if hit.locations > 1 {
                            format!(" · {} locations", hit.locations)
                        } else {
                            String::new()
                        };
                        format!("Correlation {s:.3}{copies}")
                    } else if hit.locations > 1 {
                        format!("Score {:.3} · {} locations", hit.score, hit.locations)
                    } else {
                        format!("Sound similarity {:.3}", hit.score)
                    },
                    preview: waveform(&hit.wave),
                });
            }
            page.count = page.cards.len();
            page.note=if page.count==0{"No sound windows indexed. Refresh a sound folder."}else{"Correlation marks estimated offsets. Other times are window starts. Click to listen."}.into();
        }
        Job::Locate(reference, track) => {
            report("Listening for the reference in the selected track…".into());
            ensure!(
                origin_media::probe(&track)?.audio_codec.is_some(),
                "{} has no audio track. Choose another video or recording.",
                track.file_name().unwrap_or_default().to_string_lossy()
            );
            let hit = origin_media::audio::locate(&reference, &track)?
                .context("No candidate above 0.35. Try a clearer sound.")?;
            let video = matches!(origin_media::kind(&track), Some(origin_media::Kind::Video));
            page.title = format!(
                "Sound candidate   ·   {}",
                reference.file_name().unwrap_or_default().to_string_lossy()
            );
            page.note = "Estimated offset only. Similar sounds may produce false matches.".into();
            page.cards.push(Card {
                preview: if video {
                    frame(&track, hit.at_ms)
                } else {
                    None
                },
                asset: None,
                path: track,
                kind: if video {
                    "video".into()
                } else {
                    "audio".into()
                },
                duration: None,
                time: Some(hit.at_ms),
                detail: format!("Correlation {:.3}   ·   Check by ear", hit.score),
            });
            page.count = 1;
        }
        Job::Visual(input) => {
            ensure!(db.is_file(), "Add a folder before searching.");
            report("Searching the visual index…".into());
            let dir = models()?;
            let text_query = matches!(input, Visual::Text(_));
            let hits = match input {
                Visual::Text(q) => {
                    page.title = format!("Scenes for “{q}”");
                    let v = origin_vision::Text::load(&dir)?.query(&q)?;
                    visual::search(&db, MODEL, &v, PAGE)?
                }
                #[cfg(windows)]
                Visual::Clipboard => {
                    let bytes: Vec<u8> = clipboard_win::get_clipboard(
                        clipboard_win::formats::Bitmap,
                    )
                    .map_err(|_| anyhow::anyhow!("Copy a screenshot before pasting an image."))?;
                    let temp = tempfile::tempdir()?;
                    let path = temp.path().join("capture.png");
                    image::load_from_memory_with_format(&bytes, image::ImageFormat::Bmp)?
                        .save(&path)?;
                    page.title = "Similar to clipboard image".into();
                    let v = Vision::load(&dir)?.image(&path)?;
                    visual::search_refined(&db, MODEL, &v, PAGE, &path)?
                }
                Visual::Image(path) => {
                    page.title = format!(
                        "Similar to {}",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    );
                    let v = Vision::load(&dir)?.image(&path)?;
                    visual::search_refined(&db, MODEL, &v, PAGE, &path)?
                }
            };
            for hit in hits {
                let kind = if hit.at_ms.is_some() {
                    "video"
                } else {
                    "image"
                };
                let preview = if let Some(ms) = hit.at_ms {
                    match hit.sample_id {
                        Some(id) => cached(&db, id),
                        None if ms == 0 => origin_index::posters::get(&db, hit.asset_id)?
                            .and_then(|bytes| image::load_from_memory(&bytes).ok().map(handle))
                            .or_else(|| frame(&hit.path, ms)),
                        None => frame(&hit.path, ms),
                    }
                } else {
                    photo(&hit.path)
                };
                let review = hit
                    .refinement
                    .map(|r| format!(" · {:?}", r.status))
                    .unwrap_or_default();
                let (dest, tag) = if weak_match(text_query, hit.score) {
                    (&mut page.weak, " · Weak")
                } else {
                    (&mut page.cards, "")
                };
                dest.push(Card {
                    asset: Some(hit.asset_id),
                    path: hit.path,
                    preview,
                    kind: kind.into(),
                    duration: None,
                    time: hit.at_ms,
                    detail: format!("Similarity {:.3}{review}{tag}", hit.score),
                });
            }
            page.count = page.cards.len();
            page.note = if page.count == 0 && !page.weak.is_empty() {
                "All similarity scores were below 0.070. Try another description or review weak results.".into()
            } else if page.count == 0 {
                "No indexed visuals. Add photos or refresh a video folder.".into()
            } else {
                "Ranked candidates   ·   Review the source before using a match.".into()
            };
        }
        Job::Forget(root) => {
            origin_index::catalog::forget(&db, &root)?;
            page.note = "Folder removed from the catalog. Originals kept.".into();
            browse(&db, &mut page, String::new(), 0)?;
        }
        Job::Add(root) => {
            std::fs::create_dir_all(db.parent().unwrap())?;
            report("Reading file metadata…".into());
            let workers = if settings.light { 1 } else { 2 };
            let indexed = origin_index::index_until(&root, &db, workers, false, stop, |stats| {
                if stats.discovery_complete {
                    report(stage(
                        "1 / 5   Metadata · files",
                        stats.indexed + stats.skipped + stats.failed,
                        stats.discovered,
                    ));
                } else {
                    report(Progress {
                        label: format!("Discovering media   ·   {} found", stats.discovered),
                        percent: None,
                    });
                }
            })?;
            let preview_errors = origin_index::posters::generate(&root, &db, stop, |n, total| {
                report(stage("2 / 5   Previews · videos", n, total))
            })?;
            stop.check()?;
            let mut encoder = std::cell::OnceCell::new();
            let overview = embed(
                &mut encoder,
                "3 / 5   Photos & previews",
                &db,
                &root,
                stop,
                &mut report,
            )
            .context("Name search ready. Visual indexing failed")?;
            let mut audio_errors = 0;
            let clap = clap_dir()?;
            if clap.is_dir() {
                stop.check()?;
                report("Loading local sound model…".into());
                let mut model = None;
                let counts = origin_index::sounds::index(
                    &db,
                    &root,
                    origin_vision::clap::MODEL,
                    settings.tracks,
                    stop,
                    |pcm| {
                        if model.is_none() {
                            model = Some(origin_vision::clap::Audio::load(&clap)?);
                        }
                        model.as_mut().unwrap().encode(pcm)
                    },
                    |done, total| report(stage("Sound effects · files", done, total)),
                )?;
                audio_errors = counts.failed;
            }
            let mut scene_errors = 0;
            let mut vectors = overview.encoded;
            if !settings.quick {
                report("Sampling video frames…".into());
                stop.check()?;
                let sampled = sampling::run_until(
                    &root,
                    &db,
                    sampling::Options {
                        mode: Mode::Adaptive,
                        budget: 256 * 1024 * 1024,
                        refresh: false,
                        asset_id: None,
                    },
                    stop,
                    |_, _| {},
                    |done, total| report(stage("4 / 5   Sampling · videos", done, total)),
                )?;
                scene_errors = sampled.failed;
                stop.check()?;
                match embed(
                    &mut encoder,
                    "5 / 5   Scene vectors",
                    &db,
                    &root,
                    stop,
                    &mut report,
                ) {
                    Ok(stats) => {
                        vectors += stats.encoded;
                        scene_errors += stats.failed_assets;
                    }
                    Err(e) => return Err(e.context("Name search ready. Visual indexing failed")),
                }
            }
            let mut errors = indexed.failed
                + preview_errors
                + overview.failed_assets
                + audio_errors
                + scene_errors;
            for (enabled, speech, label) in [
                (settings.ocr, false, "OCR"),
                (settings.speech, true, "Speech"),
            ] {
                if enabled {
                    stop.check()?;
                    errors += origin_index::words::index(&db, &root, speech, stop, |n, t| {
                        report(stage(label, n, t))
                    })?
                    .failed;
                }
            }
            if (settings.ocr || settings.speech) && origin_vision::language::directory()?.is_dir() {
                origin_index::words::embed(
                    &db,
                    &root,
                    origin_vision::language::MODEL,
                    stop,
                    origin_vision::language::lazy(),
                    |n, t| report(stage("Multilingual text", n, t)),
                )?;
            }
            page.note = format!(
                "{} indexed   ·   {} unchanged   ·   {errors} errors   ·   {vectors} visual encodings",
                indexed.indexed, indexed.skipped
            );
            browse(&db, &mut page, String::new(), 0)?;
        }
        Job::Browse(q, offset) => {
            if db.is_file() {
                browse(&db, &mut page, q, offset)?;
            }
        }
    }
    if db.is_file() {
        origin_index::status(&db, |row| {
            let label = format!(
                "{}   ·   {}",
                row["ready"],
                row["availability"].as_str().unwrap_or("?")
            );
            page.roots.push((
                PathBuf::from(row["root"].as_str().context("Missing root")?),
                label,
            ));
            Ok(())
        })?;
    }
    Ok(page)
}

fn browse(db: &Path, page: &mut Page, q: String, offset: usize) -> Result<()> {
    let filter = origin_index::catalog::Filter::parse(&q)?;
    page.title = if q.trim().is_empty() {
        "All media".into()
    } else {
        format!("Files matching “{}”", q.trim())
    };
    page.filter = Some(q);
    page.offset = offset;
    let (count, rows) = filter.page(db, None, offset, PAGE)?;
    page.count = count;
    for row in rows {
        let relative = row["relative_path"].as_str().context("Missing path")?;
        let path = PathBuf::from(row["root"].as_str().context("Missing root")?).join(relative);
        let kind = row["metadata"]["kind"]
            .as_str()
            .unwrap_or("file")
            .to_owned();
        let meta = &row["metadata"];
        let bytes = row["bytes"].as_u64().unwrap_or_default() as f64;
        let mut info = vec![if bytes < 1048576. {
            format!("{:.1} KiB", bytes / 1024.)
        } else {
            format!("{:.1} MiB", bytes / 1048576.)
        }];
        if let Some(h) = meta["video"]["height"].as_u64() {
            info.push(format!("{}×{h}", meta["video"]["width"]));
        }
        let duration = meta["duration_ms"].as_u64().map(|ms| {
            if ms < 1000 {
                format!("{ms} ms")
            } else {
                format!("{}:{:02}", ms / 60000, ms / 1000 % 60)
            }
        });
        let mut card = Card {
            asset: row["asset_id"].as_i64(),
            path,
            time: None,
            duration,
            preview: None,
            kind,
            detail: info.join(" · "),
        };
        if card.kind == "video" {
            let id = row["asset_id"].as_i64().context("Missing asset id")?;
            if let Some(bytes) = origin_index::posters::get(db, id)?
                && let Ok(img) = image::load_from_memory(&bytes)
            {
                card.preview = Some(handle(img));
                card.time = Some(0);
                page.cards.push(card);
                continue;
            }
            let mut sample = None;
            sampling::list(db, Some(id), |s| {
                if sample.is_none() && s["thumbnail_bytes"].as_u64().unwrap_or(0) > 0 {
                    sample = s["sample_id"].as_i64();
                    card.time = s["at_ms"].as_u64();
                }
                Ok(())
            })?;
            card.preview = sample.and_then(|id| cached(db, id));
        } else if card.kind == "audio" {
            let id = row["asset_id"].as_i64().context("Missing asset id")?;
            card.preview = origin_index::sounds::wave(db, id, origin_vision::clap::MODEL)?
                .and_then(|w| waveform(&w));
        } else if card.kind == "image" {
            card.preview = photo(&card.path);
        }
        page.cards.push(card);
    }
    Ok(())
}

fn frame(path: &Path, ms: u64) -> Option<Handle> {
    let source = origin_media::probe(path).ok()?;
    let frame = origin_media::frame(&source, ms).ok()?;
    Some(handle(image::load_from_memory(&frame.png).ok()?))
}

fn photo(path: &Path) -> Option<Handle> {
    Some(handle(oriented(path)?))
}
pub(crate) fn oriented(path: &Path) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut img = image::DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    Some(img)
}

fn cached(db: &Path, id: i64) -> Option<Handle> {
    let bytes = sampling::thumbnail(db, id).ok()?;
    Some(handle(image::load_from_memory(&bytes).ok()?))
}

pub fn play(path: &Path, ms: u64) -> Result<()> {
    use std::process::{Command, Stdio};
    ensure!(path.is_file(), "Reconnect the drive or refresh the folder.");
    let mut decode = Command::new("ffmpeg");
    let mut player = Command::new("ffplay");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        decode.creation_flags(0x08000000);
        player.creation_flags(0x08000000);
    }
    // FFplay alone can seek to a much earlier keyframe. Trim in the decoder
    // first, including 400 ms of context before the leading transient.
    let start = ms.saturating_sub(400);
    let seek = format!("{}.{:03}", start / 1000, start % 1000);
    let mut child = decode
        .args([
            "-v",
            "error",
            "-nostdin",
            "-ss",
            &seek,
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "mov,mp4,m4a,3gp,3g2,mj2,wav,mp3,flac",
            "-i",
        ])
        .arg(path)
        .args([
            "-t",
            "10",
            "-map",
            "0:V:0?",
            "-map",
            "0:a:0?",
            "-map_metadata",
            "-1",
            "-vf",
            "fps=25,scale=720:480:force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-c:v",
            "mpeg4",
            "-threads",
            "2",
            "-q:v",
            "3",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "pcm_s16le",
            "-ac",
            "2",
            "-f",
            "nut",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .spawn()
        .context("Cannot launch FFmpeg")?;
    let status = player
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-autoexit",
            "-window_title",
            "Origin preview",
            "-volume",
            "55",
            "-protocol_whitelist",
            "pipe",
            "-f",
            "nut",
            "-i",
            "pipe:0",
        ])
        .stdin(child.stdout.take().context("No preview pipe")?)
        .status();
    // Closing the player early must also stop a decoder blocked on output.
    if child.try_wait()?.is_none() {
        let _ = child.kill();
    }
    child.wait()?;
    ensure!(
        status.context("Cannot launch FFplay")?.success(),
        "Cannot play this file. Check the audio device and codec."
    );
    Ok(())
}

// SQLite stores canonical Windows paths. Explorer expects ordinary drive or UNC paths.
pub fn display_path(path: &Path) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
            return format!(r"\\{rest}");
        }
        if let Some(rest) = path.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return rest.to_owned();
        }
    }
    path.into_owned()
}

#[cfg(windows)]
fn select_in_explorer(path: &Path) -> Result<()> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName},
    };
    let wide: Vec<_> = display_path(path).encode_utf16().chain([0]).collect();
    // SAFETY: The filename is NUL-terminated and lives through parsing. With zero
    // children the shell selects the single absolute PIDL in its parent folder.
    // Free the PIDL and balance each successful COM init on this same thread.
    let result = unsafe {
        let init = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        ensure!(init >= 0, "Could not initialize Explorer ({init:#x})");
        let mut item = null_mut();
        let parsed = SHParseDisplayName(wide.as_ptr(), null_mut(), &mut item, 0, null_mut());
        let status = if parsed >= 0 {
            let result = SHOpenFolderAndSelectItems(item, 0, null(), 0);
            CoTaskMemFree(item.cast());
            result
        } else {
            parsed
        };
        CoUninitialize();
        status
    };
    ensure!(
        result >= 0,
        "Could not select file in Explorer ({result:#x})"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn shell_paths_preserve_unicode_spaces_and_network_shares() {
    assert_eq!(
        display_path(Path::new(r"\\?\C:\Media\Ảnh 01, a.png")),
        r"C:\Media\Ảnh 01, a.png"
    );
    assert_eq!(
        display_path(Path::new(r"\\?\UNC\nas\Media\A B.wav")),
        r"\\nas\Media\A B.wav"
    );
    assert_eq!(
        display_path(Path::new(r"C:\Video\a.mp4")),
        r"C:\Video\a.mp4"
    );
}

pub fn reveal(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "Reconnect the drive or refresh the folder.");
    #[cfg(windows)]
    select_in_explorer(path)?;
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()?;
    #[cfg(target_os = "linux")]
    std::process::Command::new("xdg-open")
        .arg(path.parent().context("Missing folder")?)
        .spawn()?;
    Ok(())
}
