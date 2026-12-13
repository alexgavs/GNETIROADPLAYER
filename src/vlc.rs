use libloading::Library;
use std::{
    cell::UnsafeCell,
    ffi::{c_char, c_void, CString},
    path::{Path, PathBuf},
    ptr,
    sync::Mutex,
};
type P = *mut c_void;
type New = unsafe extern "C" fn(i32, *const *const c_char) -> P;
type Release = unsafe extern "C" fn(P);
type MediaNew = unsafe extern "C" fn(P, *const c_char) -> P;
type SetMedia = unsafe extern "C" fn(P, P);
type Action = unsafe extern "C" fn(P) -> i32;
type SetInt = unsafe extern "C" fn(P, i32);
type GetTime = unsafe extern "C" fn(P) -> i64;
type SetTime = unsafe extern "C" fn(P, i64);
type SetRate = unsafe extern "C" fn(P, f32) -> i32;
type SetVolume = unsafe extern "C" fn(P, i32) -> i32;
type LockCb = unsafe extern "C" fn(P, *mut P) -> P;
type UnlockCb = unsafe extern "C" fn(P, P, *const P);
type DisplayCb = unsafe extern "C" fn(P, P);
type FormatCb =
    unsafe extern "C" fn(*mut P, *mut c_char, *mut u32, *mut u32, *mut u32, *mut u32) -> u32;
type CleanupCb = unsafe extern "C" fn(P);
type SetCallbacks = unsafe extern "C" fn(P, LockCb, Option<UnlockCb>, DisplayCb, P);
type SetFormatCallbacks = unsafe extern "C" fn(P, FormatCb, Option<CleanupCb>);
enum MediaNewFn {
    V3(MediaNew),
    Iroad4(unsafe extern "C" fn(*const c_char) -> P),
}
enum StopFn {
    V3(Release),
    Iroad4(Action),
}
enum SeekFn {
    V3(SetTime),
    Iroad4(unsafe extern "C" fn(P, i64, bool) -> i32),
}

/// Last decoded picture of one camera, RGBA.
#[derive(Default)]
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub serial: u64,
}
/// Receives pictures on the libVLC decoder thread.
pub struct Sink {
    // Written only by libVLC between format and cleanup, never concurrently.
    back: UnsafeCell<(Vec<u8>, usize, usize)>,
    pub front: Mutex<Frame>,
    repaint: Box<dyn Fn() + Send + Sync>,
}
unsafe impl Sync for Sink {}
const MAX_WIDTH: u32 = 1920;
unsafe extern "C" fn format(
    opaque: *mut P,
    chroma: *mut c_char,
    width: *mut u32,
    height: *mut u32,
    pitches: *mut u32,
    lines: *mut u32,
) -> u32 {
    let sink = &*(*opaque as *const Sink);
    if *width > MAX_WIDTH {
        *height = (*height * MAX_WIDTH / *width) & !1;
        *width = MAX_WIDTH;
    }
    ptr::copy_nonoverlapping(b"RGBA".as_ptr() as *const c_char, chroma, 4);
    *pitches = *width * 4;
    *lines = *height;
    let back = &mut *sink.back.get();
    *back = (
        vec![0; (*width * *height * 4) as usize],
        *width as usize,
        *height as usize,
    );
    1
}
unsafe extern "C" fn lock(opaque: P, planes: *mut P) -> P {
    let sink = &*(opaque as *const Sink);
    *planes = (*sink.back.get()).0.as_mut_ptr() as P;
    ptr::null_mut()
}
unsafe extern "C" fn display(opaque: P, _: P) {
    let sink = &*(opaque as *const Sink);
    let (pixels, width, height) = &*sink.back.get();
    let mut front = sink.front.lock().unwrap();
    front.pixels.clone_from(pixels);
    front.width = *width;
    front.height = *height;
    front.serial += 1;
    drop(front);
    (sink.repaint)();
}

pub struct Vlc {
    _library: Library,
    instance: P,
    pub players: [P; 3],
    pub sinks: Box<[Sink; 3]>,
    release: Release,
    player_release: Release,
    media_new: MediaNewFn,
    media_release: Release,
    media_option: unsafe extern "C" fn(P, *const c_char),
    video_size: unsafe extern "C" fn(P, u32, *mut u32, *mut u32) -> i32,
    set_media: SetMedia,
    play: Action,
    stop: StopFn,
    pause: SetInt,
    get_time: GetTime,
    get_length: GetTime,
    set_time: SeekFn,
    set_rate: SetRate,
    volume: SetVolume,
    get_state: Action,
    pub directory: PathBuf,
}
unsafe impl Send for Vlc {}

/// (libvlc library, plugin folder) candidates for this platform.
fn candidates() -> Vec<(PathBuf, Option<PathBuf>)> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_owned))
        .unwrap_or_default();
    if cfg!(windows) {
        [
            exe_dir.join("vlc"),
            PathBuf::from("C:/Program Files/VideoLAN/VLC"),
            PathBuf::from("C:/Program Files/IROAD/IROAD DASHCAM"),
        ]
        .into_iter()
        .map(|d| (d.join("libvlc.dll"), Some(d.join("plugins"))))
        .collect()
    } else if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        [
            exe_dir.join("vlc"),
            exe_dir.join("../Resources/vlc"),
            PathBuf::from("/Applications/VLC.app/Contents/MacOS"),
            home.join("Applications/VLC.app/Contents/MacOS"),
        ]
        .into_iter()
        .map(|d| (d.join("lib/libvlc.dylib"), Some(d.join("plugins"))))
        .collect()
    } else {
        // System libVLC finds its own plugins.
        vec![(PathBuf::from("libvlc.so.5"), None)]
    }
}
unsafe fn open_library(path: &Path) -> Result<Library, libloading::Error> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{
            Library as WinLibrary, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        };
        WinLibrary::load_with_flags(
            path,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
        .map(Into::into)
    }
    // VLC.app links libvlccore through @rpath, which a plain dlopen cannot resolve.
    // Loading it first by absolute path satisfies that reference; it stays loaded for the process.
    #[cfg(target_os = "macos")]
    if let Some(core) = path.parent().map(|d| d.join("libvlccore.dylib")) {
        if core.is_file() {
            std::mem::forget(Library::new(core)?);
        }
    }
    #[cfg(not(windows))]
    Library::new(path)
}

impl Vlc {
    pub unsafe fn new(repaint: impl Fn() + Send + Sync + Clone + 'static) -> Result<Self, String> {
        let found = candidates().into_iter().find_map(|(lib, plugins)| {
            if lib.is_absolute() && !lib.is_file() {
                return None;
            }
            if let Some(p) = &plugins {
                std::env::set_var("VLC_PLUGIN_PATH", p);
            }
            open_library(&lib).ok().map(|l| (l, lib))
        });
        let Some((library, path)) = found else {
            return Err(if cfg!(windows) {
                "Не найдена libVLC 3 (VLC x64 или установленный IROAD DASHCAM)"
            } else if cfg!(target_os = "macos") {
                "Не найдена libVLC: установите VLC в /Applications (brew install --cask vlc)"
            } else {
                "Не найдена libVLC: установите пакет vlc (libvlc5)"
            }
            .into());
        };
        let directory = path.parent().map(Path::to_owned).unwrap_or_default();
        macro_rules! get {
            ($name:literal,$ty:ty) => {
                *library
                    .get::<$ty>(concat!($name, "\0").as_bytes())
                    .map_err(|_| format!("libVLC: отсутствует {}", $name))?
            };
        }
        let version = get!(
            "libvlc_get_version",
            unsafe extern "C" fn() -> *const c_char
        );
        let version = std::ffi::CStr::from_ptr(version()).to_string_lossy();
        // IROAD ships a development VLC 4 ABI whose clocks still use milliseconds.
        let iroad4 = version.starts_with("4.0.0-dev")
            && directory.to_string_lossy().contains("IROAD")
            && std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 174611;
        if !version.starts_with("3.") && !iroad4 {
            return Err(format!(
                "Нужна libVLC 3.x или установленная версия IROAD, найдена {version}"
            ));
        }
        let new = get!("libvlc_new", New);
        let player_new = get!("libvlc_media_player_new", unsafe extern "C" fn(P) -> P);
        let release = get!("libvlc_release", Release);
        let player_release = get!("libvlc_media_player_release", Release);
        let media_new = if iroad4 {
            MediaNewFn::Iroad4(get!(
                "libvlc_media_new_path",
                unsafe extern "C" fn(*const c_char) -> P
            ))
        } else {
            MediaNewFn::V3(get!("libvlc_media_new_path", MediaNew))
        };
        let media_release = get!("libvlc_media_release", Release);
        let media_option = get!(
            "libvlc_media_add_option",
            unsafe extern "C" fn(P, *const c_char)
        );
        let video_size = get!(
            "libvlc_video_get_size",
            unsafe extern "C" fn(P, u32, *mut u32, *mut u32) -> i32
        );
        let set_callbacks = get!("libvlc_video_set_callbacks", SetCallbacks);
        let set_format = get!("libvlc_video_set_format_callbacks", SetFormatCallbacks);
        let set_media = get!("libvlc_media_player_set_media", SetMedia);
        let play = get!("libvlc_media_player_play", Action);
        let stop = if iroad4 {
            StopFn::Iroad4(get!("libvlc_media_player_stop_async", Action))
        } else {
            StopFn::V3(get!("libvlc_media_player_stop", Release))
        };
        let pause = get!("libvlc_media_player_set_pause", SetInt);
        let get_time = get!("libvlc_media_player_get_time", GetTime);
        let get_length = get!("libvlc_media_player_get_length", GetTime);
        let set_time = if iroad4 {
            SeekFn::Iroad4(get!(
                "libvlc_media_player_set_time",
                unsafe extern "C" fn(P, i64, bool) -> i32
            ))
        } else {
            SeekFn::V3(get!("libvlc_media_player_set_time", SetTime))
        };
        let set_rate = get!("libvlc_media_player_set_rate", SetRate);
        let volume = get!("libvlc_audio_set_volume", SetVolume);
        let get_state = get!("libvlc_media_player_get_state", Action);
        let args = [
            c"--no-video-title-show",
            c"--no-snapshot-preview",
            c"--quiet",
            c"--no-osd",
        ];
        let argv: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
        let instance = new(argv.len() as i32, argv.as_ptr());
        if instance.is_null() {
            return Err("libVLC не смогла запустить видеодвижок".into());
        }
        let sinks = Box::new(std::array::from_fn(|_| Sink {
            back: UnsafeCell::new((Vec::new(), 0, 0)),
            front: Mutex::new(Frame::default()),
            repaint: Box::new(repaint.clone()),
        }));
        let mut players = [ptr::null_mut(); 3];
        for i in 0..3 {
            players[i] = player_new(instance);
            if players[i].is_null() {
                for p in players.into_iter().filter(|p| !p.is_null()) {
                    player_release(p);
                }
                release(instance);
                return Err("Не удалось создать видеоканал".into());
            }
            let sink = &sinks[i] as *const Sink as P;
            set_callbacks(players[i], lock, None, display, sink);
            set_format(players[i], format, None);
        }
        Ok(Self {
            _library: library,
            instance,
            players,
            sinks,
            release,
            player_release,
            media_new,
            media_release,
            media_option,
            video_size,
            set_media,
            play,
            stop,
            pause,
            get_time,
            get_length,
            set_time,
            set_rate,
            volume,
            get_state,
            directory,
        })
    }
    pub unsafe fn load(&self, files: &[Option<PathBuf>; 3], volume: i32) -> Result<(), String> {
        self.stop();
        let audio = files.iter().position(Option::is_some).unwrap_or(0);
        for i in 0..3 {
            if let Some(file) = &files[i] {
                let name =
                    CString::new(file.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
                let media = match self.media_new {
                    MediaNewFn::V3(f) => f(self.instance, name.as_ptr()),
                    MediaNewFn::Iroad4(f) => f(name.as_ptr()),
                };
                if media.is_null() {
                    return Err("libVLC не открыла видео".into());
                }
                (self.media_option)(media, c":play-and-pause".as_ptr());
                (self.set_media)(self.players[i], media);
                (self.media_release)(media);
                (self.volume)(self.players[i], if i == audio { volume } else { 0 });
                if (self.play)(self.players[i]) < 0 {
                    self.stop();
                    return Err(format!("Не удалось запустить камеру {}", i + 1));
                }
            }
        }
        Ok(())
    }
    unsafe fn stop_one(&self, p: P) {
        match self.stop {
            StopFn::V3(f) => f(p),
            StopFn::Iroad4(f) => {
                f(p);
            }
        }
    }
    pub unsafe fn stop(&self) {
        for (p, sink) in self.players.iter().zip(self.sinks.iter()) {
            self.stop_one(*p);
            (self.set_media)(*p, ptr::null_mut());
            *sink.front.lock().unwrap() = Frame::default();
        }
    }
    pub unsafe fn pause(&self, yes: bool) {
        for p in self.players {
            (self.pause)(p, yes as i32);
        }
    }
    pub unsafe fn restart(&self, ch: usize) {
        (self.play)(self.players[ch]);
        self.seek(ch, 0);
    }
    pub unsafe fn time(&self, ch: usize) -> i64 {
        (self.get_time)(self.players[ch]).max(0)
    }
    pub unsafe fn length(&self, ch: usize) -> i64 {
        (self.get_length)(self.players[ch]).max(0)
    }
    pub unsafe fn decoded_size(&self, ch: usize) -> Option<(u32, u32)> {
        let (mut width, mut height) = (0, 0);
        if (self.video_size)(self.players[ch], 0, &mut width, &mut height) == 0
            && width > 0
            && height > 0
        {
            Some((width, height))
        } else {
            None
        }
    }
    pub unsafe fn state(&self, ch: usize) -> i32 {
        let s = (self.get_state)(self.players[ch]);
        if matches!(self.stop, StopFn::Iroad4(_)) {
            match s {
                5 => 6,
                6 => 5,
                _ => s,
            }
        } else {
            s
        }
    }
    pub unsafe fn seek(&self, ch: usize, ms: i64) {
        match self.set_time {
            SeekFn::V3(f) => f(self.players[ch], ms.max(0)),
            SeekFn::Iroad4(f) => {
                f(self.players[ch], ms.max(0), false);
            }
        }
    }
    pub unsafe fn rate(&self, rate: f32) {
        for p in self.players {
            (self.set_rate)(p, rate);
        }
    }
    pub unsafe fn volume(&self, ch: usize, n: i32) {
        (self.volume)(self.players[ch], n);
    }
}
impl Drop for Vlc {
    fn drop(&mut self) {
        unsafe {
            for p in self.players {
                self.stop_one(p);
                (self.player_release)(p);
            }
            (self.release)(self.instance);
        }
    }
}

pub fn ffmpeg() -> Result<PathBuf, String> {
    let name = if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let local = exe.parent().unwrap().join(name);
    let mut folders = vec![exe.parent().unwrap().to_owned()];
    folders.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    // Apps started from Finder do not inherit the shell PATH.
    folders.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(PathBuf::from));
    if local.is_file() {
        return Ok(local);
    }
    folders
        .into_iter()
        .map(|f| f.join(name))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "FFmpeg не найден. Установите ffmpeg или поместите его рядом с плеером.".into()
        })
}
