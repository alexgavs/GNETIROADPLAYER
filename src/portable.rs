use crate::{
    media::{self, Result},
    telemetry,
};
use std::{
    env, fs, io,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

struct Session(PathBuf);
impl Drop for Session {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("Could not remove {}: {e}", self.0.display());
        }
    }
}
fn choose() -> Result<Option<PathBuf>> {
    let mut cmd = if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        c.args([
            "-e",
            "POSIX path of (choose file with prompt \"Open dashcam recording\")",
        ]);
        c
    } else {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--title=JDR Player"]);
        c
    };
    let out = cmd
        .output()
        .map_err(|e| format!("File picker: {e}. Pass the recording path on the command line."))?;
    if !out.status.success() {
        if out.status.code() == Some(1)
            && (out.stderr.is_empty() || String::from_utf8_lossy(&out.stderr).contains("-128"))
        {
            return Ok(None);
        }
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let path = String::from_utf8(out.stdout).map_err(|e| e.to_string())?;
    Ok(Some(PathBuf::from(path.trim_end_matches(['\r', '\n']))))
}

fn page(dir: &Path, source: &Path, ffmpeg: &Path) -> Result<()> {
    let mut channels = Vec::new();
    let mut data = telemetry::Telemetry::default();
    if source
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("mp4"))
    {
        fs::copy(source, dir.join("CH1.mp4")).map_err(|e| e.to_string())?;
        channels.push("[1,0,false]".to_owned());
    } else {
        let r = media::prepare(source, dir, ffmpeg)?;
        println!("{}", r.description);
        data = r.telemetry;
        for (i, video) in r.videos.iter().enumerate() {
            let Some(path) = video else { continue };
            let ch = i + 1;
            // Linux browsers frequently lack HEVC. Keep the original MP4 for download.
            let proxy =
                cfg!(target_os = "linux") && r.description.contains(&format!("CH{ch}   HEVC"));
            if proxy {
                println!("Preparing H.264 preview for camera {ch}...");
                let status = Command::new(ffmpeg)
                    .args(["-nostdin", "-v", "error", "-n", "-i"])
                    .arg(path)
                    .args([
                        "-vf",
                        "scale=w='min(1280,iw)':h=-2",
                        "-c:v",
                        "libx264",
                        "-pix_fmt",
                        "yuv420p",
                        "-preset",
                        "veryfast",
                        "-c:a",
                        "copy",
                    ])
                    .arg(dir.join(format!("preview{ch}.mp4")))
                    .status()
                    .map_err(|e| e.to_string())?;
                if !status.success() {
                    return Err("Preview failed. FFmpeg with libx264 is required.".into());
                }
            }
            channels.push(format!("[{ch},{},{proxy}]", r.offsets[i]));
        }
    }
    let setup = format!(
        "<script>window.localRecording={{channels:[{}],gps:[{}],sensor:[{}]}};</script>",
        channels.join(","),
        telemetry::arrays(&data.gps),
        telemetry::arrays(&data.sensor)
    );
    let html = include_str!("map.html")
        .trim_end()
        .trim_end_matches("</html>")
        .replacen("<header>", &format!("{setup}<header>"), 1)
        + include_str!("portable.html")
        + "</html>";
    fs::write(dir.join("player.html"), html).map_err(|e| e.to_string())
}

pub fn run() -> Result<()> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--help") {
        println!(
            "jdr-player [recording.jdr|ivs|run|mp4]\njdr-player --prepare recording new-directory"
        );
        return Ok(());
    }
    let export = args.first().is_some_and(|a| a == "--prepare");
    let source = match args.as_slice() {
        [_, src, _] if export => PathBuf::from(src),
        [src] if !export => PathBuf::from(src),
        [] => match choose()? {
            Some(p) => p,
            None => return Ok(()),
        },
        _ => return Err("See --help for usage".into()),
    };
    if !source.is_file() {
        return Err("Recording not found".into());
    }
    let dir = if export {
        PathBuf::from(&args[2])
    } else {
        env::temp_dir().join(format!(
            "jdr-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    };
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    let _session = (!export).then(|| Session(dir.clone()));
    let ffmpeg = if cfg!(target_os = "macos") && Path::new("/opt/homebrew/bin/ffmpeg").exists() {
        Path::new("/opt/homebrew/bin/ffmpeg")
    } else {
        Path::new("ffmpeg")
    };
    page(&dir, &source, ffmpeg)?;
    let file = dir.join("player.html");
    println!("{}", file.display());
    if !export {
        let opener = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        if !Command::new(opener)
            .arg(&file)
            .status()
            .is_ok_and(|s| s.success())
        {
            eprintln!("Open the file above in your browser.");
        }
        println!("Keep this terminal open during playback. Press Enter to remove temporary files and exit.");
        io::stdin()
            .read_line(&mut String::new())
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
