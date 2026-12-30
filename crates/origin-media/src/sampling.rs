//! Deterministic selection on a small RGB grid, independent of source FPS.
use crate::decode::{self, Pixels};
use anyhow::{Result, ensure};
use jpeg_encoder::{ColorType, Encoder};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Fixed(u32),
    Adaptive,
}

#[derive(Debug, Serialize)]
pub struct Sample {
    pub pts_us: u64,
    pub reason: &'static str,
    pub dhash: u64,
    #[serde(skip)]
    pub jpeg: Vec<u8>,
}

const W: usize = 32;
const H: usize = 24;

struct Signature {
    cells: [[u8; 3]; W * H],
    hash: u64,
}

impl Signature {
    fn new(frame: &Pixels) -> Self {
        let mut cells = [[0; 3]; W * H];
        let (w, h) = (frame.width as usize, frame.height as usize);
        // Average each cell before differencing to suppress compression noise.
        for y in 0..H {
            let y0 = y * h / H;
            let y1 = ((y + 1) * h / H).max(y0 + 1);
            for x in 0..W {
                let x0 = x * w / W;
                let x1 = ((x + 1) * w / W).max(x0 + 1);
                let mut total = [0u32; 3];
                for row in y0..y1 {
                    for rgb in frame.rgb[(row * w + x0) * 3..(row * w + x1) * 3]
                        .as_chunks::<3>()
                        .0
                    {
                        for c in 0..3 {
                            total[c] += u32::from(rgb[c]);
                        }
                    }
                }
                cells[y * W + x] = total.map(|v| (v / ((y1 - y0) * (x1 - x0)) as u32) as u8);
            }
        }
        let mut hash = 0;
        for y in 0..8 {
            let brightness = |x: usize| {
                let [r, g, b] = cells[(3 * y + 1) * W + 1 + x * 29 / 8].map(u32::from);
                299 * r + 587 * g + 114 * b
            };
            for x in 0..8 {
                hash = hash << 1 | u64::from(brightness(x) > brightness(x + 1));
            }
        }
        Self { cells, hash }
    }

    // Global and strongest local mean absolute RGB change (0..255).
    fn change(&self, other: &Self) -> (f32, f32) {
        let mut blocks = [0u32; W * H / 4];
        for (i, (a, b)) in self.cells.iter().zip(&other.cells).enumerate() {
            let block = i / W / 2 * (W / 2) + (i % W) / 2;
            for c in 0..3 {
                blocks[block] += u32::from(a[c].abs_diff(b[c]));
            }
        }
        (
            blocks.iter().sum::<u32>() as f32 / (W * H * 3) as f32,
            *blocks.iter().max().unwrap() as f32 / 12.,
        )
    }
}

#[derive(Default)]
struct Selector {
    previous: Option<Signature>,
    kept: Option<Signature>,
    last: u64,
    next: u64,
    motion: f32,
    local: f32,
}

impl Selector {
    fn select(&mut self, frame: &Pixels, mode: Mode) -> Option<(&'static str, u64)> {
        let time = frame.us;
        if let Mode::Fixed(ms) = mode {
            if time < self.next {
                return None;
            }
            let step = u64::from(ms) * 1000;
            self.next = (time / step + 1) * step;
            return Some(("fixed", Signature::new(frame).hash));
        }
        let now = Signature::new(frame);
        let hash = now.hash;
        let reason = if let (Some(prev), Some(kept)) = (&self.previous, &self.kept) {
            let (change, peak) = now.change(prev);
            let (distance, local) = now.change(kept);
            let elapsed = time - self.last;
            let bits = (hash ^ kept.hash).count_ones();
            let cut = change >= 25. && change > self.motion * 2.2;
            // Only react to small patches when the background has settled.
            // Motion immediately following a cut often peaks in several tiles.
            let patch = self.motion < 2. && peak >= 55. && peak > self.local * 2. && change < 12.;
            self.motion = self.motion * 0.85 + change * 0.15;
            self.local = self.local * 0.85 + peak * 0.15;
            // A flat blue frame and a flat red frame have identical dHashes.
            // Only suppress matches that are close in color and detail too.
            if elapsed == 0 || (bits <= 3 && distance < 3. && local < 20.) {
                None
            } else if cut {
                Some("cut")
            } else if patch && local >= 40. {
                Some("local")
            } else if elapsed >= 350_000 && (self.motion >= 4. || distance >= 18.) {
                Some("motion")
            } else if elapsed >= 1_000_000 {
                Some("interval")
            } else {
                None
            }
        } else {
            Some("first")
        };
        if reason.is_some() {
            self.last = time;
            self.kept = Some(Signature {
                cells: now.cells,
                hash,
            });
        }
        self.previous = Some(now);
        reason.map(|r| (r, hash))
    }
}

/// Emit selected JPEGs immediately. Returns the number of frames decoded.
pub fn sample(path: &Path, mode: Mode, mut emit: impl FnMut(Sample) -> Result<()>) -> Result<u64> {
    ensure!(!matches!(mode, Mode::Fixed(0)), "interval must be positive");
    let mut selector = Selector::default();
    decode::decode(path, |frame| {
        if let Some((reason, dhash)) = selector.select(frame, mode) {
            let mut jpeg = Vec::new();
            Encoder::new(&mut jpeg, 82).encode(
                &frame.rgb,
                frame.width,
                frame.height,
                ColorType::Rgb,
            )?;
            emit(Sample {
                pts_us: frame.us,
                reason,
                dhash,
                jpeg,
            })?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_repeats_fall_away_but_color_cuts_survive_hash_collisions() {
        let mut s = Selector::default();
        let mut f = Pixels {
            us: 0,
            width: 32,
            height: 24,
            rgb: [255, 0, 0].repeat(32 * 24),
        };
        assert_eq!(s.select(&f, Mode::Adaptive), Some(("first", 0)));
        f.us = 4_000_000;
        assert_eq!(s.select(&f, Mode::Adaptive), None);
        f.rgb = [0, 0, 255].repeat(32 * 24);
        f.us += 40_000;
        assert_eq!(s.select(&f, Mode::Adaptive), Some(("cut", 0)));
        f.rgb = [255, 0, 0].repeat(32 * 24);
        f.us += 40_000;
        assert_eq!(s.select(&f, Mode::Adaptive), Some(("cut", 0)));
    }

    #[test]
    fn suppress_local_burst_after_a_cut_but_keep_another_hard_cut() {
        let mut s = Selector::default();
        let mut f = Pixels {
            us: 0,
            width: 32,
            height: 24,
            rgb: vec![0; 32 * 24 * 3],
        };
        s.select(&f, Mode::Adaptive);
        f.us = 40_000;
        f.rgb.fill(80);
        assert_eq!(s.select(&f, Mode::Adaptive).unwrap().0, "cut");
        f.us += 40_000;
        f.rgb[..6].fill(255);
        assert!(s.select(&f, Mode::Adaptive).is_none());
        f.us += 40_000;
        f.rgb.fill(255);
        assert_eq!(s.select(&f, Mode::Adaptive).unwrap().0, "cut");
    }

    #[test]
    fn small_region_change_triggers_before_interval() {
        let mut s = Selector::default();
        let mut f = Pixels {
            us: 0,
            width: 32,
            height: 24,
            rgb: vec![0; 32 * 24 * 3],
        };
        s.select(&f, Mode::Adaptive);
        f.us = 80_000;
        f.rgb[..6].fill(255);
        assert_eq!(s.select(&f, Mode::Adaptive).unwrap().0, "local");
    }
}
