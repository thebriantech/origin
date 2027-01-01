#[path = "transport.rs"]
mod transport;
#[path = "video_controls.rs"]
mod video_controls;
use super::*;
use crate::details::Details;
use anyhow::{Context, Result, ensure};
use iced::widget::column;
use origin_media::Kind;
use std::{path::Path, sync::Arc};
pub(crate) use transport::{Action, shortcut};

#[derive(Debug, Clone)]
pub struct Preview {
    frame: image::Handle,
    end: u64,
    at: u64,
}

fn decode(path: &Path, at: u64, source: Option<&origin_media::Source>) -> Result<Preview> {
    ensure!(path.is_file(), "Reconnect the drive or refresh the source.");
    if origin_media::kind(path) == Some(Kind::Image) {
        let img = library::oriented(path).context("Cannot decode this image")?;
        return Ok(Preview {
            frame: large(img),
            end: 0,
            at: 0,
        });
    }
    let src = source.context("Cannot read media streams. Reconnect or refresh the source.")?;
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
    let f = origin_media::viewer_frame(src, at)
        .or_else(|_| origin_media::viewer_frame(src, at.saturating_sub(250)))?;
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
    source: Option<Arc<origin_media::Source>>,
    details: Details,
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
        let source = if origin_media::kind(path) == Some(Kind::Image) {
            None
        } else {
            origin_media::probe(path).ok().map(Arc::new)
        };
        let details = asset
            .and_then(|id| Details::indexed(&library::database().ok()?, id, path))
            .unwrap_or_else(|| Details::live(path, source.as_deref()));
        Self {
            frames,
            source,
            details,
        }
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
        let mut positions: Vec<_> = (0..count)
            .map(|i| i * (self.frames.len() - 1) / count.saturating_sub(1).max(1))
            .collect();
        let selected = self
            .frames
            .iter()
            .enumerate()
            .min_by_key(|(_, frame)| frame.0.abs_diff(ms))
            .map(|(i, _)| i);
        if let Some(index) = selected
            && let Err(right) = positions.binary_search(&index)
        {
            // Retain the exact scene shown on the canvas even in a narrow window.
            let left = right - 1;
            let replace = if index - positions[left] < positions[right] - index {
                left
            } else {
                right
            };
            positions[replace] = index;
        }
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
    pub(crate) autoplay: bool,
    player: Option<origin_player::Player>,
    paused: bool,
    ended: bool,
    muted: bool,
    fullscreen: bool,
    pointer_activity: Option<std::time::Instant>,
    playback_error: Option<String>,
    origin: u64,
    details_open: bool,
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
            autoplay: false,
            player: None,
            paused: true,
            ended: false,
            muted: false,
            fullscreen: false,
            pointer_activity: None,
            playback_error: None,
            path,
            origin: at,
            details_open: true,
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
            if !v.dragging
                && !v.paused
                && let Some(player) = &v.player
            {
                player.send(origin_player::Control::Pause(true));
            }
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
        if let Some(player) = &v.player {
            v.ended = false;
            player.send(origin_player::Control::Seek(v.cursor));
            player.send(origin_player::Control::Pause(v.paused));
            return Task::none();
        }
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
        let source = v.clip.as_ref().and_then(|c| c.source.clone());
        // Retry probing if an offline source has reconnected.
        let initial =
            v.clip.is_none() || source.is_none() && origin_media::kind(&path) != Some(Kind::Image);
        let asset = self
            .page
            .cards
            .iter()
            .find(|card| card.path == path)
            .and_then(|card| card.asset);
        Task::perform(
            async move {
                let clip = initial.then(|| Clip::load(asset, &path));
                let src = clip
                    .as_ref()
                    .and_then(|c| c.source.as_deref())
                    .or(source.as_deref());
                let result = decode(&path, at, src).map_err(|e| format!("{e:#}"));
                (clip, result)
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
            #[cfg(feature = "ui-smoke")]
            let first = v.clip.is_none();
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
            if std::mem::take(&mut v.autoplay)
                && let Some(source) = v.clip.as_ref().and_then(|c| c.source.as_ref())
            {
                v.end = source.duration_ms.unwrap_or_default().max(0) as u64;
                v.cursor = if v.end > 0 {
                    v.origin.min(v.end - 1)
                } else {
                    v.origin
                };
                return self.transport(Action::Toggle);
            }
            #[cfg(feature = "ui-smoke")]
            if std::env::var_os("ORIGIN_SNAPSHOT").is_some() {
                if first && std::env::var_os("ORIGIN_TEST_JUMP").is_some() && v.end > 1 {
                    let target = v.end / 3;
                    return self.update(Msg::Jump(target));
                }
                if std::env::var_os("ORIGIN_TEST_SCRUB").is_some() && v.end > 1 {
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
    pub fn toggle_details(&mut self) {
        self.details_open = !self.details_open;
    }
    pub fn view<'a>(&'a self, app: &'a App) -> Element<'a, Msg> {
        let p = app.appearance.palette();
        let title = self.path.file_name().unwrap_or_default().to_string_lossy();
        let path = library::display_path(&self.path);
        let header = row![
            app.action("Back", Msg::Back, false),
            text(short(&title, if app.width < 1080. { 26 } else { 42 }))
                .font(gallery::bold())
                .size(18),
            horizontal_space(),
            app.theme_switch(),
            app.action(
                if self.details_open {
                    "Hide details"
                } else {
                    "File details"
                },
                Msg::ToggleDetails,
                false
            ),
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
        let surface = if origin_media::kind(&self.path) == Some(Kind::Audio) {
            iced::color!(0x1c1e27)
        } else {
            p.panel
        };
        let canvas = container(content)
            .center_x(Fill)
            .center_y(Fill)
            .style(move |_| skin(surface));
        let canvas: Element<'_, Msg> = if self
            .clip
            .as_ref()
            .and_then(|clip| clip.source.as_ref())
            .is_some_and(|source| source.kind == Kind::Video)
        {
            video_controls::surface(
                canvas.into(),
                self.pointer_activity,
                self.paused,
                self.end > 1,
            )
        } else {
            canvas.into()
        };
        let mut stage = row![canvas].spacing(16).height(Fill);
        if !self.fullscreen
            && self.details_open
            && let Some(clip) = &self.clip
        {
            stage = stage.push(clip.details.panel(
                &self.path,
                p,
                if app.width < 1080. { 258. } else { 294. },
            ));
        }
        let mut body = if self.fullscreen {
            column![stage]
        } else {
            column![header, stage]
        }
        .spacing(15);
        if !self.fullscreen
            && let Some(clip) = &self.clip
            && !clip.frames.is_empty()
        {
            body = body.push(clip.strip(self.cursor, app.width - 48., p));
        }
        let slider_style = move |theme: &iced::Theme, status| {
            let mut style = iced::widget::slider::default(theme, status);
            style.rail.backgrounds = (p.accent.into(), p.edge.into());
            style.handle.background = p.accent.into();
            style
        };
        if self.end > 1 {
            let timeline =
                iced::widget::slider(0.0..=(self.end - 1) as f64, self.cursor as f64, |v| {
                    Msg::Scrub(v as u64)
                })
                .on_release(Msg::Seek)
                .style(slider_style);
            body = body.push(timeline);
        }
        if self.clip.as_ref().is_some_and(|c| c.source.is_some()) {
            let label = if self.ended {
                "Replay"
            } else if self.paused {
                "Play"
            } else {
                "Pause"
            };
            let volume = if self.muted { 0 } else { app.volume };
            let mut controls = row![
                if app.manager.available(Tool::Playback) {
                    app.action(label, Msg::Transport(Action::Toggle), true)
                } else {
                    row![
                        app.action(
                            "Set up playback",
                            Feature::Worker(Tool::Playback).message(),
                            false
                        ),
                        Feature::Worker(Tool::Playback).badge(p)
                    ]
                    .spacing(5)
                    .align_y(Alignment::Center)
                    .into()
                },
                text(format!("{}  /  {}", clock(self.cursor), clock(self.end))).size(14),
                app.action(
                    if self.origin == 0 {
                        "Start"
                    } else {
                        "Return to match"
                    },
                    Msg::Jump(self.origin),
                    false
                ),
                horizontal_space(),
                app.action(
                    if volume == 0 { "Unmute" } else { "Mute" },
                    Msg::Transport(Action::Mute),
                    false
                ),
                iced::widget::slider(0..=100, volume, |n| Msg::Transport(Action::Volume(n)))
                    .width(85)
                    .style(slider_style),
            ]
            .align_y(Alignment::Center)
            .spacing(12);
            if origin_media::kind(&self.path) == Some(Kind::Video) {
                controls = controls.push(app.action(
                    if self.fullscreen {
                        "Exit fullscreen"
                    } else {
                        "Fullscreen"
                    },
                    Msg::Transport(Action::Fullscreen),
                    false,
                ));
            }
            body = body.push(controls);
        }
        if let Some(error) = self.playback_error.as_ref().or_else(|| {
            self.error.as_ref().filter(|_| {
                self.path.is_absolute()
                    && matches!(
                        origin_media::kind(&self.path),
                        Some(Kind::Video | Kind::Audio)
                    )
            })
        }) {
            body = body.push(
                row![
                    text(short(error, 80)).width(Fill),
                    app.action(
                        "Open in system player",
                        Msg::Transport(Action::OpenExternal),
                        false
                    )
                ]
                .align_y(Alignment::Center),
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
        } else if app.message != app.page.note {
            &app.message
        } else if origin_media::kind(&self.path) == Some(Kind::Audio) {
            "Waveform shows an excerpt   ·   Space to play or pause   ·   Left / Right to seek 5 s"
        } else if self.end > 0 {
            "Space  Play / pause    ·    Left / Right  Seek 5 s    ·    M  Mute    ·    F  Fullscreen    ·    Esc  Back"
        } else {
            ""
        };
        if !self.fullscreen && !note.is_empty() {
            body = body.push(text(short(note, 108)).color(p.dim).size(14));
        }
        container(body)
            .padding(if self.fullscreen { 12 } else { 24 })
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
    assert!(decode(&file, 0, None).is_err());
    ::image::RgbImage::new(640, 360).save(&file).unwrap();
    let p = decode(&file, 0, None).unwrap();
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
