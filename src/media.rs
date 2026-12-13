use crate::telemetry::Telemetry;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub type Result<T> = std::result::Result<T, String>;
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x08000000;

fn u16_at(b: &[u8], p: usize) -> u16 {
    u16::from_le_bytes([b[p], b[p + 1]])
}
fn u32_at(b: &[u8], p: usize) -> u32 {
    u32::from_le_bytes(b[p..p + 4].try_into().unwrap())
}

#[derive(Clone, Debug)]
pub struct Packet {
    pub channel: usize,
    pub kind: [u8; 2],
    pub offset: usize,
    pub size: usize,
    pub time: i64,
}

#[derive(Debug)]
pub struct Recording {
    pub packets: Vec<Packet>,
    pub frames: [usize; 3],
    pub fps: [u16; 3],
    pub codecs: [&'static str; 3],
    pub start: String,
    pub missing_header: bool,
    pub audio_rate: u32,
    pub telemetry: Telemetry,
}

fn timestamp(b: &[u8]) -> Result<(i64, String)> {
    let (y, m, d, h, min, s, ms) = (
        u16_at(b, 12),
        u16_at(b, 14),
        u16_at(b, 18),
        u16_at(b, 20),
        u16_at(b, 22),
        u16_at(b, 24),
        u16_at(b, 26),
    );
    if !(2000..=2100).contains(&y)
        || !(1..=12).contains(&m)
        || !(1..=31).contains(&d)
        || h > 23
        || min > 59
        || s > 59
        || ms > 999
    {
        return Err("Некорректная дата пакета JDR".into());
    }
    // Civil date to days, so a recording across midnight keeps a continuous clock.
    let yy = i64::from(y) - i64::from(m <= 2);
    let era = yy / 400;
    let yoe = yy - era * 400;
    let mp = i64::from(m) + if m > 2 { -3 } else { 9 };
    let days =
        era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * mp + 2) / 5 + i64::from(d) - 1;
    let time = (((days * 24 + i64::from(h)) * 60 + i64::from(min)) * 60 + i64::from(s)) * 1000
        + i64::from(ms);
    Ok((time, format!("{d:02}.{m:02}.{y} {h:02}:{min:02}:{s:02}")))
}

pub fn parse(data: &[u8]) -> Result<Recording> {
    if data.len() < 2076 {
        return Err("Файл слишком короткий для записи JDR / IVS".into());
    }
    let declared = if &data[1536..1540] == b"1BEJ" {
        u32_at(data, 1540) as usize
    } else {
        0
    };
    let mut r = Recording {
        packets: Vec::new(),
        frames: [0; 3],
        fps: [0; 3],
        codecs: [""; 3],
        start: String::new(),
        missing_header: &data[..4] != b"1NAJ",
        audio_rate: 8000,
        telemetry: Telemetry::default(),
    };
    if !r.missing_header {
        let rate = u32_at(data, 24);
        if ![8000, 16000, 22050, 32000, 44100, 48000].contains(&rate)
            || u32_at(data, 28) != 16
            || u32_at(data, 20) != 3
        {
            return Err(
                "Этот вариант звука JDR пока не поддерживается (ожидается PCM 16 bit)".into(),
            );
        }
        r.audio_rate = rate;
    }
    let mut p = 2048;
    while p + 28 <= data.len() {
        let b = &data[p..];
        if !b[0].is_ascii_digit() || !b[1].is_ascii_digit() {
            break;
        }
        let ch = ((b[0] - b'0') * 10 + b[1] - b'0') as usize;
        let kind = [b[2], b[3]];
        if ch >= 3 || ![*b"VI", *b"VP", *b"AD", *b"GP", *b"SE", *b"HS", *b"TF"].contains(&kind) {
            return Err(format!("Неизвестный пакет на смещении {p}"));
        }
        let size = (u32_at(b, 4) & 0x3fffff) as usize;
        if size == 0 || size > 0x200000 || p + 28 + size > data.len() {
            return Err(format!("Оборванный пакет на смещении {p}"));
        }
        let (time, stamp) = timestamp(b)?;
        if r.start.is_empty() {
            r.start = stamp;
        }
        let fps = u16_at(b, 8) & 255;
        if kind == *b"VI" || kind == *b"VP" {
            if !(1..=120).contains(&fps) {
                return Err(format!("Некорректная частота кадров: {fps}"));
            }
            if r.fps[ch] != 0 && r.fps[ch] != fps {
                return Err(
                    "Переменная частота кадров внутри канала пока не поддерживается".into(),
                );
            }
            if kind == *b"VI" && r.codecs[ch].is_empty() {
                let v = &data[p + 28..p + 28 + size];
                let n = if v.starts_with(&[0, 0, 0, 1]) {
                    4
                } else if v.starts_with(&[0, 0, 1]) {
                    3
                } else {
                    return Err("Неизвестная упаковка видеокадра".into());
                };
                let first = *v.get(n).ok_or("Пустой видеокадр")?;
                r.codecs[ch] = if first & 31 == 7 {
                    "h264"
                } else if first >> 1 & 63 == 32 {
                    "hevc"
                } else {
                    return Err(format!("Неизвестный видеокодек канала {}", ch + 1));
                };
            }
            r.frames[ch] += 1;
            r.fps[ch] = fps;
        }
        r.packets.push(Packet {
            channel: ch,
            kind,
            offset: p + 28,
            size,
            time,
        });
        p += 28 + size;
        if declared > 0 && r.packets.len() == declared {
            break;
        }
    }
    if r.frames.iter().sum::<usize>() == 0 {
        return Err("Видеопакеты не найдены".into());
    }
    if declared > 0 && declared != r.packets.len() {
        return Err(format!(
            "Повреждена запись: найдено {} из {declared} пакетов",
            r.packets.len()
        ));
    }
    for ch in 0..3 {
        if r.frames[ch] > 0 && r.codecs[ch].is_empty() {
            return Err(format!("Нет ключевого кадра канала {}", ch + 1));
        }
    }
    let base = r
        .packets
        .iter()
        .filter(|p| p.kind == *b"VI" || p.kind == *b"VP")
        .map(|p| p.time)
        .min()
        .unwrap();
    for p in &r.packets {
        if p.kind == *b"GP" || p.kind == *b"SE" {
            r.telemetry.packet(
                p.kind,
                &data[p.offset..p.offset + p.size],
                (p.time - base) as f64,
            );
        }
    }
    r.telemetry.sort();
    Ok(r)
}

#[derive(Clone, Debug)]
pub struct Prepared {
    pub videos: [Option<PathBuf>; 3],
    pub description: String,
    pub duration: f64,
    pub offsets: [i64; 3],
    pub recovered: bool,
    pub telemetry: Telemetry,
}

fn command_error(output: std::process::Output) -> Result<()> {
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr)
            .chars()
            .rev()
            .take(1500)
            .collect::<String>()
            .chars()
            .rev()
            .collect())
    }
}

pub fn prepare(source: &Path, dir: &Path, ffmpeg: &Path) -> Result<Prepared> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    let mut file = File::open(source).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > 1024 * 1024 * 1024 {
        return Err("Запись больше 1 ГБ: разбейте экспорт на отдельные события".into());
    }
    file.read_to_end(&mut data).map_err(|e| e.to_string())?;
    let r = parse(&data)?;
    let mut video: Vec<Option<File>> = (0..3)
        .map(|ch| {
            if r.frames[ch] > 0 {
                File::create(dir.join(format!("ch{ch}.{}", r.codecs[ch]))).map(Some)
            } else {
                Ok(None)
            }
        })
        .collect::<std::io::Result<_>>()
        .map_err(|e| e.to_string())?;
    let mut audio = File::create(dir.join("audio.pcm")).map_err(|e| e.to_string())?;
    let mut audio_bytes = 0usize;
    let mut audio_start = None;
    let mut first = [None; 3];
    for p in &r.packets {
        let payload = &data[p.offset..p.offset + p.size];
        if p.kind == *b"VI" || p.kind == *b"VP" {
            first[p.channel].get_or_insert(p.time);
            video[p.channel]
                .as_mut()
                .unwrap()
                .write_all(payload)
                .map_err(|e| e.to_string())?;
        } else if p.kind == *b"AD" {
            audio_start.get_or_insert(p.time);
            audio.write_all(payload).map_err(|e| e.to_string())?;
            audio_bytes += p.size;
        }
    }
    drop(video);
    drop(audio);
    drop(data);
    let base = first.iter().flatten().copied().min().unwrap();
    let mut prepared = Prepared {
        videos: Default::default(),
        description: String::new(),
        duration: 0.,
        offsets: [0; 3],
        recovered: r.missing_header,
        telemetry: r.telemetry.clone(),
    };
    let mut labels = Vec::new();
    for (ch, stamp) in first.iter().enumerate() {
        let Some(stamp) = stamp else { continue };
        let duration = r.frames[ch] as f64 / r.fps[ch] as f64;
        prepared.duration = prepared
            .duration
            .max(duration + (*stamp - base) as f64 / 1000.);
        prepared.offsets[ch] = *stamp - base;
        let input = dir.join(format!("ch{ch}.{}", r.codecs[ch]));
        let target = dir.join(format!("CH{}.mp4", ch + 1));
        let mut cmd = Command::new(ffmpeg);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.args([
            "-hide_banner",
            "-v",
            "error",
            "-nostdin",
            "-n",
            "-r",
            &r.fps[ch].to_string(),
            "-f",
            r.codecs[ch],
            "-i",
        ])
        .arg(&input);
        if let Some(a) = audio_start {
            // Audio packets are shared across camera IDs; concatenate them in file order.
            let audio_seconds = audio_bytes as f64 / (r.audio_rate as f64 * 2.);
            if (audio_seconds - duration).abs() > 2. {
                return Err(
                    "Длительность PCM не соответствует видео; неподдерживаемый вариант аудио"
                        .into(),
                );
            }
            cmd.args([
                "-itsoffset",
                &format!("{:.3}", (a - *stamp) as f64 / 1000.),
                "-f",
                "s16le",
                "-ar",
                &r.audio_rate.to_string(),
                "-ac",
                "1",
                "-i",
            ])
            .arg(dir.join("audio.pcm"));
        }
        cmd.args(["-map", "0:v:0", "-c:v", "copy"]);
        if r.codecs[ch] == "hevc" {
            cmd.args(["-tag:v", "hvc1"]);
        }
        if audio_start.is_some() {
            cmd.args(["-map", "1:a:0", "-c:a", "aac", "-b:a", "48k"]);
        }
        cmd.args(["-movflags", "+faststart"])
            .arg(&target)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        command_error(cmd.output().map_err(|e| format!("FFmpeg: {e}"))?)?;
        fs::remove_file(input).map_err(|e| e.to_string())?;
        prepared.videos[ch] = Some(target);
        labels.push(format!(
            "CH{}   {}   {} fps   {} fr",
            ch + 1,
            r.codecs[ch].to_uppercase(),
            r.fps[ch],
            r.frames[ch]
        ));
    }
    fs::remove_file(dir.join("audio.pcm")).map_err(|e| e.to_string())?;
    prepared.description = format!("{}\r\n{}", r.start, labels.join("\r\n"));
    Ok(prepared)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<u8> {
        let mut b = vec![0; 2048];
        b.extend(b"00VI");
        b.extend(6u32.to_le_bytes());
        b.extend(30u16.to_le_bytes());
        b.extend(0u16.to_le_bytes());
        for x in [2026u16, 12, 0, 8, 13, 39, 37, 980] {
            b.extend(x.to_le_bytes());
        }
        b.extend([0, 0, 0, 1, 0x40, 1]);
        b
    }
    #[test]
    fn headerless_hevc() {
        let r = parse(&sample()).unwrap();
        assert_eq!(r.frames, [1, 0, 0]);
        assert_eq!(r.codecs[0], "hevc");
        assert!(r.missing_header);
    }
    #[test]
    fn h264() {
        let mut b = sample();
        b[2080] = 0x67;
        assert_eq!(parse(&b).unwrap().codecs[0], "h264");
    }
    #[test]
    fn truncated_packet() {
        let mut b = sample();
        b.pop();
        assert!(parse(&b).unwrap_err().contains("Оборванный"));
    }
    #[test]
    fn invalid_channel() {
        let mut b = sample();
        b[2049] = b'9';
        assert!(parse(&b).is_err());
    }
    #[test]
    fn declared_count_is_checked() {
        let mut b = sample();
        b[1536..1540].copy_from_slice(b"1BEJ");
        b[1540..1544].copy_from_slice(&2u32.to_le_bytes());
        assert!(parse(&b).is_err());
    }
    #[test]
    fn zeroed_header_uses_event_header_count() {
        // Damaged G-ON3 files: bytes 0..1024 are zero, the event header at 1536
        // still declares the packet count and a packet index follows the media.
        let mut b = sample();
        let packet = |ch: &[u8; 2], kind: &[u8; 2], payload: &[u8]| {
            let mut h = b[2048..2076].to_vec();
            h[..2].copy_from_slice(ch);
            h[2..4].copy_from_slice(kind);
            h[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
            [h, payload.to_vec()].concat()
        };
        let extra = [
            packet(b"01", b"VI", &[0, 0, 0, 1, 0x40, 1]),
            packet(b"00", b"AD", &[0; 16]),
            packet(b"02", b"SE", &[1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0]),
        ]
        .concat();
        b.extend(extra);
        b[1536..1540].copy_from_slice(b"1BEJ");
        b[1540..1544].copy_from_slice(&4u32.to_le_bytes());
        // Walking past the declared count would hit this and fail.
        b.extend(b"99XX index entries");
        let r = parse(&b).unwrap();
        assert!(r.missing_header);
        assert_eq!(r.audio_rate, 8000);
        assert_eq!(r.packets.len(), 4);
        assert_eq!(r.frames, [1, 1, 0]);
        assert_eq!(r.telemetry.sensor, vec![[0., 1., 2., 3.]]);
    }
    #[test]
    fn midnight() {
        let mut a = sample();
        a[2068..2074].copy_from_slice(&[23, 0, 59, 0, 59, 0]);
        let t = timestamp(&a[2048..]).unwrap().0;
        a[2066..2074].copy_from_slice(&[9, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(timestamp(&a[2048..]).unwrap().0 - t, 1000);
    }
}
