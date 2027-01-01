//! Optional workers are installed independently of the visual and sound models.
use super::*;
use origin_index::words;

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Tool {
    Media,
    Playback,
    Ocr,
    Speech,
}

pub const TOOLS: [Tool; 4] = [Tool::Media, Tool::Playback, Tool::Ocr, Tool::Speech];

impl Tool {
    pub fn title(self) -> &'static str {
        match self {
            Self::Media => "Media processing",
            Self::Playback => "Audio & video playback",
            Self::Ocr => "On-screen text",
            Self::Speech => "Speech to text",
        }
    }
    pub fn detail(self) -> &'static str {
        match self {
            Self::Media => "FFmpeg and ffprobe read media, build previews and locate sounds.",
            Self::Playback if WIN => {
                "libmpv plays the original file in Origin. Download about 32 MiB."
            }
            Self::Playback => "Ubuntu installs libmpv2. System authorization is required.",
            Self::Ocr if WIN => {
                "Windows OCR reads photos and video frames using your language packs."
            }
            Self::Ocr => {
                "Ubuntu installs Tesseract and English OCR data. System authorization is required."
            }
            Self::Speech => {
                "Whisper transcribes recordings locally. Download about 85 MiB plus missing media tools."
            }
        }
    }
    pub fn system_dialog(self) -> bool {
        self == Self::Ocr || (!WIN && self == Self::Playback)
    }

    pub fn ready(self) -> bool {
        match self {
            Self::Media => dependencies().1,
            Self::Playback => origin_player::available(),
            Self::Ocr => words::ocr_available(),
            Self::Speech => words::speech_paths().is_ok() && dependencies().1,
        }
    }

    pub fn install(self, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
        let (dir, _lock) = installation()?;
        stop.check()?;
        match self {
            Self::Media => install_tools(&dir, stop, report)?,
            Self::Speech => {
                install_tools(&dir, stop, report)?;
                if words::speech_paths().is_err() {
                    speech(&dir, stop, report)?;
                }
            }
            #[cfg(windows)]
            Self::Playback => windows_player(&dir, stop, report)?,
            #[cfg(windows)]
            Self::Ocr => {
                Command::new(
                    PathBuf::from(env::var_os("SystemRoot").context("Windows folder unavailable")?)
                        .join("explorer.exe"),
                )
                .arg("ms-settings:regionlanguage")
                .spawn()?;
                return Ok(());
            }
            #[cfg(not(windows))]
            Self::Playback | Self::Ocr => {
                let packages = ubuntu_packages(self)?;
                report(
                    "Waiting for Ubuntu authorization and installation…".into(),
                    0,
                );
                let status = system("pkexec")
                    .args([
                        "/usr/bin/apt-get",
                        "--no-remove",
                        "--no-install-recommends",
                        "-y",
                        "install",
                    ])
                    .args(packages)
                    .current_dir("/")
                    .status()
                    .context("Ubuntu needs PolicyKit to install this component")?;
                ensure!(
                    status.success(),
                    "Ubuntu installation was cancelled or failed. Check Software Updater and try again."
                );
            }
        }
        ensure!(
            self.ready(),
            "{} still unavailable. Check custom paths and system libraries.",
            self.title()
        );
        Ok(())
    }
}

#[cfg(not(windows))]
fn ubuntu_packages(tool: Tool) -> Result<&'static [&'static str]> {
    ensure!(
        cfg!(target_os = "linux") && Path::new("/usr/bin/apt-get").is_file(),
        "Install libmpv2 or Tesseract using the system package manager."
    );
    match tool {
        Tool::Playback => Ok(&["libmpv2"]),
        Tool::Ocr => Ok(&["tesseract-ocr", "tesseract-ocr-eng"]),
        _ => bail!("Not a system component"),
    }
}

fn speech(dir: &Path, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
    ensure!(
        env::var_os("ORIGIN_WHISPER").is_none()
            && env::var_os("ORIGIN_WHISPER_MODEL").is_none()
            && !env::current_exe()?.with_file_name("whisper").is_dir(),
        "Check the external Whisper folder or custom paths before installing."
    );
    let tmp = tempfile::tempdir_in(dir)?;
    let base = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907";
    let file = if WIN {
        File {
            path: "whisper-bin-x64.zip",
            size: 9168428,
            sha: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        }
    } else {
        File {
            path: "whisper-bin-ubuntu-x64.tar.gz",
            size: 10413708,
            sha: "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
        }
    };
    let archive = tmp.path().join(file.path);
    download(
        &format!("{base}/{}", file.path),
        &file,
        &archive,
        stop,
        report,
    )?;
    let status = system("tar")
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(tmp.path())
        .status()?;
    ensure!(status.success(), "Could not extract the Whisper worker");
    let folder = tmp.path().join(if WIN {
        "Release"
    } else {
        "whisper-bin-ubuntu-x64"
    });
    let cli = format!("whisper-cli{}", env::consts::EXE_SUFFIX);
    let output = tempfile::tempdir_in(dir)?;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s == cli
            || (s.starts_with("ggml") || s == "whisper.dll") && s.ends_with(".dll")
            || (s.starts_with("libggml") || s.starts_with("libwhisper.")) && s.contains(".so")
        {
            fs::rename(entry.path(), output.path().join(&name))?;
        }
    }
    ensure!(
        output.path().join(cli).is_file(),
        "Whisper executable missing"
    );
    let model = File {
        path: "ggml-tiny.bin",
        size: 77691713,
        sha: "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21",
    };
    download(
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-tiny.bin",
        &model,
        &output.path().join(model.path),
        stop,
        report,
    )?;
    publish(output, &dir.join("whisper"), stop)
}

#[cfg(windows)]
fn windows_player(dir: &Path, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
    use std::os::windows::process::CommandExt;
    ensure!(
        env::var_os("ORIGIN_MPV_LIBRARY").is_none(),
        "Check your custom ORIGIN_MPV_LIBRARY path."
    );
    let temp = tempfile::tempdir_in(dir)?;
    let seven = temp.path().join("7zr.exe");
    download(
        "https://github.com/ip7z/7zip/releases/download/26.07/7zr.exe",
        &File {
            path: "7zr.exe",
            size: 601600,
            sha: "62eaefc9b69b9e9946438f552ba465521988c10611ed5e703e6bbb15747f2beb",
        },
        &seven,
        stop,
        report,
    )?;
    let archive = temp.path().join("player.7z");
    download(
        "https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z",
        &File {
            path: "player.7z",
            size: 32156873,
            sha: "9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5",
        },
        &archive,
        stop,
        report,
    )?;
    let output = tempfile::tempdir_in(dir)?;
    report("Extracting libmpv…".into(), 100);
    let status = Command::new(seven)
        .creation_flags(0x08000000)
        .current_dir(output.path())
        .arg("e")
        .arg(archive)
        .arg("libmpv-2.dll")
        .stdout(Stdio::null())
        .status()?;
    ensure!(status.success(), "Could not extract libmpv.");
    verify(
        &output.path().join("libmpv-2.dll"),
        "0cdea144d82472c0fa7b74e6184d30cbea123d2bcad9f4f8dec9bded4fccb62a",
        stop,
    )?;
    publish(output, &dir.join("player"), stop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads Whisper and (on Windows) libmpv to a fresh test directory"]
    fn install_workers() -> Result<()> {
        ensure!(
            env::var_os("ORIGIN_PACKS_DIR").is_some() && !root()?.exists(),
            "Use an empty test location"
        );
        configure();
        let status = &mut |label: String, n| {
            if n == 100 {
                println!("{label}")
            }
        };
        if WIN {
            Tool::Playback.install(&Stop::default(), status)?;
        }
        Tool::Speech.install(&Stop::default(), status)?;
        let (cli, model) = words::speech_paths()?;
        let result = Command::new(cli)
            .arg("-m")
            .arg(model)
            .arg("-f")
            .arg(env::var_os("ORIGIN_TEST_WAV").context("Set ORIGIN_TEST_WAV")?)
            .args(["-t", "2", "-l", "auto"])
            .output()?;
        let text = String::from_utf8_lossy(&result.stdout);
        println!("{text}");
        ensure!(
            result.status.success() && !text.trim().is_empty(),
            "No transcript"
        );
        println!("OCR available: {}", Tool::Ocr.ready());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn only_fixed_system_packages_can_request_authorization() {
        assert_eq!(ubuntu_packages(Tool::Playback).unwrap(), &["libmpv2"]);
        assert!(ubuntu_packages(Tool::Speech).is_err());
        assert!(ubuntu_packages(Tool::Media).is_err());
    }
}
