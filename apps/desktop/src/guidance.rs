//! Feature-specific setup hints. Keep cached text and filenames searchable offline.
use super::*;
use iced::widget::{column, tooltip};
use manager::Action;
use packs::{Pack, components::Tool};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feature {
    Model(Pack),
    Worker(Tool),
    Words,
}

impl Feature {
    pub fn title(self) -> &'static str {
        match self {
            Self::Model(pack) => pack.title(),
            Self::Worker(tool) => tool.title(),
            Self::Words => "Search indexed words",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Model(Pack::Vision) => {
                "Set up SigLIP 2 to search by description, image or screenshot."
            }
            Self::Model(Pack::Sound) => "Set up CLAP to search sounds by description or example.",
            Self::Model(Pack::Language) => {
                "Add multilingual search for indexed words. Literal search still works."
            }
            Self::Worker(Tool::Media) => {
                "Install FFmpeg and ffprobe to import media, build previews and locate sounds."
            }
            Self::Worker(Tool::Playback) => "Set up libmpv to play audio and video inside Origin.",
            Self::Worker(Tool::Ocr) => "Set up OCR to read text from images and video frames.",
            Self::Worker(Tool::Speech) => {
                "Install Whisper to transcribe speech in audio and video."
            }
            Self::Words => {
                "Search existing text directly. Set up OCR, speech or multilingual search to index more."
            }
        }
    }
    pub fn message(self) -> Msg {
        Msg::Models(Action::Explain(self))
    }

    pub fn badge(self, p: Palette) -> Element<'static, Msg> {
        let amber = if p.light {
            iced::color!(0xffde77)
        } else {
            iced::color!(0xffd35d)
        };
        let icon = button(
            container(text("i").font(gallery::bold()).size(13))
                .center_x(18)
                .center_y(18),
        )
        .padding(0)
        .style(move |_, state| button::Style {
            background: Some(
                if state == button::Status::Hovered {
                    iced::color!(0xffeaac)
                } else {
                    amber
                }
                .into(),
            ),
            text_color: iced::color!(0x362608),
            border: border::rounded(12).color(iced::color!(0xbe8b13)).width(1),
            ..Default::default()
        })
        .on_press(self.message());
        tooltip(
            icon,
            container(
                column![
                    text(self.title()).font(gallery::bold()).size(14),
                    text(self.hint()).size(13),
                    text("Click for setup").size(12).color(p.accent)
                ]
                .spacing(5),
            )
            .width(254)
            .padding(12)
            .style(move |_| skin(p.tile)),
            tooltip::Position::Bottom,
        )
        .gap(8)
        .snap_within_viewport(true)
        .into()
    }
}

impl App {
    pub fn missing_mode(&self, mode: Mode) -> Option<Feature> {
        let feature = match mode {
            Mode::Names => return None,
            Mode::Scenes => Feature::Model(Pack::Vision),
            Mode::Sounds => Feature::Model(Pack::Sound),
            Mode::Words if !self.imports.settings.ocr && !self.imports.settings.speech => {
                return Some(Feature::Words);
            }
            Mode::Words => Feature::Words,
        };
        (!self.manager.ready(feature)).then_some(feature)
    }

    pub fn setup_for(&self, msg: &Msg) -> Option<Feature> {
        use Feature::*;
        let need = match msg {
            Msg::Search if !self.query.trim().is_empty() => Model(Pack::Vision),
            Msg::PickImage | Msg::Image(_) => Model(Pack::Vision),
            #[cfg(windows)]
            Msg::PasteImage => Model(Pack::Vision),
            Msg::SearchAudio | Msg::AudioReference(_) => Model(Pack::Sound),
            Msg::Words if self.query.trim_start().starts_with('~') => Model(Pack::Language),
            Msg::PickSound | Msg::Pick | Msg::Add(_) => Worker(Tool::Media),
            Msg::Play(..) if !self.manager.available(Tool::Media) => Worker(Tool::Media),
            Msg::Play(..) | Msg::Transport(viewer::Action::Toggle) => Worker(Tool::Playback),
            Msg::Control(Control::Configure(next)) if next.ocr && !self.imports.settings.ocr => {
                Worker(Tool::Ocr)
            }
            Msg::Control(Control::Configure(next))
                if next.speech && !self.imports.settings.speech =>
            {
                Worker(Tool::Speech)
            }
            Msg::Control(Control::Configure(next))
                if next.tracks && !self.imports.settings.tracks =>
            {
                Model(Pack::Sound)
            }
            _ => return None,
        };
        (!self.manager.ready(need)).then_some(need)
    }
}

impl Feature {
    pub fn includes(self, item: Self) -> bool {
        self == item
            || (self == Self::Words
                && matches!(
                    item,
                    Self::Model(Pack::Language) | Self::Worker(Tool::Ocr | Tool::Speech)
                ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_shows_only_relevant_components() {
        assert!(Feature::Words.includes(Feature::Worker(Tool::Ocr)));
        assert!(Feature::Words.includes(Feature::Worker(Tool::Speech)));
        assert!(Feature::Words.includes(Feature::Model(Pack::Language)));
        assert!(!Feature::Words.includes(Feature::Model(Pack::Sound)));
        assert!(!Feature::Model(Pack::Vision).includes(Feature::Worker(Tool::Playback)));
    }
}
