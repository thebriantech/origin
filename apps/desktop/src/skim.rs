//! Video skimming uses only local JPEG samples, even for disconnected sources.
use super::*;
use iced_futures::futures::{StreamExt, channel::mpsc, stream};
use std::{path::Path, time::Duration};

pub type Frames = Vec<(u64, image::Handle)>;

pub fn frames(asset: i64, path: &Path) -> Frames {
    let Ok(db) = library::database() else {
        return vec![];
    };
    origin_index::sampling::storyboard(&db, asset, path, 12)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(at, bytes)| {
            let img = ::image::load_from_memory(&bytes).ok()?.into_rgba8();
            Some((
                at,
                image::Handle::from_rgba(img.width(), img.height(), img.into_raw()),
            ))
        })
        .collect()
}

#[derive(Default)]
pub struct Hover {
    slot: Option<usize>,
    generation: u64,
    frames: Frames,
    current: usize,
    manual: bool,
}

impl Hover {
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
    pub fn enter(&mut self, slot: usize) {
        if self.slot != Some(slot) {
            self.reset();
            self.slot = Some(slot);
        }
    }
    pub fn leave(&mut self, slot: usize) {
        if self.slot == Some(slot) {
            self.reset()
        }
    }
    pub fn show(&self, slot: usize) -> Option<&(u64, image::Handle)> {
        if self.slot != Some(slot) {
            return None;
        }
        self.frames.get(self.current)
    }
    pub fn scrub(&mut self, slot: usize, fraction: f32) {
        if self.slot == Some(slot) && self.frames.len() > 1 {
            self.manual = true;
            self.current =
                ((self.frames.len() - 1) as f32 * fraction.clamp(0., 1.)).round() as usize;
        }
    }
    pub fn ready(&mut self, generation: u64, frames: Frames) -> bool {
        if self.generation != generation || self.slot.is_none() {
            return false;
        }
        self.frames = frames;
        self.current = 0;
        self.frames.len() > 1
    }
    pub fn advance(&mut self, generation: u64) {
        if self.generation == generation && !self.manual && !self.frames.is_empty() {
            self.current = (self.current + 1) % self.frames.len();
        }
    }

    // The stream starts only when subscribed. Dropping it cancels pending
    // work before reading SQLite and stops the low-frequency preview clock.
    pub fn subscription(&self, page: &Page) -> Option<iced::Subscription<Msg>> {
        let card = page.cards.get(self.slot?)?;
        if self.manual || card.kind != "video" {
            return None;
        }
        let asset = card.asset?;
        let path = card.path.clone();
        let generation = self.generation;
        let ticks = stream::once(async move {
            let (mut send, rx) = mpsc::channel(1);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(240));
                if send.is_closed() {
                    return;
                }
                let sheet = frames(asset, &path);
                let animate = sheet.len() > 1;
                if send.try_send(Msg::Sheet(generation, sheet)).is_err() || !animate {
                    return;
                }
                loop {
                    std::thread::sleep(Duration::from_millis(520));
                    if let Err(err) = send.try_send(Msg::Advance(generation))
                        && err.is_disconnected()
                    {
                        break;
                    }
                }
            });
            rx
        })
        .flatten();
        Some(iced::Subscription::run_with_id(("skim", generation), ticks))
    }
}

#[test]
fn cancelled_and_manual_previews_ignore_late_events() {
    let sheet = || {
        (0..3)
            .map(|i| (i * 100, image::Handle::from_rgba(1, 1, vec![0; 4])))
            .collect()
    };
    let mut hover = Hover::default();
    hover.enter(0);
    let old = hover.generation;
    hover.enter(1);
    hover.leave(0);
    assert!(!hover.ready(old, sheet()));
    let current = hover.generation;
    assert!(hover.ready(current, sheet()));
    hover.advance(old);
    assert_eq!(hover.show(1).unwrap().0, 0);
    hover.advance(current);
    assert_eq!(hover.show(1).unwrap().0, 100);
    hover.scrub(1, 1.5);
    hover.advance(current);
    assert_eq!(hover.show(1).unwrap().0, 200);
    hover.leave(1);
    assert!(hover.show(1).is_none());
}
