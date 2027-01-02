use super::*;
use origin_index::{
    Stop,
    queue::{Entry, Queue},
};

#[derive(Clone, Debug)]
pub enum Control {
    Start,
    Configure(origin_index::queue::Settings),
    Add(PathBuf),
    Pause(i64),
    Resume(i64),
    Cancel(i64),
    End(Option<String>),
}

#[derive(Default)]
pub struct Imports {
    queue: Option<Queue>,
    pub entries: Vec<Entry>,
    active: Option<(i64, Stop)>,
    pub progress: Option<library::Progress>,
    pub note: String,
    pub settings: origin_index::queue::Settings,
    pub options_open: bool,
    pub save_error: Option<String>,
}

impl Imports {
    pub fn update(&mut self, cmd: Control) -> Task<Msg> {
        let saving = matches!(cmd, Control::Configure(_));
        match self.apply(cmd) {
            Ok(t) => t,
            Err(e) => {
                self.note = format!("Queue unavailable · {e:#}");
                if saving {
                    self.save_error = Some(format!("Could not save options. {e:#}"));
                }
                Task::none()
            }
        }
    }

    fn apply(&mut self, cmd: Control) -> anyhow::Result<Task<Msg>> {
        if self.queue.is_none() {
            let q = Queue::open(&library::database()?)?;
            self.settings = q.settings()?;
            self.queue = Some(q);
        }
        let q = self.queue.as_ref().unwrap();
        match cmd {
            Control::Start => {}
            Control::Configure(s) => {
                q.save(s)?;
                self.save_error = None;
                self.settings = s;
            }
            Control::Add(root) => {
                #[cfg(windows)]
                let root = PathBuf::from(library::display_path(&root));
                q.push(&root)?;
            }
            Control::Pause(id) | Control::Cancel(id) => {
                if matches!(cmd, Control::Pause(_)) {
                    q.pause(id)?;
                } else {
                    q.cancel(id)?;
                }
                if let Some((running, stop)) = &self.active
                    && *running == id
                {
                    stop.request();
                    self.progress = Some("Stopping after the current operation…".into());
                }
            }
            Control::Resume(id) => q.resume(id)?,
            Control::End(error) => {
                if let Some((id, stop)) = self.active.take() {
                    if stop.check().is_err() {
                        self.note = "Stopped · completed work retained".into();
                    } else if let Some(e) = &error {
                        self.note = e.clone();
                    }
                    q.finish(id, error.as_deref())?;
                }
                self.progress = None;
            }
        }
        let next = if self.active.is_none() {
            q.claim()?
        } else {
            None
        };
        self.entries = q.entries()?;
        let Some(entry) = next else {
            return Ok(Task::none());
        };
        self.note.clear();
        let stop = Stop::default();
        self.active = Some((entry.id, stop.clone()));
        self.progress = Some("Starting import…".into());
        let settings = self.settings;
        let (mut tx, rx) = iced_futures::futures::channel::mpsc::channel(8);
        std::thread::spawn(move || {
            use iced_futures::futures::{SinkExt, executor::block_on};
            let mut prev = None;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                library::run(Job::Add(entry.root), &stop, settings, |p| {
                    let now = std::time::Instant::now();
                    if p.percent.is_none()
                        || matches!(p.percent, Some(0 | 100))
                        || prev.is_none_or(|t| now.duration_since(t).as_millis() >= 150)
                    {
                        prev = Some(now);
                        let _ = block_on(tx.send(Msg::ImportProgress(p)));
                    }
                })
            }))
            .map_err(|_| "Import stopped unexpectedly".to_string())
            .and_then(|r| r.map_err(|e| format!("{e:#}")));
            let _ = block_on(tx.send(Msg::Imported(result)));
        });
        Ok(Task::run(rx, |m| m))
    }

    pub fn queue_panel(&self, p: Palette) -> Column<'_, Msg> {
        let mut list = Column::new().spacing(8);
        for item in &self.entries {
            let id = item.id;
            let (caption, control) = match item.state.as_str() {
                "paused" => ("Resume", Control::Resume(id)),
                "failed" => ("Retry", Control::Resume(id)),
                _ => ("Pause", Control::Pause(id)),
            };
            let name = item
                .root
                .file_name()
                .unwrap_or(item.root.as_os_str())
                .to_string_lossy();
            let mut line = iced::widget::column![
                text(short(&name, 20)).size(14),
                text(&item.state).color(p.accent).size(12),
                row![
                    button(text(caption).size(13)).on_press(Msg::Control(control)),
                    button(text("Cancel").size(13))
                        .on_press(Msg::Control(Control::Cancel(id)))
                        .style(button::secondary)
                ]
                .spacing(6)
            ]
            .spacing(5);
            if !item.detail.is_empty() {
                line = line.push(text(short(&item.detail, 100)).size(12).color(p.dim));
            }
            list = list.push(
                container(line)
                    .width(Fill)
                    .padding(9)
                    .style(move |_| skin(p.tile)),
            );
        }
        list
    }
}
