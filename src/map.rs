//! Native route map with OpenStreetMap tiles and the G-sensor chart.
use crate::{i18n::Lang, telemetry::Telemetry};
use eframe::egui::{
    self, pos2, vec2, Color32, ColorImage, Rect, Sense, Stroke, TextureHandle, TextureOptions,
};
use std::{
    collections::HashMap,
    f64::consts::PI,
    sync::mpsc::{self, Receiver, Sender},
};

type Key = (i32, i64, i64);
enum Tile {
    Loading,
    Ready(TextureHandle),
    Failed,
}
pub struct Map {
    zoom: i32,
    center: [f64; 2],
    pub follow: bool,
    fitted: usize,
    tiles: HashMap<Key, Tile>,
    order: Vec<Key>,
    request: Sender<Key>,
    loaded: Receiver<(Key, Option<ColorImage>)>,
    offline: bool,
}
fn fetch(key: Key) -> Option<ColorImage> {
    let (z, x, y) = key;
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // OS TLS (SChannel, Security.framework, OpenSSL): no C crypto build per target.
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into();
    let bytes = agent
        .get(format!("https://tile.openstreetmap.org/{z}/{x}/{y}.png"))
        .header("User-Agent", "JDR-Player/0.1 (desktop dashcam viewer)")
        .call()
        .ok()?
        .into_body()
        .read_to_vec()
        .ok()?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    Some(ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        &image,
    ))
}
pub fn project(lat: f64, lon: f64, z: i32) -> [f64; 2] {
    let s = 256. * 2f64.powi(z);
    let y = lat.clamp(-85.0511, 85.0511) * PI / 180.;
    [
        (lon + 180.) / 360. * s,
        (1. - (y.tan() + 1. / y.cos()).ln() / PI) / 2. * s,
    ]
}
fn unproject(x: f64, y: f64, z: i32) -> [f64; 2] {
    let s = 256. * 2f64.powi(z);
    let n = PI - 2. * PI * y / s;
    [180. / PI * n.sinh().atan(), x / s * 360. - 180.]
}
/// Last sample at or before `t` (with 100 ms tolerance).
pub fn near(points: &[[f64; 4]], t: f64) -> Option<&[f64; 4]> {
    let i = points.partition_point(|p| p[0] <= t + 100.);
    i.checked_sub(1).map(|i| &points[i])
}

impl Map {
    pub fn new(ctx: &egui::Context) -> Self {
        let (request, jobs) = mpsc::channel::<Key>();
        let (done, loaded) = mpsc::channel();
        let ctx = ctx.clone();
        // ponytail: one sequential worker respects the OSM tile policy; add a pool if it feels slow.
        std::thread::spawn(move || {
            for key in jobs {
                if done.send((key, fetch(key))).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            zoom: 15,
            center: [0., 0.],
            follow: false,
            fitted: usize::MAX,
            tiles: HashMap::new(),
            order: Vec::new(),
            request,
            loaded,
            offline: false,
        }
    }
    fn fit(&mut self, gps: &[[f64; 4]], size: egui::Vec2) {
        if gps.is_empty() {
            return;
        }
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        for p in gps {
            lo = [lo[0].min(p[1]), lo[1].min(p[2])];
            hi = [hi[0].max(p[1]), hi[1].max(p[2])];
        }
        self.center = [(lo[0] + hi[0]) / 2., (lo[1] + hi[1]) / 2.];
        self.zoom = 17;
        while self.zoom > 2 {
            let (a, b) = (
                project(lo[0], lo[1], self.zoom),
                project(hi[0], hi[1], self.zoom),
            );
            if (a[0] - b[0]).abs() < size.x as f64 - 120.
                && (a[1] - b[1]).abs() < size.y as f64 - 120.
            {
                break;
            }
            self.zoom -= 1;
        }
    }
    /// Draws the map page; returns a time in ms when the user clicked to seek.
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        data: &Telemetry,
        version: usize,
        time: f64,
        duration: f64,
        lang: Lang,
        demo: bool,
    ) -> Option<i64> {
        let t = |k| lang.show(k);
        while let Ok((key, image)) = self.loaded.try_recv() {
            let tile = match image {
                Some(image) => Tile::Ready(ui.ctx().load_texture(
                    format!("tile{key:?}"),
                    image,
                    TextureOptions::LINEAR,
                )),
                None => {
                    self.offline = true;
                    Tile::Failed
                }
            };
            self.tiles.insert(key, tile);
        }
        let mut seek = None;
        let fix = near(&data.gps, time).filter(|p| time - p[0] <= 3000.);
        if self.follow {
            if let Some(p) = fix {
                self.center = [p[1], p[2]];
            }
        }
        ui.horizontal(|ui| {
            ui.heading("JDR Player");
            ui.label(t(if demo { "demo" } else { "map_subtitle" }));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(crate::gui::clock(time as i64));
            });
        });
        ui.separator();
        let chart_height = 230.;
        let map_size = vec2(
            ui.available_width(),
            (ui.available_height() - chart_height).max(150.),
        );
        let (response, painter) = ui.allocate_painter(map_size, Sense::click_and_drag());
        let rect = response.rect;
        if self.fitted != version {
            self.fitted = version;
            self.fit(&data.gps, rect.size());
        }
        painter.rect_filled(rect, 0., Color32::from_rgb(0xd1, 0xd8, 0xdc));
        if data.gps.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                t("nogps"),
                egui::FontId::proportional(16.),
                Color32::from_gray(40),
            );
        } else {
            if response.dragged() {
                let c = project(self.center[0], self.center[1], self.zoom);
                let d = response.drag_delta();
                self.center = unproject(c[0] - d.x as f64, c[1] - d.y as f64, self.zoom);
                self.follow = false;
            }
            if response.hovered() {
                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                if scroll != 0. {
                    self.zoom = (self.zoom + scroll.signum() as i32).clamp(2, 19);
                }
            }
            let c = project(self.center[0], self.center[1], self.zoom);
            let (left, top) = (
                c[0] - rect.width() as f64 / 2.,
                c[1] - rect.height() as f64 / 2.,
            );
            let screen = |lat: f64, lon: f64| {
                let p = project(lat, lon, self.zoom);
                pos2(
                    rect.left() + (p[0] - left) as f32,
                    rect.top() + (p[1] - top) as f32,
                )
            };
            let n = 1i64 << self.zoom;
            let painter = painter.with_clip_rect(rect);
            for ty in
                (top / 256.).floor() as i64..=((top + rect.height() as f64) / 256.).floor() as i64
            {
                for tx in (left / 256.).floor() as i64
                    ..=((left + rect.width() as f64) / 256.).floor() as i64
                {
                    if ty < 0 || ty >= n {
                        continue;
                    }
                    let key = (self.zoom, tx.rem_euclid(n), ty);
                    match self.tiles.get(&key) {
                        Some(Tile::Ready(texture)) => {
                            let min = pos2(
                                rect.left() + (tx as f64 * 256. - left) as f32,
                                rect.top() + (ty as f64 * 256. - top) as f32,
                            );
                            painter.image(
                                texture.id(),
                                Rect::from_min_size(min, vec2(256., 256.)),
                                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        }
                        Some(_) => {}
                        None => {
                            self.tiles.insert(key, Tile::Loading);
                            self.order.push(key);
                            let _ = self.request.send(key);
                            if self.order.len() > 200 {
                                let old = self.order.remove(0);
                                self.tiles.remove(&old);
                            }
                        }
                    }
                }
            }
            let line: Vec<_> = data.gps.iter().map(|p| screen(p[1], p[2])).collect();
            painter.add(egui::Shape::line(
                line.clone(),
                Stroke::new(5., Color32::WHITE),
            ));
            painter.add(egui::Shape::line(
                line,
                Stroke::new(3., Color32::from_rgb(0x17, 0x7c, 0x9e)),
            ));
            if let Some(p) = fix {
                let at = screen(p[1], p[2]);
                painter.circle(
                    at,
                    8.,
                    Color32::from_rgb(0xef, 0x7f, 0x40),
                    Stroke::new(3., Color32::WHITE),
                );
            }
            if response.clicked() {
                if let Some(click) = response.interact_pointer_pos() {
                    seek = data
                        .gps
                        .iter()
                        .map(|p| (screen(p[1], p[2]).distance(click), p[0]))
                        .filter(|(d, _)| *d < 24.)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, ms)| ms as i64);
                }
            }
            painter.text(
                rect.right_bottom() - vec2(6., 6.),
                egui::Align2::RIGHT_BOTTOM,
                "© OpenStreetMap contributors",
                egui::FontId::proportional(11.),
                Color32::from_rgb(0x24, 0x38, 0x44),
            );
        }
        // Controls and readout float over the map.
        let mut controls = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(
            rect.min + vec2(16., 16.),
            vec2(420., 36.),
        )));
        controls.horizontal(|ui| {
            if ui.button("+").clicked() {
                self.zoom = (self.zoom + 1).min(19);
            }
            if ui.button("−").clicked() {
                self.zoom = (self.zoom - 1).max(2);
            }
            if ui.button(t("fit")).clicked() {
                self.follow = false;
                self.fit(&data.gps, rect.size());
            }
            if ui
                .add(egui::Button::new(t("follow")).selected(self.follow))
                .clicked()
            {
                self.follow = !self.follow;
            }
        });
        let readout =
            Rect::from_min_size(pos2(rect.right() - 236., rect.top() + 16.), vec2(220., 96.));
        ui.painter().rect_filled(
            readout,
            7.,
            Color32::from_rgba_unmultiplied(0x20, 0x28, 0x2e, 0xea),
        );
        let (speed, coords, status) = match fix {
            Some(p) => (
                format!("{:.0} {}", p[3], t("kmh")),
                format!("{:.6}, {:.6}", p[1], p[2]),
                t(if self.offline { "offline" } else { "fix" }),
            ),
            None => ("—".into(), "—".into(), t("nofix")),
        };
        let mut r = ui.new_child(egui::UiBuilder::new().max_rect(readout.shrink(12.)));
        r.label(egui::RichText::new(speed).size(26.).strong());
        r.label(coords);
        r.small(status);
        if let Some(ms) = self.chart(ui, &data.sensor, time, duration, lang) {
            seek = Some(ms);
        }
        seek
    }
    fn chart(
        &self,
        ui: &mut egui::Ui,
        samples: &[[f64; 4]],
        time: f64,
        duration: f64,
        lang: Lang,
    ) -> Option<i64> {
        let colors = [
            Color32::from_rgb(0x6d, 0xc7, 0xdd),
            Color32::from_rgb(0xe9, 0xb6, 0x6f),
            Color32::from_rgb(0xb7, 0x9d, 0xe9),
        ];
        ui.add_space(8.);
        ui.horizontal(|ui| {
            ui.strong(lang.show("chart"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(p) = near(samples, time) {
                    ui.label(format!("{:.0} / {:.0} / {:.0}", p[1], p[2], p[3]));
                }
                for (axis, color) in ["Z", "Y", "X"].iter().zip(colors.iter().rev()) {
                    ui.colored_label(*color, *axis);
                }
            });
        });
        let size = vec2(ui.available_width(), (ui.available_height() - 24.).max(60.));
        let (response, painter) = ui.allocate_painter(size, Sense::click());
        let rect = response.rect;
        ui.small(lang.show("hint"));
        if samples.is_empty() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                lang.show("nosensor"),
                egui::FontId::proportional(14.),
                Color32::from_gray(150),
            );
            return None;
        }
        let max = samples
            .iter()
            .flat_map(|p| p[1..].iter().map(|v| v.abs()))
            .fold(1024f64, f64::max)
            * 1.15;
        for k in 0..5 {
            let y = rect.top() + 8. + (rect.height() - 16.) * k as f32 / 4.;
            painter.hline(
                rect.x_range(),
                y,
                Stroke::new(1., Color32::from_rgb(0x3a, 0x46, 0x4d)),
            );
        }
        let duration = duration.max(1.);
        let x = |ms: f64| rect.left() + (ms / duration) as f32 * rect.width();
        for (axis, color) in colors.iter().enumerate() {
            let points = samples
                .iter()
                .map(|p| {
                    pos2(
                        x(p[0]),
                        rect.center().y - (p[axis + 1] / max) as f32 * (rect.height() - 16.) / 2.,
                    )
                })
                .collect();
            painter.add(egui::Shape::line(points, Stroke::new(1.5, *color)));
        }
        painter.vline(x(time), rect.y_range(), Stroke::new(1., Color32::WHITE));
        response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
            .map(|p| ((p.x - rect.left()) / rect.width() * duration as f32) as i64)
    }
}
