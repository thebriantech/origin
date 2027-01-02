//! Catalog-level import preferences, kept separate from the live queue.
use super::*;
use gallery::bold;
use iced::widget::{column, toggler};
use icons::Icon;
use origin_index::queue::Settings;

#[derive(Clone, Copy)]
enum OptionRow {
    Scenes,
    Tracks,
    Ocr,
    Speech,
    Light,
    Monitor,
}

impl OptionRow {
    fn enabled(self, s: Settings) -> bool {
        match self {
            Self::Scenes => !s.quick,
            Self::Tracks => s.tracks,
            Self::Ocr => s.ocr,
            Self::Speech => s.speech,
            Self::Light => s.light,
            Self::Monitor => s.monitor,
        }
    }

    fn toggle(self, mut s: Settings) -> Settings {
        let field = match self {
            Self::Scenes => &mut s.quick,
            Self::Tracks => &mut s.tracks,
            Self::Ocr => &mut s.ocr,
            Self::Speech => &mut s.speech,
            Self::Light => &mut s.light,
            Self::Monitor => &mut s.monitor,
        };
        *field = !*field;
        s
    }

    fn requirement(self) -> Option<Feature> {
        match self {
            Self::Tracks => Some(Feature::Model(Pack::Sound)),
            Self::Ocr => Some(Feature::Worker(Tool::Ocr)),
            Self::Speech => Some(Feature::Worker(Tool::Speech)),
            _ => None,
        }
    }

    fn view(self, app: &App, corners: border::Radius) -> Element<'static, Msg> {
        let p = app.appearance.palette();
        let s = app.imports.settings;
        let on = self.enabled(s);
        let (icon, title, hint) = match self {
            Self::Scenes => (
                Icon::Video,
                "Scan video scenes",
                if on {
                    "Sample frames throughout each video. Turn off for faster imports."
                } else {
                    "Only the video poster is sampled. Turn on to include scenes inside the video."
                },
            ),
            Self::Tracks => (
                Icon::Audio,
                "Index audio from videos",
                "Include sounds from video tracks in Sound AI results.",
            ),
            Self::Ocr => (
                Icon::Words,
                "Read text (OCR)",
                if s.quick {
                    "Read text in photos. Turn on scene scanning to include more video frames."
                } else {
                    "Find words visible in photos and sampled video frames."
                },
            ),
            Self::Speech => (
                Icon::Play,
                "Transcribe speech",
                "Find spoken words in audio and video with local Whisper transcription.",
            ),
            Self::Light => (
                Icon::Options,
                "Reduce disk load",
                "Check one file at a time instead of two. Imports may take longer.",
            ),
            Self::Monitor => (
                Icon::Refresh,
                "Auto-refresh folders",
                "Check online folders every 5 minutes while Origin is open and idle.",
            ),
        };
        let missing = self.requirement().filter(|&f| !app.manager.ready(f));
        let mut line = row![
            container(icon.draw(20, true, p.light)).center_y(62),
            column![
                text(title).font(bold()).size(16),
                text(hint).size(14).color(p.dim)
            ]
            .spacing(4)
            .width(Fill)
        ]
        .align_y(Alignment::Center)
        .spacing(12);
        let toggle = Msg::Control(Control::Configure(self.toggle(s)));
        let action = if let Some(feature) = missing {
            line = line.push(feature.badge(p));
            if on {
                line = line.push(
                    button(text("Turn off").size(13))
                        .padding([7, 9])
                        .style(move |_, state| style(p, false, state))
                        .on_press(toggle),
                );
            } else {
                line = line.push(text("Set up").size(14).font(bold()).color(p.accent));
            }
            feature.message()
        } else {
            line = line.push(
                toggler(on)
                    .size(22)
                    .style(move |theme, state| toggler::Style {
                        background: if on { p.accent } else { p.edge },
                        foreground: if on { p.bg } else { Color::WHITE },
                        ..toggler::default(theme, state)
                    }),
            );
            toggle
        };
        button(line)
            .padding([14, 16])
            .width(Fill)
            .on_press(action)
            .style(move |_, state| button::Style {
                background: Some(
                    if state == button::Status::Hovered {
                        p.tile
                    } else {
                        p.panel
                    }
                    .into(),
                ),
                text_color: p.ink,
                border: border::rounded(corners),
                ..Default::default()
            })
            .into()
    }
}

impl App {
    pub fn options_view(&self) -> Element<'_, Msg> {
        use OptionRow::*;
        let p = self.appearance.palette();
        let heading = |label: &'static str| text(label).size(17).font(bold()).color(p.ink);
        let group = |rows: &[OptionRow]| {
            let body = Column::with_children(rows.iter().enumerate().map(|(i, r)| {
                let corners = border::top(if i == 0 { 9 } else { 0 })
                    .bottom(if i + 1 == rows.len() { 9 } else { 0 });
                r.view(self, corners)
            }))
            .spacing(1);
            container(body).style(move |_| skin(p.edge)).padding(1)
        };
        let header = row![
            image(self.logo.clone()).width(32).height(32),
            text("Import options").size(27).font(bold()),
            horizontal_space(),
            self.theme_switch(),
            self.action("Back to library", Msg::Options, false)
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let content = column![
            heading("What to index"),
            group(&[Scenes, Tracks, Ocr, Speech])
        ]
        .spacing(12)
        .width(iced::Length::FillPortion(6));
        let imports = &self.imports;
        let (message, action) = if let Some(progress) = &imports.progress {
            (format!("Import in progress · {}", progress.label), None)
        } else if !imports.entries.is_empty() {
            (
                "Resume or retry pending imports from the library.".into(),
                None,
            )
        } else if self.manager.stop.is_some() {
            ("Finish setup before starting an import.".into(), None)
        } else if !self.manager.available(Tool::Media) {
            (
                "Install FFmpeg and ffprobe to import or refresh folders.".into(),
                Some(("Set up media tools", Feature::Worker(Tool::Media).message())),
            )
        } else if self.page.roots.is_empty() {
            (
                "Choose a folder to start indexing with these settings.".into(),
                Some(("Add folder", Msg::Pick)),
            )
        } else {
            let n = self
                .page
                .roots
                .iter()
                .filter(|(_, status)| status.ends_with("online"))
                .count();
            if n == 0 {
                ("Reconnect a source folder to refresh it.".into(), None)
            } else {
                (
                    format!(
                        "Refresh to apply these settings to existing files. Online folders · {n} / {}",
                        self.page.roots.len()
                    ),
                    Some(("Refresh folders", Msg::Models(manager::Action::Refresh))),
                )
            }
        };
        let mut next = column![text(message).size(14).color(p.dim)].spacing(12);
        if let Some((label, msg)) = action {
            next = next.push(self.action(label, msg, true));
        }
        let activity = column![
            heading("Background activity"),
            group(&[Light, Monitor]),
            container(next)
                .width(Fill)
                .padding(18)
                .style(move |_| skin(p.panel))
        ]
        .spacing(12)
        .width(iced::Length::FillPortion(5));
        let note = imports.save_error.as_deref().unwrap_or(if imports.progress.is_some() {
            "The current folder keeps its settings. Changes are saved for the next import."
        } else {
            "Settings are saved automatically for this library. New imports use the latest settings."
        });
        let body = column![
            header,
            text(note).size(15).color(if imports.save_error.is_some() {
                p.ink
            } else {
                p.dim
            }),
            row![content, activity].spacing(24)
        ]
        .spacing(18)
        .max_width(1030);
        container(scrollable(container(body).padding([24, 32]).center_x(Fill)))
            .width(Fill)
            .height(Fill)
            .style(move |_| skin(p.bg))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::{OptionRow::*, *};

    #[test]
    fn each_switch_changes_only_its_own_preference() {
        let rows = [Scenes, Tracks, Ocr, Speech, Light, Monitor];
        let defaults = Settings::default();
        assert_eq!(
            rows.map(|row| row.enabled(defaults)),
            [true, false, false, false, false, false]
        );
        for (index, row) in rows.iter().enumerate() {
            let changed = row.toggle(defaults);
            let restored = row.toggle(changed);
            for (other, check) in rows.iter().enumerate() {
                assert_eq!(
                    check.enabled(changed) != check.enabled(defaults),
                    index == other
                );
                assert_eq!(check.enabled(restored), check.enabled(defaults));
            }
        }
    }
}
