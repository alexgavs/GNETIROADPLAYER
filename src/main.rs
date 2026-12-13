#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod drives;
mod i18n;
mod media;
mod telemetry;
mod vlc;
use i18n::Lang;
use std::{
    ffi::c_void,
    fs, mem,
    path::{Path, PathBuf},
    ptr,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        LibraryLoader::*,
        SystemServices::{SS_LEFTNOWORDWRAP, SS_RIGHT},
    },
    UI::{
        Controls::{Dialogs::*, *},
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        Shell::*,
        WindowsAndMessaging::*,
    },
};
const TBM_GETPOS: u32 = WM_USER;
const CAMERA_DOUBLE: u32 = WM_APP + 1;

const OPEN: u16 = 100;
const PLAY: u16 = 101;
const PREV: u16 = 102;
const NEXT: u16 = 103;
const BACK: u16 = 104;
const FORWARD: u16 = 105;
const MUTE: u16 = 106;
const SPEED: u16 = 107;
const EXPORT: u16 = 108;
const LAYOUT: u16 = 109;
const LIST: u16 = 120;
const SEEK: u16 = 121;
const MAP: u16 = 110;
const SCAN: u16 = 111;
const BROWSE: u16 = 112;
const LANGUAGE: u16 = 160;
const DRIVE: u16 = 161;
const BG: u32 = 0x272321;
const PANEL: u32 = 0x37302c;
const TEXT: u32 = 0xece8e4;
const ACCENT: u32 = 0xcba459;
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn text(hwnd: HWND, s: &str) {
    unsafe {
        SetWindowTextW(hwnd, w(s).as_ptr());
    }
}
fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}
fn supported(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["jdr", "ivs", "run", "mp4"].contains(&e.to_string_lossy().to_lowercase().as_str())
    })
}
fn original(path: &Path) -> bool {
    path.extension().is_some_and(|e| {
        ["jdr", "ivs", "run"].contains(&e.to_string_lossy().to_lowercase().as_str())
    })
}

struct App {
    hwnd: HWND,
    views: [HWND; 3],
    labels: [HWND; 3],
    buttons: Vec<(u16, HWND)>,
    list: HWND,
    slider: HWND,
    info: HWND,
    status: HWND,
    time_label: HWND,
    font: HFONT,
    bg: HBRUSH,
    panel: HBRUSH,
    vlc: vlc::Vlc,
    ffmpeg: PathBuf,
    root: PathBuf,
    files: Vec<PathBuf>,
    selected: usize,
    prepared: Option<media::Prepared>,
    pending: Option<Receiver<media::Result<media::Prepared>>>,
    job: usize,
    paused: bool,
    muted: bool,
    rate: usize,
    layout: usize,
    seeking: bool,
    last_sync: Instant,
    load_time: Instant,
    error_shown: bool,
    last_position: i64,
    demo: bool,
    overlays: [HWND; 3],
    language: Lang,
    language_box: HWND,
    drive_box: HWND,
    drives: Vec<drives::Drive>,
    scan: Option<(Receiver<drives::Scan>, Option<PathBuf>)>,
    last_drives: Instant,
    auto_seen: Vec<PathBuf>,
    fullscreen: bool,
    saved_rect: RECT,
    saved_style: isize,
    saved_maximized: bool,
    map: telemetry::MapServer,
}
impl App {
    unsafe fn new() -> Result<Self, String> {
        let root = std::env::temp_dir().join(format!(
            "jdr-player-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis()
        ));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        Ok(Self {
            hwnd: ptr::null_mut(),
            views: [ptr::null_mut(); 3],
            labels: [ptr::null_mut(); 3],
            buttons: Vec::new(),
            list: ptr::null_mut(),
            slider: ptr::null_mut(),
            info: ptr::null_mut(),
            status: ptr::null_mut(),
            time_label: ptr::null_mut(),
            font: ptr::null_mut(),
            bg: CreateSolidBrush(BG),
            panel: CreateSolidBrush(PANEL),
            vlc: vlc::Vlc::new()?,
            ffmpeg: vlc::ffmpeg()?,
            root,
            files: Vec::new(),
            selected: 0,
            prepared: None,
            pending: None,
            job: 0,
            paused: false,
            muted: false,
            rate: 1,
            layout: 0,
            seeking: false,
            last_sync: Instant::now(),
            load_time: Instant::now(),
            error_shown: false,
            last_position: 0,
            demo: false,
            overlays: [ptr::null_mut(); 3],
            language: Lang::Ru,
            language_box: ptr::null_mut(),
            drive_box: ptr::null_mut(),
            drives: Vec::new(),
            scan: None,
            last_drives: Instant::now() - Duration::from_secs(10),
            auto_seen: Vec::new(),
            fullscreen: false,
            saved_rect: mem::zeroed(),
            saved_style: 0,
            saved_maximized: false,
            map: telemetry::MapServer::new()?,
        })
    }
    unsafe fn child(&self, class: &str, label: &str, id: u16, style: u32) -> HWND {
        let h = CreateWindowExW(
            0,
            w(class).as_ptr(),
            w(label).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            1,
            1,
            self.hwnd,
            id as usize as *mut c_void,
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        );
        SendMessageW(h, WM_SETFONT, self.font as usize, 1);
        h
    }
    unsafe fn create(&mut self) {
        self.font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            w("Segoe UI").as_ptr(),
        );
        for (id, label) in [
            (OPEN, "open"),
            (PLAY, "pause"),
            (PREV, "|<"),
            (NEXT, ">|"),
            (BACK, "back"),
            (FORWARD, "forward"),
            (MUTE, "sound_on"),
            (SPEED, "1×"),
            (EXPORT, "export"),
            (LAYOUT, "layout"),
            (MAP, "map"),
            (SCAN, "scan"),
            (BROWSE, "browse"),
        ] {
            let label = if [PREV, NEXT, SPEED].contains(&id) {
                label
            } else {
                self.language.text(label)
            };
            let h = self.child("BUTTON", label, id, WS_TABSTOP | BS_OWNERDRAW as u32);
            self.buttons.push((id, h));
        }
        self.list = self.child(
            "LISTBOX",
            "",
            LIST,
            WS_TABSTOP | WS_VSCROLL | LBS_NOTIFY as u32 | LBS_NOINTEGRALHEIGHT as u32,
        );
        self.slider = self.child("msctls_trackbar32", "", SEEK, WS_TABSTOP | TBS_NOTICKS);
        SendMessageW(self.slider, TBM_SETRANGEMIN, 0, 0);
        SendMessageW(self.slider, TBM_SETRANGEMAX, 1, 10000);
        self.language_box = self.child(
            "COMBOBOX",
            "",
            LANGUAGE,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32,
        );
        for name in ["English", "עברית", "Русский"] {
            SendMessageW(
                self.language_box,
                CB_ADDSTRING,
                0,
                w(name).as_ptr() as isize,
            );
        }
        SendMessageW(self.language_box, CB_SETCURSEL, self.language.index(), 0);
        self.drive_box = self.child(
            "COMBOBOX",
            "",
            DRIVE,
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        );
        self.refresh_drives();
        self.info = self.child("STATIC", self.language.text("empty"), 130, 0);
        self.status = self.child(
            "STATIC",
            self.language.text("ready"),
            131,
            SS_LEFTNOWORDWRAP,
        );
        self.time_label = self.child("STATIC", "00:00 / 00:00", 132, SS_RIGHT);
        for i in 0..3 {
            self.views[i] = self.child(
                "JdrCameraView",
                self.language.text("camera_empty"),
                140 + i as u16,
                0,
            );
            self.labels[i] = self.child(
                "STATIC",
                &format!(
                    "CH{}   {}",
                    i + 1,
                    self.language.text(["front", "camera2", "camera3"][i])
                ),
                150 + i as u16,
                0,
            );
            self.overlays[i] = CreateWindowExW(
                WS_EX_LAYERED,
                w("JdrCameraHit").as_ptr(),
                ptr::null(),
                WS_CHILD | WS_VISIBLE,
                0,
                0,
                1,
                1,
                self.hwnd,
                (170 + i) as *mut c_void,
                GetModuleHandleW(ptr::null()),
                ptr::null(),
            );
            SetLayeredWindowAttributes(self.overlays[i], 0, 1, LWA_ALPHA);
            SetWindowLongPtrW(self.overlays[i], GWLP_USERDATA, i as isize);
        }
        DragAcceptFiles(self.hwnd, 1);
        SetTimer(self.hwnd, 1, 100, None);
        self.resize();
    }
    unsafe fn resize(&self) {
        let mut r: RECT = mem::zeroed();
        GetClientRect(self.hwnd, &mut r);
        let width = r.right.max(900);
        let height = r.bottom.max(550);
        if self.fullscreen {
            for (_, b) in &self.buttons {
                ShowWindow(*b, SW_HIDE);
            }
            for h in [
                self.list,
                self.slider,
                self.info,
                self.status,
                self.time_label,
                self.language_box,
                self.drive_box,
            ] {
                ShowWindow(h, SW_HIDE);
            }
            for i in 0..3 {
                let visible = self.layout == i + 1;
                ShowWindow(self.labels[i], SW_HIDE);
                ShowWindow(self.views[i], if visible { SW_SHOW } else { SW_HIDE });
                ShowWindow(self.overlays[i], if visible { SW_SHOW } else { SW_HIDE });
                if visible {
                    MoveWindow(self.views[i], 0, 0, r.right, r.bottom, 1);
                    SetWindowPos(
                        self.overlays[i],
                        HWND_TOP,
                        0,
                        0,
                        r.right,
                        r.bottom,
                        SWP_NOACTIVATE,
                    );
                }
            }
            return;
        }
        for (_, b) in &self.buttons {
            ShowWindow(*b, SW_SHOW);
        }
        for h in [
            self.list,
            self.slider,
            self.info,
            self.status,
            self.time_label,
            self.language_box,
            self.drive_box,
        ] {
            ShowWindow(h, SW_SHOW);
        }
        let side = 290;
        let vw = width - side - 30;
        let top = 66;
        let bottom = height - 118;
        let vh = bottom - top;
        let b = |id: u16| self.buttons.iter().find(|(n, _)| *n == id).unwrap().1;
        MoveWindow(b(OPEN), 16, 17, 148, 32, 1);
        MoveWindow(b(EXPORT), 174, 17, 130, 32, 1);
        MoveWindow(b(LAYOUT), 314, 17, 138, 32, 1);
        MoveWindow(b(MAP), 462, 17, 154, 32, 1);
        MoveWindow(self.language_box, width - 160, 19, 140, 180, 1);
        let sx = width - side - 8;
        MoveWindow(self.drive_box, sx, 99, side - 16, 200, 1);
        MoveWindow(b(SCAN), sx, 135, 133, 28, 1);
        MoveWindow(b(BROWSE), sx + 141, 135, 133, 28, 1);
        MoveWindow(self.list, sx, 175, side - 16, (height - 475).max(60), 1);
        MoveWindow(self.info, sx, height - 280, side - 16, 164, 1);
        MoveWindow(self.slider, 14, height - 106, width - 305, 27, 1);
        MoveWindow(self.time_label, width - 282, height - 102, 260, 25, 1);
        let mut x = 16;
        for (id, ww) in [
            (PREV, 44),
            (BACK, 64),
            (PLAY, 96),
            (FORWARD, 64),
            (NEXT, 44),
            (SPEED, 60),
            (MUTE, 112),
        ] {
            MoveWindow(b(id), x, height - 67, ww, 34, 1);
            x += ww + 8;
        }
        MoveWindow(self.status, 16, height - 25, width - 28, 22, 1);
        let active: Vec<_> = (0..3)
            .filter(|i| {
                self.prepared
                    .as_ref()
                    .is_none_or(|p| p.videos[*i].is_some())
            })
            .collect();
        for i in 0..3 {
            let rank = active.iter().position(|c| *c == i).unwrap_or(i);
            let (x, y, ww, hh) = if self.layout > 0 || active.len() == 1 {
                (16, top, vw, vh)
            } else if rank == 0 {
                (16, top, vw * 2 / 3 - 6, vh)
            } else if active.len() == 2 {
                (22 + vw * 2 / 3, top, vw - vw * 2 / 3 - 6, vh)
            } else {
                (
                    22 + vw * 2 / 3,
                    top + (rank as i32 - 1) * (vh / 2 + 4),
                    vw - vw * 2 / 3 - 6,
                    vh / 2 - 4,
                )
            };
            let visible = (self.layout == 0 || self.layout == i + 1) && active.contains(&i);
            ShowWindow(self.views[i], if visible { SW_SHOW } else { SW_HIDE });
            ShowWindow(self.labels[i], if visible { SW_SHOW } else { SW_HIDE });
            ShowWindow(self.overlays[i], if visible { SW_SHOW } else { SW_HIDE });
            MoveWindow(self.labels[i], x + 8, y + 4, ww - 16, 24, 1);
            MoveWindow(self.views[i], x, y + 29, ww, hh - 29, 1);
            SetWindowPos(
                self.overlays[i],
                HWND_TOP,
                x,
                y + 29,
                ww,
                hh - 29,
                SWP_NOACTIVATE,
            );
        }
        InvalidateRect(self.hwnd, ptr::null(), 0);
    }
    unsafe fn toggle_fullscreen(&mut self, ch: usize) {
        if !self.fullscreen {
            if self
                .prepared
                .as_ref()
                .is_some_and(|p| p.videos[ch].is_none())
            {
                return;
            }
            GetWindowRect(self.hwnd, &mut self.saved_rect);
            self.saved_style = GetWindowLongPtrW(self.hwnd, GWL_STYLE);
            self.saved_maximized = IsZoomed(self.hwnd) != 0;
            self.fullscreen = true;
            self.layout = ch + 1;
            SetWindowLongPtrW(
                self.hwnd,
                GWL_STYLE,
                self.saved_style & !(WS_OVERLAPPEDWINDOW as isize),
            );
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = mem::zeroed();
            info.cbSize = mem::size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(monitor, &mut info);
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right - info.rcMonitor.left,
                info.rcMonitor.bottom - info.rcMonitor.top,
                SWP_FRAMECHANGED,
            );
        } else {
            self.fullscreen = false;
            self.layout = 0;
            SetWindowLongPtrW(self.hwnd, GWL_STYLE, self.saved_style);
            let r = self.saved_rect;
            SetWindowPos(
                self.hwnd,
                ptr::null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_FRAMECHANGED | SWP_NOZORDER,
            );
            if self.saved_maximized {
                ShowWindow(self.hwnd, SW_MAXIMIZE);
            }
        }
        self.resize();
        SetFocus(self.hwnd);
    }
    unsafe fn refresh_drives(&mut self) {
        let selected = SendMessageW(self.drive_box, CB_GETCURSEL, 0, 0);
        let previous = if selected > 0 {
            self.drives
                .get(selected as usize - 1)
                .map(|d| d.path.clone())
        } else {
            None
        };
        self.drives = drives::list();
        SendMessageW(self.drive_box, CB_RESETCONTENT, 0, 0);
        SendMessageW(
            self.drive_box,
            CB_ADDSTRING,
            0,
            w(self.language.text("drive")).as_ptr() as isize,
        );
        for drive in &self.drives {
            let label = format!(
                "{}{}",
                drive.path.display(),
                if drive.removable { "  SD / USB" } else { "" }
            );
            SendMessageW(self.drive_box, CB_ADDSTRING, 0, w(&label).as_ptr() as isize);
        }
        let index = previous
            .and_then(|p| self.drives.iter().position(|d| d.path == p))
            .map(|i| i + 1)
            .unwrap_or(0);
        SendMessageW(self.drive_box, CB_SETCURSEL, index, 0);
    }
    unsafe fn scan_drive(&mut self, root: PathBuf, manual: bool) {
        if self.pending.is_some() {
            return;
        }
        self.vlc.stop();
        self.demo = false;
        self.last_position = 0;
        self.prepared = None;
        self.paused = true;
        self.files.clear();
        self.selected = 0;
        self.fill_playlist();
        self.update_info();
        self.resize();
        SendMessageW(self.slider, TBM_SETPOS, 1, 0);
        text(self.time_label, "00:00 / 00:00");
        text(self.button(PLAY), self.language.text("play"));
        {
            let mut state = self.map.state.lock().unwrap();
            self.reset_map(&mut state);
        }
        text(self.status, self.language.text("scan_progress"));
        let (tx, rx) = mpsc::channel();
        self.scan = Some((rx, manual.then(|| root.clone())));
        std::thread::spawn(move || {
            let _ = tx.send(drives::scan(&root));
        });
    }
    unsafe fn fill_playlist(&mut self) {
        SendMessageW(self.list, LB_RESETCONTENT, 0, 0);
        for p in &self.files {
            SendMessageW(
                self.list,
                LB_ADDSTRING,
                0,
                w(&p.file_name().unwrap_or_default().to_string_lossy()).as_ptr() as isize,
            );
        }
        SendMessageW(self.list, LB_SETCURSEL, self.selected, 0);
    }
    unsafe fn update_info(&self) {
        if let Some(p) = &self.prepared {
            let gps = if p.telemetry.gps.is_empty() {
                self.language.text("gps_none").to_owned()
            } else {
                format!("GPS: {}", p.telemetry.gps.len())
            };
            let sensor = if p.telemetry.sensor.is_empty() {
                self.language.text("sensor_none").to_owned()
            } else {
                format!("G-sensor: {} XYZ", p.telemetry.sensor.len())
            };
            text(
                self.info,
                &format!(
                    "{}\r\n\r\n{}\r\n{}\r\n{}",
                    p.description,
                    self.language.text(if p.recovered {
                        "header_bad"
                    } else {
                        "header_good"
                    }),
                    gps,
                    sensor
                ),
            );
        } else {
            text(self.info, self.language.text("empty"));
        }
    }
    unsafe fn translate(&mut self) {
        for (id, key) in [
            (OPEN, "open"),
            (PLAY, if self.paused { "play" } else { "pause" }),
            (BACK, "back"),
            (FORWARD, "forward"),
            (MUTE, if self.muted { "sound_off" } else { "sound_on" }),
            (EXPORT, "export"),
            (LAYOUT, "layout"),
            (MAP, "map"),
            (SCAN, "scan"),
            (BROWSE, "browse"),
        ] {
            text(self.button(id), self.language.text(key));
        }
        for i in 0..3 {
            text(
                self.labels[i],
                &format!(
                    "CH{}   {}",
                    i + 1,
                    self.language.text(["front", "camera2", "camera3"][i])
                ),
            );
        }
        for h in self.views {
            text(h, self.language.text("camera_empty"));
        }
        for h in [self.info, self.status, self.time_label] {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            SetWindowLongPtrW(
                h,
                GWL_EXSTYLE,
                if self.language.rtl() {
                    ex | WS_EX_RTLREADING as isize
                } else {
                    ex & !(WS_EX_RTLREADING as isize)
                },
            );
        }
        self.refresh_drives();
        if self.demo {
            self.demonstration();
            return;
        }
        self.update_info();
        text(
            self.status,
            self.language.text(if self.prepared.is_some() {
                "playing"
            } else {
                "ready"
            }),
        );
        self.map.state.lock().unwrap().language = self.language.index();
        InvalidateRect(self.hwnd, ptr::null(), 1);
    }
    fn reset_map(&self, state: &mut telemetry::MapState) {
        *state = telemetry::MapState {
            version: state.version + 1,
            language: self.language.index(),
            ..Default::default()
        };
    }
    unsafe fn demonstration(&mut self) {
        self.demo = true;
        self.vlc.stop();
        self.prepared = None;
        self.paused = true;
        let mut data = telemetry::Telemetry::default();
        for i in 0..61 {
            let t = i as f64;
            data.gps.push([
                t * 1000.,
                60.1685 + t * 0.000018,
                24.9380 + t * 0.000038,
                32. + (t / 8.).sin() * 6.,
            ]);
        }
        for i in 0..600 {
            let t = i as f64 / 10.;
            data.sensor.push([
                t * 1000.,
                (t * 2.).sin() * 80.,
                (t * 1.2).cos() * 55.,
                1024. + (t * 3.).sin() * 40.,
            ]);
        }
        {
            let mut state = self.map.state.lock().unwrap();
            state.data = data;
            state.ms = 23000;
            state.duration = 60000.;
            state.language = self.language.index();
            state.version += 1;
            state.demo = true;
        }
        text(self.info, self.language.text("privacy_demo"));
        text(self.status, self.language.text("privacy_demo"));
        text(self.button(PLAY), self.language.text("play"));
    }
    unsafe fn message(&self, title: &str, error: &str) {
        MessageBoxW(
            self.hwnd,
            w(error).as_ptr(),
            w(title).as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
    unsafe fn browse(&mut self, root: Option<&Path>) {
        if let Some(path) = root.filter(|p| !p.is_dir()) {
            self.scan_drive(path.to_owned(), false);
            return;
        }
        // The native dialog pumps WM_TIMER. Defer scan results until it closes.
        KillTimer(self.hwnd, 1);
        let chosen = file_dialog(self.hwnd, false, self.language, root);
        SetTimer(self.hwnd, 1, 100, None);
        if let Some(path) = chosen {
            self.open(path);
        }
    }
    unsafe fn open(&mut self, path: PathBuf) {
        if self.pending.is_some() {
            return;
        }
        self.scan = None;
        if !supported(&path) {
            self.message("JDR Player", self.language.text("format"));
            return;
        }
        let dir = path.parent().unwrap_or(Path::new("."));
        let mut files: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file() && supported(p))
            .collect();
        if original(&path) {
            files.retain(|p| original(p));
        } else {
            files.retain(|p| {
                !original(p)
                    && !p
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .contains("rear-camera")
                    && !p
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .ends_with("_ch2")
                    && !p
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .ends_with("_ch3")
            });
        }
        if !files.contains(&path) {
            files.push(path.clone());
        }
        files.sort();
        self.selected = files.iter().position(|p| p == &path).unwrap_or(0);
        self.files = files;
        self.fill_playlist();
        self.load();
    }
    unsafe fn load(&mut self) {
        if self.pending.is_some() || self.files.is_empty() {
            return;
        }
        self.vlc.stop();
        self.last_position = 0;
        self.demo = false;
        self.prepared = None;
        self.job += 1;
        self.seeking = false;
        {
            let mut s = self.map.state.lock().unwrap();
            self.reset_map(&mut s);
        }
        let source = self.files[self.selected].clone();
        let dir = self.root.join(self.job.to_string());
        let ffmpeg = self.ffmpeg.clone();
        text(
            self.status,
            &format!(
                "{} {}",
                self.language.text("preparing"),
                source.file_name().unwrap_or_default().to_string_lossy()
            ),
        );
        text(self.info, self.language.text("preparing_detail"));
        for (_, b) in &self.buttons {
            EnableWindow(*b, 0);
        }
        let (tx, rx) = mpsc::channel();
        EnableWindow(self.drive_box, 0);
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let result = if original(&source) {
                media::prepare(&source, &dir, &ffmpeg)
            } else {
                Ok(mp4_group(&source))
            };
            let _ = tx.send(result);
        });
    }
    unsafe fn seek(&mut self, time: i64) {
        if let Some(p) = &self.prepared {
            let max = (p.duration * 1000.) as i64;
            let time = time.clamp(0, max.saturating_sub(150));
            for i in 0..3 {
                if p.videos[i].is_some() {
                    self.vlc.seek(i, time - p.offsets[i]);
                }
            }
            self.last_sync = Instant::now();
        }
    }
    unsafe fn master(&self) -> usize {
        self.prepared
            .as_ref()
            .and_then(|p| p.videos.iter().position(Option::is_some))
            .unwrap_or(0)
    }
    unsafe fn action(&mut self, id: u16) {
        if self.pending.is_some() {
            return;
        }
        match id {
            OPEN => self.browse(None),
            PLAY => {
                if let Some(p) = &self.prepared {
                    if self.vlc.state(self.master()) == 6
                        || (self.paused
                            && p.duration > 0.
                            && self.last_position >= (p.duration * 1000.) as i64 - 200)
                    {
                        for i in 0..3 {
                            if p.videos[i].is_some() {
                                self.vlc.restart(i);
                            }
                        }
                        self.paused = false;
                        self.last_position = 0;
                        self.load_time = Instant::now();
                    } else {
                        self.paused = !self.paused;
                        self.vlc.pause(self.paused);
                    }
                    text(
                        self.button(PLAY),
                        self.language
                            .text(if self.paused { "play" } else { "pause" }),
                    );
                }
            }
            PREV | NEXT => {
                if !self.files.is_empty() {
                    self.selected = if id == PREV {
                        self.selected.saturating_sub(1)
                    } else {
                        (self.selected + 1).min(self.files.len() - 1)
                    };
                    SendMessageW(self.list, LB_SETCURSEL, self.selected, 0);
                    self.load();
                }
            }
            BACK | FORWARD => {
                let master = self.master();
                let offset = self
                    .prepared
                    .as_ref()
                    .map(|p| p.offsets[master])
                    .unwrap_or(0);
                let t = self.vlc.time(master) + offset + if id == BACK { -10000 } else { 10000 };
                self.seek(t);
            }
            MUTE => {
                self.muted = !self.muted;
                self.vlc
                    .volume(self.master(), if self.muted { 0 } else { 80 });
                text(
                    self.button(MUTE),
                    self.language
                        .text(if self.muted { "sound_off" } else { "sound_on" }),
                );
            }
            SPEED => {
                self.rate = (self.rate + 1) % 4;
                let rate = [0.5, 1., 2., 4.][self.rate];
                self.vlc.rate(rate);
                text(self.button(SPEED), &format!("{rate}×"));
            }
            LAYOUT => {
                loop {
                    self.layout = (self.layout + 1) % 4;
                    if self.layout == 0
                        || self
                            .prepared
                            .as_ref()
                            .is_none_or(|p| p.videos[self.layout - 1].is_some())
                    {
                        break;
                    }
                }
                text(
                    self.button(LAYOUT),
                    if self.layout == 0 {
                        self.language.text("layout")
                    } else {
                        ["", "CH1", "CH2", "CH3"][self.layout]
                    },
                );
                self.resize();
            }
            EXPORT => {
                if let Some(p) = &self.prepared {
                    if let Some(path) = file_dialog(self.hwnd, true, self.language, None) {
                        match export(p, &path) {
                            Ok(n) => text(
                                self.status,
                                &format!(
                                    "{}: {n} · {}",
                                    self.language.text("exported"),
                                    path.parent().unwrap().display()
                                ),
                            ),
                            Err(e) => self.message(
                                self.language.text("export"),
                                if e == "exists" {
                                    self.language.text("export_exists")
                                } else {
                                    &e
                                },
                            ),
                        }
                    }
                }
            }
            MAP => {
                let available = {
                    let s = self.map.state.lock().unwrap();
                    !s.data.gps.is_empty() || !s.data.sensor.is_empty()
                };
                if available {
                    ShellExecuteW(
                        self.hwnd,
                        w("open").as_ptr(),
                        w(&self.map.url).as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                } else {
                    self.message(
                        self.language.text("map"),
                        self.language.text("map_unavailable"),
                    );
                }
            }
            SCAN | BROWSE => {
                let selected = SendMessageW(self.drive_box, CB_GETCURSEL, 0, 0);
                let root = selected
                    .checked_sub(1)
                    .and_then(|i| self.drives.get(i as usize))
                    .map(|d| d.path.clone());
                if id == BROWSE {
                    self.browse(root.as_deref());
                } else if let Some(root) = root {
                    if !self.auto_seen.contains(&root) {
                        self.auto_seen.push(root.clone());
                    }
                    self.scan_drive(root, true);
                } else {
                    self.browse(None);
                }
            }
            _ => {}
        }
    }
    fn button(&self, id: u16) -> HWND {
        self.buttons.iter().find(|(n, _)| *n == id).unwrap().1
    }
    unsafe fn tick(&mut self) {
        if !self.demo && self.last_drives.elapsed() > Duration::from_secs(5) {
            self.last_drives = Instant::now();
            self.refresh_drives();
            let inserted: Vec<_> = self
                .drives
                .iter()
                .filter(|d| d.removable && d.path.is_dir())
                .map(|d| d.path.clone())
                .collect();
            if self.prepared.is_none() && self.pending.is_none() && self.scan.is_none() {
                if let Some(root) = inserted.iter().find(|p| !self.auto_seen.contains(p)) {
                    let root = root.clone();
                    self.auto_seen.push(root.clone());
                    if let Some(i) = self.drives.iter().position(|d| d.path == root) {
                        SendMessageW(self.drive_box, CB_SETCURSEL, i + 1, 0);
                    }
                    self.scan_drive(root, false);
                }
            }
            self.auto_seen.retain(|p| inserted.contains(p));
        }
        if let Some((rx, manual_root)) = &self.scan {
            match rx.try_recv() {
                Ok(result) => {
                    let manual_root = manual_root.clone();
                    self.scan = None;
                    if let Some(error) = result.error {
                        text(self.status, self.language.text("drive_unavailable"));
                        text(self.info, self.language.text("drive_unavailable"));
                        self.message(
                            self.language.text("drive"),
                            &format!("{}\r\n{}", self.language.text("drive_unavailable"), error),
                        );
                    } else if result.files.is_empty() {
                        text(
                            self.status,
                            self.language.text(if result.limited {
                                "scan_partial"
                            } else {
                                "scan_empty"
                            }),
                        );
                        if let Some(root) = manual_root {
                            self.browse(Some(&root));
                        }
                    } else {
                        self.files = result.files;
                        self.selected = 0;
                        self.fill_playlist();
                        self.load();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan = None;
                    text(self.status, self.language.text("scan_empty"));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(result) => {
                    EnableWindow(self.drive_box, 1);
                    self.pending = None;
                    for (_, b) in &self.buttons {
                        EnableWindow(*b, 1);
                    }
                    match result {
                        Ok(p) => {
                            let result = self.vlc.load(
                                &p.videos,
                                self.views,
                                if self.muted { 0 } else { 80 },
                            );
                            match result {
                                Ok(()) => {
                                    {
                                        let mut s = self.map.state.lock().unwrap();
                                        s.data = p.telemetry.clone();
                                        s.duration = p.duration * 1000.;
                                        s.language = self.language.index();
                                        s.version += 1;
                                    }
                                    self.prepared = Some(p);
                                    self.paused = false;
                                    self.rate = 1;
                                    self.layout = 0;
                                    self.load_time = Instant::now();
                                    self.last_sync = Instant::now();
                                    self.error_shown = false;
                                    text(self.button(PLAY), self.language.text("pause"));
                                    text(self.button(SPEED), "1×");
                                    text(self.status, self.language.text("playing"));
                                    self.update_info();
                                    self.resize();
                                }
                                Err(e) => self.message(self.language.text("error"), &e),
                            }
                        }
                        Err(e) => {
                            text(self.status, self.language.text("failed"));
                            text(self.info, &e);
                            self.message(self.language.text("failed"), &e);
                        }
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    EnableWindow(self.drive_box, 1);
                    self.pending = None;
                    for (_, b) in &self.buttons {
                        EnableWindow(*b, 1);
                    }
                    text(self.status, self.language.text("failed"));
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.prepared.is_none() {
            return;
        }
        for i in 0..3 {
            SetWindowPos(
                self.overlays[i],
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        let master = self.master();
        let offset = self.prepared.as_ref().unwrap().offsets[master];
        let player_state = self.vlc.state(master);
        let t = if player_state == 6 {
            self.last_position
        } else {
            self.vlc.time(master) + offset
        };
        self.last_position = t;
        let native_length = self.vlc.length(master);
        let length = if native_length > 0 {
            native_length + offset
        } else {
            0
        };
        if let Some(p) = self.prepared.as_mut() {
            if length > 0 {
                p.duration = length as f64 / 1000.;
            }
        }
        let p = self.prepared.as_ref().unwrap();
        let duration = (p.duration * 1000.) as i64;
        let seek = {
            let mut s = self.map.state.lock().unwrap();
            s.ms = t;
            s.duration = duration as f64;
            s.seek.take()
        };
        if let Some(ms) = seek {
            self.seek(ms);
        }
        let p = self.prepared.as_ref().unwrap();
        if !self.seeking {
            SendMessageW(
                self.slider,
                TBM_SETPOS,
                1,
                if duration > 0 {
                    (t * 10000 / duration).clamp(0, 10000) as isize
                } else {
                    0
                },
            );
            text(
                self.time_label,
                &format!("{} / {}", clock(t), clock(duration)),
            );
        }
        if !self.paused
            && !self.seeking
            && self.load_time.elapsed() > Duration::from_secs(2)
            && self.last_sync.elapsed() > Duration::from_millis(700)
        {
            for i in 0..3 {
                if i != master && p.videos[i].is_some() {
                    let target = t - p.offsets[i];
                    if (self.vlc.time(i) - target).abs() > 180 {
                        self.vlc.seek(i, target);
                    }
                }
            }
            self.last_sync = Instant::now();
        }
        if self.vlc.state(master) == 7 && !self.error_shown {
            self.error_shown = true;
            text(self.status, self.language.text("decode_error"));
        }
        if (player_state == 6 || (player_state == 4 && duration > 0 && t >= duration - 200))
            && !self.paused
            && t > 0
        {
            self.paused = true;
            self.vlc.pause(true);
            text(self.button(PLAY), self.language.text("play"));
            text(self.status, self.language.text("ended"));
        }
    }
}

fn mp4_group(source: &Path) -> media::Prepared {
    let mut videos: [Option<PathBuf>; 3] = Default::default();
    videos[0] = Some(source.to_owned());
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    let normalized = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_lowercase()
    };
    let key = normalized(&name);
    let base = key
        .split("(forward-camera)")
        .next()
        .unwrap_or(&key)
        .trim_end_matches("_ch1.mp4");
    if key.contains("forward-camera") || key.ends_with("_ch1.mp4") {
        if let Ok(entries) = fs::read_dir(source.parent().unwrap_or(Path::new("."))) {
            for p in entries.flatten().map(|e| e.path()) {
                let n = normalized(&p.file_name().unwrap_or_default().to_string_lossy());
                if n.starts_with(base) && n.ends_with(".mp4") {
                    if n == format!("{base}(rear-camera).mp4") || n == format!("{base}_ch2.mp4") {
                        videos[1] = Some(p);
                    } else if n == format!("{base}_ch3.mp4") {
                        videos[2] = Some(p);
                    }
                }
            }
        }
    }
    media::Prepared {
        videos,
        description: format!("MP4\r\n{}", name),
        duration: 0.,
        offsets: [0; 3],
        recovered: false,
        telemetry: Default::default(),
    }
}
fn export(p: &media::Prepared, path: &Path) -> Result<usize, String> {
    let parent = path.parent().ok_or("Не выбрана папка")?;
    let stem = path.file_stem().ok_or("Не указано имя")?.to_string_lossy();
    let targets: Vec<_> = p
        .videos
        .iter()
        .enumerate()
        .filter_map(|(i, v)| {
            v.as_ref()
                .map(|v| (v, parent.join(format!("{stem}_CH{}.mp4", i + 1))))
        })
        .collect();
    if targets.iter().any(|(_, t)| t.exists()) {
        return Err("exists".into());
    }
    for (src, dst) in &targets {
        let mut from = fs::File::open(src).map_err(|e| e.to_string())?;
        let mut to = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(dst)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut from, &mut to).map_err(|e| e.to_string())?;
    }
    Ok(targets.len())
}
unsafe fn file_dialog(
    hwnd: HWND,
    save: bool,
    language: Lang,
    root: Option<&Path>,
) -> Option<PathBuf> {
    let mut buffer = vec![0u16; 32768];
    let filter = w(if save {
        "MP4\0*.mp4\0\0"
    } else {
        "JDR / IVS / MP4\0*.jdr;*.ivs;*.run;*.mp4\0*.*\0*.*\0\0"
    });
    let title = w(language.text(if save { "export" } else { "open" }));
    let mut ofn: OPENFILENAMEW = mem::zeroed();
    ofn.lStructSize = mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = hwnd;
    let initial = root.map(|p| w(&p.to_string_lossy()));
    if let (Some(dir), Some(path)) = (&initial, root) {
        // Explorer can prefer the last visited directory over lpstrInitialDir.
        let pattern = w(&format!("{}*.jdr;*.ivs;*.run;*.mp4", path.display()));
        buffer[..pattern.len()].copy_from_slice(&pattern);
        ofn.lpstrInitialDir = dir.as_ptr();
    }
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buffer.as_mut_ptr();
    ofn.nMaxFile = buffer.len() as u32;
    ofn.Flags = OFN_EXPLORER
        | OFN_NOCHANGEDIR
        | OFN_PATHMUSTEXIST
        | if save { 0 } else { OFN_FILEMUSTEXIST };
    ofn.lpstrTitle = title.as_ptr();
    // Keep the UTF-16 extension alive through the blocking native dialog.
    let ext = w("mp4");
    if save {
        ofn.lpstrDefExt = ext.as_ptr();
    }
    let ok = if save {
        GetSaveFileNameW(&mut ofn)
    } else {
        GetOpenFileNameW(&mut ofn)
    };
    if ok == 0 {
        None
    } else {
        let end = buffer.iter().position(|x| *x == 0).unwrap_or(buffer.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end])))
    }
}
use std::os::windows::ffi::OsStringExt;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_NCCREATE {
        let cs = &*(lp as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
    }
    let app = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if app.is_null() {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let app = &mut *app;
    app.hwnd = hwnd;
    match msg {
        WM_CREATE => {
            app.create();
            0
        }
        WM_SIZE => {
            app.resize();
            0
        }
        WM_ERASEBKGND => 1,
        WM_GETMINMAXINFO => {
            let m = &mut *(lp as *mut MINMAXINFO);
            m.ptMinTrackSize = POINT { x: 960, y: 650 };
            0
        }
        WM_COMMAND => {
            let id = (wp & 65535) as u16;
            let code = (wp >> 16) as u16;
            if id == LANGUAGE && code == CBN_SELCHANGE as u16 {
                let n = SendMessageW(app.language_box, CB_GETCURSEL, 0, 0);
                app.language = Lang::from_index(n.max(0) as usize);
                app.translate();
            } else if id == DRIVE && code == CBN_SELCHANGE as u16 {
                app.action(SCAN);
            } else if id == LIST && code == LBN_DBLCLK as u16 && app.pending.is_none() {
                let selected = SendMessageW(app.list, LB_GETCURSEL, 0, 0);
                if selected >= 0 {
                    app.selected = selected as usize;
                    app.load();
                }
            } else if code == 0 {
                app.action(id);
            }
            0
        }
        CAMERA_DOUBLE => {
            if wp < 3 {
                app.toggle_fullscreen(wp);
            }
            0
        }
        WM_TIMER => {
            app.tick();
            0
        }
        WM_HSCROLL => {
            let code = wp & 65535;
            if code == TB_THUMBTRACK as usize {
                app.seeking = true;
            } else {
                let pos = SendMessageW(app.slider, TBM_GETPOS, 0, 0);
                if let Some(p) = &app.prepared {
                    app.seek((p.duration * 1000. * pos as f64 / 10000.) as i64);
                }
                app.seeking = false;
            }
            0
        }
        WM_DROPFILES => {
            let drop = wp as HDROP;
            let n = DragQueryFileW(drop, 0, ptr::null_mut(), 0);
            let mut b = vec![0u16; n as usize + 1];
            DragQueryFileW(drop, 0, b.as_mut_ptr(), b.len() as u32);
            DragFinish(drop);
            app.open(PathBuf::from(std::ffi::OsString::from_wide(
                &b[..n as usize],
            )));
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORLISTBOX => {
            let dc = wp as HDC;
            SetTextColor(dc, TEXT);
            SetBkColor(dc, PANEL);
            app.panel as isize
        }
        WM_DRAWITEM => {
            let di = &*(lp as *const DRAWITEMSTRUCT);
            let selected = di.itemState & ODS_SELECTED != 0;
            let disabled = di.itemState & ODS_DISABLED != 0;
            let brush = CreateSolidBrush(if selected { 0x65503b } else { PANEL });
            FillRect(di.hDC, &di.rcItem, brush);
            DeleteObject(brush);
            let mut label = [0u16; 128];
            let len = GetWindowTextW(di.hwndItem, label.as_mut_ptr(), 128);
            SetBkMode(di.hDC, TRANSPARENT as i32);
            SetTextColor(di.hDC, if disabled { 0x807870 } else { TEXT });
            SelectObject(di.hDC, app.font);
            let mut r = di.rcItem;
            DrawTextW(
                di.hDC,
                label.as_ptr(),
                len,
                &mut r,
                DT_CENTER
                    | DT_VCENTER
                    | DT_SINGLELINE
                    | if app.language.rtl() { DT_RTLREADING } else { 0 },
            );
            if di.itemState & ODS_FOCUS != 0 {
                DrawFocusRect(di.hDC, &r);
            }
            1
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r: RECT = mem::zeroed();
            GetClientRect(hwnd, &mut r);
            FillRect(dc, &r, app.bg);
            if !app.fullscreen {
                SelectObject(dc, app.font);
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, ACCENT);
                let mut title = RECT {
                    left: 638,
                    top: 23,
                    right: r.right - 180,
                    bottom: 48,
                };
                DrawTextW(
                    dc,
                    w("JDR Player").as_ptr(),
                    -1,
                    &mut title,
                    DT_RIGHT | DT_SINGLELINE,
                );
                SetTextColor(dc, TEXT);
                let mut label = RECT {
                    left: r.right - 298,
                    top: 70,
                    right: r.right - 16,
                    bottom: 94,
                };
                DrawTextW(
                    dc,
                    w(app.language.text("records")).as_ptr(),
                    -1,
                    &mut label,
                    DT_SINGLELINE | if app.language.rtl() { DT_RTLREADING } else { 0 },
                );
            }
            EndPaint(hwnd, &ps);
            0
        }
        WM_CLOSE => {
            if app.pending.is_some() {
                app.message(
                    self::i18n::Lang::text(app.language, "preparing"),
                    app.language.text("wait"),
                );
            } else {
                DestroyWindow(hwnd);
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            app.vlc.stop();
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn cli(args: &[std::ffi::OsString]) -> Result<bool, String> {
    if args.get(1).is_some_and(|s| s == "--scan") {
        let root = args.get(2).ok_or("--scan <drive or folder>")?;
        let result = drives::scan(Path::new(root));
        if let Some(error) = result.error {
            return Err(format!("Drive unavailable: {error}"));
        }
        println!(
            "{} recordings; limited={}",
            result.files.len(),
            result.limited
        );
        return Ok(true);
    }
    if args.get(1).is_some_and(|s| s == "--inspect") {
        for p in &args[2..] {
            let path = Path::new(p);
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let r = media::parse(&bytes)?;
            println!(
                "{} | {} | frames={:?} | fps={:?} | codecs={:?} | recovered={} | gps={} sensor={}",
                path.display(),
                r.start,
                r.frames,
                r.fps,
                r.codecs,
                r.missing_header,
                r.telemetry.gps.len(),
                r.telemetry.sensor.len()
            );
        }
        return Ok(true);
    }
    if args.get(1).is_some_and(|s| s == "--prepare") {
        if args.len() != 4 {
            return Err("--prepare <source.jdr|ivs> <new output folder>".into());
        }
        let out = Path::new(&args[3]);
        if out.exists() {
            return Err("Для проверки выберите новую папку вывода".into());
        }
        let p = media::prepare(Path::new(&args[2]), out, &vlc::ffmpeg()?)?;
        println!(
            "{}\n{:?}\n{:.3} seconds",
            p.description, p.videos, p.duration
        );
        return Ok(true);
    }
    if args.get(1).is_some_and(|s| s == "--check-vlc") {
        unsafe {
            let v = vlc::Vlc::new()?;
            println!("libVLC OK: {}", v.directory.display());
        }
        return Ok(true);
    }
    if args.get(1).is_some_and(|s| s == "--probe-playback") {
        let files: [Option<PathBuf>; 3] =
            std::array::from_fn(|i| args.get(i + 2).map(PathBuf::from));
        if files[0].is_none() {
            return Err("--probe-playback <CH1.mp4> [CH2.mp4] [CH3.mp4]".into());
        }
        unsafe {
            let v = vlc::Vlc::new()?;
            v.load(&files, [ptr::null_mut(); 3], 0)?;
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(15) {
                if files
                    .iter()
                    .enumerate()
                    .all(|(i, f)| f.is_none() || (v.time(i) > 1000 && v.decoded_size(i).is_some()))
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            for (i, file) in files.iter().enumerate() {
                if file.is_some() {
                    if v.time(i) < 500 || v.decoded_size(i).is_none() {
                        return Err(format!(
                            "Channel {} did not decode: state={}, time={}",
                            i + 1,
                            v.state(i),
                            v.time(i)
                        ));
                    }
                    println!(
                        "CH{} decoded {:?}, clock={} ms, length={} ms",
                        i + 1,
                        v.decoded_size(i),
                        v.time(i),
                        v.length(i)
                    );
                }
            }
            v.pause(true);
            std::thread::sleep(Duration::from_millis(500));
            let t = v.time(0);
            std::thread::sleep(Duration::from_millis(400));
            if (v.time(0) - t).abs() > 150 {
                return Err("Pause did not hold the playback clock".into());
            }
            v.seek(0, 10000);
            std::thread::sleep(Duration::from_millis(800));
            if (v.time(0) - 10000).abs() > 1200 {
                return Err(format!("Seek has wrong clock units: {} ms", v.time(0)));
            }
            println!("PASS: decode, pause, millisecond seek");
        }
        return Ok(true);
    }
    Ok(false)
}

fn run() -> Result<(), String> {
    let args: Vec<_> = std::env::args_os().collect();
    if cli(&args)? {
        return Ok(());
    }
    unsafe {
        let mut app = Box::new(App::new()?);
        let instance = GetModuleHandleW(ptr::null());
        let name = w("RustJdrPlayer");
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            lpszClassName: name.as_ptr(),
            ..mem::zeroed()
        };
        if RegisterClassW(&wc) == 0 {
            return Err("Не удалось зарегистрировать окно".into());
        }
        let camera_class = w("JdrCameraHit");
        let camera_wc = WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(camera_proc),
            hInstance: instance,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_HAND),
            hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
            lpszClassName: camera_class.as_ptr(),
            ..mem::zeroed()
        };
        RegisterClassW(&camera_wc);
        let view_class = w("JdrCameraView");
        let view_wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(view_proc),
            hInstance: instance,
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: GetStockObject(BLACK_BRUSH) as HBRUSH,
            lpszClassName: view_class.as_ptr(),
            ..mem::zeroed()
        };
        RegisterClassW(&view_wc);
        let controls = INITCOMMONCONTROLSEX {
            dwSize: mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES,
        };
        InitCommonControlsEx(&controls);
        let hwnd = CreateWindowExW(
            0,
            name.as_ptr(),
            w("JDR Player — GNET / IROAD").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1420,
            900,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            &mut *app as *mut App as *mut c_void,
        );
        if hwnd.is_null() {
            return Err("Не удалось открыть окно".into());
        }
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        if args.get(1).is_some_and(|s| s == "--demo") {
            app.demonstration();
            #[cfg(debug_assertions)]
            println!("{}", app.map.url);
        } else if let Some(source) = args.get(1) {
            app.open(PathBuf::from(source));
        }
        let mut msg: MSG = mem::zeroed();
        loop {
            let result = GetMessageW(&mut msg, ptr::null_mut(), 0, 0);
            if result <= 0 {
                break;
            }
            if msg.message == WM_KEYDOWN
                && app.pending.is_none()
                && (app.fullscreen
                    || msg.hwnd == app.hwnd
                    || app.views.contains(&msg.hwnd)
                    || app.overlays.contains(&msg.hwnd))
            {
                match msg.wParam {
                    27 if app.fullscreen => {
                        app.toggle_fullscreen(app.layout.saturating_sub(1));
                        continue;
                    }
                    32 => {
                        app.action(PLAY);
                        continue;
                    }
                    37 => {
                        app.action(BACK);
                        continue;
                    }
                    39 => {
                        app.action(FORWARD);
                        continue;
                    }
                    _ => {}
                }
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let root = app.root.clone();
        DeleteObject(app.font);
        DeleteObject(app.bg);
        DeleteObject(app.panel);
        drop(app);
        let _ = fs::remove_dir_all(root);
    }
    Ok(())
}
unsafe extern "system" fn view_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_SETFONT => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, wp as isize);
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            let mut r: RECT = mem::zeroed();
            GetClientRect(hwnd, &mut r);
            FillRect(dc, &r, GetStockObject(BLACK_BRUSH) as HBRUSH);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x7c7771);
            let font = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as HFONT;
            if !font.is_null() {
                SelectObject(dc, font);
            }
            let mut label = [0u16; 512];
            let n = GetWindowTextW(hwnd, label.as_mut_ptr(), 512);
            DrawTextW(
                dc,
                label.as_ptr(),
                n,
                &mut r,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}
unsafe extern "system" fn camera_proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    if msg == WM_LBUTTONDBLCLK {
        PostMessageW(
            GetParent(hwnd),
            CAMERA_DOUBLE,
            GetWindowLongPtrW(hwnd, GWLP_USERDATA) as usize,
            0,
        );
        return 0;
    }
    if msg == WM_LBUTTONDOWN {
        SetFocus(GetParent(hwnd));
        return 0;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        if !std::env::args_os().any(|a| a.to_string_lossy().starts_with("--")) {
            unsafe {
                MessageBoxW(
                    ptr::null_mut(),
                    w(&e).as_ptr(),
                    w("JDR Player").as_ptr(),
                    MB_OK | MB_ICONERROR,
                );
            }
        }
        std::process::exit(1);
    }
}
