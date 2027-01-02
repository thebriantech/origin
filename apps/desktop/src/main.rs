#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod appearance;
use appearance::{Appearance, Palette};
mod details;
mod gallery;
mod guidance;
use guidance::Feature;
use packs::{Pack, components::Tool};
mod icons;
mod imports;
mod options;
use gallery::Mode;
mod library;
mod manager;
mod packs;
mod skim;
mod viewer;
use imports::{Control, Imports};

use iced::{
    Alignment, Color, Element, Fill, Font, Size, Task, border,
    widget::{
        Column, Row, button, column, container, horizontal_space, image, row, scrollable, text,
        text_input, vertical_space,
    },
    window,
};
use library::{Job, PAGE, Page, Visual};
use std::path::PathBuf;

const BRAND: &[u8] = include_bytes!("../../../assets/brand/origin.png");
fn escape(key: iced::keyboard::Key, msg: Msg) -> Option<Msg> {
    (key == iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape)).then_some(msg)
}

fn main() -> iced::Result {
    packs::configure();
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
    let application = application.subscription(|_app| {
        let mut events = vec![window::resize_events().map(|(_, size)| Msg::Width(size.width))];
        events.extend(_app.hover.subscription(&_app.page));
        if _app.manager.open || _app.imports.options_open {
            events.push(iced::keyboard::on_key_press(if _app.manager.open {
                |key, _| escape(key, Msg::Models(manager::Action::Close))
            } else {
                |key, _| escape(key, Msg::Options)
            }));
        } else if _app.viewer.is_some() {
            events.push(iced::keyboard::on_key_press(viewer::shortcut));
        } else {
            events.push(iced::event::listen_with(|event, _, _| {
                if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
                    key,
                    modifiers,
                    ..
                }) = event
                    && modifiers.command()
                    && !modifiers.alt()
                    && !modifiers.shift()
                {
                    use iced::keyboard::Key::Character;
                    return match key.as_ref() {
                        Character("f" | "F") => Some(Msg::Focus),
                        Character("1") => Some(Msg::Mode(Mode::Scenes)),
                        Character("2") => Some(Msg::Mode(Mode::Names)),
                        Character("3") => Some(Msg::Mode(Mode::Sounds)),
                        Character("4") => Some(Msg::Mode(Mode::Words)),
                        #[cfg(windows)]
                        Character("v" | "V")
                            if clipboard_win::is_format_avail(
                                clipboard_win::formats::CF_BITMAP,
                            ) =>
                        {
                            Some(Msg::PasteImage)
                        }
                        _ => None,
                    };
                }
                None
            }));
        }
        #[cfg(feature = "ui-smoke")]
        if _app.snapshot_pending {
            events.push(window::frames().map(|_| Msg::Rendered));
        }
        iced::Subscription::batch(events)
    });
    let size = Size::new(1190., 798.);
    #[cfg(feature = "ui-smoke")]
    let size = match std::env::var("ORIGIN_TEST_WINDOW").as_deref() {
        Ok("small") => Size::new(940., 580.),
        Ok("wide") => Size::new(1440., 850.),
        _ => size,
    };
    application
        .window(window::Settings {
            icon,
            size,
            min_size: Some(Size::new(940., 580.)),
            position: window::Position::Centered,
            ..Default::default()
        })
        .default_font(if cfg!(windows) {
            Font::with_name("Segoe UI")
        } else {
            Font::DEFAULT
        })
        .theme(|app| app.appearance.theme())
        .run_with(move || {
            let mut app = App {
                manager: Default::default(),
                hover: Default::default(),
                appearance: Appearance::load(),
                query: String::new(),
                page: Page::default(),
                mode: Mode::Scenes,
                width: size.width,
                busy: false,
                demo: std::env::current_exe()
                    .ok()
                    .and_then(|p| p.parent().map(|dir| dir.join("Demo")))
                    .filter(|dir| dir.is_dir()),
                volume: 55,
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
    Models(manager::Action),
    EnterTile(usize),
    LeaveTile(usize),
    Skim(usize, f32),
    Sheet(u64, skim::Frames),
    Advance(u64),
    ToggleTheme,
    ToggleDetails,
    Width(f32),
    Focus,
    Mode(Mode),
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
    Jump(u64),
    Decoded(u64, Option<viewer::Clip>, Result<viewer::Preview, String>),
    Play(PathBuf, u64),
    Transport(viewer::Action),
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
    manager: manager::Manager,
    hover: skim::Hover,
    appearance: Appearance,
    mode: Mode,
    width: f32,
    query: String,
    page: Page,
    busy: bool,
    volume: u8,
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

fn style(p: Palette, primary: bool, state: button::Status) -> button::Style {
    let bg = match (primary, state) {
        (_, button::Status::Disabled) => p.tile,
        (true, button::Status::Hovered) => p.highlight,
        (true, _) => p.accent,
        (_, button::Status::Hovered) => p.hover,
        _ => p.tile,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: if state == button::Status::Disabled {
            p.dim
        } else if primary {
            p.bg
        } else {
            p.ink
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
        self.mode = match &job {
            Job::Browse(q, _) if !q.is_empty() => Mode::Names,
            Job::Words(_) => Mode::Words,
            Job::SoundSearch(_) | Job::Locate(..) => Mode::Sounds,
            _ => Mode::Scenes,
        };
        self.hover.reset();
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
        if (!self.manager.open || matches!(msg, Msg::Pick))
            && let Some(feature) = self.setup_for(&msg)
        {
            if matches!(msg, Msg::Image(_) | Msg::AudioReference(_) | Msg::Add(_)) {
                self.busy = false;
            }
            return self.manage(manager::Action::Explain(feature));
        }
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
            Msg::Models(action) => return self.manage(action),
            Msg::EnterTile(slot) if !self.busy && self.viewer.is_none() => self.hover.enter(slot),
            Msg::EnterTile(_) => {}
            Msg::LeaveTile(slot) => self.hover.leave(slot),
            Msg::Skim(slot, pos) => self.hover.scrub(slot, pos),
            Msg::Sheet(id, frames) => {
                let _ready = self.hover.ready(id, frames);
                #[cfg(feature = "ui-smoke")]
                if std::env::var_os("ORIGIN_TEST_HOVER").is_some() {
                    assert!(_ready, "test clip requires cached frames");
                    self.hover.scrub(0, 0.65);
                    self.snapshot_pending = true;
                }
            }
            Msg::Advance(id) => self.hover.advance(id),
            Msg::Width(width) => self.width = width,
            Msg::Focus if self.viewer.is_none() => {
                return text_input::focus(text_input::Id::new("query"));
            }
            Msg::Focus => {}
            Msg::Mode(mode) if !self.busy && self.viewer.is_none() => {
                if self.mode == Mode::Names
                    && mode != Mode::Names
                    && matches!(
                        self.query.as_str(),
                        "kind:video" | "kind:image" | "kind:audio"
                    )
                {
                    self.query.clear();
                }
                self.mode = mode;
                return text_input::focus(text_input::Id::new("query"));
            }
            Msg::Mode(_) => {}
            Msg::ToggleDetails => {
                if let Some(v) = &mut self.viewer {
                    v.toggle_details();
                }
            }
            Msg::ToggleTheme => {
                if self.appearance.toggle().is_err() {
                    self.message =
                        "Theme changed for this session. Could not save preference.".into();
                }
            }
            Msg::Options => {
                self.imports.options_open = !self.imports.options_open;
                self.hover.reset();
                if !self.imports.options_open {
                    return text_input::focus(text_input::Id::new("query"));
                }
            }
            Msg::Rescan => {
                if self.manager.stop.is_none()
                    && self.imports.settings.monitor
                    && !self.busy
                    && self.imports.entries.is_empty()
                {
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
                        self.hover.reset();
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
                    if let Ok(mode) = std::env::var("ORIGIN_TEST_MODELS") {
                        self.imports.options_open = mode == "options";
                        if !self.imports.options_open {
                            let action = match mode.as_str() {
                                "sound" => manager::Action::Explain(Feature::Model(Pack::Sound)),
                                "words" => manager::Action::Explain(Feature::Words),
                                _ => manager::Action::Open,
                            };
                            let _ = self.manage(action);
                        }
                    }
                    if std::env::var_os("ORIGIN_TEST_HOVER").is_some() {
                        self.hover.enter(0);
                        return Task::none();
                    }
                    if std::env::var_os("ORIGIN_TEST_PLAY").is_some()
                        && let Some(card) = self.page.cards.first()
                    {
                        return self
                            .update(Msg::Play(card.path.clone(), self.page.start_time(card)));
                    }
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
            Msg::Back => return self.close_viewer(),
            Msg::Inspect(p, t) => {
                self.hover.reset();
                return self.inspect(p, t);
            }
            Msg::Jump(ms) => {
                self.scrub(ms);
                return self.seek();
            }
            Msg::Decoded(id, clip, result) => return self.decoded(id, clip, result),
            Msg::Scrub(ms) => self.scrub(ms),
            Msg::Seek => return self.seek(),
            Msg::Query(s) => self.query = s,
            Msg::Copy(s) => {
                self.message = "Path copied".into();
                return iced::clipboard::write(s);
            }
            Msg::Play(path, ms) => {
                self.hover.reset();
                let task = self.inspect(path, ms);
                if let Some(viewer) = &mut self.viewer {
                    viewer.autoplay = true;
                }
                return task;
            }
            Msg::Transport(action) => return self.transport(action),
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
                self.manager.open = false;
                self.imports.options_open = false;
                self.busy = true;
                return Task::perform(async { rfd::FileDialog::new().pick_folder() }, |p| {
                    p.map_or(Msg::Cancel, Msg::Add)
                });
            }
        }
        Task::none()
    }

    fn action(&self, label: &str, msg: Msg, primary: bool) -> Element<'static, Msg> {
        let p = self.appearance.palette();
        button(text(label.to_owned()).size(15))
            .padding([8, 14])
            .on_press_maybe((!self.busy).then_some(msg))
            .style(move |_, s| style(p, primary, s))
            .into()
    }

    fn view(&self) -> Element<'_, Msg> {
        if self.manager.open {
            return self.model_view();
        }
        if self.imports.options_open {
            return self.options_view();
        }
        if let Some(v) = &self.viewer {
            return v.view(self);
        }
        let p = self.appearance.palette();
        let side = self.sidebar();
        let search = self.search_bar();
        let header = self.gallery_header();
        let mut grid = Column::new().spacing(20);
        if self.page.cards.is_empty() {
            let mut actions = Row::new().spacing(12);
            let (lead, tip) = if let Some(error) = &self.page.error {
                actions = actions
                    .push(self.action("All media", Msg::All, false))
                    .push(if self.mode == Mode::Words {
                        self.action("Set up Words", Feature::Words.message(), true)
                    } else {
                        self.action("AI models", Msg::Models(manager::Action::Open), true)
                    });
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
                actions = actions.push(self.action("Add folder", Msg::Pick, true));
                if self.missing_mode(Mode::Scenes).is_some()
                    || self.missing_mode(Mode::Sounds).is_some()
                {
                    actions = actions.push(self.action(
                        "Set up AI",
                        Msg::Models(manager::Action::Open),
                        false,
                    ));
                }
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
                        text(lead).size(26).font(gallery::bold()),
                        text(tip).size(16).color(p.dim).align_x(Alignment::Center),
                        actions,
                        vertical_space().height(48)
                    ]
                    .spacing(18)
                    .align_x(Alignment::Center),
                )
                .center_x(Fill)
                .style(move |_| skin(p.panel)),
            );
        }
        grid = self.results(grid);
        let mut status = Column::new().spacing(5);
        if let Some(progress) = &self.imports.progress {
            status = status.push(text(&progress.label).size(14).color(p.accent));
            if let Some(percent) = progress.percent {
                status = status
                    .push(iced::widget::progress_bar(0.0..=100.0, f32::from(percent)).height(5));
            }
        } else if !self.imports.note.is_empty() {
            status = status.push(
                text(short(&self.imports.note, 100))
                    .size(13)
                    .color(p.accent),
            );
        }
        let content = column![
            search,
            status,
            header,
            scrollable(grid)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new().width(6).scroller_width(6)
                ))
                .id(scrollable::Id::new("gallery"))
                .width(Fill)
                .height(Fill),
            text(short(&self.message, 106))
                .size(14)
                .color(if self.busy { p.accent } else { p.dim })
        ]
        .spacing(12);
        container(row![
            side,
            container(content)
                .width(Fill)
                .height(Fill)
                .padding([20, 24])
        ])
        .width(Fill)
        .height(Fill)
        .style(move |_| skin(p.bg))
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
                manager: Default::default(),
                hover: Default::default(),
                appearance: Appearance::Dark,
                query: "cat".into(),
                mode: Mode::Scenes,
                width: 1190.,
                page: Page {
                    roots: vec![("demo".into(), "online".into())],
                    cards: vec![library::Card {
                        path: "old.mp4".into(),
                        kind: "video".into(),
                        asset: None,
                        time: Some(18701),
                        duration: None,
                        preview: None,
                        detail: String::new(),
                    }],
                    count: 1,
                    ..Page::default()
                },
                busy: true,
                volume: 55,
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
