//! Monochrome line icons drawn once at 3x resolution with Iced's raster backend.
use iced::widget::image::{self, Handle};
use std::{cell::RefCell, collections::HashMap};
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum Icon {
    Sun,
    Moon,
    Grid,
    Video,
    Photo,
    Audio,
    Folder,
    Import,
    Options,
    Refresh,
    Remove,
    Copy,
    Search,
    #[cfg(windows)]
    Paste,
    Scene,
    Words,
    Play,
    PlaySolid,
    Pause,
    Rewind,
    Forward,
    Locate,
    Previous,
    Next,
}

impl Icon {
    fn render(self, active: bool, light: bool) -> Handle {
        use Icon::*;
        let mut path = PathBuilder::new();
        let lines: &[&[u8]] = match self {
            Sun => {
                path.push_circle(12., 12., 4.);
                &[
                    &[12, 1, 12, 4],
                    &[12, 20, 12, 23],
                    &[1, 12, 4, 12],
                    &[20, 12, 23, 12],
                    &[4, 4, 6, 6],
                    &[18, 18, 20, 20],
                    &[4, 20, 6, 18],
                    &[18, 6, 20, 4],
                ]
            }
            Moon => {
                path.move_to(10., 2.);
                path.cubic_to(0., 5., 1., 21., 13., 21.);
                path.cubic_to(17., 21., 20., 18., 22., 14.);
                path.cubic_to(14., 17., 7., 10., 10., 2.);
                &[]
            }
            Grid => &[
                &[3, 3, 10, 3, 10, 10, 3, 10, 3, 3],
                &[14, 3, 21, 3, 21, 10, 14, 10, 14, 3],
                &[3, 14, 10, 14, 10, 21, 3, 21, 3, 14],
                &[14, 14, 21, 14, 21, 21, 14, 21, 14, 14],
            ],
            Video => &[
                &[2, 6, 15, 6, 15, 18, 2, 18, 2, 6],
                &[15, 10, 22, 6, 22, 18, 15, 14],
            ],
            Photo => {
                path.push_circle(8., 8., 1.5);
                &[
                    &[3, 3, 21, 3, 21, 21, 3, 21, 3, 3],
                    &[3, 17, 8, 12, 11, 15, 16, 10, 21, 15],
                ]
            }
            Audio => &[
                &[2, 11, 2, 13],
                &[6, 7, 6, 17],
                &[10, 3, 10, 21],
                &[14, 9, 14, 15],
                &[18, 6, 18, 18],
                &[22, 10, 22, 14],
            ],
            Folder => &[&[2, 5, 9, 5, 12, 8, 22, 8, 22, 20, 2, 20, 2, 5]],
            Import => &[
                &[2, 5, 9, 5, 12, 8, 22, 8, 22, 20, 2, 20, 2, 5],
                &[9, 14, 15, 14],
                &[12, 11, 12, 17],
            ],
            Options => {
                path.push_circle(8., 7., 2.5);
                path.push_circle(16., 17., 2.5);
                &[
                    &[2, 7, 5, 7],
                    &[11, 7, 22, 7],
                    &[2, 17, 13, 17],
                    &[19, 17, 22, 17],
                ]
            }
            Refresh => {
                path.move_to(20., 10.);
                path.cubic_to(17., 0., 3., 2., 3., 12.);
                path.cubic_to(3., 22., 17., 24., 21., 15.);
                &[&[20, 4, 20, 10, 14, 10]]
            }
            Remove => &[&[6, 6, 18, 18], &[18, 6, 6, 18]],
            Copy => &[
                &[8, 8, 21, 8, 21, 21, 8, 21, 8, 8],
                &[4, 16, 3, 16, 3, 3, 16, 3, 16, 4],
            ],
            Search => {
                path.push_circle(10., 10., 7.);
                &[&[15, 15, 21, 21]]
            }
            #[cfg(windows)]
            Paste => &[
                &[8, 5, 4, 5, 4, 21, 20, 21, 20, 5, 16, 5],
                &[8, 3, 16, 3, 16, 7, 8, 7, 8, 3],
                &[9, 12, 15, 12],
                &[9, 16, 13, 16],
            ],
            Scene => &[
                &[2, 9, 2, 4, 7, 4],
                &[17, 4, 22, 4, 22, 9],
                &[2, 15, 2, 20, 7, 20],
                &[17, 20, 22, 20, 22, 15],
                &[10, 8, 16, 12, 10, 16, 10, 8],
            ],
            Words => &[
                &[3, 5, 21, 5],
                &[3, 10, 16, 10],
                &[3, 15, 21, 15],
                &[3, 20, 12, 20],
            ],
            Play => &[&[6, 4, 19, 12, 6, 20, 6, 4]],
            PlaySolid => &[&[6, 3, 21, 12, 6, 21, 6, 3]],
            Pause => &[&[8, 5, 8, 19], &[16, 5, 16, 19]],
            Rewind | Forward => {
                let x = |v: f32| if self == Forward { 24. - v } else { v };
                path.move_to(x(9.), 4.);
                path.cubic_to(x(16.), 1., x(22.), 6., x(22.), 13.);
                path.cubic_to(x(22.), 25., x(2.), 25., x(2.), 13.);
                path.line_to(x(2.), 10.);
                path.move_to(x(12.), 1.);
                path.line_to(x(8.), 4.);
                path.line_to(x(12.), 7.);
                &[]
            }
            Locate => {
                path.push_circle(10., 10., 7.5);
                &[
                    &[15, 15, 21, 21],
                    &[6, 9, 6, 11],
                    &[10, 6, 10, 14],
                    &[14, 8, 14, 12],
                ]
            }
            Previous => &[&[15, 5, 8, 12, 15, 19]],
            Next => &[&[9, 5, 16, 12, 9, 19]],
        };
        for points in lines {
            path.move_to(points[0] as f32, points[1] as f32);
            for p in points[2..].as_chunks::<2>().0 {
                path.line_to(p[0] as f32, p[1] as f32);
            }
        }
        let mut pix = Pixmap::new(72, 72).unwrap();
        let mut paint = Paint::default();
        let [r, g, b] = if matches!(self, PlaySolid | Pause | Rewind | Forward) {
            [255, 255, 255]
        } else if light && active {
            [86, 53, 173]
        } else if light {
            [70, 77, 102]
        } else if active {
            [194, 176, 255]
        } else {
            [194, 199, 215]
        };
        paint.set_color_rgba8(r, g, b, 255);
        let stroke = Stroke {
            width: if self == Pause { 4. } else { 1.8 },
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        let path = path.finish().unwrap();
        let transform = Transform::from_scale(3., 3.);
        if self == PlaySolid {
            pix.fill_path(&path, &paint, tiny_skia::FillRule::Winding, transform, None);
        } else {
            pix.stroke_path(&path, &paint, &stroke, transform, None);
        }
        let mut rgba = pix.take();
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel[..3].copy_from_slice(&[r, g, b]);
        }
        Handle::from_rgba(72, 72, rgba)
    }

    pub(super) fn draw(self, size: u16, active: bool, light: bool) -> image::Image<Handle> {
        thread_local! {
            static CACHE: RefCell<HashMap<(Icon,bool,bool),Handle>> = RefCell::default();
        }
        let handle = CACHE.with(|icons| {
            icons
                .borrow_mut()
                .entry((self, active, light))
                .or_insert_with(|| self.render(active, light))
                .clone()
        });
        image::Image::new(handle).width(size).height(size)
    }
}
