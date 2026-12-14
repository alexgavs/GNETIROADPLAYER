//! One native window for Windows, macOS and Linux (egui), video through libVLC.
use crate::{drives, i18n::Lang, map::Map, media, original, supported, telemetry::Telemetry, vlc};
use eframe::egui::{
    self, pos2, vec2, Button, Color32, ColorImage, Key, Rect, RichText, Sense, TextureHandle,
    TextureOptions, ViewportCommand,
};
use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const BG: Color32 = Color32::from_rgb(0x21, 0x23, 0x27);
const PANEL: Color32 = Color32::from_rgb(0x2c, 0x30, 0x37);
const TEXT: Color32 = Color32::from_rgb(0xe4, 0xe8, 0xec);
const ACCENT: Color32 = Color32::from_rgb(0x59, 0xa4, 0xcb);
const PRESSED: Color32 = Color32::from_rgb(0x3b, 0x50, 0x65);
const RATES: [f32; 4] = [0.5, 1., 2., 4.];

pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    format!("{:02}:{:02}", s / 60, s % 60)
}
/// Translated text key plus untranslated detail (file name, error).
#[derive(Clone, Default)]
struct Msg(&'static str, String);
impl Msg {
    fn key(k: &'static str) -> Self {
        Self(k, String::new())
    }
    fn show(&self, lang: Lang) -> String {
        let text = match (self.0, self.1.as_str()) {
            ("", d) => d.to_owned(),
            (k, "") => lang.text(k).to_owned(),
            (k, d) => format!("{} {d}", lang.text(k)),
        };
        text.replace("\r\n", "\n")
    }
}

struct App {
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
    seeking: Option<f64>,
    last_sync: Instant,
    load_time: Instant,
    error_shown: bool,
    last_position: i64,
    demo: Option<Telemetry>,
    language: Lang,
    drives: Vec<drives::Drive>,
    drive: usize,
    scan: Option<(Receiver<drives::Scan>, Option<PathBuf>)>,
    last_drives: Instant,
    auto_seen: Vec<PathBuf>,
    fullscreen: bool,
    status: Msg,
    info: Msg,
    textures: [Option<TextureHandle>; 3],
    serials: [u64; 3],
    map: Option<Map>,
    map_open: bool,
    map_version: usize,
    started: Instant,
    shots: u8,
    /// Export dialog open with the chosen camera (0 = all).
    export_choice: Option<usize>,
    exporting: Option<(Receiver<ExportEvent>, f32, String)>,
}
enum ExportEvent {
    Progress(f32, String),
    Done(Result<(usize, PathBuf), String>),
}

pub fn run(args: &[OsString]) -> Result<(), String> {
    let args = args.to_vec();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("JDR Player — GNET / IROAD")
            .with_inner_size([1420., 900.])
            .with_min_inner_size([960., 650.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "JDR Player",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            let mut app = App::new(&cc.egui_ctx)?;
            match args.get(1) {
                Some(a) if a == "--demo" => app.demonstration(),
                Some(path) => app.open(PathBuf::from(path)),
                None => {}
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())
}
fn style(ctx: &egui::Context) {
    // Same dark look on every system, whatever the OS theme.
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = PANEL;
        v.extreme_bg_color = Color32::BLACK;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = PRESSED;
        v.selection.stroke.color = ACCENT;
        v.widgets.inactive.weak_bg_fill = PANEL;
        v.widgets.inactive.bg_fill = PANEL;
        v.widgets.hovered.weak_bg_fill = PRESSED;
        v.widgets.active.weak_bg_fill = PRESSED;
        for t in s.text_styles.values_mut() {
            t.size = t.size.max(15.);
        }
        s.spacing.item_spacing = vec2(8., 8.);
    });
}

impl App {
    fn new(ctx: &egui::Context) -> Result<Self, String> {
        let root = std::env::temp_dir().join(format!(
            "jdr-player-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_millis()
        ));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        let repaint = ctx.clone();
        Ok(Self {
            vlc: unsafe { vlc::Vlc::new(move || repaint.request_repaint())? },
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
            seeking: None,
            last_sync: Instant::now(),
            load_time: Instant::now(),
            error_shown: false,
            last_position: 0,
            demo: None,
            language: std::env::var("JDR_LANG")
                .ok()
                .and_then(|l| l.parse().ok())
                .map(Lang::from_index)
                .unwrap_or(Lang::Ru),
            drives: Vec::new(),
            drive: 0,
            scan: None,
            last_drives: Instant::now() - Duration::from_secs(10),
            auto_seen: Vec::new(),
            fullscreen: false,
            status: Msg::key("ready"),
            info: Msg::key("empty"),
            textures: Default::default(),
            serials: [0; 3],
            map: None,
            map_open: false,
            map_version: 0,
            started: Instant::now(),
            shots: 0,
            export_choice: None,
            exporting: None,
        })
    }
    fn t(&self, key: &str) -> String {
        self.language.show(key)
    }
    fn message(&self, title: &str, text: &str) {
        rfd::MessageDialog::new()
            .set_title(title)
            .set_description(text)
            .set_level(rfd::MessageLevel::Error)
            .show();
    }
    fn reset_view(&mut self) {
        unsafe { self.vlc.stop() };
        self.demo = None;
        self.last_position = 0;
        self.prepared = None;
        self.textures = Default::default();
        self.map_version += 1;
    }
    fn demonstration(&mut self) {
        self.reset_view();
        self.paused = true;
        let mut data = Telemetry::default();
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
        self.demo = Some(data);
        self.last_position = 23000;
        self.info = Msg::key("privacy_demo");
        self.status = Msg::key("privacy_demo");
    }
    fn scan_drive(&mut self, root: PathBuf, manual: bool) {
        if self.pending.is_some() {
            return;
        }
        self.reset_view();
        self.paused = true;
        self.files.clear();
        self.selected = 0;
        self.info = Msg::key("empty");
        self.status = Msg::key("scan_progress");
        let (tx, rx) = mpsc::channel();
        self.scan = Some((rx, manual.then(|| root.clone())));
        std::thread::spawn(move || {
            let _ = tx.send(drives::scan(&root));
        });
    }
    fn browse(&mut self, root: Option<&Path>) {
        if let Some(path) = root.filter(|p| !p.is_dir()) {
            self.scan_drive(path.to_owned(), false);
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title(self.language.text("open"))
            .add_filter(
                "JDR / IVS / MP4",
                &["jdr", "ivs", "run", "mp4", "JDR", "IVS", "RUN", "MP4"],
            );
        if let Some(root) = root {
            dialog = dialog.set_directory(root);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(path);
        }
    }
    fn open(&mut self, path: PathBuf) {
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
                let stem = p
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase();
                !original(p)
                    && !stem.contains("rear-camera")
                    && !stem.ends_with("_ch2")
                    && !stem.ends_with("_ch3")
            });
        }
        if !files.contains(&path) {
            files.push(path.clone());
        }
        files.sort();
        self.selected = files.iter().position(|p| p == &path).unwrap_or(0);
        self.files = files;
        self.load();
    }
    fn load(&mut self) {
        if self.pending.is_some() || self.files.is_empty() {
            return;
        }
        self.reset_view();
        self.job += 1;
        self.seeking = None;
        let source = self.files[self.selected].clone();
        let dir = self.root.join(self.job.to_string());
        let ffmpeg = self.ffmpeg.clone();
        self.status = Msg(
            "preparing",
            source
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
        );
        self.info = Msg::key("preparing_detail");
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let result = if original(&source) {
                media::prepare(&source, &dir, &ffmpeg)
            } else {
                Ok(crate::mp4_group(&source))
            };
            let _ = tx.send(result);
        });
    }
    fn seek(&mut self, time: i64) {
        if let Some(p) = &self.prepared {
            let max = (p.duration * 1000.) as i64;
            let time = time.clamp(0, max.saturating_sub(150));
            for i in 0..3 {
                if p.videos[i].is_some() {
                    unsafe { self.vlc.seek(i, time - p.offsets[i]) };
                }
            }
            self.last_position = time;
            self.last_sync = Instant::now();
        } else if self.demo.is_some() {
            self.last_position = time;
        }
    }
    fn master(&self) -> usize {
        self.prepared
            .as_ref()
            .and_then(|p| p.videos.iter().position(Option::is_some))
            .unwrap_or(0)
    }
    fn play(&mut self) {
        let Some(p) = &self.prepared else { return };
        unsafe {
            if self.vlc.state(self.master()) == 6
                || (self.paused
                    && p.duration > 0.
                    && self.last_position >= (p.duration * 1000.) as i64 - 200)
            {
                for (i, v) in p.videos.iter().enumerate() {
                    if v.is_some() {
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
        }
    }
    fn step(&mut self, forward: bool) {
        let master = self.master();
        let offset = self
            .prepared
            .as_ref()
            .map(|p| p.offsets[master])
            .unwrap_or(0);
        let t = unsafe { self.vlc.time(master) } + offset + if forward { 10000 } else { -10000 };
        self.seek(t);
    }
    fn select(&mut self, index: usize) {
        if !self.files.is_empty() {
            self.selected = index.min(self.files.len() - 1);
            self.load();
        }
    }
    fn mute(&mut self) {
        self.muted = !self.muted;
        unsafe {
            self.vlc
                .volume(self.master(), if self.muted { 0 } else { 80 })
        };
    }
    fn speed(&mut self) {
        self.rate = (self.rate + 1) % RATES.len();
        unsafe { self.vlc.rate(RATES[self.rate]) };
    }
    fn cycle_layout(&mut self) {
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
    }
    fn export(&mut self) {
        if self.prepared.is_some() && self.exporting.is_none() {
            self.export_choice = Some(self.layout);
        }
    }
    fn start_export(&mut self, camera: usize) {
        let Some(p) = &self.prepared else { return };
        let source = self.files.get(self.selected).cloned();
        let stem = source
            .as_ref()
            .and_then(|f| f.file_stem())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "recording".into());
        let name = if camera == 0 {
            format!("{stem}.mp4")
        } else {
            format!("{stem}_CH{camera}.mp4")
        };
        let mut dialog = rfd::FileDialog::new()
            .set_title(self.language.text("export"))
            .add_filter("MP4", &["mp4"])
            .set_file_name(name);
        if let Some(dir) = source.as_ref().and_then(|f| f.parent()) {
            dialog = dialog.set_directory(dir);
        }
        let Some(path) = dialog.save_file() else {
            return;
        };
        let videos = p.videos.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::export(&videos, &path, camera, |done, total, dst| {
                let name = dst.file_name().unwrap_or_default().to_string_lossy();
                let _ = tx.send(ExportEvent::Progress(
                    done as f32 / total as f32,
                    name.into_owned(),
                ));
            });
            let _ = tx.send(ExportEvent::Done(result.map(|n| (n, path))));
        });
        self.exporting = Some((rx, 0., String::new()));
    }
    fn export_windows(&mut self, ctx: &egui::Context) {
        if let Some((rx, fraction, name)) = &mut self.exporting {
            let mut done = None;
            while let Ok(event) = rx.try_recv() {
                match event {
                    ExportEvent::Progress(f, n) => (*fraction, *name) = (f, n),
                    ExportEvent::Done(r) => done = Some(r),
                }
            }
            let (fraction, name) = (*fraction, name.clone());
            egui::Modal::new(egui::Id::unique("exporting")).show(ctx, |ui| {
                ui.set_width(420.);
                ui.heading(self.language.text("exporting"));
                ui.label(&name);
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .show_percentage()
                        .desired_height(22.),
                );
            });
            ctx.request_repaint_after(Duration::from_millis(50));
            match done {
                Some(Ok((n, path))) => {
                    self.exporting = None;
                    self.status = Msg(
                        "exported",
                        format!(": {n} · {}", path.parent().unwrap_or(&path).display()),
                    );
                }
                Some(Err(e)) => {
                    self.exporting = None;
                    if e == "exists" {
                        self.message(
                            self.language.text("export"),
                            self.language.text("export_exists"),
                        );
                    } else {
                        self.message(self.language.text("export"), &e);
                    }
                }
                None => {}
            }
            return;
        }
        let Some(mut choice) = self.export_choice else {
            return;
        };
        let videos = self
            .prepared
            .as_ref()
            .map(|p| p.videos.clone())
            .unwrap_or_default();
        let mut action = None;
        // BG fill: radio circles use PANEL and would vanish on a PANEL window.
        let frame = egui::Frame::popup(&ctx.global_style()).fill(BG);
        let modal = egui::Modal::new(egui::Id::unique("export"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(380.);
                ui.heading(self.language.text("export_which"));
                ui.add_space(6.);
                ui.radio_value(&mut choice, 0, self.language.text("all_cameras"));
                let names = ["front", "camera2", "camera3"];
                for i in 0..3 {
                    ui.add_enabled_ui(videos[i].is_some(), |ui| {
                        ui.radio_value(
                            &mut choice,
                            i + 1,
                            format!("CH{}   {}", i + 1, self.language.text(names[i])),
                        );
                    });
                }
                ui.add_space(10.);
                ui.horizontal(|ui| {
                    if Self::button(ui, 150., self.t("save")) {
                        action = Some(true);
                    }
                    if Self::button(ui, 120., self.t("cancel")) {
                        action = Some(false);
                    }
                });
            });
        if modal.should_close() {
            action.get_or_insert(false);
        }
        self.export_choice = Some(choice);
        match action {
            Some(true) => {
                self.export_choice = None;
                self.start_export(choice);
            }
            Some(false) => self.export_choice = None,
            None => {}
        }
    }
    fn telemetry(&self) -> Option<&Telemetry> {
        self.demo
            .as_ref()
            .or(self.prepared.as_ref().map(|p| &p.telemetry))
    }
    fn open_map(&mut self) {
        if self
            .telemetry()
            .is_some_and(|d| !d.gps.is_empty() || !d.sensor.is_empty())
        {
            self.map_open = true;
        } else {
            self.message(
                self.language.text("map"),
                self.language.text("map_unavailable"),
            );
        }
    }
    fn scan_or_browse(&mut self, browse: bool) {
        let root = self
            .drive
            .checked_sub(1)
            .and_then(|i| self.drives.get(i))
            .map(|d| d.path.clone());
        if browse {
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
    fn refresh_drives(&mut self) {
        let previous = self
            .drive
            .checked_sub(1)
            .and_then(|i| self.drives.get(i))
            .map(|d| d.path.clone());
        self.drives = drives::list();
        self.drive = previous
            .and_then(|p| self.drives.iter().position(|d| d.path == p))
            .map(|i| i + 1)
            .unwrap_or(0);
    }

    /// Background results and playback clock, once per frame.
    fn tick(&mut self) {
        if self.demo.is_none() && self.last_drives.elapsed() > Duration::from_secs(5) {
            self.last_drives = Instant::now();
            self.refresh_drives();
            let inserted: Vec<_> = self
                .drives
                .iter()
                .filter(|d| d.removable && d.path.is_dir())
                .map(|d| d.path.clone())
                .collect();
            if self.prepared.is_none() && self.pending.is_none() && self.scan.is_none() {
                if let Some(root) = inserted
                    .iter()
                    .find(|p| !self.auto_seen.contains(p))
                    .cloned()
                {
                    self.auto_seen.push(root.clone());
                    if let Some(i) = self.drives.iter().position(|d| d.path == root) {
                        self.drive = i + 1;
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
                        self.status = Msg::key("drive_unavailable");
                        self.info = Msg::key("drive_unavailable");
                        self.message(
                            self.language.text("drive"),
                            &format!("{}\n{error}", self.language.text("drive_unavailable")),
                        );
                    } else if result.files.is_empty() {
                        self.status = Msg::key(if result.limited {
                            "scan_partial"
                        } else {
                            "scan_empty"
                        });
                        if let Some(root) = manual_root {
                            self.browse(Some(&root));
                        }
                    } else {
                        self.files = result.files;
                        self.selected = 0;
                        self.load();
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.status = Msg::key("scan_empty");
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Ok(p)) => {
                    self.pending = None;
                    match unsafe { self.vlc.load(&p.videos, if self.muted { 0 } else { 80 }) } {
                        Ok(()) => {
                            self.prepared = Some(p);
                            self.map_version += 1;
                            self.paused = false;
                            self.rate = 1;
                            self.layout = 0;
                            self.load_time = Instant::now();
                            self.last_sync = Instant::now();
                            self.error_shown = false;
                            self.status = Msg::key("playing");
                        }
                        Err(e) => self.message(self.language.text("error"), &e),
                    }
                }
                Ok(Err(e)) => {
                    self.pending = None;
                    self.status = Msg::key("failed");
                    self.info = Msg("", e.clone());
                    self.message(self.language.text("failed"), &e);
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.status = Msg::key("failed");
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.prepared.is_none() {
            return;
        }
        let master = self.master();
        let offset = self.prepared.as_ref().unwrap().offsets[master];
        let state = unsafe { self.vlc.state(master) };
        let t = if state == 6 {
            self.last_position
        } else {
            (unsafe { self.vlc.time(master) }) + offset
        };
        self.last_position = t;
        let native = unsafe { self.vlc.length(master) };
        let p = self.prepared.as_mut().unwrap();
        if native > 0 {
            p.duration = (native + offset) as f64 / 1000.;
        }
        let duration = (p.duration * 1000.) as i64;
        if !self.paused
            && self.seeking.is_none()
            && self.load_time.elapsed() > Duration::from_secs(2)
            && self.last_sync.elapsed() > Duration::from_millis(700)
        {
            for i in 0..3 {
                if i != master && p.videos[i].is_some() {
                    let target = t - p.offsets[i];
                    if (unsafe { self.vlc.time(i) } - target).abs() > 180 {
                        unsafe { self.vlc.seek(i, target) };
                    }
                }
            }
            self.last_sync = Instant::now();
        }
        if state == 7 && !self.error_shown {
            self.error_shown = true;
            self.status = Msg::key("decode_error");
        }
        if (state == 6 || (state == 4 && duration > 0 && t >= duration - 200))
            && !self.paused
            && t > 0
        {
            self.paused = true;
            unsafe { self.vlc.pause(true) };
            self.status = Msg::key("ended");
        }
    }
    fn upload_frames(&mut self, ctx: &egui::Context) {
        for i in 0..3 {
            let frame = self.vlc.sinks[i].front.lock().unwrap();
            if frame.serial == self.serials[i] || frame.width == 0 {
                continue;
            }
            self.serials[i] = frame.serial;
            let image =
                ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.pixels);
            drop(frame);
            match &mut self.textures[i] {
                Some(t) => t.set(image, TextureOptions::LINEAR),
                None => {
                    self.textures[i] =
                        Some(ctx.load_texture(format!("camera{i}"), image, TextureOptions::LINEAR))
                }
            }
        }
    }
    fn info_text(&self) -> String {
        let Some(p) = self.prepared.as_ref().filter(|_| self.pending.is_none()) else {
            return self.info.show(self.language);
        };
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
        let header = self.language.text(
            if self.files.get(self.selected).is_some_and(|f| !original(f)) {
                "mp4"
            } else if p.recovered {
                "header_bad"
            } else {
                "header_good"
            },
        );
        Msg(
            "",
            format!("{}\n\n{header}\n{gps}\n{sensor}", p.description),
        )
        .show(self.language)
    }
    fn toggle_fullscreen(&mut self, ctx: &egui::Context, ch: usize) {
        if !self.fullscreen
            && self
                .prepared
                .as_ref()
                .is_some_and(|p| p.videos[ch].is_none())
        {
            return;
        }
        self.fullscreen = !self.fullscreen;
        self.layout = if self.fullscreen { ch + 1 } else { 0 };
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.fullscreen));
    }
    /// One camera pane; returns true on double-click.
    fn camera(&self, ui: &mut egui::Ui, i: usize, rect: Rect, caption: bool) -> bool {
        let video = if caption {
            ui.painter().text(
                rect.min + vec2(8., 4.),
                egui::Align2::LEFT_TOP,
                format!(
                    "CH{}   {}",
                    i + 1,
                    self.t(["front", "camera2", "camera3"][i])
                ),
                egui::FontId::proportional(15.),
                TEXT,
            );
            Rect::from_min_max(rect.min + vec2(0., 29.), rect.max)
        } else {
            rect
        };
        let response = ui.interact(video, ui.scope_id().with(("camera", i)), Sense::click());
        let painter = ui.painter_at(video);
        painter.rect_filled(video, 0., Color32::BLACK);
        match &self.textures[i] {
            Some(texture) => {
                let size = texture.resolution_vec2();
                let scale = (video.width() / size.x).min(video.height() / size.y);
                painter.image(
                    texture.id(),
                    Rect::from_center_size(video.center(), size * scale),
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
            }
            None => {
                painter.text(
                    video.center(),
                    egui::Align2::CENTER_CENTER,
                    self.t("camera_empty"),
                    egui::FontId::proportional(15.),
                    Color32::from_gray(150),
                );
            }
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .double_clicked()
    }
    fn cameras(&mut self, ui: &mut egui::Ui) {
        let area = ui.available_rect_before_wrap();
        let active: Vec<_> = (0..3)
            .filter(|i| {
                self.prepared
                    .as_ref()
                    .is_none_or(|p| p.videos[*i].is_some())
            })
            .collect();
        let (left, top, vw, vh) = (area.left(), area.top(), area.width(), area.height());
        let mut double = None;
        for &i in &active {
            if self.layout != 0 && self.layout != i + 1 {
                continue;
            }
            let rank = active.iter().position(|c| *c == i).unwrap();
            let (x, y, w, h) = if self.layout > 0 || active.len() == 1 {
                (left, top, vw, vh)
            } else if rank == 0 {
                (left, top, vw * 2. / 3. - 6., vh)
            } else if active.len() == 2 {
                (left + vw * 2. / 3. + 6., top, vw / 3. - 6., vh)
            } else {
                (
                    left + vw * 2. / 3. + 6.,
                    top + (rank - 1) as f32 * (vh / 2. + 4.),
                    vw / 3. - 6.,
                    vh / 2. - 4.,
                )
            };
            let rect = Rect::from_min_size(pos2(x, y), vec2(w, h));
            if self.camera(ui, i, rect, !self.fullscreen) {
                double = Some(i);
            }
        }
        if let Some(i) = double {
            self.toggle_fullscreen(ui.ctx(), i);
        }
    }
    fn button(ui: &mut egui::Ui, width: f32, text: impl Into<String>) -> bool {
        ui.add_sized([width, 32.], Button::new(text.into()))
            .clicked()
    }
    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.add_enabled_ui(self.pending.is_none(), |ui| {
                if Self::button(ui, 148., self.t("open")) {
                    self.browse(None);
                }
                if Self::button(ui, 130., self.t("export")) {
                    self.export();
                }
                let layout = if self.layout == 0 {
                    self.t("layout")
                } else {
                    format!("CH{}", self.layout)
                };
                if Self::button(ui, 138., layout) {
                    self.cycle_layout();
                }
                if Self::button(ui, 154., self.t("map")) {
                    self.open_map();
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut index = self.language.index();
                egui::ComboBox::from_id_salt("language")
                    .width(140.)
                    .selected_text(language_name(index))
                    .show_ui(ui, |ui| {
                        for i in 0..3 {
                            ui.selectable_value(&mut index, i, language_name(i));
                        }
                    });
                self.language = Lang::from_index(index);
            });
        });
    }
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(30.);
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            let names: Vec<String> = std::iter::once(self.t("drive"))
                .chain(self.drives.iter().map(|d| {
                    format!(
                        "{}{}",
                        d.path.display(),
                        if d.removable && cfg!(windows) {
                            "  SD / USB"
                        } else {
                            ""
                        }
                    )
                }))
                .collect();
            let mut drive = self.drive.min(names.len() - 1);
            egui::ComboBox::from_id_salt("drive")
                .width(ui.available_width())
                .selected_text(names[drive].clone())
                .show_ui(ui, |ui| {
                    for (i, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut drive, i, name);
                    }
                });
            if drive != self.drive {
                self.drive = drive;
                self.scan_or_browse(false);
            }
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 8.) / 2.;
                if ui
                    .add_sized([w, 28.], Button::new(self.t("scan")))
                    .clicked()
                {
                    self.scan_or_browse(false);
                }
                if ui
                    .add_sized([w, 28.], Button::new(self.t("browse")))
                    .clicked()
                {
                    self.scan_or_browse(true);
                }
            });
        });
        let info_height = 170.;
        egui::Frame::new().fill(PANEL).show(ui, |ui| {
            ui.set_min_size(vec2(
                ui.available_width(),
                (ui.available_height() - info_height - 16.).max(60.),
            ));
            egui::ScrollArea::vertical()
                .max_height((ui.available_height() - info_height - 16.).max(60.))
                .auto_shrink(false)
                .show(ui, |ui| {
                    let mut load = None;
                    for (i, f) in self.files.iter().enumerate() {
                        let name = f.file_name().unwrap_or_default().to_string_lossy();
                        let r = ui.selectable_label(i == self.selected, name);
                        if r.double_clicked() && self.pending.is_none() {
                            load = Some(i);
                        } else if r.clicked() {
                            self.selected = i;
                        }
                    }
                    if let Some(i) = load {
                        self.select(i);
                    }
                });
        });
        egui::Frame::new()
            .fill(PANEL)
            .inner_margin(6.)
            .show(ui, |ui| {
                ui.set_min_size(vec2(ui.available_width(), info_height));
                ui.label(self.info_text());
            });
    }
    fn transport(&mut self, ui: &mut egui::Ui) {
        let duration = if let Some(p) = &self.prepared {
            p.duration * 1000.
        } else if self.demo.is_some() {
            60000.
        } else {
            0.
        };
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = (ui.available_width() - 290.).max(100.);
            let mut position = self.seeking.unwrap_or(self.last_position as f64);
            let r = ui.add_enabled(
                duration > 0. && self.pending.is_none(),
                egui::Slider::new(&mut position, 0.0..=duration.max(1.)).show_value(false),
            );
            if r.dragged() {
                self.seeking = Some(position);
            } else if r.drag_stopped() || r.changed() {
                self.seeking = None;
                self.seek(position as i64);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!(
                    "{} / {}",
                    clock(position as i64),
                    clock(duration as i64)
                ));
            });
        });
        ui.add_space(4.);
        ui.add_enabled_ui(self.pending.is_none(), |ui| {
            ui.horizontal(|ui| {
                if Self::button(ui, 44., "|<") {
                    self.select(self.selected.saturating_sub(1));
                }
                if Self::button(ui, 64., self.t("back")) {
                    self.step(false);
                }
                if Self::button(ui, 96., self.t(if self.paused { "play" } else { "pause" })) {
                    self.play();
                }
                if Self::button(ui, 64., self.t("forward")) {
                    self.step(true);
                }
                if Self::button(ui, 44., ">|") {
                    self.select(self.selected + 1);
                }
                if Self::button(ui, 60., format!("{}×", RATES[self.rate])) {
                    self.speed();
                }
                if Self::button(
                    ui,
                    112.,
                    self.t(if self.muted { "sound_off" } else { "sound_on" }),
                ) {
                    self.mute();
                }
            });
        });
        ui.label(RichText::new(self.status.show(self.language)).size(14.));
    }
    fn keys(&mut self, ctx: &egui::Context) {
        if self.pending.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let (space, left, right, esc, dropped) = ctx.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::Escape),
                i.raw.dropped_files.first().map(|f| f.path().to_owned()),
            )
        });
        if space {
            self.play();
        }
        if left || right {
            self.step(right);
        }
        if esc && self.fullscreen {
            self.toggle_fullscreen(ctx, self.layout.saturating_sub(1));
        }
        if let Some(path) = dropped {
            self.open(path);
        }
    }
    fn map_window(&mut self, ctx: &egui::Context) {
        if !self.map_open {
            return;
        }
        let map = self.map.get_or_insert_with(|| Map::new(ctx));
        let data = self
            .demo
            .clone()
            .or(self.prepared.as_ref().map(|p| p.telemetry.clone()))
            .unwrap_or_default();
        let duration = self
            .prepared
            .as_ref()
            .map_or(60000., |p| p.duration * 1000.);
        let (time, version, lang, demo) = (
            self.last_position as f64,
            self.map_version,
            self.language,
            self.demo.is_some(),
        );
        let mut seek = None;
        let mut close = false;
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("map"),
            egui::ViewportBuilder::default()
                .with_title(format!("JDR Player · {}", lang.text("map")))
                .with_inner_size([1000., 760.]),
            |ui, _| {
                egui::CentralPanel::default().show(ui, |ui| {
                    seek = map.ui(ui, &data, version, time, duration, lang, demo);
                });
                close = ui.input(|i| i.viewport().close_requested());
            },
        );
        if close {
            self.map_open = false;
        }
        if let Some(ms) = seek {
            self.seek(ms);
        }
    }
}
impl App {
    /// JDR_SCREENSHOT=file.png saves the window (and an open map as file-map.png), then quits.
    /// Used for the README pictures and for checking the interface without a screen recorder.
    fn screenshots(&mut self, ctx: &egui::Context) {
        let Some(path) = std::env::var_os("JDR_SCREENSHOT").map(PathBuf::from) else {
            return;
        };
        let elapsed = self.started.elapsed();
        self.map_open |= self.demo.is_some() && self.shots == 0;
        if self.shots == 0 && elapsed > Duration::from_secs(6) {
            self.shots = 1;
            let mut targets = vec![(egui::ViewportId::ROOT, path.clone())];
            if self.map_open {
                targets.push((
                    egui::ViewportId::from_hash_of("map"),
                    path.with_extension("map.png"),
                ));
            }
            for (id, file) in targets {
                ctx.send_viewport_cmd_to(
                    id,
                    ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
                        let [w, h] = image.resolution();
                        let bytes: Vec<u8> =
                            image.pixels().iter().flat_map(|c| c.to_array()).collect();
                        if let Err(e) = image::save_buffer(
                            &file,
                            &bytes,
                            w as u32,
                            h as u32,
                            image::ColorType::Rgba8,
                        ) {
                            eprintln!("screenshot {}: {e}", file.display());
                        }
                    })),
                );
            }
        } else if self.shots == 1 && elapsed > Duration::from_secs(9) {
            self.shots = 2;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }
}
fn language_name(i: usize) -> &'static str {
    ["English", "עברית", "Русский"][i]
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.tick();
        self.upload_frames(&ctx);
        self.keys(&ctx);
        if ctx.input(|i| i.viewport().close_requested())
            && (self.pending.is_some() || self.exporting.is_some())
        {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.message(self.language.text("preparing"), self.language.text("wait"));
        }
        if self.fullscreen {
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(Color32::BLACK))
                .show(ui, |ui| self.cameras(ui));
        } else {
            egui::Panel::top("toolbar")
                .exact_size(66.)
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(16, 0)),
                )
                .show(ui, |ui| self.toolbar(ui));
            egui::Panel::bottom("transport")
                .exact_size(118.)
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(16, 0)),
                )
                .show(ui, |ui| self.transport(ui));
            egui::Panel::right("sidebar")
                .exact_size(290.)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(8, 0)),
                )
                .show(ui, |ui| self.sidebar(ui));
            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(BG)
                        .inner_margin(egui::Margin::symmetric(16, 0)),
                )
                .show(ui, |ui| self.cameras(ui));
        }
        self.export_windows(&ctx);
        self.map_window(&ctx);
        self.screenshots(&ctx);
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}
impl Drop for App {
    fn drop(&mut self) {
        unsafe { self.vlc.stop() };
        let _ = fs::remove_dir_all(&self.root);
    }
}
