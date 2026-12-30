use super::*;
use iced::keyboard::{Key, Modifiers, key::Named};
use origin_player::{Control, Options, Player};

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Toggle,
    VideoHover(bool),
    SeekBy(i64),
    Mute,
    Volume(u8),
    Fullscreen,
    Escape,
    OpenExternal,
    Tick(u64),
}

pub(crate) fn shortcut(key: Key, modifiers: Modifiers) -> Option<Msg> {
    if modifiers.command() || modifiers.alt() {
        return None;
    }
    Some(Msg::Transport(match key.as_ref() {
        Key::Named(Named::Space) => Action::Toggle,
        Key::Named(Named::ArrowLeft) => Action::SeekBy(-5000),
        Key::Named(Named::ArrowRight) => Action::SeekBy(5000),
        Key::Named(Named::Escape) => Action::Escape,
        Key::Character("f" | "F") => Action::Fullscreen,
        Key::Character("m" | "M") => Action::Mute,
        _ => return None,
    }))
}

fn fullscreen(on: bool) -> Task<Msg> {
    let mode = if on {
        window::Mode::Fullscreen
    } else {
        window::Mode::Windowed
    };
    window::get_latest().and_then(move |id| window::change_mode(id, mode))
}

impl App {
    pub(crate) fn close_viewer(&mut self) -> Task<Msg> {
        if self.viewer.take().is_some_and(|v| v.fullscreen) {
            fullscreen(false)
        } else {
            Task::none()
        }
    }

    pub(crate) fn transport(&mut self, action: Action) -> Task<Msg> {
        let Some(v) = &mut self.viewer else {
            return Task::none();
        };
        match action {
            Action::VideoHover(inside) => {
                v.pointer_activity = inside.then(std::time::Instant::now);
            }
            Action::Escape if !v.fullscreen => return self.close_viewer(),
            Action::Fullscreen | Action::Escape => {
                v.fullscreen = !v.fullscreen;
                return fullscreen(v.fullscreen);
            }
            Action::SeekBy(delta) if v.end > 1 => {
                let to = v.cursor.saturating_add_signed(delta).min(v.end - 1);
                return self.update(Msg::Jump(to));
            }
            Action::Mute | Action::Volume(_) => {
                if let Action::Volume(value) = action {
                    self.volume = value;
                    v.muted = false;
                } else if self.volume == 0 {
                    self.volume = 55;
                    v.muted = false;
                } else {
                    v.muted = !v.muted;
                }
                if let Some(player) = &v.player {
                    player.send(Control::Volume(if v.muted { 0 } else { self.volume }));
                }
            }
            Action::Toggle if !v.pending && !v.dragging => {
                if let Some(player) = &v.player {
                    if v.ended {
                        player.send(Control::Seek(0));
                        v.ended = false;
                    }
                    v.paused = !v.paused;
                    player.send(Control::Pause(v.paused));
                } else if let Some(source) = v.clip.as_ref().and_then(|c| c.source.as_ref()) {
                    let dimensions = source.video.as_ref().map(|video| {
                        if video.rotation_deg.rem_euclid(180) == 90 {
                            (video.height, video.width)
                        } else {
                            (video.width, video.height)
                        }
                    });
                    let opts = Options {
                        path: library::display_path(&v.path).into(),
                        start_ms: v.cursor,
                        volume: if v.muted { 0 } else { self.volume },
                        dimensions,
                        silent: cfg!(feature = "ui-smoke"),
                    };
                    let (tx, rx) = iced_futures::futures::channel::mpsc::channel(1);
                    let tx = std::cell::RefCell::new(tx);
                    // Only a wake-up crosses this channel. A slow UI never queues frames.
                    match Player::start(opts, move || {
                        let _ = tx.borrow_mut().try_send(());
                    }) {
                        Ok(player) => {
                            v.player = Some(player);
                            v.playback_error = None;
                            v.error = None;
                            v.paused = false;
                            let id = self.preview_id;
                            let ticks = Task::run(rx, move |_| Msg::Transport(Action::Tick(id)));
                            #[cfg(feature = "ui-smoke")]
                            if std::env::var("ORIGIN_TEST_OVERLAY").as_deref() == Ok("fullscreen") {
                                return Task::batch([ticks, self.transport(Action::Fullscreen)]);
                            }
                            return ticks;
                        }
                        Err(e) => v.playback_error = Some(e.to_string()),
                    }
                }
            }
            Action::Tick(id) if id == self.preview_id => {
                if let Some(player) = &v.player {
                    let sample = player.latest();
                    if let Some(error) = sample.error {
                        v.player = None;
                        v.paused = true;
                        v.playback_error = Some(error);
                        #[cfg(feature = "ui-smoke")]
                        if std::env::var_os("ORIGIN_SNAPSHOT").is_some() {
                            self.snapshot_pending = true;
                        }
                        return Task::none();
                    }
                    if let Some(frame) = sample.frame {
                        v.frame = Some(image::Handle::from_rgba(
                            frame.width,
                            frame.height,
                            frame.rgba,
                        ));
                    }
                    if !v.dragging {
                        v.ended = sample.ended;
                        if v.ended {
                            v.paused = true;
                        }
                        v.cursor = if v.end == 0 {
                            sample.position_ms
                        } else if v.ended {
                            v.end
                        } else {
                            sample.position_ms.min(v.end)
                        };
                    }
                    #[cfg(feature = "ui-smoke")]
                    if std::env::var_os("ORIGIN_SNAPSHOT").is_some()
                        && let Ok(target) = std::env::var("ORIGIN_TEST_PLAY")
                        && ((target == "end" && v.ended)
                            || (!v.paused && target.parse::<u64>().is_ok_and(|t| v.cursor >= t)))
                    {
                        let overlay = std::env::var("ORIGIN_TEST_OVERLAY");
                        if overlay.as_deref() != Ok("playing") {
                            player.send(Control::Pause(true));
                            v.paused = true;
                        }
                        if overlay.is_ok() {
                            v.pointer_activity = Some(std::time::Instant::now());
                        }
                        self.snapshot_pending = true;
                    }
                }
            }
            Action::OpenExternal => {
                if let Err(e) = library::open_player(&v.path) {
                    v.playback_error = Some(e.to_string());
                }
            }
            _ => {}
        }
        Task::none()
    }
}

#[test]
fn keyboard_controls_are_scoped_to_unmodified_keys() {
    assert!(matches!(
        shortcut(Key::Named(Named::ArrowLeft), Modifiers::empty()),
        Some(Msg::Transport(Action::SeekBy(-5000)))
    ));
    assert!(matches!(
        shortcut(Key::Named(Named::Space), Modifiers::empty()),
        Some(Msg::Transport(Action::Toggle))
    ));
    assert!(shortcut(Key::Character("f".into()), Modifiers::ALT).is_none());
}
