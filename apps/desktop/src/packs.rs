//! Desktop-only downloads, separate from user catalogs and custom model directories.
pub mod components;
use anyhow::{Context, Result, bail, ensure};
use origin_index::Stop;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pack {
    Vision,
    Sound,
    Language,
}
pub const PACKS: [Pack; 3] = [Pack::Vision, Pack::Sound, Pack::Language];

struct File {
    path: &'static str,
    size: u64,
    sha: &'static str,
}

impl Pack {
    pub fn title(self) -> &'static str {
        match self {
            Self::Vision => "Images & video",
            Self::Sound => "Sound effects",
            Self::Language => "Multilingual text",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Vision => "siglip2",
            Self::Sound => "clap",
            Self::Language => "multilingual",
        }
    }
    fn config(self) -> (&'static str, &'static str, &'static [File]) {
        match self {
            Self::Vision => (
                "ORIGIN_MODEL_DIR",
                "onnx-community/siglip2-base-patch16-224-ONNX/resolve/dedd1e35000301332db9d8d769b3c0f9d5af72ad",
                &[
                    File {
                        path: "tokenizer.json",
                        size: 34363039,
                        sha: "cb9140fae3ac5122c972d37adf83e1248471a38147ad76f8215c8872c6fd8322",
                    },
                    File {
                        path: "onnx/text_model_quantized.onnx",
                        size: 283438275,
                        sha: "3a0603d3a00c05a80a6ded4743c16aaac7b1e62cdcc7e362e7ce418659b96400",
                    },
                    File {
                        path: "onnx/vision_model_quantized.onnx",
                        size: 94553333,
                        sha: "5f2b401c1a4fc095702a5d45348e17ad46c4f87064085365b43c6e8eaa5c0070",
                    },
                ],
            ),
            Self::Sound => (
                "ORIGIN_CLAP_DIR",
                "Xenova/clap-htsat-unfused/resolve/c28f2883575e590e04d3146ff0713c2448d691ba",
                &[
                    File {
                        path: "tokenizer.json",
                        size: 2108774,
                        sha: "dc239041d98de27ffc3975473a1a23e3db4c937b23c138c38bbc66588bd247e5",
                    },
                    File {
                        path: "onnx/audio_model.onnx",
                        size: 117528416,
                        sha: "a1c2b43c44f71e0fa841a4b86700886c199bf87699ea45632c4d831bc6c88957",
                    },
                    File {
                        path: "onnx/text_model.onnx",
                        size: 501513769,
                        sha: "6df7c51f2d78e236a03f2b816e613d538c815639d13644fe7c2124f439da9648",
                    },
                ],
            ),
            Self::Language => (
                "ORIGIN_LANGUAGE_DIR",
                "sentence-transformers/clip-ViT-B-32-multilingual-v1/resolve/58edf8cada9e398793dca955574a48cbb7f18be2",
                &[
                    File {
                        path: "tokenizer.json",
                        size: 1961847,
                        sha: "5b4e1a8171c81dfd666ae40265b9530c6e0b3d53923fe8ac493dcc84229adf81",
                    },
                    File {
                        path: "2_Dense/model.safetensors",
                        size: 1572984,
                        sha: "d12568dc7300970a4d3dbb49068ad16cd89b99840b74b026f8e48071e9414f74",
                    },
                    File {
                        path: "onnx/model_quint8_avx2.onnx",
                        size: 135377779,
                        sha: "fbc8fbeaa5237d96bd1bf430057c70d34de8334a463e933a5faa305f6caeed9c",
                    },
                ],
            ),
        }
    }

    pub fn mib(self) -> u64 {
        self.config()
            .2
            .iter()
            .map(|f| f.size)
            .sum::<u64>()
            .div_ceil(1 << 20)
    }

    pub fn external(self) -> Option<PathBuf> {
        env::var_os(self.config().0).map(PathBuf::from).or_else(|| {
            let path = env::current_exe().ok()?.with_file_name(self.name());
            path.is_dir().then_some(path)
        })
    }

    pub fn path(self) -> Result<PathBuf> {
        if let Some(p) = self.external() {
            return Ok(p);
        }
        Ok(root()?.join(self.name()))
    }

    pub fn outdated(self) -> bool {
        managed(self)
            && self.path().is_ok_and(|path| {
                fs::read_to_string(path.join(".revision")).is_ok_and(|rev| rev != self.config().1)
            })
    }

    pub fn ready(self) -> bool {
        if self.outdated() {
            return false;
        }
        self.path().is_ok_and(|base| {
            self.config().2.iter().all(|f| {
                base.join(f.path)
                    .metadata()
                    .is_ok_and(|m| m.len() == f.size)
            })
        })
    }
}

pub fn root() -> Result<PathBuf> {
    let dir = env::var_os("ORIGIN_PACKS_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|d| d.join("Origin/packs")))
        .context("Cannot locate the local application folder")?;
    ensure!(dir.is_absolute(), "Use an absolute model folder");
    Ok(dir)
}

const WIN: bool = cfg!(windows);
const LIB: &str = if WIN {
    "onnxruntime.dll"
} else {
    "libonnxruntime.so"
};

pub fn configure() {
    if let Ok(dir) = root() {
        origin_vision::desktop_fallbacks(
            dir.join("runtime-1.23.2").join(LIB),
            dir.join("multilingual"),
        );
        origin_media::set_tool_dir(dir.join("media"));
        origin_index::words::set_speech_fallback(dir.join("whisper"));
        #[cfg(windows)]
        origin_player::set_library_fallback(dir.join("player/libmpv-2.dll"));
    }
}

fn installed_runtime() -> bool {
    env::var_os("ORT_DYLIB_PATH")
        .map(PathBuf::from)
        .map_or_else(
            || root().is_ok_and(|dir| dir.join("runtime-1.23.2").join(LIB).is_file()),
            |file| file.is_absolute() && file.is_file(),
        )
}

fn has_tool(name: &str) -> bool {
    let file = format!("{name}{}", env::consts::EXE_SUFFIX);
    root().is_ok_and(|p| p.join("media").join(&file).is_file())
        || env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .any(|p| p.is_absolute() && p.join(&file).is_file())
}

pub fn dependencies() -> (bool, bool) {
    (
        installed_runtime(),
        has_tool("ffmpeg") && has_tool("ffprobe"),
    )
}

fn verify(file: &Path, sha: &str, stop: &Stop) -> Result<()> {
    let mut input = fs::File::open(file)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        stop.check()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    ensure!(
        format!("{:x}", hash.finalize()) == sha,
        "Checksum mismatch. Retry the download."
    );
    Ok(())
}

fn system(name: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(
            PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
                .join(format!("System32/{name}.exe")),
        );
        cmd.creation_flags(0x08000000);
        cmd
    }
    #[cfg(not(windows))]
    Command::new(format!("/usr/bin/{name}"))
}

type Report<'a> = dyn FnMut(String, u8) + 'a;

fn download(
    url: &str,
    file: &File,
    target: &Path,
    stop: &Stop,
    report: &mut Report<'_>,
) -> Result<()> {
    stop.check()?;
    let label = file.path.rsplit('/').next().unwrap();
    let mut child = system("curl")
        .args([
            "--disable",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--connect-timeout",
            "20",
            "--speed-limit",
            "1024",
            "--speed-time",
            "60",
            "--max-time",
            "3600",
            "--max-filesize",
            &file.size.to_string(),
            "--output",
        ])
        .arg(target)
        .arg(url)
        .stdin(Stdio::null())
        .spawn()
        .context("Cannot start system curl")?;
    loop {
        if let Err(e) = stop.check() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        if let Some(status) = child.try_wait()? {
            ensure!(
                status.success(),
                "Could not download {label} ({status}). Check your connection and free disk space."
            );
            break;
        }
        let bytes = target.metadata().map(|m| m.len()).unwrap_or(0);
        report(
            format!(
                "Downloading {label}   ·   {:.1} / {:.1} MiB",
                bytes as f64 / 1048576.,
                file.size as f64 / 1048576.
            ),
            (bytes.saturating_mul(100) / file.size).min(99) as u8,
        );
        std::thread::sleep(Duration::from_millis(200));
    }
    ensure!(
        target.metadata()?.len() == file.size,
        "Incomplete download of {label}"
    );
    report(format!("Verifying {label}"), 100);
    verify(target, file.sha, stop)
}

fn unpack(
    tmp: &Path,
    url: &str,
    archive: File,
    entries: &[(&str, &str)],
    stop: &Stop,
    report: &mut Report<'_>,
) -> Result<()> {
    let file = tmp.join(archive.path);
    download(url, &archive, &file, stop, report)?;
    report(format!("Extracting {}", archive.path), 100);
    let status = system("tar")
        .arg("-xf")
        .arg(&file)
        .arg("-C")
        .arg(tmp)
        .args(entries.iter().map(|(src, _)| *src))
        .status()
        .context("Cannot start system tar")?;
    ensure!(
        status.success(),
        "Extraction failed. Check available disk space."
    );
    for (src, dest) in entries {
        fs::rename(tmp.join(src), tmp.join(dest))?;
    }
    fs::remove_file(file)?;
    Ok(())
}

fn install_runtime(dir: &Path, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
    if let Some(user) = env::var_os("ORT_DYLIB_PATH") {
        let path = PathBuf::from(user);
        ensure!(
            path.is_absolute() && path.is_file(),
            "Fix or unset your custom ORT_DYLIB_PATH."
        );
        return Ok(());
    }
    let dest = dir.join("runtime-1.23.2");
    let digest = if WIN {
        "dec964ab1ee36cc9b0ae247d13b376627992fc57dec0454354017ab8fd84f1ea"
    } else {
        "13ab8084954fa4a47c777880180b90810d6020f021441395712b48a75b74c68b"
    };
    if dest.join(LIB).is_file() && verify(&dest.join(LIB), digest, stop).is_ok() {
        return Ok(());
    }
    let temp = tempfile::tempdir_in(dir)?;
    if WIN {
        unpack(
            temp.path(),
            "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-win-x64-1.23.2.zip",
            File {
                path: "runtime.zip",
                size: 78127794,
                sha: "0b38df9af21834e41e73d602d90db5cb06dbd1ca618948b8f1d66d607ac9f3cd",
            },
            &[
                ("onnxruntime-win-x64-1.23.2/lib/onnxruntime.dll", LIB),
                ("onnxruntime-win-x64-1.23.2/LICENSE", "LICENSE"),
            ],
            stop,
            report,
        )?;
    } else {
        unpack(
            temp.path(),
            "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/onnxruntime-linux-x64-1.23.2.tgz",
            File {
                path: "runtime.tgz",
                size: 8309231,
                sha: "1fa4dcaef22f6f7d5cd81b28c2800414350c10116f5fdd46a2160082551c5f9b",
            },
            &[
                (
                    "onnxruntime-linux-x64-1.23.2/lib/libonnxruntime.so.1.23.2",
                    LIB,
                ),
                ("onnxruntime-linux-x64-1.23.2/LICENSE", "LICENSE"),
            ],
            stop,
            report,
        )?;
    }
    verify(&temp.path().join(LIB), digest, stop)?;
    publish(temp, &dest, stop)
}

fn install_tools(dir: &Path, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
    let managed_media = dir.join("media");
    let hashes = if WIN {
        [
            (
                "ffmpeg.exe",
                "ed8f66cb877087a96f5bbb40a2944f0e764f2ad8870d5cb647360d912e62bc07",
            ),
            (
                "ffprobe.exe",
                "df0199f606faa88e9ad192732a7c3987acfb647663534c297772e17730611a08",
            ),
        ]
    } else {
        [
            (
                "ffmpeg",
                "e7e7fb30477f717e6f55f9180a70386c62677ef8a4d4d1a5d948f4098aa3eb99",
            ),
            (
                "ffprobe",
                "4f231a1960d83e403d08f7971e271707bec278a9ae18e21b8b5b03186668450d",
            ),
        ]
    };
    report("Checking media tools".into(), 0);
    if has_tool("ffmpeg")
        && has_tool("ffprobe")
        && (!owned(&managed_media)
            || hashes
                .iter()
                .all(|(path, hash)| verify(&managed_media.join(path), hash, stop).is_ok()))
    {
        return Ok(());
    }
    let temp = tempfile::tempdir_in(dir)?;
    if WIN {
        unpack(
            temp.path(),
            "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
            File {
                path: "media.zip",
                size: 119467219,
                sha: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
            },
            &[
                ("ffmpeg-9.1-essentials_build/bin/ffmpeg.exe", "ffmpeg.exe"),
                ("ffmpeg-9.1-essentials_build/bin/ffprobe.exe", "ffprobe.exe"),
                ("ffmpeg-9.1-essentials_build/LICENSE", "LICENSE"),
            ],
            stop,
            report,
        )?;
    } else {
        #[cfg(unix)]
        for file in [
            File {
                path: "ffmpeg",
                size: 79826272,
                sha: "e7e7fb30477f717e6f55f9180a70386c62677ef8a4d4d1a5d948f4098aa3eb99",
            },
            File {
                path: "ffprobe",
                size: 79665792,
                sha: "4f231a1960d83e403d08f7971e271707bec278a9ae18e21b8b5b03186668450d",
            },
        ] {
            use std::os::unix::fs::PermissionsExt;
            let url = format!(
                "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1/{}-linux-x64",
                file.path
            );
            let path = temp.path().join(file.path);
            download(&url, &file, &path, stop, report)?;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
        }
    }
    publish(temp, &dir.join("media"), stop)
}

const MARKER: &str = ".origin-managed";
fn owned(path: &Path) -> bool {
    !path.is_symlink() && fs::read(path.join(MARKER)).is_ok_and(|data| data == b"Origin pack v1")
}

// Stage on the same volume. Only replace data previously installed by Origin.
fn publish(temp: tempfile::TempDir, dest: &Path, stop: &Stop) -> Result<()> {
    fs::write(temp.path().join(MARKER), b"Origin pack v1")?;
    stop.check()?;
    if !dest.try_exists()? {
        fs::rename(temp.path(), dest)?;
        return Ok(());
    }
    ensure!(owned(dest), "The target folder is not managed by Origin.");
    let previous = tempfile::tempdir_in(dest.parent().unwrap())?;
    let backup = previous.path().join("previous");
    fs::rename(dest, &backup)?;
    if let Err(e) = fs::rename(temp.path(), dest) {
        if fs::rename(&backup, dest).is_err() {
            let saved = previous.keep();
            bail!("Previous files saved at {}. {e}", saved.display());
        }
        return Err(e.into());
    }
    Ok(())
}

pub fn managed(pack: Pack) -> bool {
    pack.external().is_none() && pack.path().is_ok_and(|p| owned(&p))
}

fn installation() -> Result<(PathBuf, fs::File)> {
    ensure!(
        cfg!(all(
            target_arch = "x86_64",
            any(windows, target_os = "linux")
        )),
        "Windows or Linux x64 required"
    );
    let dir = root()?;
    fs::create_dir_all(&dir)?;
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("install.lock"))?;
    lock.try_lock().context("Another installation is running")?;
    Ok((dir, lock))
}

pub fn run(packs: &[Pack], remove: bool, stop: &Stop, report: &mut Report<'_>) -> Result<()> {
    let (dir, _lock) = installation()?;
    if !remove {
        install_runtime(&dir, stop, report)?;
        install_tools(&dir, stop, report)?;
    }
    for &pack in packs {
        stop.check()?;
        let dest = pack.path()?;
        if remove {
            ensure!(managed(pack), "Only Origin downloads can be removed");
            let trash = tempfile::tempdir_in(&dir)?;
            fs::rename(dest, trash.path().join("removed"))?;
            trash.close()?;
            continue;
        }
        let (_, revision, files) = pack.config();
        let custom = pack.external().is_some();
        let temp = tempfile::tempdir_in(&dir)?;
        let mut changed = !custom && (!dest.join(".revision").is_file() || pack.outdated());
        for file in files {
            report(format!("Checking {}   ·   {}", pack.title(), file.path), 0);
            let old = dest.join(file.path);
            let path = temp.path().join(file.path);
            fs::create_dir_all(path.parent().unwrap())?;
            if old.is_file() && verify(&old, file.sha, stop).is_ok() {
                if !custom && fs::hard_link(&old, &path).is_err() {
                    fs::copy(&old, &path)?;
                }
            } else {
                ensure!(
                    !custom,
                    "Your external {} pack is incomplete or damaged. Check {}",
                    pack.title(),
                    old.display()
                );
                changed = true;
                let url = format!("https://huggingface.co/{revision}/{}", file.path);
                download(&url, file, &path, stop, report)?;
            }
        }
        if changed {
            fs::write(temp.path().join(".revision"), revision)?;
            publish(temp, &dest, stop)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelled_or_unowned_install_keeps_old_files() -> Result<()> {
        let base = tempfile::tempdir()?;
        let target = base.path().join("model");
        fs::create_dir(&target)?;
        fs::write(target.join("original"), b"keep")?;
        let stop = Stop::default();
        assert!(publish(tempfile::tempdir_in(base.path())?, &target, &stop).is_err());
        fs::write(target.join(MARKER), b"Origin pack v1")?;
        stop.request();
        assert!(publish(tempfile::tempdir_in(base.path())?, &target, &stop).is_err());
        assert_eq!(fs::read(target.join("original"))?, b"keep");
        let next = tempfile::tempdir_in(base.path())?;
        fs::write(next.path().join("new"), b"updated")?;
        publish(next, &target, &Stop::default())?;
        assert_eq!(fs::read(target.join("new"))?, b"updated");
        assert!(owned(&target));
        Ok(())
    }

    #[test]
    fn checks_bytes_and_cancellation() -> Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        let stop = Stop::default();
        let hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        verify(file.path(), hash, &stop)?;
        fs::write(file.path(), b"corrupt")?;
        assert!(verify(file.path(), hash, &stop).is_err());
        stop.request();
        assert!(verify(file.path(), hash, &stop).is_err());
        Ok(())
    }
    #[test]
    #[ignore = "Downloads the pinned runtime, media tools if needed and model packs"]
    fn install_in_empty_test_folder() -> Result<()> {
        let folder = root()?;
        ensure!(
            env::var_os("ORIGIN_PACKS_DIR").is_some() && !folder.exists(),
            "Specify a fresh test directory"
        );
        configure();
        run(&PACKS, false, &Stop::default(), &mut |label, percent| {
            if percent == 100 {
                println!("{label}")
            }
        })?;
        ensure!(
            PACKS.into_iter().all(Pack::ready) && dependencies() == (true, true),
            "Incomplete setup"
        );
        let _ = origin_vision::Text::load(&Pack::Vision.path()?)?.query("coffee")?;
        Ok(())
    }
}
