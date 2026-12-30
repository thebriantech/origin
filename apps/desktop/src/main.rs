#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod imports;
mod library;
mod viewer;
use imports::{Control, Imports};

use iced::{
    Alignment, Color, Element, Fill, Font, Size, Task, Theme, border, color,
    widget::{
        Column, Row, button, column, container, horizontal_space, image, row, scrollable, text,
        text_input, vertical_space,
    },
    window,
};
use library::{Job, PAGE, Page, Visual};
use std::path::PathBuf;

const BRAND: &[u8] = include_bytes!("../../../assets/brand/origin.png");
const BG: Color = color!(0x101216);
const PANEL: Color = color!(0x191c23);
const TILE: Color = color!(0x22262f);
const DIM: Color = color!(0xa2adbe);
const ACCENT: Color = color!(0x77e1c4);

fn main() -> iced::Result {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        // Before starting the renderer or any worker threads, use the bundled
        // runtime and decoders when present. Only affects this Windows process.
        let dll = dir.join("onnxruntime.dll");
        if dll.is_file() {
            // SAFETY: Windows environment access is thread-safe.
            unsafe {
                std::env::set_var("ORT_DYLIB_PATH", dll);
            }
        }
        if dir.join("ffmpeg.exe").is_file() && dir.join("ffprobe.exe").is_file() {
            let original = std::env::var_os("PATH").unwrap_or_default();
            if let Ok(paths) = std::env::join_paths(
                std::iter::once(dir.to_owned()).chain(std::env::split_paths(&original)),
            ) {
                // SAFETY: Windows environment access is thread-safe.
                unsafe {
                    std::env::set_var("PATH", paths);
                }
            }
        }
    }
    let logo = ::image::load_from_memory(BRAND).unwrap().thumbnail(96, 96);
    let rgba = logo.to_rgba8();
    let icon = window::icon::from_rgba(rgba.to_vec(), rgba.width(), rgba.height()).ok();
    let application = iced::application("Origin   /   Media search", App::update, App::view);
    #[cfg(any(windows, feature = "ui-smoke"))]
    let application = application.subscription(|_app| {
        let mut events = Vec::new();
        #[cfg(windows)]
        events.push(iced::event::listen_with(|event, _, _| {
            if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                key, modifiers, ..
            }) = event
                && modifiers.control()
                && matches!(key.as_ref(), iced::keyboard::Key::Character("v" | "V"))
                && clipboard_win::is_format_avail(clipboard_win::formats::CF_BITMAP)
            {
                return Some(Msg::PasteImage);
            }
            None
        }));
        #[cfg(feature = "ui-smoke")]
        if _app.snapshot_pending {
            events.push(window::frames().map(|_| Msg::Rendered));
        }
        iced::Subscription::batch(events)
    });
    application
        .window(window::Settings {
            icon,
            size: Size::new(1110., 730.),
            min_size: Some(Size::new(940., 580.)),
            position: window::Position::Centered,
            ..Default::default()
        })
        .default_font(if cfg!(windows) {
            Font::with_name("Segoe UI")
        } else {
            Font::DEFAULT
        })
        .theme(|_| Theme::Dark)
        .run_with(move || {
            let mut app = App {
                query: String::new(),
                page: Page::default(),
                busy: false,
                demo: std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|dir| dir.join("Demo")))
                    .filter(|dir| dir.is_dir()),
                playing: false,
                preview_id: 0,
                viewer: None,
                message: String::new(),
                imports: Imports::default(),
                percent: None,
                #[cfg(feature = "ui-smoke")]
                snapshot_pending: false,
                logo: library::handle(logo),
            };
            let job = Job::Browse(String::new(), 0);
            #[cfg(feature = "ui-smoke")]
            let job = std::env::var_os("ORIGIN_TEST_FOLDER")
                .map(|p| Job::Add(p.into()))
                .unwrap_or(job);
            #[cfg(feature = "ui-smoke")]
            let job = if let Some(path) = std::env::var_os("ORIGIN_TEST_IMAGE") {
                Job::Visual(Visual::Image(path.into()))
            } else if let Ok(q) = std::env::var("ORIGIN_TEST_TEXT") {
                app.query = q.clone();
                Job::Visual(Visual::Text(q))
            } else {
                job
            };
            #[cfg(feature = "ui-smoke")]
            let job = match (
                std::env::var_os("ORIGIN_TEST_SOUND"),
                std::env::var_os("ORIGIN_TEST_TRACK"),
            ) {
                (Some(q), Some(t)) => Job::Locate(q.into(), t.into()),
                _ => job,
            };
            #[cfg(feature = "ui-smoke")]
            let job = if let Ok(q) = std::env::var("ORIGIN_TEST_SFX") {
                app.query = q.clone();
                Job::SoundSearch(library::SoundQuery::Text(q))
            } else {
                job
            };
            #[cfg(feature = "ui-smoke")]
            let job = if let Ok(q) = std::env::var("ORIGIN_TEST_WORDS") {
                app.query = q.clone();
                Job::Words(q)
            } else {
                job
            };
            let task = if let Job::Add(path) = job {
                app.imports.update(Control::Add(path))
            } else {
                Task::batch([app.start(job), app.imports.update(Control::Start)])
            };
            let (mut tx, rx) = iced_futures::futures::channel::mpsc::channel(1);
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(300));
                    if tx.try_send(Msg::Rescan).is_err() {
                        break;
                    }
                }
            });
            (app, Task::batch([task, Task::run(rx, |m| m)]))
        })
}

#[derive(Debug, Clone)]
enum Msg {
    Control(Control),
    ImportProgress(library::Progress),
    Imported(Result<Page, String>),
    Options,
    Words,
    Rescan,
    Query(String),
    Search,
    Names,
    Filter(&'static str),
    Forget(PathBuf),
    ConfirmForget(PathBuf),
    ShowWeak,
    #[cfg(windows)]
    PasteImage,
    PickImage,
    PickSound,
    SearchAudio,
    AudioReference(PathBuf),
    Sound(PathBuf, PathBuf),
    Image(PathBuf),
    All,
    Browse(usize),
    Pick,
    Add(PathBuf),
    Show(PathBuf),
    Inspect(PathBuf, u64),
    Scrub(u64),
    Seek,
    Back,
    Decoded(u64, Result<viewer::Preview, String>),
    Play(PathBuf, u64),
    Played(Result<(), String>),
    Copy(String),
    Progress(library::Progress),
    Done(Result<Page, String>),
    Cancel,
    #[cfg(feature = "ui-smoke")]
    Rendered,
    #[cfg(feature = "ui-smoke")]
    Snapshot(window::Screenshot),
}

struct App {
    query: String,
    page: Page,
    busy: bool,
    playing: bool,
    preview_id: u64,
    viewer: Option<viewer::Viewer>,
    demo: Option<PathBuf>,
    message: String,
    imports: Imports,
    percent: Option<u8>,
    #[cfg(feature = "ui-smoke")]
    snapshot_pending: bool,
    logo: image::Handle,
}

fn style(primary: bool, state: button::Status) -> button::Style {
    let bg = match (primary, state) {
        (_, button::Status::Disabled) => color!(0x232731),
        (true, button::Status::Hovered) => color!(0xaff5de),
        (true, _) => ACCENT,
        (_, button::Status::Hovered) => color!(0x3b4452),
        _ => TILE,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: if state == button::Status::Disabled {
            DIM
        } else if primary {
            BG
        } else {
            Color::WHITE
        },
        border: border::rounded(8),
        ..Default::default()
    }
}

fn skin(bg: Color) -> container::Style {
    container::Style {
        background: Some(bg.into()),
        border: border::rounded(10),
        ..Default::default()
    }
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let start = s.chars().take(max - 10).collect::<String>();
    let tail = s.chars().rev().take(8).collect::<Vec<_>>();
    format!("{start}…{}", tail.into_iter().rev().collect::<String>())
}

fn clock(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

impl App {
    fn start(&mut self, job: Job) -> Task<Msg> {
        self.busy = true;
        self.page.begin(&job, &mut self.query);
        self.message = "Working…".into();
        let (mut tx, rx) = iced_futures::futures::channel::mpsc::channel(8);
        std::thread::spawn(move || {
            use iced_futures::futures::SinkExt;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                library::run(
                    job,
                    &origin_index::Stop::default(),
                    Default::default(),
                    |s| {
                        // Preserve stage transitions even on a fast, entirely cached rescan.
                        let _ =
                            iced_futures::futures::executor::block_on(tx.send(Msg::Progress(s)));
                    },
                )
            }))
            .map_err(|_| "Media job stopped. Try a smaller folder.".to_string())
            .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = iced_futures::futures::executor::block_on(tx.send(Msg::Done(result)));
        });
        Task::run(rx, |m| m)
    }

    fn update(&mut self, msg: Msg) -> Task<Msg> {
        match msg {
            #[cfg(feature = "ui-smoke")]
            Msg::Rendered => {
                if std::mem::take(&mut self.snapshot_pending) {
                    return window::get_latest()
                        .then(|id| window::screenshot(id.unwrap()).map(Msg::Snapshot));
                }
            }
            #[cfg(feature = "ui-smoke")]
            Msg::Snapshot(shot) => {
                if let Some(path) = std::env::var_os("ORIGIN_SNAPSHOT") {
                    let file = std::fs::File::create_new(path).unwrap();
                    use ::image::ImageEncoder;
                    ::image::codecs::png::PngEncoder::new(file)
                        .write_image(
                            &shot.bytes,
                            shot.size.width,
                            shot.size.height,
                            ::image::ExtendedColorType::Rgba8,
                        )
                        .unwrap();
                }
                return iced::exit();
            }
            Msg::Options => self.imports.expanded = !self.imports.expanded,
            Msg::Rescan => {
                if self.imports.settings.monitor && !self.busy && self.imports.entries.is_empty() {
                    return Task::batch(
                        self.page
                            .roots
                            .clone()
                            .into_iter()
                            .filter(|(_, label)| label.ends_with("online"))
                            .map(|(root, _)| self.imports.update(Control::Add(root)))
                            .collect::<Vec<_>>(),
                    );
                }
            }
            Msg::Control(cmd) => return self.imports.update(cmd),
            Msg::ImportProgress(p) => self.imports.progress = Some(p),
            Msg::Imported(result) => {
                let error = result.as_ref().err().cloned();
                if let Ok(page) = result {
                    self.imports.note = page.note.clone();
                    if !self.busy
                        && (self.page.title.is_empty()
                            || self.page.title == "All media" && self.page.offset == 0)
                    {
                        self.page = page;
                    } else {
                        self.page.roots = page.roots;
                    }
                }
                let task = self.imports.update(Control::End(error));
                #[cfg(feature = "ui-smoke")]
                if std::env::var_os("ORIGIN_SNAPSHOT").is_some() && self.imports.progress.is_none()
                {
                    self.snapshot_pending = true;
                }
                return task;
            }
            Msg::Done(result) => {
                self.busy = false;
                self.percent = None;
                match result {
                    Ok(page) => {
                        self.message = page.note.clone();
                        self.page = page;
                    }
                    Err(e) => {
                        self.message = "Could not finish this request.".into();
                        self.page.error = Some(e);
                    }
                }
                #[cfg(feature = "ui-smoke")]
                if std::env::var_os("ORIGIN_SNAPSHOT").is_some() {
                    if std::env::var_os("ORIGIN_TEST_INSPECT").is_some()
                        && let Some(card) = self.page.cards.first()
                    {
                        return self.inspect(card.path.clone(), card.time.unwrap_or_default());
                    }
                    // A fast job can finish before Iced has rendered its result page.
                    self.snapshot_pending = true;
                }
                return scrollable::snap_to(
                    scrollable::Id::new("gallery"),
                    scrollable::RelativeOffset::START,
                );
            }
            Msg::Progress(progress) => {
                self.message = progress.label;
                self.percent = progress.percent;
            }
            Msg::Back => self.viewer = None,
            Msg::Inspect(p, t) => return self.inspect(p, t),
            Msg::Decoded(id, result) => self.decoded(id, result),
            Msg::Scrub(ms) => self.scrub(ms),
            Msg::Seek => return self.seek(),
            Msg::Query(s) => self.query = s,
            Msg::Copy(s) => {
                self.message = "Path copied".into();
                return iced::clipboard::write(s);
            }
            Msg::Play(path, ms) => {
                self.playing = true;
                self.message =
                    "Previewing up to 10 seconds   ·   Press Q in the player to stop".into();
                return Task::perform(
                    async move { library::play(&path, ms).map_err(|e| format!("{e:#}")) },
                    Msg::Played,
                );
            }
            Msg::Played(result) => {
                self.playing = false;
                if let Err(e) = result {
                    self.message = e;
                } else if self.message.starts_with("Previewing") {
                    self.message = self.page.note.clone();
                }
            }
            Msg::Show(path) => {
                if let Err(e) = library::reveal(&path) {
                    self.message = e.to_string()
                }
            }
            Msg::Cancel => self.busy = false,
            Msg::Sound(q, p) => return self.start(Job::Locate(q, p)),
            Msg::AudioReference(p) => {
                return self.start(Job::SoundSearch(library::SoundQuery::File(p)));
            }
            Msg::Image(p) => return self.start(Job::Visual(Visual::Image(p))),
            Msg::Add(p) => {
                self.busy = false;
                return self.imports.update(Control::Add(p));
            }
            Msg::ConfirmForget(root) => {
                self.query.clear();
                return self.start(Job::Forget(root));
            }
            _ if self.busy || self.viewer.is_some() => {}
            Msg::Words => return self.start(Job::Words(self.query.clone())),
            Msg::Filter(kind) => {
                self.query = format!("kind:{kind}");
                return self.start(Job::Browse(self.query.clone(), 0));
            }
            Msg::Forget(root) if self.imports.entries.is_empty() => {
                self.busy = true;
                return Task::perform(
                    async move {
                        let desc = format!(
                            "Remove {} and its cached index from Origin? Original files will stay on disk.",
                            library::display_path(&root)
                        );
                        let choice = rfd::MessageDialog::new()
                            .set_title("Remove source")
                            .set_description(desc)
                            .set_buttons(rfd::MessageButtons::YesNo)
                            .show();
                        if choice == rfd::MessageDialogResult::Yes {
                            Msg::ConfirmForget(root)
                        } else {
                            Msg::Cancel
                        }
                    },
                    |m| m,
                );
            }
            Msg::Forget(_) => self.message = "Finish or cancel imports first.".into(),
            Msg::ShowWeak => {
                self.page.cards.append(&mut self.page.weak);
                self.page.count = self.page.cards.len();
                self.page.note =
                    "Includes weak matches. Check the source before using a result.".into();
                self.message = self.page.note.clone();
            }
            Msg::All => {
                self.query.clear();
                return self.start(Job::Browse(String::new(), 0));
            }
            Msg::SearchAudio => {
                if !self.query.trim().is_empty() {
                    return self.start(Job::SoundSearch(library::SoundQuery::Text(
                        self.query.trim().to_owned(),
                    )));
                }
                self.busy = true;
                return Task::perform(
                    async {
                        rfd::FileDialog::new()
                            .set_title("Search indexed sounds by example")
                            .add_filter("Reference sound", &["wav", "mp3", "flac"])
                            .pick_file()
                    },
                    |p| p.map_or(Msg::Cancel, Msg::AudioReference),
                );
            }
            Msg::PickSound => {
                self.busy = true;
                return Task::perform(
                    async {
                        let query = rfd::FileDialog::new()
                            .set_title("1 of 2   •   Choose a sound effect (20 ms to 10 seconds)")
                            .add_filter("Reference sound", &["wav", "mp3", "flac"])
                            .pick_file()?;
                        let track = rfd::FileDialog::new()
                            .set_title("2 of 2   •   Choose the video or recording to search")
                            .add_filter("Search in", &["mp4", "mov", "wav", "mp3", "flac"])
                            .pick_file()?;
                        Some((query, track))
                    },
                    |paths: Option<(PathBuf, PathBuf)>| {
                        paths.map_or(Msg::Cancel, |(q, t)| Msg::Sound(q, t))
                    },
                );
            }
            #[cfg(windows)]
            Msg::PasteImage => return self.start(Job::Visual(Visual::Clipboard)),
            Msg::PickImage => {
                self.busy = true;
                return Task::perform(
                    async {
                        rfd::FileDialog::new()
                            .add_filter("Reference image", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                    },
                    |p| p.map_or(Msg::Cancel, Msg::Image),
                );
            }
            Msg::Search if !self.query.trim().is_empty() => {
                return self.start(Job::Visual(Visual::Text(self.query.trim().to_owned())));
            }
            Msg::Names | Msg::Search => return self.start(Job::Browse(self.query.clone(), 0)),
            Msg::Browse(n) => {
                return self.start(Job::Browse(self.page.filter.clone().unwrap_or_default(), n));
            }
            Msg::Pick => {
                self.busy = true;
                return Task::perform(async { rfd::FileDialog::new().pick_folder() }, |p| {
                    p.map_or(Msg::Cancel, Msg::Add)
                });
            }
        }
        Task::none()
    }

    fn action(&self, label: &str, msg: Msg, primary: bool) -> Element<'static, Msg> {
        button(text(label.to_owned()).size(15))
            .padding([10, 15])
            .on_press_maybe((!self.busy).then_some(msg))
            .style(move |_, s| style(primary, s))
            .into()
    }

    fn view(&self) -> Element<'_, Msg> {
        if let Some(v) = &self.viewer {
            return v.view(self);
        }
        let mut folders = self.imports.panel();
        for (path, status) in &self.page.roots {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            folders = folders
                .push(
                    button(
                        column![
                            text(short(&name, 20)).size(15),
                            text(status).size(13).color(DIM),
                            text("Refresh").size(13).color(ACCENT)
                        ]
                        .spacing(3),
                    )
                    .width(Fill)
                    .padding(12)
                    .style(|_, s| style(false, s))
                    .on_press_maybe((!self.busy).then(|| Msg::Add(path.clone()))),
                )
                .push(
                    button(text("Remove from library").size(12))
                        .style(button::text)
                        .on_press_maybe(
                            (!self.busy && self.imports.entries.is_empty())
                                .then(|| Msg::Forget(path.clone())),
                        ),
                );
        }
        let side = container(
            column![
                row![
                    image(self.logo.clone()).width(40).height(40),
                    text("Origin").size(28)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
                self.action("+   Add folder", Msg::Pick, true),
                self.action("All media", Msg::All, false),
                row![
                    button(text("Video").size(13))
                        .on_press(Msg::Filter("video"))
                        .style(button::secondary),
                    button(text("Image").size(13))
                        .on_press(Msg::Filter("image"))
                        .style(button::secondary),
                    button(text("Audio").size(13))
                        .on_press(Msg::Filter("audio"))
                        .style(button::secondary)
                ]
                .spacing(5),
                row![
                    self.action("Sound AI", Msg::SearchAudio, false),
                    self.action("Words", Msg::Words, false)
                ]
                .spacing(5),
                self.action("Find sound", Msg::PickSound, false),
                text("SOURCE FOLDERS").size(12).color(DIM),
                scrollable(folders).height(Fill),
                button(
                    text(if self.imports.expanded {
                        "Hide options"
                    } else {
                        "Import options"
                    })
                    .size(14)
                )
                .on_press(Msg::Options)
                .style(button::text)
            ]
            .spacing(15),
        )
        .width(224)
        .height(Fill)
        .padding(20)
        .style(|_| skin(PANEL));
        let search = row![
            text_input("Describe a scene or enter a file name…", &self.query)
                .on_input(Msg::Query)
                .on_submit(Msg::Search)
                .padding(12)
                .size(16),
            self.action("AI search", Msg::Search, true),
            self.action("File name", Msg::Names, false),
            self.action("Use image", Msg::PickImage, false)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        #[cfg(windows)]
        let search = search.push(self.action("Paste", Msg::PasteImage, false));
        let title = if self.page.title.is_empty() {
            "Your library".to_owned()
        } else {
            short(&self.page.title, 52)
        };
        let mut header = row![text(title).size(24), horizontal_space()]
            .align_y(Alignment::Center)
            .spacing(8);
        if !self.page.weak.is_empty() {
            header = header.push(self.action(
                &format!("Show weak ({})", self.page.weak.len()),
                Msg::ShowWeak,
                false,
            ));
        }
        if self.page.offset > 0 {
            header = header.push(self.action(
                "Prev",
                Msg::Browse(self.page.offset.saturating_sub(PAGE)),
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
                .color(DIM)
                .size(14),
            );
        }
        if self.page.offset + PAGE < self.page.count {
            header = header.push(self.action("Next", Msg::Browse(self.page.offset + PAGE), false));
        }
        let mut grid = Column::new().spacing(14);
        if self.page.cards.is_empty() {
            let mut actions = Row::new().spacing(12);
            let (lead, tip) = if let Some(error) = &self.page.error {
                actions = actions.push(self.action("All media", Msg::All, false));
                ("Request failed", error.as_str())
            } else if self.busy {
                ("Working…", self.message.as_str())
            } else if !self.page.weak.is_empty() {
                ("No strong matches", self.page.note.as_str())
            } else if self.imports.progress.is_some()
                && self.page.roots.is_empty()
                && self.page.title.is_empty()
            {
                (
                    "Indexing in background",
                    "Choose All media to browse completed files, or search while the import runs.",
                )
            } else if self.page.roots.is_empty() {
                actions = actions.push(self.action("+   Add folder", Msg::Pick, true));
                if let Some(path) = &self.demo {
                    actions = actions.push(self.action("Load demo", Msg::Add(path.clone()), false));
                }
                (
                    "Start with a media folder",
                    "Choose a small folder of photos, videos or sound effects.\nOrigin keeps the index on this computer.",
                )
            } else if self.page.filter.is_none() && !self.page.note.is_empty() {
                ("No matches", self.page.note.as_str())
            } else {
                ("No matches", "Try a shorter name or clear your search.")
            };
            if let Some(percent) = self.percent {
                grid = grid
                    .push(iced::widget::progress_bar(0.0..=100.0, f32::from(percent)).height(8));
            }
            grid = grid.push(
                container(
                    column![
                        vertical_space().height(48),
                        image(self.logo.clone()).width(72).height(72),
                        text(lead).size(26),
                        text(tip).size(16).color(DIM).align_x(Alignment::Center),
                        actions,
                        vertical_space().height(48)
                    ]
                    .spacing(18)
                    .align_x(Alignment::Center),
                )
                .center_x(Fill)
                .style(|_| skin(PANEL)),
            );
        }
        for chunk in self.page.cards.chunks(3) {
            let mut line = Row::new().spacing(14);
            for card in chunk {
                let preview: Element<'_, Msg> = match &card.preview {
                    Some(h) => image(h.clone())
                        .width(Fill)
                        .height(122)
                        .content_fit(iced::ContentFit::Contain)
                        .into(),
                    None => container(
                        text(if card.kind == "audio" {
                            "Listen".to_string()
                        } else {
                            card.kind.to_uppercase()
                        })
                        .size(20)
                        .color(ACCENT),
                    )
                    .center_x(Fill)
                    .center_y(122)
                    .into(),
                };
                let play = || {
                    (!self.playing && !self.busy)
                        .then(|| Msg::Play(card.path.clone(), card.time.unwrap_or_default()))
                };
                let inspect = || Msg::Inspect(card.path.clone(), card.time.unwrap_or_default());
                let preview: Element<'_, Msg> = if card.kind == "audio" || card.kind == "video" {
                    button(preview)
                        .width(Fill)
                        .padding(0)
                        .on_press_maybe(play())
                        .style(|_, s| style(false, s))
                        .into()
                } else {
                    button(preview)
                        .width(Fill)
                        .padding(0)
                        .on_press_maybe((!self.busy).then(inspect))
                        .style(|_, s| style(false, s))
                        .into()
                };
                let name = card.path.file_name().unwrap_or_default().to_string_lossy();
                let path = library::display_path(&card.path);
                let folder = card
                    .path
                    .parent()
                    .map(library::display_path)
                    .unwrap_or_default();
                let label = card
                    .time
                    .map(clock)
                    .unwrap_or_else(|| card.kind.to_uppercase());
                let control: Element<'_, Msg> = if card.kind == "video" {
                    button(text(format!("Play  {label}")).size(13))
                        .padding([5, 2])
                        .on_press_maybe(play())
                        .style(button::text)
                        .into()
                } else {
                    text(label).size(13).color(ACCENT).into()
                };
                let mut info = column![
                    preview,
                    button(text(short(&name, 26)).size(15))
                        .padding(0)
                        .on_press_maybe((!self.busy).then(inspect))
                        .style(button::text),
                    iced::widget::tooltip(
                        text(short(
                            folder.rsplit(['/', '\\']).next().unwrap_or_default(),
                            28
                        ))
                        .size(13)
                        .color(DIM),
                        container(text(folder).size(13))
                            .padding(8)
                            .style(|_| skin(TILE)),
                        iced::widget::tooltip::Position::Top,
                    ),
                    row![
                        control,
                        horizontal_space(),
                        button(text("Copy").size(13))
                            .on_press(Msg::Copy(path))
                            .style(button::text),
                        button(text("Show").size(13))
                            .on_press(Msg::Show(card.path.clone()))
                            .style(button::text)
                    ]
                    .align_y(Alignment::Center)
                ]
                .spacing(7);
                if !card.detail.is_empty() {
                    info = info.push(text(&card.detail).size(13).color(DIM));
                }
                line = line.push(
                    container(info)
                        .width(Fill)
                        .padding(10)
                        .style(|_| skin(PANEL)),
                );
            }
            for _ in chunk.len()..3 {
                line = line.push(horizontal_space());
            }
            grid = grid.push(line);
        }
        let mut status = Column::new().spacing(5);
        if let Some(progress) = &self.imports.progress {
            status = status.push(text(&progress.label).size(14).color(ACCENT));
            if let Some(percent) = progress.percent {
                status = status
                    .push(iced::widget::progress_bar(0.0..=100.0, f32::from(percent)).height(5));
            }
        } else if !self.imports.note.is_empty() {
            status = status.push(text(short(&self.imports.note, 100)).size(13).color(ACCENT));
        }
        let content = column![
            search,
            status,
            header,
            scrollable(grid)
                .id(scrollable::Id::new("gallery"))
                .width(Fill)
                .height(Fill),
            text(short(&self.message, 120))
                .size(14)
                .color(if self.busy { ACCENT } else { DIM })
        ]
        .spacing(16);
        container(row![
            side,
            container(content).width(Fill).height(Fill).padding(24)
        ])
        .width(Fill)
        .height(Fill)
        .style(|_| skin(BG))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_search_invalidates_previous_hits_before_failure() {
        for job in [
            Job::Locate("q.wav".into(), "silent.mp4".into()),
            Job::Visual(Visual::Image("q.png".into())),
            Job::Visual(Visual::Text("cat".into())),
        ] {
            let mut app = App {
                query: "cat".into(),
                page: Page {
                    roots: vec![("demo".into(), "online".into())],
                    cards: vec![library::Card {
                        path: "old.mp4".into(),
                        kind: "video".into(),
                        time: Some(18701),
                        preview: None,
                        detail: String::new(),
                    }],
                    count: 1,
                    ..Page::default()
                },
                busy: true,
                playing: false,
                preview_id: 0,
                viewer: None,
                demo: None,
                message: String::new(),
                imports: Imports::default(),
                percent: None,
                #[cfg(feature = "ui-smoke")]
                snapshot_pending: false,
                logo: image::Handle::from_rgba(1, 1, vec![0; 4]),
            };
            let _ = app.update(Msg::Cancel);
            assert_eq!(app.query, "cat");
            assert_eq!(app.page.cards.len(), 1);
            app.page.begin(&job, &mut app.query);
            assert!(app.page.cards.is_empty());
            assert_eq!(
                app.query.is_empty(),
                !matches!(job, Job::Visual(Visual::Text(_)))
            );
            let _ = app.update(Msg::Done(Err("silent".into())));
            assert_eq!(app.page.error.as_deref(), Some("silent"));
            assert_eq!(app.page.count, 0);
            assert_eq!(app.page.roots.len(), 1);
        }
    }

    #[test]
    fn time_and_unicode_labels() {
        assert_eq!(clock(3_723_045), "01:02:03.045");
        assert_eq!(short("mèo.png", 10), "mèo.png");
        assert!(short("Đường về nhà tới tháng trước.mp4", 16).ends_with(".mp4"));
    }
}
