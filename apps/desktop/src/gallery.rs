use super::icons::Icon;
use super::*;
use iced::color;
use iced::widget::{column, stack, tooltip};

const SIDEBAR: f32 = 218.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Scenes,
    Names,
    Sounds,
    Words,
}

impl Mode {
    fn submit(self) -> Msg {
        match self {
            Self::Scenes => Msg::Search,
            Self::Names => Msg::Names,
            Self::Sounds => Msg::SearchAudio,
            Self::Words => Msg::Words,
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Scenes => "Describe a scene in your library…",
            Self::Names => "Search paths or enter filters like kind:video…",
            Self::Sounds => "Describe a sound or leave blank to choose a file…",
            Self::Words => "Search speech and on-screen text…",
        }
    }
}

pub(super) fn bold() -> Font {
    Font {
        weight: iced::font::Weight::Semibold,
        ..if cfg!(windows) {
            Font::with_name("Segoe UI")
        } else {
            Font::DEFAULT
        }
    }
}

fn quiet(p: Palette, state: button::Status, active: bool) -> button::Style {
    let mut s = style(p, false, state);
    s.background = match state {
        button::Status::Hovered | button::Status::Pressed => Some(p.hover.into()),
        _ if active => Some(p.selected.into()),
        _ => None,
    };
    s.text_color = if active {
        p.accent
    } else if state == button::Status::Disabled {
        p.dim
    } else {
        p.ink
    };
    s
}

fn tool(p: Palette, icon: Icon, label: &'static str, msg: Option<Msg>) -> Element<'static, Msg> {
    tooltip(
        button(
            icon.draw(17, false, p.light)
                .opacity(if msg.is_some() { 1.0 } else { 0.35_f32 }),
        )
        .padding(7)
        .style(move |_, s| quiet(p, s, false))
        .on_press_maybe(msg),
        container(text(label).size(13))
            .padding([6, 10])
            .style(move |_| skin(p.tile)),
        tooltip::Position::Bottom,
    )
    .gap(10)
    .snap_within_viewport(true)
    .into()
}
fn layout(width: f32) -> (usize, f32) {
    let available = width - SIDEBAR - 62.;
    let count = ((available + 18.) / 269.).floor().clamp(2., 6.) as usize;
    let height = ((available + 18.) / count as f32 - 18.) * 9. / 16.;
    (count, height.clamp(120., 228.))
}
impl App {
    pub(super) fn theme_switch(&self) -> Element<'static, Msg> {
        let p = self.appearance.palette();
        let (icon, label) = if p.light {
            (Icon::Moon, "Switch to dark mode")
        } else {
            (Icon::Sun, "Switch to light mode")
        };
        tool(p, icon, label, Some(Msg::ToggleTheme))
    }

    pub(super) fn sidebar(&self) -> Element<'_, Msg> {
        let p = self.appearance.palette();
        let mut folders = self.imports.panel(p, &self.manager);
        for (path, status) in &self.page.roots {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            let refresh = (!self.busy).then(|| Msg::Add(path.clone()));
            let remove =
                (!self.busy && self.imports.entries.is_empty()).then(|| Msg::Forget(path.clone()));
            folders = folders.push(
                column![
                    row![
                        Icon::Folder.draw(17, false, p.light),
                        tooltip(
                            text(short(&name, 18)).size(14).width(Fill),
                            container(text(library::display_path(path)).size(13))
                                .padding(8)
                                .style(move |_| skin(p.tile)),
                            tooltip::Position::Right
                        )
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    row![
                        text(status).size(12).color(p.dim),
                        horizontal_space(),
                        tool(p, Icon::Refresh, "Refresh folder", refresh),
                        tool(p, Icon::Remove, "Remove from library", remove)
                    ]
                    .align_y(Alignment::Center)
                ]
                .spacing(2),
            );
        }
        let mut nav = Column::new().spacing(3);
        for (label, icon, kind) in [
            ("All media", Icon::Grid, ""),
            ("Videos", Icon::Video, "video"),
            ("Images", Icon::Photo, "image"),
            ("Audio", Icon::Audio, "audio"),
        ] {
            let active = match self.page.filter.as_deref() {
                Some("") => kind.is_empty(),
                Some(q) => q.strip_prefix("kind:") == Some(kind),
                None => false,
            };
            let msg = if kind.is_empty() {
                Msg::All
            } else {
                Msg::Filter(kind)
            };
            nav = nav.push(
                button(
                    row![icon.draw(18, active, p.light), text(label).size(15)]
                        .spacing(12)
                        .align_y(Alignment::Center),
                )
                .padding([9, 12])
                .width(Fill)
                .style(move |_, s| quiet(p, s, active))
                .on_press_maybe((!self.busy).then_some(msg)),
            );
        }
        let link = |icon: Icon, label: &'static str, msg: Msg| {
            button(
                row![icon.draw(18, false, p.light), text(label).size(14)]
                    .spacing(12)
                    .align_y(Alignment::Center),
            )
            .width(Fill)
            .padding([9, 12])
            .style(move |_, s| quiet(p, s, false))
            .on_press_maybe((!self.busy).then_some(msg))
        };
        let brand = row![
            image(self.logo.clone()).width(36).height(36),
            text("Origin").font(bold()).size(26),
            horizontal_space(),
            self.theme_switch()
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        let add = button(
            container(
                row![
                    Icon::Import.draw(18, true, p.light),
                    text("Add folder").font(bold()).size(15)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .center_x(Fill),
        )
        .style(move |_, s| quiet(p, s, true))
        .padding(10)
        .on_press_maybe((!self.busy).then_some(Msg::Pick));
        let media = Feature::Worker(Tool::Media);
        let with_media = |item: Element<'static, Msg>| {
            row![item]
                .push_maybe((!self.manager.ready(media)).then(|| media.badge(p)))
                .spacing(6)
                .align_y(Alignment::Center)
        };
        let options = if self.imports.expanded {
            "Hide options"
        } else {
            "Import options"
        };
        container(
            column![
                container(brand).padding([4, 8]),
                with_media(add.into()),
                nav,
                container(text("Source folders").size(14).font(bold()).color(p.dim))
                    .padding([0, 10]),
                scrollable(container(folders).padding([0, 9]).width(Fill)).height(Fill),
                column![
                    link(
                        Icon::Scene,
                        if self.manager.stop.is_some() {
                            "Installing AI…"
                        } else {
                            "AI models"
                        },
                        Msg::Models(manager::Action::Open)
                    ),
                    with_media(link(Icon::Locate, "Find sound", Msg::PickSound).into()),
                    link(Icon::Options, options, Msg::Options)
                ]
            ]
            .spacing(18),
        )
        .width(SIDEBAR)
        .height(Fill)
        .padding([18, 14])
        .style(move |_| container::Style {
            background: Some(p.panel.into()),
            ..Default::default()
        })
        .into()
    }

    pub(super) fn search_bar(&self) -> Element<'_, Msg> {
        let p = self.appearance.palette();
        let input = text_input(self.mode.hint(), &self.query)
            .id(text_input::Id::new("query"))
            .on_input(Msg::Query)
            .on_submit(self.mode.submit())
            .size(16)
            .padding([11, 8])
            .style(move |theme, state| {
                let mut s = text_input::default(theme, state);
                s.background = p.field.into();
                s.border = border::rounded(6).color(p.accent).width(
                    if matches!(state, text_input::Status::Focused) {
                        1.
                    } else {
                        0.
                    },
                );
                s.placeholder = p.dim;
                s.value = p.ink;
                s.selection = p.selected;
                s
            });
        let field = row![
            Icon::Search.draw(20, false, p.light),
            input,
            button(
                row![
                    Icon::Photo.draw(17, false, p.light),
                    text("Use image").size(14)
                ]
                .spacing(7)
                .align_y(Alignment::Center)
            )
            .padding([7, 9])
            .style(move |_, s| quiet(p, s, false))
            .on_press_maybe((!self.busy).then_some(Msg::PickImage))
        ]
        .spacing(6)
        .align_y(Alignment::Center);
        let field = field.push_maybe(self.missing_mode(Mode::Scenes).map(|f| f.badge(p)));
        #[cfg(windows)]
        let field = field.push(tool(
            p,
            Icon::Paste,
            "Paste image (Ctrl+V)",
            (!self.busy).then_some(Msg::PasteImage),
        ));
        let bar = row![
            container(field)
                .padding([2, 10])
                .width(Fill)
                .style(move |_| container::Style {
                    border: border::rounded(10).width(1).color(p.edge),
                    ..skin(p.field)
                }),
            button(
                text(
                    if self.mode == Mode::Sounds && self.query.trim().is_empty() {
                        "Use sound"
                    } else {
                        "Search"
                    }
                )
                .font(bold())
                .size(15)
            )
            .padding([13, 24])
            .style(move |_, s| style(p, true, s))
            .on_press_maybe((!self.busy).then(|| self.mode.submit()))
        ]
        .spacing(12)
        .align_y(Alignment::Center);
        let mut tabs = Row::new().spacing(5).align_y(Alignment::Center);
        for (label, icon, mode) in [
            ("Scenes", Icon::Scene, Mode::Scenes),
            ("File name", Icon::Folder, Mode::Names),
            ("Sound AI", Icon::Audio, Mode::Sounds),
            ("Words", Icon::Words, Mode::Words),
        ] {
            let active = mode == self.mode;
            tabs = tabs.push(
                button(
                    row![icon.draw(16, active, p.light), text(label).size(14)]
                        .spacing(8)
                        .align_y(Alignment::Center),
                )
                .padding([7, 12])
                .style(move |_, s| quiet(p, s, active))
                .on_press_maybe((!self.busy).then_some(Msg::Mode(mode))),
            );
            if let Some(feature) = self.missing_mode(mode) {
                tabs = tabs.push(feature.badge(p));
            }
        }
        column![bar, tabs].spacing(10).into()
    }

    pub(super) fn gallery_header(&self) -> Element<'_, Msg> {
        let p = self.appearance.palette();
        let title = match self.page.filter.as_deref() {
            Some("kind:video") => "Videos",
            Some("kind:image") => "Images",
            Some("kind:audio") => "Audio",
            _ if self.page.title.is_empty() => "Your library",
            _ => &self.page.title,
        };
        let mut header = row![
            text(short(
                title,
                ((self.width - 530.) / 12.).clamp(24., 64.) as usize
            ))
            .font(bold())
            .size(22),
            horizontal_space()
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !self.page.weak.is_empty() {
            header = header.push(self.action(
                &format!("Show weak ({})", self.page.weak.len()),
                Msg::ShowWeak,
                false,
            ));
        }
        if self.page.count > 0 {
            header = header.push(
                text(format!(
                    "{}–{} of {}",
                    self.page.offset + 1,
                    self.page.offset + self.page.cards.len(),
                    self.page.count
                ))
                .size(14)
                .color(p.dim),
            );
        }
        if self.page.count > PAGE || self.page.offset > 0 {
            header = header
                .push(tool(
                    p,
                    Icon::Previous,
                    "Previous page",
                    (!self.busy && self.page.offset > 0)
                        .then(|| Msg::Browse(self.page.offset.saturating_sub(PAGE))),
                ))
                .push(tool(
                    p,
                    Icon::Next,
                    "Next page",
                    (!self.busy && self.page.offset + PAGE < self.page.count)
                        .then(|| Msg::Browse(self.page.offset + PAGE)),
                ));
        }
        header.into()
    }
    pub(super) fn results<'a>(&'a self, mut grid: Column<'a, Msg>) -> Column<'a, Msg> {
        let (cols, height) = layout(self.width);
        for (row_index, chunk) in self.page.cards.chunks(cols).enumerate() {
            let mut line = Row::new().spacing(18);
            for (i, card) in chunk.iter().enumerate() {
                line = line.push(self.tile(card, height, row_index * cols + i));
            }
            for _ in chunk.len()..cols {
                line = line.push(horizontal_space());
            }
            grid = grid.push(line);
        }
        grid.padding(iced::Padding::ZERO.right(14))
    }

    fn tile<'a>(&'a self, card: &'a library::Card, height: f32, slot: usize) -> Element<'a, Msg> {
        let p = self.appearance.palette();
        let (icon, kind, play) = match card.kind.as_str() {
            "video" => (Icon::Video, "Video", true),
            "audio" => (Icon::Audio, "Audio", true),
            _ => (Icon::Photo, "Image", false),
        };
        let skim = self.hover.show(slot);
        let media: Element<'_, Msg> = match skim.map(|(_, h)| h).or(card.preview.as_ref()) {
            Some(h) => image(h.clone())
                .width(Fill)
                .height(height)
                .content_fit(iced::ContentFit::Contain)
                .into(),
            None => container(icon.draw(38, true, false))
                .center_x(Fill)
                .center_y(height)
                .into(),
        };
        let at = self.page.start_time(card);
        let inspect = || Msg::Inspect(card.path.clone(), at);
        let msg = if play {
            (!self.busy).then(|| Msg::Play(card.path.clone(), at))
        } else {
            (!self.busy).then(inspect)
        };
        let label = if let Some((ms, _)) = skim {
            format!("Preview  {}", clock(*ms))
        } else {
            match card.time {
                Some(ms) if play && self.page.filter.is_none() => clock(ms),
                _ => card.duration.clone().unwrap_or_else(|| kind.to_owned()),
            }
        };
        let badge = container(
            row![
                if play { Icon::Play } else { icon }.draw(13, false, false),
                text(label).size(12).color(Color::WHITE)
            ]
            .align_y(Alignment::Center)
            .spacing(5),
        )
        .padding([3, 7])
        .style(move |_| container::Style {
            border: border::rounded(5),
            background: Some(Color::from_rgba8(13, 14, 21, 0.89).into()),
            ..Default::default()
        });
        let overlay = container(badge)
            .align_right(Fill)
            .align_bottom(height)
            .padding(8);
        let preview = button(stack![media, overlay])
            .width(Fill)
            .padding(0)
            .on_press_maybe(msg)
            .style(move |_, s| button::Style {
                background: Some(
                    if card.kind == "audio" {
                        color!(0x1c1e27)
                    } else {
                        color!(0x0c0d12)
                    }
                    .into(),
                ),
                border: border::rounded(7)
                    .color(p.accent)
                    .width(if s == button::Status::Hovered {
                        1.5
                    } else {
                        0.
                    }),
                ..Default::default()
            });
        let preview: Element<'_, Msg> = if card.kind == "video" && card.asset.is_some() {
            let (cols, _) = layout(self.width);
            let tile_width = (self.width - SIDEBAR - 62. + 18.) / cols as f32 - 18.;
            iced::widget::mouse_area(preview)
                .on_enter(Msg::EnterTile(slot))
                .on_move(move |point| Msg::Skim(slot, point.x / tile_width))
                .on_exit(Msg::LeaveTile(slot))
                .into()
        } else {
            preview.into()
        };
        let name = card.path.file_name().unwrap_or_default().to_string_lossy();
        let folder = card
            .path
            .parent()
            .map(library::display_path)
            .unwrap_or_default();
        let path = library::display_path(&card.path);
        let cap = ((height * 16. / 9. - 68.) / 8.3).clamp(17., 46.) as usize;
        let name = button(text(short(&name, cap)).font(bold()).size(15))
            .padding(0)
            .style(move |_, s| button::Style {
                text_color: if s == button::Status::Hovered {
                    p.accent
                } else {
                    p.ink
                },
                ..Default::default()
            })
            .on_press_maybe((!self.busy).then(inspect));
        let location = tooltip(
            column![
                name,
                text(short(
                    folder.rsplit(['/', '\\']).next().unwrap_or_default(),
                    cap + 3
                ))
                .color(p.dim)
                .size(13)
            ]
            .spacing(3)
            .width(Fill),
            container(text(path.clone()).size(13))
                .padding(8)
                .style(move |_| skin(p.tile)),
            tooltip::Position::Top,
        )
        .snap_within_viewport(true);
        let requirement = if !self.manager.available(Tool::Media) {
            Tool::Media
        } else {
            Tool::Playback
        };
        let mut info = column![
            preview,
            row![location,]
                .push_maybe(
                    (play && !self.manager.available(requirement))
                        .then(|| Feature::Worker(requirement).badge(p))
                )
                .push(tool(p, Icon::Copy, "Copy path", Some(Msg::Copy(path))))
                .push(tool(
                    p,
                    Icon::Folder,
                    "Show file",
                    Some(Msg::Show(card.path.clone()))
                ))
                .align_y(Alignment::Center)
        ]
        .spacing(7);
        if !card.detail.is_empty() {
            info = info.push(text(&card.detail).size(13).color(
                if card.detail.starts_with("Similarity") {
                    p.accent
                } else {
                    p.dim
                },
            ));
        }
        info.width(Fill).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gallery_fits_minimum_and_wide_windows() {
        for (width, cols) in [(940., 2), (1190., 3), (1440., 4), (1920., 6)] {
            assert_eq!(layout(width).0, cols);
        }
    }
    #[test]
    fn enter_dispatches_selected_search() {
        assert!(matches!(Mode::Scenes.submit(), Msg::Search));
        assert!(matches!(Mode::Names.submit(), Msg::Names));
        assert!(matches!(Mode::Words.submit(), Msg::Words));
        assert!(matches!(Mode::Sounds.submit(), Msg::SearchAudio));
    }
}
