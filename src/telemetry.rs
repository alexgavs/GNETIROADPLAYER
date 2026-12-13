#[cfg(windows)]
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
#[cfg(windows)]
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};

#[derive(Clone, Debug, Default)]
pub struct Telemetry {
    pub gps: Vec<[f64; 4]>,
    pub sensor: Vec<[f64; 4]>,
}
fn f64_at(b: &[u8], p: usize) -> f64 {
    f64::from_le_bytes(b[p..p + 8].try_into().unwrap())
}
fn ddmm(value: f64, max: f64) -> Option<f64> {
    if !value.is_finite() {
        return None;
    }
    let a = value.abs();
    let degrees = (a / 100.).floor();
    let minutes = a - degrees * 100.;
    let result = value.signum() * (degrees + minutes / 60.);
    if minutes >= 60. || result.abs() > max {
        None
    } else {
        Some(result)
    }
}
impl Telemetry {
    pub fn packet(&mut self, kind: [u8; 2], payload: &[u8], ms: f64) {
        if kind == *b"GP" && payload.len() == 360 {
            let fix = u32::from_le_bytes(payload[36..40].try_into().unwrap());
            if fix < 2 {
                return;
            }
            let (Some(lat), Some(lon)) = (
                ddmm(f64_at(payload, 64), 90.),
                ddmm(f64_at(payload, 72), 180.),
            ) else {
                return;
            };
            if lat == 0. && lon == 0. {
                return;
            }
            let speed = f64_at(payload, 88);
            if !speed.is_finite() || !(0.0..=500.0).contains(&speed) {
                return;
            }
            if !self.gps.iter().any(|p| (p[0] - ms).abs() < 100.) {
                self.gps.push([ms, lat, lon, speed]);
            }
        } else if kind == *b"SE" && payload.len() == 12 {
            let axes: Vec<_> = payload
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes(b.try_into().unwrap()) as f64)
                .collect();
            if axes.iter().all(|v| v.abs() < 1_000_000.)
                && !self.sensor.iter().any(|p| (p[0] - ms).abs() < 1.)
            {
                self.sensor.push([ms, axes[0], axes[1], axes[2]]);
            }
        }
    }
    pub fn sort(&mut self) {
        self.gps.sort_by(|a, b| a[0].total_cmp(&b[0]));
        self.sensor.sort_by(|a, b| a[0].total_cmp(&b[0]));
    }
}

#[cfg(windows)]
#[derive(Default)]
pub struct MapState {
    pub demo: bool,
    pub data: Telemetry,
    pub ms: i64,
    pub duration: f64,
    pub language: usize,
    pub version: usize,
    pub seek: Option<i64>,
}
#[cfg(windows)]
pub struct MapServer {
    pub state: Arc<Mutex<MapState>>,
    pub url: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}
#[cfg(windows)]
impl MapServer {
    pub fn new() -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let address = listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .to_string();
        let mut nonce = [0u8; 16];
        unsafe {
            if BCryptGenRandom(
                std::ptr::null_mut(),
                nonce.as_mut_ptr(),
                16,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            ) < 0
            {
                return Err("Could not initialize local map token".into());
            }
        }
        let token = nonce.iter().map(|x| format!("{x:02x}")).collect::<String>();
        let prefix = format!("/{token}/");
        let url = format!("http://{address}{prefix}");
        let state = Arc::new(Mutex::new(MapState::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (shared, stopping) = (state.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = respond(stream, &address, &prefix, &shared);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(25))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            state,
            url,
            stop,
            thread: Some(thread),
        })
    }
}
#[cfg(windows)]
impl Drop for MapServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
pub fn arrays(points: &[[f64; 4]]) -> String {
    points
        .iter()
        .map(|p| format!("[{:.0},{:.7},{:.7},{:.4}]", p[0], p[1], p[2], p[3]))
        .collect::<Vec<_>>()
        .join(",")
}
#[cfg(windows)]
fn respond(
    mut stream: TcpStream,
    host: &str,
    prefix: &str,
    state: &Arc<Mutex<MapState>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_millis(500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut request = Vec::new();
    let mut buf = [0u8; 2048];
    while request.len() < 8192 {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        request.extend_from_slice(&buf[..n]);
        if request.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let req = String::from_utf8_lossy(&request);
    let first = req.lines().next().unwrap_or("");
    let parts: Vec<_> = first.split_whitespace().collect();
    let valid_host = req.lines().any(|line| {
        line.split_once(':')
            .is_some_and(|(k, v)| k.eq_ignore_ascii_case("host") && v.trim() == host)
    });
    if parts.len() != 3 || parts[0] != "GET" || !valid_host || !parts[1].starts_with(prefix) {
        stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    }
    let route = &parts[1][prefix.len()..];
    let (mime, body) = if route.is_empty() {
        (
            "text/html; charset=utf-8",
            include_str!("map.html").to_owned(),
        )
    } else if route == "state" {
        let s = state.lock().unwrap();
        ("application/json",format!("{{\"time\":{},\"duration\":{},\"language\":{},\"version\":{},\"demo\":{},\"gps\":[{}],\"sensor\":[{}]}}",s.ms,s.duration,s.language,s.version,s.demo,arrays(&s.data.gps),arrays(&s.data.sensor)))
    } else if let Some(ms) = route.strip_prefix("seek?ms=") {
        if let Ok(ms) = ms.parse::<i64>() {
            let mut s = state.lock().unwrap();
            if ms >= 0 && (ms as f64) <= s.duration {
                s.seek = Some(ms);
            }
        }
        ("application/json", "{}".into())
    } else {
        stream.write_all(
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )?;
        return Ok(());
    };
    let header=format!("HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: default-src 'self'; img-src 'self' https://tile.openstreetmap.org; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\nConnection: close\r\n\r\n",body.len());
    stream.write_all(header.as_bytes())?;
    stream.write_all(body.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn converts_nmea_degrees() {
        assert!((ddmm(4916.45, 90.).unwrap() - 49.2741666667).abs() < 1e-7);
        assert!((ddmm(-12311.12, 180.).unwrap() + 123.1853333333).abs() < 1e-7);
        assert!(ddmm(3290., 90.).is_none());
    }
    #[test]
    fn validates_gps() {
        let mut p = vec![0; 360];
        p[36..40].copy_from_slice(&3u32.to_le_bytes());
        p[64..72].copy_from_slice(&4916.45f64.to_le_bytes());
        p[72..80].copy_from_slice(&12311.12f64.to_le_bytes());
        let mut t = Telemetry::default();
        t.packet(*b"GP", &p, 1000.);
        assert_eq!(t.gps.len(), 1);
        p[36] = 0;
        t.packet(*b"GP", &p, 2000.);
        assert_eq!(t.gps.len(), 1);
    }
    #[test]
    fn sensor_preserves_signed_raw_units() {
        let mut t = Telemetry::default();
        let p = [-1024i32, 64, 980]
            .into_iter()
            .flat_map(i32::to_le_bytes)
            .collect::<Vec<_>>();
        t.packet(*b"SE", &p, 0.);
        assert_eq!(t.sensor[0], [0., -1024., 64., 980.]);
    }
}
