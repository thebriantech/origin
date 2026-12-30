use super::*;
use anyhow::{Context, Result, ensure};
use iced::widget::column;
use origin_media::Kind;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct Preview {
    frame: image::Handle,
    end: u64,
    at: u64,
}

fn decode(path: &Path, at: u64) -> Result<Preview> {
    ensure!(path.is_file(), "Reconnect the drive or refresh the source.");
    if origin_media::kind(path) == Some(Kind::Image) {
        let img = library::oriented(path).context("Cannot decode this image")?;
        return Ok(Preview {
            frame: large(img),
            end: 0,
            at: 0,
        });
    }
    let src = origin_media::probe(path)?;
    let end = src.duration_ms.unwrap_or_default().max(0) as u64;
    let at = at.min(end.saturating_sub(1));
    if src.kind == Kind::Audio {
        let pcm = origin_media::audio::excerpt(path, at)?;
        let peaks = pcm
            .chunks(pcm.len().div_ceil(256).max(1))
            .map(|part| (part.iter().fold(0f32, |m, s| m.max(s.abs())) * 255.) as u8)
            .collect::<Vec<_>>();
        return Ok(Preview {
            frame: library::waveform(&peaks).context("No audio at this position")?,
            end,
            at,
        });
    }
    let f = origin_media::viewer_frame(&src, at)
        .or_else(|_| origin_media::viewer_frame(&src, at.saturating_sub(250)))?;
    Ok(Preview {
        frame: large(::image::load_from_memory(&f.png)?),
        end,
        at: f.at_ms,
    })
}

fn large(img: ::image::DynamicImage) -> image::Handle {
    let img = if img.width() > 1920 || img.height() > 1080 {
        img.thumbnail(1920, 1080)
    } else {
        img
    }
    .into_rgba8();
    image::Handle::from_rgba(img.width(), img.height(), img.into_raw())
}

#[derive(Debug, Clone, Default)]
pub struct Clip {
    frames: skim::Frames,
}

impl Clip {
    fn load(asset: Option<i64>, path: &Path) -> Self {
        let frames = if let Some(id) = asset
            && origin_media::kind(path) == Some(Kind::Video)
        {
            skim::frames(id, path)
        } else {
            vec![]
        };
        Self { frames }
    }

    fn nearest(&self, ms: u64) -> Option<&(u64, image::Handle)> {
        self.frames.iter().min_by_key(|(at, _)| at.abs_diff(ms))
    }

    fn strip(&self, ms: u64, width: f32, p: Palette) -> Element<'_, Msg> {
        let mut row = Row::new().spacing(7);
        let count = self
            .frames
            .len()
            .min((width / 108.).floor().max(2.) as usize);
        let positions: Vec<_> = (0..count)
            .map(|i| i * (self.frames.len() - 1) / count.saturating_sub(1).max(1))
            .collect();
        let selected = positions
            .iter()
            .min_by_key(|&&i| self.frames[i].0.abs_diff(ms))
            .copied();
        for i in positions {
            let (time, handle) = &self.frames[i];
            let active = selected == Some(i);
            let frame = column![
                image(handle.clone())
                    .content_fit(iced::ContentFit::Contain)
                    .width(Fill)
                    .height(54),
                text(clock(*time))
                    .size(12)
                    .color(if active { p.accent } else { p.dim })
            ]
            .align_x(Alignment::Center)
            .spacing(4);
            row = row.push(
                button(frame)
                    .width(Fill)
                    .padding(4)
                    .on_press(Msg::Jump(*time))
                    .style(move |_, s| {
                        let mut style = style(p, false, s);
                        if active {
                            style.background = Some(p.selected.into());
                            style.border = border::rounded(7).width(1.5).color(p.accent);
                        }
                        style
                    }),
            );
        }
        row.into()
    }
}

pub struct Viewer {
    origin: u64,
    clip: Option<Clip>,
    dragging: bool,
    queued: bool,
    path: PathBuf,
    cursor: u64,
    end: u64,
    pending: bool,
    frame: Option<image::Handle>,
    error: Option<String>,
}

impl App {
    pub fn inspect(&mut self, path: PathBuf, at: u64) -> Task<Msg> {
        self.viewer = Some(Viewer {
            path,
            origin: at,
            clip: None,
            dragging: false,
            queued: false,
            cursor: at,
            end: 0,
            pending: false,
            frame: None,
            error: None,
        });
        self.seek()
    }
    pub fn scrub(&mut self, at: u64) {
        if let Some(v) = &mut self.viewer {
            v.dragging = true;
            v.cursor = if v.end > 0 {
                at.min(v.end.saturating_sub(1))
            } else {
                at
            };
        }
    }
    pub fn seek(&mut self) -> Task<Msg> {
        let Some(v) = &mut self.viewer else {
            return Task::none();
        };
        v.dragging = false;
        if v.pending {
            v.queued = true;
            return Task::none();
        }
        v.queued = false;
        v.pending = true;
        v.error = None;
        self.preview_id += 1;
        let id = self.preview_id;
        let path = v.path.clone();
        let at = v.cursor;
        let initial = v.clip.is_none();
        let asset = self
            .page
            .cards
            .iter()
            .find(|card| card.path == path)
            .and_then(|card| card.asset);
        Task::perform(
            async move {
                let clip = initial.then(|| Clip::load(asset, &path));
                (clip, decode(&path, at).map_err(|e| format!("{e:#}")))
            },
            move |(clip, result)| Msg::Decoded(id, clip, result),
        )
    }
    pub fn decoded(
        &mut self,
        id: u64,
        clip: Option<Clip>,
        result: Result<Preview, String>,
    ) -> Task<Msg> {
        if id != self.preview_id {
            return Task::none();
        }
        if let Some(v) = &mut self.viewer {
            v.pending = false;
            if let Some(clip) = clip {
                v.clip = Some(clip)
            }
            if v.queued && !v.dragging {
                return self.seek();
            }
            if v.dragging {
                return Task::none();
            }
            match result {
                Ok(p) => {
                    v.cursor = p.at;
                    v.frame = Some(p.frame);
                    v.end = p.end;
                }
                Err(e) => {
                    v.error = Some(e);
                    v.frame = None;
                }
            }
            #[cfg(feature = "ui-smoke")]
            if std::env::var_os("ORIGIN_SNAPSHOT").is_some() {
                if std::env::var_os("ORIGIN_TEST_SCRUB").is_some()
                    && v.cursor == v.origin
                    && v.end > 1
                {
                    let target = v.end / 3;
                    self.scrub(target);
                }
                self.snapshot_pending = true;
            }
        }
        Task::none()
    }
}

impl Viewer {
    pub fn view<'a>(&'a self, app: &'a App) -> Element<'a, Msg> {
        let p = app.appearance.palette();
        let title = self.path.file_name().unwrap_or_default().to_string_lossy();
        let path = library::display_path(&self.path);
        let header = row![
            app.action("Back", Msg::Back, false),
            text(short(&title, 47)).size(19),
            horizontal_space(),
            app.theme_switch(),
            app.action("Copy path", Msg::Copy(path.clone()), false),
            app.action("Show file", Msg::Show(self.path.clone()), false)
        ]
        .align_y(Alignment::Center)
        .spacing(12);
        let nearest = self.clip.as_ref().and_then(|c| c.nearest(self.cursor));
        let cached = nearest.filter(|_| self.dragging || self.pending || self.error.is_some());
        let content: Element<'_, Msg> = if let Some((_, h)) = cached {
            image(h.clone())
                .width(Fill)
                .height(Fill)
                .content_fit(iced::ContentFit::Contain)
                .into()
        } else if let Some(err) = &self.error {
            text(short(err, 140)).into()
        } else if let Some(h) = &self.frame {
            image(h.clone())
                .content_fit(iced::ContentFit::Contain)
                .width(Fill)
                .height(Fill)
                .into()
        } else {
            text("Loading preview…").color(p.dim).into()
        };
        let mut body = column![
            header,
            text(short(&path, 103)).size(13).color(p.dim),
            container(content)
                .center_x(Fill)
                .center_y(Fill)
                .style(move |_| skin(p.panel))
        ]
        .spacing(15);
        if let Some(clip) = &self.clip
            && !clip.frames.is_empty()
        {
            body = body.push(clip.strip(self.cursor, app.width - 48., p));
        }
        if self.end > 1 {
            let timeline =
                iced::widget::slider(0.0..=(self.end - 1) as f64, self.cursor as f64, |v| {
                    Msg::Scrub(v as u64)
                })
                .on_release(Msg::Seek);
            let play = button(text("Play 10 s"))
                .padding([10, 15])
                .style(move |_, s| style(p, true, s))
                .on_press_maybe(
                    (!app.playing && !self.pending)
                        .then(|| Msg::Play(self.path.clone(), self.cursor)),
                );
            body = body.push(
                row![
                    play,
                    text(clock(self.cursor)),
                    timeline,
                    text(clock(self.end)),
                    app.action(
                        if self.origin == 0 {
                            "Start"
                        } else {
                            "Return to match"
                        },
                        Msg::Jump(self.origin),
                        false
                    )
                ]
                .align_y(Alignment::Center)
                .spacing(16),
            );
        }
        let hint;
        let note = if let Some((ms, _)) = cached {
            hint = format!(
                "Cached scene at {}   ·   {}",
                clock(*ms),
                if self.error.is_some() {
                    "Original unavailable. Reconnect the drive or refresh the folder."
                } else if self.pending {
                    "Loading original…"
                } else {
                    "Release to inspect the selected time."
                }
            );
            &hint
        } else if self.pending {
            "Loading preview…"
        } else if app.playing || app.message != app.page.note {
            &app.message
        } else if origin_media::kind(&self.path) == Some(Kind::Audio) {
            "Waveform from the selected time · up to 10 seconds"
        } else if self.end > 0 {
            "Drag the timeline to inspect a frame. Playback includes up to 400 ms of lead-in."
        } else {
            ""
        };
        container(body.push(text(short(note, 108)).color(p.dim).size(14)))
            .padding(24)
            .width(Fill)
            .height(Fill)
            .style(move |_| skin(p.bg))
            .into()
    }
}

#[test]
fn inspect_still_and_missing_source() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.png");
    assert!(decode(&file, 0).is_err());
    ::image::RgbImage::new(640, 360).save(&file).unwrap();
    let p = decode(&file, 0).unwrap();
    assert_eq!((p.at, p.end), (0, 0));
}
#[test]
fn scrub_preview_uses_real_timestamps_and_handles_sparse_cache() {
    let mut clip = Clip::default();
    assert!(clip.nearest(500).is_none());
    clip.frames = [50, 80, 2500]
        .into_iter()
        .map(|at| (at, image::Handle::from_rgba(1, 1, vec![0; 4])))
        .collect();
    assert_eq!(clip.nearest(0).unwrap().0, 50);
    assert_eq!(clip.nearest(140).unwrap().0, 80);
    assert_eq!(clip.nearest(2400).unwrap().0, 2500);
    assert_eq!(clip.nearest(u64::MAX).unwrap().0, 2500);
}
