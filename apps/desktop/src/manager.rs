use super::*;
use gallery::bold;
use iced::widget::column;
use icons::Icon;
use origin_index::Stop;
use packs::{
    PACKS, Pack,
    components::{TOOLS, Tool},
};

#[derive(Debug, Clone)]
pub enum Action {
    Open,
    Explain(Feature),
    Enable(Feature),
    Close,
    Install(Option<Pack>),
    AddTool(Tool),
    Remove(Pack),
    Confirm(Pack),
    Cancel,
    Progress(String, u8),
    Finished(Result<(), String>),
    Refresh,
}

#[derive(Default)]
pub struct Manager {
    pub open: bool,
    pub stop: Option<Stop>,
    confirm: Option<Pack>,
    removing: bool,
    status: String,
    percent: u8,
    failed: bool,
    installed: bool,
    installing: Option<Tool>,
    tools: Tools,
    focus: Option<Feature>,
}

struct Tools([bool; 4], [bool; 3]);
impl Default for Tools {
    fn default() -> Self {
        let runtime = packs::dependencies().0;
        Self(TOOLS.map(Tool::ready), PACKS.map(|p| runtime && p.ready()))
    }
}
impl Manager {
    pub fn ready(&self, feature: Feature) -> bool {
        match feature {
            Feature::Model(p) => {
                self.tools.1[p as usize] && (p == Pack::Language || self.available(Tool::Media))
            }
            Feature::Worker(t) => self.available(t),
            Feature::Words => {
                self.ready(Feature::Model(Pack::Language))
                    && self.available(Tool::Ocr)
                    && self.available(Tool::Speech)
            }
        }
    }
    pub fn available(&self, t: Tool) -> bool {
        self.tools.0[t as usize]
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        if let Some(s) = &self.stop {
            s.request()
        }
    }
}

fn show_status() -> Task<Msg> {
    scrollable::snap_to(
        scrollable::Id::new("setup"),
        scrollable::RelativeOffset::START,
    )
}

impl App {
    pub fn manage(&mut self, action: Action) -> Task<Msg> {
        use Action::*;
        let m = &mut self.manager;
        match action {
            Open | Explain(_) => {
                let focus = if let Explain(f) = action {
                    Some(f)
                } else {
                    None
                };
                if m.stop.is_none() && m.focus != focus {
                    m.status.clear();
                    m.installed = false;
                }
                m.focus = focus;
                self.hover.reset();
                m.open = true;
                m.tools = Tools::default();
                m.confirm = None;
                return show_status();
            }
            Close => {
                m.open = false;
                m.confirm = None;
                if self.viewer.is_none() && !self.imports.options_open && !self.busy {
                    return text_input::focus(text_input::Id::new("query"));
                }
            }
            Cancel => {
                if let Some(stop) = &m.stop {
                    stop.request();
                    m.status = "Stopping download…".into()
                } else {
                    m.confirm = None
                }
            }
            Progress(label, n) => {
                m.status = label;
                m.percent = n;
            }
            Finished(result) => {
                m.tools = Tools::default();
                let component = m.installing.take();
                let cancelled = m.stop.take().is_some_and(|s| s.check().is_err());
                m.failed = result.is_err() && !cancelled;
                m.status = match result {
                    Err(_) if cancelled => {
                        "Download cancelled. Completed packs are still available.".into()
                    }
                    Err(err) => err,
                    Ok(()) if component==Some(Tool::Ocr) && cfg!(windows) && !m.available(Tool::Ocr) =>
                        "In Windows, add a supported language and install its OCR data. Reopen this screen to check again.".into(),
                    Ok(()) if component == Some(Tool::Playback) => {
                        "Playback ready. Return to your media to start playing.".into()
                    }
                    Ok(()) if (component == Some(Tool::Speech) && !self.imports.settings.speech)
                        || (component == Some(Tool::Ocr) && !self.imports.settings.ocr) => {
                        "Installed. Choose Enable for imports below to start indexing this feature.".into()
                    }
                    Ok(()) if !m.removing && self.imports.options_open
                        && m.focus == Some(Feature::Model(Pack::Sound))
                        && !self.imports.settings.tracks => {
                        "CLAP is ready. Enable audio from videos for future imports.".into()
                    }
                    Ok(()) if m.removing => {
                        "Model removed. Your catalog and media are unchanged.".into()
                    }
                    Ok(()) => {
                        m.installed = true;
                        if self.page.roots.is_empty() {
                            "Ready to search. Add a folder to index your media.".into()
                        } else {
                            "Setup complete. Refresh existing folders to index them with the new models.".into()
                        }
                    }
                }
            }
            _ if m.stop.is_some() || self.busy || self.imports.progress.is_some() => {}
            Enable(feature) => {
                if m.ready(feature) {
                    let mut s = self.imports.settings;
                    match feature {
                        Feature::Worker(Tool::Ocr) => s.ocr = true,
                        Feature::Worker(Tool::Speech) => s.speech = true,
                        Feature::Model(Pack::Sound) => s.tracks = true,
                        _ => return Task::none(),
                    }
                    let task = self.imports.update(Control::Configure(s));
                    if self.imports.save_error.is_some() {
                        m.failed = true;
                        m.status = self.imports.note.clone();
                        return task;
                    }
                    m.installed = true;
                    m.failed = false;
                    m.removing = false;
                    m.status =
                        "Enabled for new imports. Refresh existing folders to index them.".into();
                    return Task::batch([show_status(), task]);
                }
            }
            Refresh => {
                self.imports.options_open = false;
                m.open = false;
                m.installed = false;
                m.status.clear();
                let roots = self.page.roots.clone();
                return Task::batch(
                    roots
                        .into_iter()
                        .filter(|(_, status)| status.ends_with("online"))
                        .map(|(path, _)| self.imports.update(Control::Add(path)))
                        .collect::<Vec<_>>(),
                );
            }
            Remove(pack) => m.confirm = Some(pack),
            Install(_) | Confirm(_) | AddTool(_) => {
                let tool = if let AddTool(t) = action {
                    Some(t)
                } else {
                    None
                };
                m.installing = tool;
                m.installed = false;
                let (list, remove) = match action {
                    AddTool(_) => (vec![], false),
                    Install(Some(p)) => (vec![p], false),
                    Install(None) => (PACKS.to_vec(), false),
                    Confirm(p) if m.confirm == Some(p) => (vec![p], true),
                    _ => return Task::none(),
                };
                let stop = Stop::default();
                m.stop = Some(stop.clone());
                m.status = if remove {
                    "Removing model…"
                } else {
                    "Checking local files…"
                }
                .into();
                m.percent = 0;
                m.removing = remove;
                m.failed = false;
                m.confirm = None;
                let (mut tx, rx) = iced_futures::futures::channel::mpsc::channel(4);
                std::thread::spawn(move || {
                    use iced_futures::futures::{SinkExt, executor::block_on};
                    let mut report = |label, n| {
                        if let Err(e) = tx.try_send(Msg::Models(Progress(label, n)))
                            && e.is_disconnected()
                        {
                            stop.request()
                        }
                    };
                    let result = match tool {
                        Some(t) => t.install(&stop, &mut report),
                        None => packs::run(&list, remove, &stop, &mut report),
                    }
                    .map_err(|e| format!("{e:#}"));
                    let _ = block_on(tx.send(Msg::Models(Finished(result))));
                });
                return Task::batch([show_status(), Task::run(rx, |m| m)]);
            }
        }
        Task::none()
    }

    pub fn model_view(&self) -> Element<'_, Msg> {
        use Action::*;
        let p = self.appearance.palette();
        let m = &self.manager;
        let active = m.stop.is_some();
        let locked = active || self.imports.progress.is_some() || self.busy;
        let command = |label: &str, action: Action, primary: bool, enabled: bool| {
            button(text(label.to_string()).size(14).font(bold()))
                .padding([10, 16])
                .on_press_maybe(enabled.then_some(Msg::Models(action)))
                .style(move |_, s| style(p, primary, s))
        };
        let ready = PACKS.iter().filter(|pack| pack.ready()).count();
        let (runtime, tools) = packs::dependencies();
        let all = ready == 3 && runtime && tools;
        let back = if self.imports.options_open {
            "Back to options"
        } else if self.viewer.is_some() {
            "Back to preview"
        } else {
            "Back to library"
        };
        let mut content = column![
            row![image(self.logo.clone()).width(32).height(32),text("AI models & tools").size(27).font(bold()),horizontal_space(),
                self.theme_switch(),command(back,Close,false,true)].spacing(12).align_y(Alignment::Center),
            text("Search runs on this computer. Downloads contact GitHub and Hugging Face. Your media stays here.").color(p.dim).size(14),
        ].spacing(15).max_width(880);
        let mut extras = Vec::new();
        if !runtime {
            extras.push(if cfg!(windows) {
                "ONNX Runtime (75 MiB)"
            } else {
                "ONNX Runtime (8 MiB)"
            })
        }
        if !tools {
            extras.push(if cfg!(windows) {
                "FFmpeg (114 MiB)"
            } else {
                "FFmpeg (153 MiB)"
            })
        }
        let note = if extras.is_empty() {
            "ONNX Runtime and FFmpeg detected".into()
        } else {
            format!("Included with setup   ·   {}", extras.join(" and "))
        };
        let mut summary = column![
            row![
                column![
                    text(format!("{ready} of 3 models installed"))
                        .font(bold())
                        .size(18),
                    text(note.clone()).size(13).color(p.dim)
                ]
                .spacing(5)
                .width(Fill),
                command(
                    if all {
                        "Check models"
                    } else {
                        "Install 3 models"
                    },
                    Install(None),
                    true,
                    !locked
                )
            ]
            .align_y(Alignment::Center)
            .spacing(14)
        ]
        .spacing(10);
        if let Some(f) = m.focus {
            let mut note_text = if m.ready(f) && f != Feature::Words {
                "This component is installed.".to_owned()
            } else {
                f.hint().to_owned()
            };
            if matches!(f, Feature::Model(_) | Feature::Words) && !extras.is_empty() {
                note_text.push_str(&format!("  {note}."));
            }
            summary = column![
                row![
                    text(f.title()).size(18).font(bold()),
                    horizontal_space(),
                    command("All components", Open, false, true)
                ]
                .align_y(Alignment::Center),
                text(note_text).size(14)
            ]
            .spacing(8);
        }
        if active {
            summary =
                summary.push(iced::widget::progress_bar(0.0..=100.0, m.percent as f32).height(5));
        }
        if self.imports.progress.is_some() {
            summary = summary
                .push(text("Setup will be available when the current import finishes.").size(14));
        } else if !m.status.is_empty() {
            let mut status = row![text(&m.status).size(14).width(Fill).color(if m.failed {
                p.ink
            } else {
                p.dim
            })]
            .align_y(Alignment::Center)
            .spacing(8);
            if active {
                if !m.installing.is_some_and(Tool::system_dialog) {
                    status = status.push(command("Cancel", Cancel, false, true));
                }
            } else if m.installed && !m.failed && !m.removing {
                if !m.available(Tool::Media) {
                    status = status.push(command(
                        "Install media tools",
                        AddTool(Tool::Media),
                        true,
                        !locked,
                    ));
                } else if self.page.roots.is_empty() {
                    status = status.push(self.action("Add folder", Msg::Pick, true))
                } else if self.page.roots.iter().any(|(_, s)| s.ends_with("online")) {
                    status = status.push(command("Refresh folders", Refresh, true, !locked))
                }
            }
            summary = summary.push(status);
        }
        content = content.push(
            container(summary)
                .padding(18)
                .style(move |_| skin(p.selected)),
        );
        for pack in PACKS
            .into_iter()
            .filter(|p| m.focus.is_none_or(|f| f.includes(Feature::Model(*p))))
        {
            let (icon, name, description) = match pack {
                Pack::Vision => (
                    Icon::Photo,
                    "SigLIP 2",
                    "Find a photo or scene from a description or screenshot.",
                ),
                Pack::Sound => (
                    Icon::Audio,
                    "CLAP",
                    "Search by sound sample or describe an effect.",
                ),
                Pack::Language => (
                    Icon::Words,
                    "Multilingual CLIP",
                    "Match existing captions and transcripts across languages.",
                ),
            };
            let external = pack.external().is_some();
            let installed = pack.ready();
            let label = if pack.outdated() {
                "Update"
            } else if external && !installed {
                "Verify"
            } else if !installed {
                "Install"
            } else if !runtime || !tools {
                "Set up"
            } else if external {
                "Verify"
            } else {
                "Check & repair"
            };
            let state = if pack.outdated() {
                "Update available"
            } else if external {
                "External"
            } else if installed {
                "Installed"
            } else {
                "Available"
            };
            let mut line = row![
                container(icon.draw(24, true, p.light))
                    .padding(12)
                    .style(move |_| skin(p.selected)),
                column![
                    text(pack.title()).font(bold()).size(17),
                    text(description).size(14).color(p.dim),
                    text(format!("{name}   ·   {} MiB   ·   {state}", pack.mib()))
                        .size(13)
                        .color(if installed { p.accent } else { p.dim })
                ]
                .spacing(5)
                .width(Fill)
            ]
            .spacing(12)
            .align_y(Alignment::Center);
            if self.imports.options_open
                && m.focus == Some(Feature::Model(Pack::Sound))
                && pack == Pack::Sound
                && m.ready(Feature::Model(pack))
                && !self.imports.settings.tracks
            {
                line = line.push(command(
                    "Enable for imports",
                    Enable(Feature::Model(pack)),
                    true,
                    !locked,
                ));
            } else if m.confirm == Some(pack) {
                line = line
                    .push(command("Keep", Cancel, false, true))
                    .push(command("Confirm removal", Confirm(pack), true, !locked))
            } else {
                if packs::managed(pack) {
                    line = line.push(command("Remove", Remove(pack), false, !locked));
                }
                line = line.push(command(label, Install(Some(pack)), !installed, !locked));
            }
            content = content.push(container(line).padding(18).style(move |_| skin(p.panel)));
        }
        if m.focus.is_none() {
            content = content.push(text("Playback & indexing").size(20).font(bold()));
        }
        for tool in TOOLS
            .into_iter()
            .filter(|t| m.focus.is_none_or(|f| f.includes(Feature::Worker(*t))))
        {
            let present = m.available(tool);
            let enable = present
                && match tool {
                    Tool::Ocr => !self.imports.settings.ocr,
                    Tool::Speech => !self.imports.settings.speech,
                    _ => false,
                };
            let label = if enable {
                "Enable for imports"
            } else if present {
                "Ready"
            } else if cfg!(windows) && tool == Tool::Ocr {
                "Language settings"
            } else if tool.system_dialog() {
                "Install via Ubuntu"
            } else {
                "Install"
            };
            let line = row![
                column![
                    text(tool.title()).font(bold()).size(16),
                    text(tool.detail()).size(14).color(p.dim)
                ]
                .spacing(5)
                .width(Fill),
                command(
                    label,
                    if enable {
                        Enable(Feature::Worker(tool))
                    } else {
                        AddTool(tool)
                    },
                    !present || enable,
                    (!present || enable) && !locked
                )
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            content = content.push(container(line).padding(16).style(move |_| skin(p.panel)));
        }
        let tip = match m.focus {
            Some(Feature::Worker(Tool::Playback)) => {
                "Playback is optional. You can still browse files and copy their paths."
            }
            Some(Feature::Worker(Tool::Media)) => {
                "Use Add folder after setup. Existing catalog entries remain available."
            }
            Some(Feature::Model(Pack::Sound)) if self.imports.options_open => {
                "Enable audio from videos, then refresh existing folders to include their soundtracks."
            }
            Some(Feature::Model(Pack::Vision | Pack::Sound)) => {
                "After setup, refresh existing folders. File name search works without AI."
            }
            _ => {
                "Enable OCR or speech for new imports. Refresh existing folders to include previously imported media."
            }
        };
        content = content.push(text(tip).size(13).color(p.dim));
        container(
            scrollable(container(content).center_x(Fill).padding([26, 32]))
                .id(scrollable::Id::new("setup")),
        )
        .width(Fill)
        .height(Fill)
        .style(move |_| skin(p.bg))
        .into()
    }
}
