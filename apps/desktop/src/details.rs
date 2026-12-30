use super::*;
use iced::widget::{column, text::Wrapping};
use origin_media::{Kind, Source};
use std::path::Path;

#[derive(Debug, Clone, Default)]
pub struct Details {
    indexed: bool,
    fields: Vec<(&'static str, String)>,
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.;
    if mb >= 1024. {
        format!("{:.2} GiB", mb / 1024.)
    } else if mb >= 1. {
        format!("{mb:.2} MiB")
    } else if bytes >= 1024 {
        format!("{:.1} KiB", mb * 1024.)
    } else {
        format!("{bytes} B")
    }
}

impl Details {
    pub fn indexed(db: &Path, asset: i64, path: &Path) -> Option<Self> {
        let filter = origin_index::catalog::Filter::parse("").ok()?;
        let (_, mut page) = filter.page(db, Some(asset), 0, 1).ok()?;
        let row = page.pop()?;
        let stored = Path::new(row["root"].as_str()?).join(row["relative_path"].as_str()?);
        if stored != path {
            return None;
        }
        let meta = &row["metadata"];
        let mut details = Self {
            indexed: true,
            fields: vec![("File size", size(row["bytes"].as_u64()?))],
        };
        let v = &meta["video"];
        if let (Some(w), Some(h)) = (v["width"].as_u64(), v["height"].as_u64()) {
            details.fields.push(("Resolution", format!("{w} × {h}")));
        }
        details.streams(
            meta["duration_ms"].as_u64(),
            v["codec"].as_str(),
            meta["audio_codec"].as_str(),
            v["rotation_deg"].as_i64(),
            origin_media::kind(path) == Some(Kind::Image),
        );
        Some(details)
    }

    fn streams(
        &mut self,
        duration: Option<u64>,
        visual: Option<&str>,
        audio: Option<&str>,
        angle: Option<i64>,
        still: bool,
    ) {
        if !still && let Some(ms) = duration.filter(|ms| *ms > 0) {
            self.fields.push(("Duration", clock(ms)));
        }
        if let Some(s) = visual {
            self.fields.push((
                if still { "Image codec" } else { "Video codec" },
                s.to_uppercase(),
            ));
        }
        if let Some(s) = audio {
            self.fields.push(("Audio codec", s.to_uppercase()));
        }
        if let Some(n) = angle.filter(|n| *n != 0) {
            self.fields.push(("Rotation", format!("{n}°")));
        }
    }

    pub fn live(path: &Path, source: Option<&Source>) -> Self {
        let mut result = Self::default();
        if let Ok(meta) = path.metadata() {
            result.fields.push(("File size", size(meta.len())));
        }
        if let Some(s) = source {
            if let Some(v) = &s.video {
                result
                    .fields
                    .push(("Resolution", format!("{} × {}", v.width, v.height)));
            }
            result.streams(
                s.duration_ms.and_then(|d| u64::try_from(d).ok()),
                s.video.as_ref().map(|v| v.codec.as_str()),
                s.audio_codec.as_deref(),
                s.video.as_ref().map(|v| i64::from(v.rotation_deg)),
                s.kind == Kind::Image,
            );
        } else if origin_media::kind(path) == Some(Kind::Image)
            && let Ok((w, h)) = ::image::image_dimensions(path)
        {
            result.fields.push(("Resolution", format!("{w} × {h}")));
        }
        result
    }

    pub fn panel(&self, path: &Path, p: Palette, width: f32) -> Element<'static, Msg> {
        let mut items = column![
            text("File details").size(19).font(gallery::bold()),
            text(if self.indexed {
                "Saved in library"
            } else {
                "Source file"
            })
            .size(13)
            .color(p.accent)
        ]
        .spacing(6);
        let mut fields = Column::new().spacing(12);
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_uppercase();
        for (name, value) in std::iter::once(("Format", ext)).chain(self.fields.iter().cloned()) {
            fields = fields.push(
                row![
                    text(name).size(14).color(p.dim),
                    horizontal_space(),
                    text(value).font(gallery::bold()).size(14)
                ]
                .spacing(6),
            );
        }
        let location = column![
            text("Location").size(14).color(p.dim),
            text(library::display_path(path))
                .size(13)
                .wrapping(Wrapping::Glyph)
        ]
        .spacing(6);
        items = items
            .push(vertical_space().height(8))
            .push(fields)
            .push(vertical_space().height(6))
            .push(location);
        container(
            scrollable(
                container(items)
                    .width(Fill)
                    .padding(iced::Padding::ZERO.right(16)),
            )
            .direction(scrollable::Direction::Vertical(
                scrollable::Scrollbar::new().width(5).scroller_width(5),
            )),
        )
        .width(width)
        .height(Fill)
        .padding(18)
        .style(move |_| skin(p.panel))
        .into()
    }
}

#[test]
fn file_units_and_still_metadata() {
    assert_eq!(size(1024), "1.0 KiB");
    assert_eq!(size(1 << 30), "1.00 GiB");
    let mut info = Details::default();
    info.streams(Some(100), Some("png"), None, Some(0), true);
    assert_eq!(info.fields, vec![("Image codec", "PNG".to_owned())]);
    let mut audio = Details::default();
    audio.streams(Some(2400), None, Some("aac"), None, false);
    assert_eq!(audio.fields[0].1, "00:00:02.400");
    assert_eq!(audio.fields[1].1, "AAC");
}
