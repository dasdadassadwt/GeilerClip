# GeilerClip Implementation Plan

**Goal:** the clipper described in the spec, in three usable stages.
**Architecture:** `geilerclip --tray` is the engine; `geilerclip` opens a window process that ends when closed. Files without Windows calls (marked *) are the part Linux and macOS can reuse.
**Tech Stack:** Rust, `windows` 0.62 only.
**Spec:** docs/superpowers/specs/2026-12-31-geilerclip-design.md

## Files
| File | Job |
|---|---|
| `mp4.rs`* | Write and read MP4, markers and game name included |
| `ring.rs`* | Segments that start at a keyframe; what a clip takes from them |
| `voice.rs`* | Phrase matching, hype, laughter |
| `webp.rs`* | Lossless WebP |
| `settings.rs`* | Settings file, theme |
| `library.rs`* | Items, filters, favourites and tags, cleanup |
| `video.rs` | Graphics device, screen capture, encoder |
| `audio.rs` | PC and microphone sound, AAC |
| `engine.rs` | Tray, hotkeys, controller, CS2, saving |
| `export.rs` | Trim, cut, shrink |
| `player.rs` | Playback |
| `app.rs`, `view.rs`, `win.rs` | Window, in Pulse's style |
| `gfx.rs`, `edit.rs`, `build.rs` | From Pulse |

## Stages
1. Capture and tray: mp4, ring, video, audio, engine. Proof: a saved clip that ffprobe accepts, with three sound tracks.
2. Library and player.
3. Editor and smart triggers.
Each stage ends with `cargo test` and a measurement against the budgets.

## Review focus (each gets a test)
1. A still screen: no new pictures for minutes, yet clips need a start and the right length.
2. A trigger right after start, with less buffered than asked for.
3. Silence on the PC: sound must stay in step with the picture.
4. A crash while recording: the file must be playable at the next start.
5. A damaged or foreign file in the library folder must not break the list.
