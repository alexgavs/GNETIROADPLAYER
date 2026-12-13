# Recording reader

These observations cover the tested files and installed vendor builds. They are not a complete format specification.

## Why a playable recording may be rejected

The GNET reader checks a 512-byte main header before reading the event directory. It expects little-endian magic 0x4A414E31 and a size of 512 at offset 508. Six affected files had zeros throughout the first 1,024 bytes. The opening check fails before the decoder reaches video. The event header and subsequent media packets were still readable.

The IROAD reader exposes separate time and keyframe seek operations and tracks stream clocks. The tested X10 IVS exports shared the packet layout below. The player implements its own sequential reader and delegates MP4 playback and seeking to libVLC.

## Observed layout

| Offset | Structure |
| --- | --- |
| 0 | Main header, channel and audio settings |
| 512 | Event directory, 1,024 bytes |
| 1,536 | Event header, 512 bytes, including packet count |
| 2,048 | First packet |

Each packet has a 28-byte header. The first two bytes identify the channel. The next two identify the packet type. The low 22 bits at offset 4 contain payload length. The frame rate for video is at offset 8. Eight little-endian 16-bit fields starting at offset 12 encode a Windows SYSTEMTIME timestamp.

The reader walks packet boundaries, checks sizes and channel numbers, and checks the declared packet count when available. VI and VP carry video. Parameter sets distinguish H.264 and HEVC. AD carries shared PCM on the supported recordings. GP supplies fixes and SE contains three signed sensor axes. The reader converts GPS degrees and minutes to decimal degrees and aligns telemetry to video time.

FFmpeg copies video to MP4 without re-encoding and converts PCM audio to AAC. Headerless audio assumes 8 kHz on the tested variant. Missing packet data, different audio formats, variable frame rates and other firmware layouts can prevent recovery. The player makes no repairs to the card.
