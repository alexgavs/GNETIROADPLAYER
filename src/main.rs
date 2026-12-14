#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod drives;
mod gui;
mod i18n;
mod map;
mod media;
mod telemetry;
mod vlc;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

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
/// Copies the prepared MP4 of one camera (1..=3) or of all cameras (0).
/// One camera goes to `path`; all cameras go to `<stem>_CH<n>.mp4` beside it.
fn export(
    videos: &[Option<PathBuf>; 3],
    path: &Path,
    camera: usize,
    mut progress: impl FnMut(u64, u64, &Path),
) -> Result<usize, String> {
    let parent = path.parent().ok_or("Не выбрана папка")?;
    let stem = path.file_stem().ok_or("Не указано имя")?.to_string_lossy();
    let targets: Vec<_> = videos
        .iter()
        .enumerate()
        .filter(|(i, _)| camera == 0 || camera == i + 1)
        .filter_map(|(i, v)| {
            let dst = if camera == 0 {
                parent.join(format!("{stem}_CH{}.mp4", i + 1))
            } else {
                path.with_extension("mp4")
            };
            v.clone().map(|v| (v, dst))
        })
        .collect();
    if targets.is_empty() {
        return Err("Нет видео выбранной камеры".into());
    }
    if targets.iter().any(|(_, t)| t.exists()) {
        return Err("exists".into());
    }
    let total = targets
        .iter()
        .map(|(s, _)| fs::metadata(s).map(|m| m.len()).unwrap_or(0))
        .sum::<u64>()
        .max(1);
    let mut done = 0;
    let mut buf = vec![0; 1 << 20];
    for (src, dst) in &targets {
        let mut copy = || -> std::io::Result<()> {
            use std::io::{Read, Write};
            let mut from = fs::File::open(src)?;
            let mut to = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(dst)?;
            loop {
                let n = from.read(&mut buf)?;
                if n == 0 {
                    return to.sync_all();
                }
                to.write_all(&buf[..n])?;
                done += n as u64;
                progress(done, total, dst);
            }
        };
        if let Err(e) = copy() {
            let _ = fs::remove_file(dst);
            return Err(e.to_string());
        }
    }
    Ok(targets.len())
}
fn cli(args: &[std::ffi::OsString]) -> Result<bool, String> {
    if args.get(1).is_some_and(|s| s == "--help") {
        println!("jdr-player [recording.jdr|ivs|run|mp4 | --demo]\njdr-player --prepare|--inspect|--scan|--check-vlc|--probe-playback ...");
        return Ok(true);
    }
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
            let v = vlc::Vlc::new(|| {})?;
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
            let v = vlc::Vlc::new(|| {})?;
            v.load(&files, 0)?;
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
                    if v.sinks[i].front.lock().unwrap().serial == 0 {
                        return Err(format!(
                            "Channel {} produced no frames for the window",
                            i + 1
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
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let result = cli(&args).and_then(|done| if done { Ok(()) } else { gui::run(&args) });
    if let Err(e) = result {
        eprintln!("JDR Player: {e}");
        // Started from Explorer, Finder or a launcher there is no terminal to read.
        if !args
            .get(1)
            .is_some_and(|a| a.to_string_lossy().starts_with("--"))
        {
            rfd::MessageDialog::new()
                .set_title("JDR Player")
                .set_description(&e)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn export_one_or_all_cameras() {
        let dir = std::env::temp_dir().join(format!("jdr-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("src.mp4");
        fs::write(&src, vec![7u8; 3 << 20]).unwrap();
        let videos = [Some(src.clone()), None, Some(src)];
        let mut last = 0;
        let one = dir.join("00000719_CH3.mp4");
        assert_eq!(
            export(&videos, &one, 3, |d, t, _| last = d * 100 / t).unwrap(),
            1
        );
        assert_eq!((fs::metadata(&one).unwrap().len(), last), (3 << 20, 100));
        assert!(export(&videos, &dir.join("x.mp4"), 2, |_, _, _| {}).is_err());
        assert_eq!(
            export(&videos, &dir.join("00000720.mp4"), 0, |_, _, _| {}).unwrap(),
            2
        );
        assert!(dir.join("00000720_CH1.mp4").exists() && !dir.join("00000720_CH2.mp4").exists());
        assert_eq!(
            export(&videos, &one, 3, |_, _, _| {}).unwrap_err(),
            "exists"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
