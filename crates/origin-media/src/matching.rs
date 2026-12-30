//! Geometric screenshot check for an axis-aligned crop and uniform resize.
//! Pixel agreement is evidence for a region, not proof of authorship.
use crate::decode;
use anyhow::{Result, ensure};
use image::{DynamicImage, ImageDecoder, ImageReader, imageops::FilterType};
use serde::Serialize;
use std::path::Path;

const GRID: usize = 24;
const COARSE: usize = 6;
type Color = [i32; 3];

fn read(path: &Path) -> Result<Integral> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut img = DynamicImage::from_decoder(decoder)?;
    img.apply_orientation(orientation);
    let rgb = img.resize(224, 224, FilterType::Triangle).into_rgb8();
    Ok(Integral::new(
        rgb.width() as usize,
        rgb.height() as usize,
        &rgb,
    ))
}

#[derive(Copy, Clone)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

// Summed-area tables allow patch comparisons at multiple scales without
// materializing resized crops. Both inputs are bounded to 224 pixels per side.
struct Integral {
    w: usize,
    h: usize,
    sums: Vec<Color>,
}

impl Integral {
    fn new(w: usize, h: usize, rgb: &[u8]) -> Self {
        let stride = w + 1;
        let mut sums = vec![[0; 3]; stride * (h + 1)];
        for (y, row) in rgb.chunks_exact(3 * w).enumerate() {
            let mut running = [0; 3];
            for (x, p) in row.as_chunks::<3>().0.iter().enumerate() {
                let i = (y + 1) * stride + x + 1;
                for c in 0..3 {
                    running[c] += i32::from(p[c]);
                    sums[i][c] = running[c] + sums[i - stride][c];
                }
            }
        }
        Self { w, h, sums }
    }

    fn full(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.w,
            h: self.h,
        }
    }

    fn patch(&self, r: Rect, x: usize, y: usize, n: usize) -> Color {
        let x0 = r.x + x * r.w / n;
        let x1 = r.x + (x + 1) * r.w / n;
        let y0 = r.y + y * r.h / n;
        let y1 = r.y + (y + 1) * r.h / n;
        let area = ((x1 - x0) * (y1 - y0)) as i32;
        let at = |x: usize, y: usize| self.sums[y * (self.w + 1) + x];
        let (a, b, c, d) = (at(x0, y0), at(x0, y1), at(x1, y0), at(x1, y1));
        std::array::from_fn(|i| (a[i] + d[i] - b[i] - c[i]) / area)
    }

    fn grid(&self, r: Rect, n: usize) -> Vec<Color> {
        (0..n * n).map(|i| self.patch(r, i % n, i / n, n)).collect()
    }
}

fn distance(a: Color, b: Color) -> u32 {
    (a[0].abs_diff(b[0]) + a[1].abs_diff(b[1]) + a[2].abs_diff(b[2])) / 3
}

pub struct Reference {
    aspect: f32,
    coarse: Vec<Color>,
    fine: Vec<Color>,
    textured: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Evidence {
    /// Mean absolute patch error, clipped per cell to limit overlay effects.
    pub error: f32,
    pub inlier_fraction: f32,
    /// Normalized x, y, width and height in display orientation.
    pub region: [f32; 4],
    pub pts_us: Option<u64>,
    pub time_ambiguous: bool,
}

impl Evidence {
    pub fn supported(&self) -> bool {
        self.error <= 15. && self.inlier_fraction >= 0.75
    }
}

impl Reference {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self::from_image(&read(path)?))
    }

    fn from_image(img: &Integral) -> Self {
        let aspect = img.w as f32 / img.h as f32;
        if img.w.min(img.h) < GRID {
            return Self {
                aspect,
                coarse: vec![],
                fine: vec![],
                textured: false,
            };
        }
        let fine = img.grid(img.full(), GRID);
        // Require local structure in at least three quadrants. A flat color,
        // a letterbox edge or a lone corner logo is weak evidence.
        let mut edges = [0; 4];
        for y in 1..GRID {
            for x in 1..GRID {
                let i = y * GRID + x;
                if distance(fine[i], fine[i - 1]).max(distance(fine[i], fine[i - GRID])) > 15 {
                    edges[2 * y / GRID * 2 + 2 * x / GRID] += 1;
                }
            }
        }
        Self {
            aspect,
            coarse: img.grid(img.full(), COARSE),
            fine,
            textured: edges.iter().filter(|&&n| n >= 12).count() >= 3,
        }
    }

    pub fn textured(&self) -> bool {
        self.textured
    }

    fn compare(&self, img: &Integral, pts_us: Option<u64>) -> Option<Evidence> {
        if !self.textured || img.w.min(img.h) < GRID {
            return None;
        }
        let max_w = (img.h as f32 * self.aspect).min(img.w as f32);
        let max_h = max_w / self.aspect;
        let mut best = None;
        let mut cost = u32::MAX;
        // Fit a scaled template at a grid of translations. Include both
        // borders and the center, then refine translation and scale locally.
        for scale in (9..=20).rev() {
            let w = (max_w * scale as f32 / 20.).round() as usize;
            let h = (max_h * scale as f32 / 20.).round() as usize;
            if w.min(h) < GRID {
                break;
            }
            let dx = img.w - w;
            let dy = img.h - h;
            let nx = 2 * dx.div_ceil(2 * (w / 6).max(1));
            let ny = 2 * dy.div_ceil(2 * (h / 6).max(1));
            for j in 0..=ny {
                for i in 0..=nx {
                    let r = Rect {
                        x: dx * i / nx.max(1),
                        y: dy * j / ny.max(1),
                        w,
                        h,
                    };
                    let mut total = 0;
                    for (k, &v) in self.coarse.iter().enumerate() {
                        total += distance(v, img.patch(r, k % COARSE, k / COARSE, COARSE)).min(80);
                        if total >= cost {
                            break;
                        }
                    }
                    if total < cost {
                        best = Some(r);
                        cost = total;
                    }
                }
            }
        }
        let mut r = best?;
        let mut error = self.loss(img, r, u32::MAX);
        for step in [8, 4, 2, 1] {
            let base = r;
            for dw in [-step, 0, step] {
                let w = base.w.saturating_add_signed(dw);
                let h = (w as f32 / self.aspect).round() as usize;
                if w.min(h) < GRID || w > img.w || h > img.h {
                    continue;
                }
                for dy in [-step, 0, step] {
                    for dx in [-step, 0, step] {
                        let x = base.x.saturating_add_signed(dx - dw / 2).min(img.w - w);
                        let y = base
                            .y
                            .saturating_add_signed(dy + (base.h as isize - h as isize) / 2)
                            .min(img.h - h);
                        let candidate = Rect { x, y, w, h };
                        let value = self.loss(img, candidate, error);
                        if value < error {
                            r = candidate;
                            error = value;
                        }
                    }
                }
            }
        }
        let n = (GRID * GRID) as f32;
        let inliers = img
            .grid(r, GRID)
            .into_iter()
            .zip(&self.fine)
            .filter(|&(a, &b)| distance(a, b) <= 20)
            .count();
        Some(Evidence {
            error: error as f32 / n,
            inlier_fraction: inliers as f32 / n,
            region: [
                r.x as f32 / img.w as f32,
                r.y as f32 / img.h as f32,
                r.w as f32 / img.w as f32,
                r.h as f32 / img.h as f32,
            ],
            pts_us,
            time_ambiguous: false,
        })
    }

    fn loss(&self, img: &Integral, r: Rect, stop: u32) -> u32 {
        let mut sum = 0;
        for (i, &v) in self.fine.iter().enumerate() {
            sum += distance(v, img.patch(r, i % GRID, i / GRID, GRID)).min(80);
            if sum >= stop {
                break;
            }
        }
        sum
    }

    pub fn inspect(&self, path: &Path, center_us: Option<u64>) -> Result<Option<Evidence>> {
        ensure!(self.textured, "not enough detail in reference");
        let Some(center) = center_us else {
            return Ok(self.compare(&read(path)?, None));
        };
        let mut matches = Vec::new();
        decode::window(path, center, |frame| {
            let img = Integral::new(frame.width.into(), frame.height.into(), &frame.rgb);
            if let Some(hit) = self.compare(&img, Some(frame.us)) {
                matches.push(hit);
            }
            Ok(())
        })?;
        Ok(select_time(&matches))
    }
}

fn select_time(frames: &[Evidence]) -> Option<Evidence> {
    let mut best = frames
        .iter()
        .min_by(|a, b| a.error.total_cmp(&b.error))?
        .clone();
    // Tiny decoder differences can put the minimum in the middle of a
    // plateau. Measure the span of all near-ties in presentation order.
    let mut ties = frames
        .iter()
        .filter(|m| m.supported() && m.error <= best.error + 0.5)
        .filter_map(|m| m.pts_us);
    if let (Some(first), Some(last)) = (ties.next(), ties.next_back()) {
        best.time_ambiguous = last.abs_diff(first) > 500_000;
    }
    Some(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locate_off_center_crop_and_reject_unrelated_image() {
        let pattern = |seed: u32| {
            image::RgbImage::from_fn(200, 150, |x, y| {
                let v = ((x / 12 + 37 * (y / 12)) ^ seed).wrapping_mul(2654435761);
                image::Rgb([(v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8])
            })
        };
        let original = pattern(13);
        let crop = image::imageops::crop_imm(&original, 20, 40, 150, 100).to_image();
        let reference = Reference::from_image(&Integral::new(150, 100, &crop));
        let evidence = reference
            .compare(&Integral::new(200, 150, &original), None)
            .unwrap();
        assert!(evidence.supported(), "{evidence:?}");
        for (a, b) in evidence
            .region
            .into_iter()
            .zip([0.1, 40. / 150., 0.75, 100. / 150.])
        {
            assert!((a - b).abs() < 0.03, "{evidence:?}");
        }
        assert!(
            !reference
                .compare(&Integral::new(200, 150, &pattern(123)), None)
                .unwrap()
                .supported()
        );
    }

    #[test]
    fn blank_and_tiny_queries_abstain() {
        for side in [12, 80] {
            assert!(
                !Reference::from_image(&Integral::new(side, side, &vec![128; side * side * 3]))
                    .textured()
            );
        }
    }

    #[test]
    fn repeated_scene_has_no_unique_time() {
        let frame = |t, error| Evidence {
            error,
            inlier_fraction: 1.,
            region: [0., 0., 1., 1.],
            pts_us: Some(t),
            time_ambiguous: false,
        };
        let single =
            select_time(&[frame(100, 3.), frame(300_000, 2.9), frame(900_000, 12.)]).unwrap();
        assert_eq!(single.pts_us, Some(300_000));
        assert!(!single.time_ambiguous);
        let plateau =
            select_time(&[frame(0, 2.1), frame(400_000, 2.), frame(900_000, 2.1)]).unwrap();
        assert!(plateau.time_ambiguous);
        assert!(
            select_time(&[frame(0, 2.), frame(900_000, 2.1)])
                .unwrap()
                .time_ambiguous
        );
    }
}
