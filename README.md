# GNET / IROAD Player

A dashcam player for Windows, macOS and Linux written in Rust. Open a GNET JDR or IROAD IVS recording directly, review up to three synchronized cameras, and export one MP4 per channel. The player reads source recordings without modifying them.

![Three-camera player with video intentionally left blank](docs/player.png)

## macOS and Linux preview

Extract the archive and open a terminal in the extracted folder. Use macOS on Apple Silicon or Intel, or desktop Linux x86-64 with glibc 2.35 or newer. Install FFmpeg (including libx264 on Linux) and a browser with MP4 playback. Linux uses xdg-open and optionally Zenity for file selection. The macOS binary is ad-hoc signed and has no Apple notarization.

~~~sh
./jdr-player --help
./jdr-player "/path/to/recording.jdr"
./jdr-player --prepare "/path/to/recording.ivs" new-output-folder
~~~

With no arguments the launcher opens a file picker. A recording opens in the default browser from local files. Use Play, double-click a camera for fullscreen, click the chart to seek or use the MP4 links to save channels. Leave the terminal open and press Enter after viewing to delete the temporary session. Forced termination may leave private files in the temporary directory. The --prepare option keeps the output folder including telemetry. Map tiles use the internet.

The portable preview opens one recording at a time. Linux generates H.264 previews for HEVC dashcam streams, which takes extra time and disk space. Use Safari on macOS for HEVC. Standalone MP4 files require browser codec support. Automatic card scanning, playlists and the native VLC interface are Windows features.

## Windows build and run

Use 64-bit Windows with Rust and Cargo. The tested GNU toolchain needs MinGW-w64 including windres. The MSVC build uses the Microsoft linker to embed the manifest.

1. Install 64-bit VLC 3.x in its default location or place its complete runtime, including plugins, in a vlc folder beside the executable. A specific IROAD DASHCAM development runtime is also recognized. Other VLC 4 builds are unsupported.
2. Put ffmpeg.exe on PATH or next to the executable. Allow free space for temporary media.
3. From PowerShell in this directory, run

~~~powershell
cargo test --locked
cargo build --release --locked
.\target\release\jdr-player.exe
~~~

Open a recording, drag a file onto the window or select a drive. While idle, the player checks for newly available removable media every five seconds. Folder discovery searches up to four levels deep with a 20,000-entry limit. A failed drive selection clears the previous playback and telemetry.

For a nonstandard folder, select a drive and click **Browse…**. Windows Explorer opens at the drive root. Select a recording at any depth to load the playlist from its folder. If a manual drive scan finds nothing, the file picker opens automatically. Background scans do not open the picker.

Double-click a camera to enter full screen. Double-click again or press Esc to return. With the player focused, use Space to pause and the arrow keys to jump ten seconds. For paired MP4 exports open the forward camera or the file ending in _CH1.mp4.

Choose English, Hebrew or Russian in the upper right. Some technical diagnostics remain in Russian.

## Route and acceleration

**Map / sensors** opens a synchronized page in your default browser. Click the route or the X/Y/Z chart to seek. Sensor values are raw device units. A missing GPS fix leaves the position unavailable.

![Demo map and three-axis sensor chart](docs/telemetry.png)

Both screenshots use --demo with empty camera panes and synthetic telemetry. Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright). The browser requests map tiles from OpenStreetMap, revealing the viewed area to the tile provider. The local player serves telemetry on loopback. Without internet the chart and recorded route remain available without the background tiles.

## Compatibility and recovery

| Tested sample | Video | Frames per channel |
| --- | --- | --- |
| GNET G-ON3 | HEVC | 1530 / 1530 / 1529 |
| GNET L2 | H.264 | 1452 / 1450 |
| IROAD X10 IVS | HEVC | 1877 / 625 |
| GNET with missing header | HEVC | 1646 / 1646 / 1646 |

The ten exported video streams passed full FFmpeg decoding, frame-count and codec checks. All had an audio track. The local verification script requires the corresponding private fixtures, Python, ffprobe and FFmpeg. No recordings or vendor binaries are included.

[Format notes](docs/format.md) explain how the reader handles missing headers and where recovery stops. This is an independent project. Compatibility depends on the firmware and recording variant.
