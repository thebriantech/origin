//! Minimal libmpv client API 2.x and software renderer bindings.
//! The library, core and render context have nested lifetimes. No borrowed
//! mpv event or render buffer escapes a call.
use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::{
    ffi::{CStr, CString, c_char, c_int, c_ulong, c_void},
    path::PathBuf,
    ptr,
};

type Raw = *mut c_void;
#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    userdata: u64,
    data: Raw,
}
#[repr(C)]
struct Param {
    key: c_int,
    data: Raw,
}

static FALLBACK: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Called once by the desktop before starting any workers.
pub fn set_library_fallback(path: PathBuf) {
    if path.is_absolute() {
        let _ = FALLBACK.set(path);
    }
}

/// Check the same client ABI and required symbols as the actual player.
pub fn available() -> bool {
    Api::load().is_ok()
}

fn library() -> Result<Library> {
    let mut paths = Vec::new();
    if let Some(file) = std::env::var_os("ORIGIN_MPV_LIBRARY") {
        let file = PathBuf::from(file);
        ensure!(file.is_absolute(), "ORIGIN_MPV_LIBRARY must be absolute");
        paths.push(file);
    } else {
        #[cfg(windows)]
        paths.push(std::env::current_exe()?.with_file_name("libmpv-2.dll"));
        #[cfg(target_os = "macos")]
        paths.extend(
            [
                "/opt/homebrew/lib/libmpv.2.dylib",
                "/usr/local/lib/libmpv.2.dylib",
                "libmpv.2.dylib",
            ]
            .map(PathBuf::from),
        );
        #[cfg(not(any(windows, target_os = "macos")))]
        paths.push(PathBuf::from("libmpv.so.2"));
        if let Some(path) = FALLBACK.get().filter(|p| p.is_file()) {
            paths.push(path.clone());
        }
    }
    for path in paths {
        // SAFETY: Only load the installed runtime or an explicit user override.
        // Never look for native code inside the media folder.
        if let Ok(lib) = unsafe { Library::new(path) } {
            return Ok(lib);
        }
    }
    anyhow::bail!("Install libmpv 2.x or set ORIGIN_MPV_LIBRARY to the library file.")
}

macro_rules! api {
    ($($key:ident: fn($($arg:ty),*) -> $out:ty),* $(,)?)=>{
        struct Api {
            $($key:unsafe extern "C" fn($($arg),*) -> $out,)*
            _lib:Library,
        }
        impl Api {
            fn load()->Result<Self>{
                let lib=library()?;
                // SAFETY: The C signatures match client.h and render.h for
                // mpv client ABI 2. The loaded library owns all function pointers.
                unsafe {
                    let version=lib.get::<unsafe extern "C" fn()->c_ulong>(b"mpv_client_api_version\0")?;
                    ensure!(version()>>16==2,"Unsupported libmpv ABI");
                    Ok(Self {
                        $($key:*lib.get(concat!("mpv_",stringify!($key),"\0").as_bytes())?,)*
                        _lib:lib,
                    })
                }
            }
        }
    }
}

api! {
    create:fn()->Raw,
    set_option_string:fn(Raw,*const c_char,*const c_char)->c_int,
    initialize:fn(Raw)->c_int,
    command:fn(Raw,*const *const c_char)->c_int,
    get_property:fn(Raw,*const c_char,c_int,Raw)->c_int,
    wait_event:fn(Raw,f64)->*const Event,
    render_context_create:fn(*mut Raw,Raw,*mut Param)->c_int,
    render_context_update:fn(Raw)->u64,
    render_context_render:fn(Raw,*mut Param)->c_int,
    render_context_free:fn(Raw)->(),
    terminate_destroy:fn(Raw)->(),
    error_string:fn(c_int)->*const c_char,
}

impl Api {
    fn check(&self, code: c_int) -> Result<()> {
        if code < 0 {
            // SAFETY: mpv_error_string returns a permanent NUL-terminated string.
            let message = unsafe { CStr::from_ptr((self.error_string)(code)) };
            anyhow::bail!("{}", message.to_string_lossy())
        }
        Ok(())
    }
}

pub struct Core {
    api: Api,
    handle: Raw,
}
impl Core {
    pub fn open(start: u64, volume: u8, silent: bool) -> Result<Self> {
        let api = Api::load()?;
        // SAFETY: null is checked before use and Drop owns the single handle.
        let handle = unsafe { (api.create)() };
        ensure!(!handle.is_null(), "Cannot create libmpv");
        let core = Self { api, handle };
        for (key, value) in [
            ("config", "no"),
            ("load-scripts", "no"),
            ("input-default-bindings", "no"),
            ("input-vo-keyboard", "no"),
            ("osc", "no"),
            ("terminal", "no"),
            ("vo", "libmpv"),
            ("keep-open", "yes"),
            ("audio-display", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("autoload-files", "no"),
            ("access-references", "no"),
            ("demuxer", "lavf"),
            ("demuxer-lavf-o", "protocol_whitelist=file"),
            ("hwdec", "no"),
            ("vd-lavc-threads", "4"),
            ("osd-level", "0"),
            ("start", &seconds(start)),
            ("volume", &volume.min(100).to_string()),
        ] {
            core.option(key, value)?;
        }
        if silent {
            core.option("ao", "null")?;
        }
        // SAFETY: a live, not yet initialized handle with all options set.
        core.api.check(unsafe { (core.api.initialize)(handle) })?;
        Ok(core)
    }

    fn option(&self, key: &str, value: &str) -> Result<()> {
        let name = CString::new(key)?;
        let value = CString::new(value)?;
        // SAFETY: mpv copies both strings during this synchronous call.
        self.api
            .check(unsafe {
                (self.api.set_option_string)(self.handle, name.as_ptr(), value.as_ptr())
            })
            .with_context(|| format!("Setting {key}"))
    }

    pub fn command(&self, args: &[&str]) -> Result<()> {
        let strings = args
            .iter()
            .map(|v| CString::new(*v))
            .collect::<Result<Vec<_>, _>>()?;
        let mut ptrs = strings.iter().map(|s| s.as_ptr()).collect::<Vec<_>>();
        ptrs.push(ptr::null());
        // SAFETY: argv is null terminated, and all strings outlive the command.
        self.api
            .check(unsafe { (self.api.command)(self.handle, ptrs.as_ptr()) })
    }
    pub fn position(&self) -> Option<u64> {
        let mut seconds = 0_f64;
        // SAFETY: MPV_FORMAT_DOUBLE (5) writes one double.
        let code = unsafe {
            (self.api.get_property)(
                self.handle,
                c"time-pos".as_ptr(),
                5,
                ptr::from_mut(&mut seconds).cast(),
            )
        };
        (code >= 0).then(|| (seconds * 1000.).round() as u64)
    }
    pub fn flag(&self, key: &CStr) -> bool {
        let mut value = 0_i32;
        // SAFETY: MPV_FORMAT_FLAG (3) writes one C int.
        let code = unsafe {
            (self.api.get_property)(
                self.handle,
                key.as_ptr(),
                3,
                ptr::from_mut(&mut value).cast(),
            )
        };
        code >= 0 && value != 0
    }
    pub fn events(&self) -> Result<()> {
        loop {
            // SAFETY: copy the event ID immediately, before the next wait.
            let id = unsafe { (*(self.api.wait_event)(self.handle, 0.)).id };
            match id {
                0 => return Ok(()),
                1 | 7 => anyhow::bail!("Cannot continue playback. Check the source and decoder."),
                _ => {}
            }
        }
    }
    pub fn renderer(&self) -> Result<Renderer<'_>> {
        let mut ctx = ptr::null_mut();
        let mut params = [
            Param {
                key: 1,
                data: c"sw".as_ptr().cast_mut().cast(),
            },
            Param::end(),
        ];
        // SAFETY: the initialized core outlives the renderer. The parameter
        // list ends with MPV_RENDER_PARAM_INVALID and is borrowed synchronously.
        self.api.check(unsafe {
            (self.api.render_context_create)(&mut ctx, self.handle, params.as_mut_ptr())
        })?;
        Ok(Renderer {
            api: &self.api,
            ctx,
        })
    }
}

pub fn seconds(ms: u64) -> String {
    format!("{}.{:03}", ms / 1000, ms % 1000)
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: renderers borrow this instance and have already been dropped.
        unsafe { (self.api.terminate_destroy)(self.handle) }
    }
}

impl Param {
    fn end() -> Self {
        Self {
            key: 0,
            data: ptr::null_mut(),
        }
    }
}
pub struct Renderer<'a> {
    api: &'a Api,
    ctx: Raw,
}
// SAFETY: libmpv 2.x allows transferring a software renderer to a dedicated
// thread. Only its owner calls render/update; there is no shared context.
unsafe impl Send for Renderer<'_> {}

impl Renderer<'_> {
    pub fn frame(&mut self, width: u32, height: u32) -> Result<Option<Vec<u8>>> {
        // SAFETY: only the render thread uses this live context.
        if unsafe { (self.api.render_context_update)(self.ctx) } & 1 == 0 {
            return Ok(None);
        }
        ensure!(
            (1..=1920).contains(&width) && (1..=1080).contains(&height),
            "Invalid surface"
        );
        let mut size = [width as i32, height as i32];
        let mut stride = width as usize * 4;
        let mut pixels = vec![0_u32; width as usize * height as usize];
        let mut params = [
            Param {
                key: 17,
                data: size.as_mut_ptr().cast(),
            },
            Param {
                key: 18,
                data: c"rgb0".as_ptr().cast_mut().cast(),
            },
            Param {
                key: 19,
                data: ptr::from_mut(&mut stride).cast(),
            },
            Param {
                key: 20,
                data: pixels.as_mut_ptr().cast(),
            },
            Param::end(),
        ];
        // SAFETY: the surface is pixel aligned, writable and spans exactly
        // height * stride bytes. No pointer is retained after render returns.
        self.api
            .check(unsafe { (self.api.render_context_render)(self.ctx, params.as_mut_ptr()) })?;
        // The fourth byte of rgb0 is unspecified; Iced expects opaque RGBA.
        let mut bytes = Vec::with_capacity(pixels.len() * 4);
        for pixel in pixels {
            let [r, g, b, _] = pixel.to_ne_bytes();
            bytes.extend_from_slice(&[r, g, b, 255]);
        }
        Ok(Some(bytes))
    }
}
impl Drop for Renderer<'_> {
    fn drop(&mut self) {
        // SAFETY: exclusive context, released exactly once before the core.
        unsafe { (self.api.render_context_free)(self.ctx) }
    }
}
