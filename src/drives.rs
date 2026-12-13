use std::{
    collections::VecDeque,
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
#[derive(Clone)]
pub struct Drive {
    pub path: PathBuf,
    pub removable: bool,
}
#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use windows_sys::Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
        System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE},
    };
    unsafe {
        let mask = GetLogicalDrives();
        (0..26)
            .filter(|i| mask & (1 << i) != 0)
            .filter_map(|i| {
                let root = format!("{}:\\", (b'A' + i) as char);
                let wide: Vec<_> = root.encode_utf16().chain(Some(0)).collect();
                let kind = GetDriveTypeW(wide.as_ptr());
                if [DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_REMOTE].contains(&kind) {
                    Some(Drive {
                        path: PathBuf::from(root),
                        removable: kind == DRIVE_REMOVABLE,
                    })
                } else {
                    None
                }
            })
            .collect()
    }
}
/// Mounted volumes: /Volumes on macOS, the usual automount folders on Linux.
#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    let user = std::env::var("USER").unwrap_or_default();
    let roots = if cfg!(target_os = "macos") {
        vec![PathBuf::from("/Volumes")]
    } else {
        vec![
            PathBuf::from("/media").join(&user),
            PathBuf::from("/run/media").join(&user),
            PathBuf::from("/mnt"),
        ]
    };
    let mut drives: Vec<_> = roots
        .iter()
        .flat_map(|r| fs::read_dir(r).into_iter().flatten().flatten())
        // The macOS system volume appears as a symlink to /.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| Drive {
            path: e.path(),
            removable: true,
        })
        .collect();
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    drives
}
pub struct Scan {
    pub files: Vec<PathBuf>,
    pub limited: bool,
    pub error: Option<String>,
}
pub fn scan(root: &Path) -> Scan {
    let mut result = Scan {
        files: Vec::new(),
        limited: false,
        error: None,
    };
    if let Err(error) = fs::read_dir(root) {
        result.error = Some(error.to_string());
        return result;
    }
    let mut queue = VecDeque::from([(root.to_owned(), 0)]);
    let mut visited = 0;
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut sub = Vec::new();
        for entry in entries.flatten() {
            visited += 1;
            if visited > 20000 {
                result.limited = true;
                break;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let p = entry.path();
            if kind.is_file() && crate::original(&p) && has_packets(&p) {
                result.files.push(p);
            } else if kind.is_dir()
                && depth < 4
                && !entry.file_name().to_string_lossy().starts_with(['.', '$'])
                && !entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case("System Volume Information")
            {
                sub.push(p);
            }
        }
        if result.limited {
            break;
        }
        sub.sort_by_key(|p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            (
                ![
                    "data",
                    "locker",
                    "record",
                    "recordings",
                    "dcim",
                    "normal",
                    "event",
                    "parking",
                    "movie",
                ]
                .contains(&name.as_str()),
                name,
            )
        });
        for p in sub {
            queue.push_back((p, depth + 1));
        }
        // Known card folders have priority over scanning an entire fixed drive.
        if result.files.len() > 10000 {
            result.limited = true;
            break;
        }
    }
    result.files.sort();
    result
}
fn has_packets(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    if file.seek(SeekFrom::Start(2048)).is_err() {
        return false;
    }
    let mut tag = [0u8; 4];
    file.read_exact(&mut tag).is_ok()
        && tag[0].is_ascii_digit()
        && tag[1].is_ascii_digit()
        && [*b"VI", *b"VP", *b"AD", *b"GP", *b"SE"].contains(&[tag[2], tag[3]])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_nested_recordings() {
        let root = std::env::temp_dir().join(format!("jdr-scan-test-{}", std::process::id()));
        fs::create_dir_all(root.join("data/sub")).unwrap();
        let mut packet = vec![0; 2048];
        packet.extend(b"00VI");
        fs::write(root.join("data/a.JDR"), &packet).unwrap();
        fs::write(root.join("data/sub/b.ivs"), &packet).unwrap();
        fs::write(root.join("data/empty.jdr"), []).unwrap();
        fs::write(root.join("data/ignore.txt"), []).unwrap();
        let found = scan(&root);
        assert_eq!(found.files.len(), 2);
        assert!(!found.limited);
        fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod missing_drive_test {
    #[test]
    fn missing_drive_is_an_error() {
        let root = std::env::temp_dir().join(format!("jdr-missing-{}", std::process::id()));
        let result = super::scan(&root);
        assert!(result.error.is_some());
        assert!(result.files.is_empty());
    }
}
