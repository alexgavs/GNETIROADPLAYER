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
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| i32::from_le_bytes(*b) as f64)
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
