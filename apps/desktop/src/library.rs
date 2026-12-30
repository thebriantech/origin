use anyhow::{Context, Result, ensure};
use iced::widget::image::Handle;
use origin_index::sampling;
use origin_media::sampling::Mode;
use std::path::{Path, PathBuf};

pub const PAGE: usize = 12;
#[derive(Debug, Clone)]
pub enum Job {
    Add(PathBuf),
    Browse(String, usize),
}

#[derive(Clone, Debug)]
pub struct Card {
    pub path: PathBuf,
    pub time: Option<u64>,
    pub preview: Option<Handle>,
    pub kind: String,
}

#[derive(Clone, Debug, Default)]
pub struct Page {
    pub cards: Vec<Card>,
    pub roots: Vec<(PathBuf, String)>,
    pub count: usize,
    pub offset: usize,
    pub title: String,
    pub note: String,
    pub filter: Option<String>,
}

fn database() -> Result<PathBuf> {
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

pub fn run(job: Job, mut report: impl FnMut(String)) -> Result<Page> {
    let db = database()?;
    let mut page = Page::default();
    match job {
        Job::Add(root) => {
            std::fs::create_dir_all(db.parent().unwrap())?;
            report("Reading file metadata…".into());
            let indexed = origin_index::index(&root, &db, 2, false, |stats| {
                report(format!(
                    "Indexing   ·   {} read   /   {} unchanged   /   {} failed",
                    stats.indexed, stats.skipped, stats.failed
                ));
            })?;
            report("Sampling video frames…".into());
            let sampled = sampling::run(
                &root,
                &db,
                Mode::Adaptive,
                256 * 1024 * 1024,
                false,
                |_, _| {},
            )?;
            page.note = format!(
                "{} indexed   ·   {} unchanged   ·   {} errors",
                indexed.indexed,
                indexed.skipped,
                indexed.failed + sampled.failed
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
    let key = q.trim().to_lowercase();
    page.title = if key.is_empty() {
        "All media".into()
    } else {
        format!("Files matching “{}”", q.trim())
    };
    page.filter = Some(q);
    page.offset = offset;
    origin_index::list(db, false, |row| {
        if row["state"] != "ready" {
            return Ok(());
        }
        let relative = row["relative_path"].as_str().context("Missing path")?;
        if !relative.to_lowercase().contains(&key) {
            return Ok(());
        }
        page.count += 1;
        if page.count <= offset || page.cards.len() >= PAGE {
            return Ok(());
        }
        let path = PathBuf::from(row["root"].as_str().context("Missing root")?).join(relative);
        let kind = row["metadata"]["kind"]
            .as_str()
            .unwrap_or("file")
            .to_owned();
        let mut card = Card {
            path,
            time: None,
            preview: None,
            kind,
        };
        if card.kind == "video" {
            let id = row["asset_id"].as_i64().context("Missing asset id")?;
            let mut sample = None;
            sampling::list(db, Some(id), |s| {
                if sample.is_none() && s["thumbnail_bytes"].as_u64().unwrap_or(0) > 0 {
                    sample = s["sample_id"].as_i64();
                    card.time = s["at_ms"].as_u64();
                }
                Ok(())
            })?;
            card.preview = sample.and_then(|id| cached(db, id));
        } else if card.kind == "image" {
            card.preview = photo(&card.path);
        }
        page.cards.push(card);
        Ok(())
    })
}

fn photo(path: &Path) -> Option<Handle> {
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
    Some(handle(img))
}

fn cached(db: &Path, id: i64) -> Option<Handle> {
    let bytes = sampling::thumbnail(db, id).ok()?;
    Some(handle(image::load_from_memory(&bytes).ok()?))
}

pub fn reveal(path: &Path) -> Result<()> {
    ensure!(path.is_file(), "Reconnect the drive or refresh the folder.");
    #[cfg(windows)]
    std::process::Command::new("explorer.exe")
        .arg("/select,")
        .arg(path)
        .spawn()?;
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
