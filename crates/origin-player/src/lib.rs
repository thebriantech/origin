//! Local playback. The decoder controls the media clock and audio; consumers
//! read the most recent frame, never a backlog of decoded video.
mod mpv;
use anyhow::{Context, Result, ensure};
pub use mpv::{available, set_library_fallback};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

pub struct Options {
    pub path: PathBuf,
    pub start_ms: u64,
    pub volume: u8,
    pub dimensions: Option<(u32, u32)>,
    pub silent: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Control {
    Pause(bool),
    Seek(u64),
    Volume(u8),
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Default)]
pub struct Snapshot {
    pub frame: Option<Frame>,
    pub position_ms: u64,
    pub ended: bool,
    pub error: Option<String>,
}

type State = Arc<Mutex<Snapshot>>;

pub struct Player {
    tx: mpsc::Sender<Control>,
    state: State,
}

impl Player {
    /// Dropping this controller closes the command channel and stops playback.
    pub fn start(options: Options, notify: impl Fn() + Send + 'static) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let state = State::default();
        state.lock().unwrap().position_ms = options.start_ms;
        let shared = state.clone();
        thread::Builder::new()
            .name("origin-player".into())
            .spawn(move || {
                if let Err(e) = run(options, rx, &shared, &notify) {
                    shared.lock().unwrap().error = Some(format!("{e:#}"));
                    notify();
                }
            })?;
        Ok(Self { tx, state })
    }

    pub fn send(&self, cmd: Control) {
        let _ = self.tx.send(cmd);
    }

    pub fn latest(&self) -> Snapshot {
        let mut state = self.state.lock().unwrap();
        Snapshot {
            frame: state.frame.take(),
            position_ms: state.position_ms,
            ended: state.ended,
            error: state.error.take(),
        }
    }
}

fn surface(w: u32, h: u32) -> (u32, u32) {
    let (w, h) = if w == 0 || h == 0 {
        (1280, 720)
    } else {
        (w, h)
    };
    let scale = (1280. / w as f64).min(720. / h as f64).min(1.);
    (
        ((w as f64 * scale).round() as u32).max(1),
        ((h as f64 * scale).round() as u32).max(1),
    )
}

fn run(
    options: Options,
    rx: mpsc::Receiver<Control>,
    state: &State,
    notify: &impl Fn(),
) -> Result<()> {
    let path = options.path;
    ensure!(
        path.is_absolute() && path.is_file(),
        "Reconnect the drive or refresh the folder"
    );
    let name = path.to_str().context("Unsupported path encoding")?;
    let core = mpv::Core::open(options.start_ms, options.volume, options.silent)?;
    let renderer = options
        .dimensions
        .map(|(w, h)| core.renderer().map(|ctx| (ctx, surface(w, h))))
        .transpose()?;
    let stop = AtomicBool::new(false);
    thread::scope(|scope| -> Result<()> {
        let stop = &stop;
        let render = renderer.map(|(mut context, (width, height))| {
            scope.spawn(move || -> Result<()> {
                while !stop.load(Ordering::Relaxed) {
                    if let Some(rgba) = context.frame(width, height)? {
                        state.lock().unwrap().frame = Some(Frame {
                            width,
                            height,
                            rgba,
                        });
                    } else {
                        thread::sleep(Duration::from_millis(6));
                    }
                }
                Ok(())
            })
        });
        let result = (|| -> Result<()> {
            if options.dimensions.is_none() {
                core.command(&["set", "vid", "no"])?;
            }
            core.command(&["loadfile", name, "replace"])?;
            loop {
                match rx.recv_timeout(Duration::from_millis(16)) {
                    Ok(Control::Pause(p)) => {
                        core.command(&["set", "pause", if p { "yes" } else { "no" }])?
                    }
                    Ok(Control::Seek(ms)) => {
                        core.command(&["seek", &mpv::seconds(ms), "absolute+exact"])?
                    }
                    Ok(Control::Volume(v)) => {
                        core.command(&["set", "volume", &v.min(100).to_string()])?
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if render.as_ref().is_some_and(|r| r.is_finished()) {
                    break;
                }
                core.events()?;
                let time = core.position();
                let ended = core.flag(c"eof-reached");
                let mut current = state.lock().unwrap();
                let changed = current.frame.is_some()
                    || ended != current.ended
                    || time.is_some_and(|t| t != current.position_ms);
                if let Some(ms) = time {
                    current.position_ms = ms;
                }
                current.ended = ended;
                drop(current);
                if changed {
                    notify()
                }
            }
            Ok(())
        })();
        stop.store(true, Ordering::Relaxed);
        if let Some(handle) = render {
            handle
                .join()
                .map_err(|_| anyhow::anyhow!("Renderer stopped"))??;
        }
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn surfaces_fit_and_preserve_orientation() {
        assert_eq!(surface(3840, 2160), (1280, 720));
        assert_eq!(surface(1080, 1920), (405, 720));
        assert_eq!(surface(352, 240), (352, 240));
        assert_eq!(mpv::seconds(12_045), "12.045");
    }

    #[test]
    #[ignore = "requires installed libmpv 2.x and ffmpeg"]
    fn whole_video_pause_seek_and_replay() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("Đoạn thử 14s.mp4");
        ensure!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=320x180:rate=24:duration=14",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=14",
                    "-c:v",
                    "libx264",
                    "-c:a",
                    "aac"
                ])
                .arg(&path)
                .status()?
                .success(),
            "fixture"
        );
        let (tx, rx) = mpsc::channel();
        let player = Player::start(
            Options {
                path,
                start_ms: 0,
                volume: 0,
                dimensions: Some((320, 180)),
                silent: true,
            },
            move || {
                let _ = tx.send(());
            },
        )?;
        let wait = |at: u64, until: u64, eof: bool| -> Result<u64> {
            let now = std::time::Instant::now();
            let mut frames = 0;
            loop {
                let _ = rx.recv_timeout(Duration::from_millis(100));
                let sample = player.latest();
                ensure!(sample.error.is_none(), "{:?}", sample.error);
                if let Some(f) = sample.frame {
                    assert_eq!(f.rgba.len(), 320 * 180 * 4);
                    if f.rgba.iter().step_by(4).any(|&b| b > 50) {
                        frames += 1
                    }
                }
                if (at..=until).contains(&sample.position_ms)
                    && sample.ended == eof
                    && (frames > 0 || eof)
                {
                    return Ok(frames);
                }
                ensure!(
                    now.elapsed() < Duration::from_secs(19),
                    "time {} eof {} frames {}",
                    sample.position_ms,
                    sample.ended,
                    frames
                );
            }
        };
        let count = wait(11_200, 13_500, false)?;
        ensure!(count > 60, "too few rendered frames: {count}");
        player.send(Control::Pause(true));
        thread::sleep(Duration::from_millis(200));
        let paused = player.latest().position_ms;
        thread::sleep(Duration::from_millis(250));
        assert_eq!(player.latest().position_ms, paused);
        player.send(Control::Seek(12_400));
        wait(12_300, 12_500, false)?;
        player.send(Control::Pause(false));
        wait(13_800, 14_100, true)?;
        player.send(Control::Seek(0));
        player.send(Control::Pause(false));
        wait(100, 1800, false)?;
        drop(player);
        while rx.recv_timeout(Duration::from_secs(3)).is_ok() {}
        ensure!(
            matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)),
            "player did not close"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires installed libmpv 2.x and ffmpeg"]
    fn audio_starts_at_match_and_plays_to_end() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("sound.wav");
        ensure!(
            std::process::Command::new("ffmpeg")
                .args([
                    "-loglevel",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=13"
                ])
                .arg(&path)
                .status()?
                .success(),
            "fixture"
        );
        let player = Player::start(
            Options {
                path,
                start_ms: 11_000,
                volume: 40,
                dimensions: None,
                silent: true,
            },
            || {},
        )?;
        player.send(Control::Volume(65));
        let now = std::time::Instant::now();
        loop {
            thread::sleep(Duration::from_millis(60));
            let sample = player.latest();
            ensure!(sample.error.is_none(), "{:?}", sample.error);
            ensure!(sample.frame.is_none() && sample.position_ms >= 10_900);
            if sample.ended {
                break;
            }
            ensure!(now.elapsed() < Duration::from_secs(6), "audio timeout");
        }
        ensure!(now.elapsed() > Duration::from_secs(1));
        Ok(())
    }
}
