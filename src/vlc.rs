use std::{
    ffi::{c_void, CString},
    path::PathBuf,
    ptr,
};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE, HWND},
    System::LibraryLoader::*,
};
type P = *mut c_void;
type New = unsafe extern "C" fn(i32, *const *const i8) -> P;
type Release = unsafe extern "C" fn(P);
type MediaNew = unsafe extern "C" fn(P, *const i8) -> P;
type SetMedia = unsafe extern "C" fn(P, P);
type SetHwnd = unsafe extern "C" fn(P, P);
type Action = unsafe extern "C" fn(P) -> i32;
type SetInt = unsafe extern "C" fn(P, i32);
type GetTime = unsafe extern "C" fn(P) -> i64;
type SetTime = unsafe extern "C" fn(P, i64);
type SetRate = unsafe extern "C" fn(P, f32) -> i32;
type SetVolume = unsafe extern "C" fn(P, i32) -> i32;
enum MediaNewFn {
    V3(MediaNew),
    Iroad4(unsafe extern "C" fn(*const i8) -> P),
}
enum StopFn {
    V3(Release),
    Iroad4(Action),
}
enum SeekFn {
    V3(SetTime),
    Iroad4(unsafe extern "C" fn(P, i64, bool) -> i32),
}

pub struct Vlc {
    module: HMODULE,
    instance: P,
    pub players: [P; 3],
    release: Release,
    player_release: Release,
    media_new: MediaNewFn,
    media_release: Release,
    media_option: unsafe extern "C" fn(P, *const i8),
    video_size: unsafe extern "C" fn(P, u32, *mut u32, *mut u32) -> i32,
    set_media: SetMedia,
    set_hwnd: SetHwnd,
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

impl Vlc {
    pub unsafe fn new() -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let roots = [
            exe.parent().unwrap().join("vlc"),
            PathBuf::from("C:/Program Files/VideoLAN/VLC"),
            PathBuf::from("C:/Program Files/IROAD/IROAD DASHCAM"),
        ];
        let directory = roots
            .into_iter()
            .find(|p| p.join("libvlc.dll").is_file())
            .ok_or("Не найдена libVLC 3 (VLC x64 или установленный IROAD DASHCAM)")?;
        std::env::set_var("VLC_PLUGIN_PATH", directory.join("plugins"));
        let path: Vec<u16> = directory
            .join("libvlc.dll")
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect();
        let module = LoadLibraryExW(
            path.as_ptr(),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        );
        if module.is_null() {
            return Err(format!("Не удалось загрузить {}", directory.display()));
        }
        macro_rules! get {
            ($name:literal,$ty:ty) => {{
                let f = GetProcAddress(module, concat!($name, "\0").as_ptr());
                match f {
                    Some(f) => std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f),
                    None => {
                        FreeLibrary(module);
                        return Err(format!("libVLC: отсутствует {}", $name));
                    }
                }
            }};
        }
        let version = get!("libvlc_get_version", unsafe extern "C" fn() -> *const i8);
        let version = std::ffi::CStr::from_ptr(version()).to_string_lossy();
        // IROAD ships a development VLC 4 ABI whose clocks still use milliseconds.
        let iroad4 = version.starts_with("4.0.0-dev")
            && directory.to_string_lossy().contains("IROAD")
            && std::fs::metadata(directory.join("libvlc.dll"))
                .map(|m| m.len())
                .unwrap_or(0)
                == 174611;
        if !version.starts_with("3.") && !iroad4 {
            FreeLibrary(module);
            return Err(format!(
                "Нужна libVLC 3.x x64 или установленная версия IROAD, найдена {version}"
            ));
        }
        let new = get!("libvlc_new", New);
        let player_new = get!("libvlc_media_player_new", unsafe extern "C" fn(P) -> P);
        let release = get!("libvlc_release", Release);
        let player_release = get!("libvlc_media_player_release", Release);
        let media_new = if iroad4 {
            MediaNewFn::Iroad4(get!(
                "libvlc_media_new_path",
                unsafe extern "C" fn(*const i8) -> P
            ))
        } else {
            MediaNewFn::V3(get!("libvlc_media_new_path", MediaNew))
        };
        let media_release = get!("libvlc_media_release", Release);
        let media_option = get!(
            "libvlc_media_add_option",
            unsafe extern "C" fn(P, *const i8)
        );
        let video_size = get!(
            "libvlc_video_get_size",
            unsafe extern "C" fn(P, u32, *mut u32, *mut u32) -> i32
        );
        let set_media = get!("libvlc_media_player_set_media", SetMedia);
        let set_hwnd = get!("libvlc_media_player_set_hwnd", SetHwnd);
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
            CString::new("--no-video-title-show").unwrap(),
            CString::new("--no-snapshot-preview").unwrap(),
            CString::new("--quiet").unwrap(),
            CString::new("--no-osd").unwrap(),
        ];
        let argv: Vec<_> = args.iter().map(|a| a.as_ptr()).collect();
        let instance = new(argv.len() as i32, argv.as_ptr());
        if instance.is_null() {
            FreeLibrary(module);
            return Err("libVLC не смогла запустить видеодвижок".into());
        }
        let mut players = [ptr::null_mut(); 3];
        for i in 0..3 {
            players[i] = player_new(instance);
            if players[i].is_null() {
                for p in players {
                    if !p.is_null() {
                        player_release(p);
                    }
                }
                release(instance);
                FreeLibrary(module);
                return Err("Не удалось создать видеоканал".into());
            }
        }
        Ok(Self {
            module,
            instance,
            players,
            release,
            player_release,
            media_new,
            media_release,
            media_option,
            video_size,
            set_media,
            set_hwnd,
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
    pub unsafe fn load(
        &self,
        files: &[Option<PathBuf>; 3],
        windows: [HWND; 3],
        volume: i32,
    ) -> Result<(), String> {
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
                if windows[i].is_null() {
                    for option in [":vout=dummy", ":aout=dummy"] {
                        let option = CString::new(option).unwrap();
                        (self.media_option)(media, option.as_ptr());
                    }
                }
                let hold = CString::new(":play-and-pause").unwrap();
                (self.media_option)(media, hold.as_ptr());
                (self.set_media)(self.players[i], media);
                (self.media_release)(media);
                (self.set_hwnd)(self.players[i], windows[i]);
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
        for p in self.players {
            self.stop_one(p);
            (self.set_media)(p, ptr::null_mut());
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
use std::os::windows::ffi::OsStrExt;
impl Drop for Vlc {
    fn drop(&mut self) {
        unsafe {
            for p in self.players {
                self.stop_one(p);
                (self.player_release)(p);
            }
            (self.release)(self.instance);
            FreeLibrary(self.module);
        }
    }
}

pub fn ffmpeg() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let local = exe.parent().unwrap().join("ffmpeg.exe");
    if local.is_file() {
        return Ok(local);
    }
    for folder in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
        let p = folder.join("ffmpeg.exe");
        if p.is_file() {
            return Ok(p);
        }
    }
    Err("FFmpeg не найден. Поместите ffmpeg.exe рядом с плеером.".into())
}
