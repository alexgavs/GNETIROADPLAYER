# GNET / IROAD Player

A dashcam player for Windows, macOS and Linux written in Rust, with the same native interface on all three. Open a GNET JDR or IROAD IVS recording directly, review up to three synchronized cameras, and export one MP4 per channel. The player reads source recordings without modifying them.

![Three-camera player with video intentionally left blank](docs/player.png)

## Requirements

The player opens the same native window on Windows, macOS and Linux. It needs libVLC 3.x and FFmpeg.

| System | libVLC | FFmpeg |
| --- | --- | --- |
| Windows 10/11 x64 | 64-bit VLC 3.x in its default location, a vlc folder beside the executable, or an installed IROAD DASHCAM | ffmpeg.exe beside the executable or on PATH |
| macOS (Apple Silicon or Intel) | VLC.app in /Applications or ~/Applications (`brew install --cask vlc`) | `brew install ffmpeg` |
| Linux x86-64 | the vlc / libvlc5 package | the ffmpeg package |

The macOS app is ad-hoc signed and has no Apple notarization. On first launch, right-click it and choose Open. To build the app locally run `./macos-app.sh`; it writes target/JDR Player.app (universal, ad-hoc signed).

## Build and run

~~~sh
cargo test --locked
cargo build --release --locked
./target/release/jdr-player            # or "recording.jdr", or --demo
~~~

On Linux the build needs libssl-dev, libxkbcommon-dev and libgtk-3-dev. The Windows GNU toolchain also needs MinGW-w64 windres for the manifest.

Open a recording, drag a file onto the window or select a drive. While idle, the player checks for newly mounted drives every five seconds: drive letters on Windows, /Volumes on macOS, /media and /run/media on Linux. Folder discovery searches up to four levels deep with a 20,000-entry limit. A failed drive selection clears the previous playback and telemetry.

For a nonstandard folder, select a drive and click **Browse…**. The system file dialog opens at the drive root. Select a recording at any depth to load the playlist from its folder. If a manual drive scan finds nothing, the file picker opens automatically. Background scans do not open the picker.

Double-click a camera to enter full screen. Double-click again or press Esc to return. With the player focused, use Space to pause and the arrow keys to jump ten seconds. For paired MP4 exports open the forward camera or the file ending in _CH1.mp4.

Choose English, Hebrew or Russian in the upper right. Some technical diagnostics remain in Russian.

## Route and acceleration

**Map / sensors** opens a second window with the route on OpenStreetMap and the G-sensor X/Y/Z chart, synchronized with playback. Click the route or the chart to seek. Sensor values are raw device units. A missing GPS fix leaves the position unavailable.

![Demo map and three-axis sensor chart](docs/telemetry.png)

Both screenshots use --demo with empty camera panes and synthetic telemetry. Map data © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright). The player downloads map tiles from OpenStreetMap, revealing the viewed area to the tile provider. Without internet the chart and the recorded route remain available without the background tiles.

## Compatibility and recovery

| Tested sample | Video | Frames per channel |
| --- | --- | --- |
| GNET G-ON3 | HEVC | 1530 / 1530 / 1529 |
| GNET L2 | H.264 | 1452 / 1450 |
| IROAD X10 IVS | HEVC | 1877 / 625 |
| GNET with missing header | HEVC | 1646 / 1646 / 1646 |
| GNET with missing header, second file | HEVC | 1636 / 1635 / 1636 |

The ten exported video streams passed full FFmpeg decoding, frame-count and codec checks. All had an audio track. The local verification script requires the corresponding private fixtures, Python, ffprobe and FFmpeg. No recordings or vendor binaries are included.

[Format notes](docs/format.md) explain how the reader handles missing headers and where recovery stops. This is an independent project. Compatibility depends on the firmware and recording variant.
