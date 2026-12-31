# GeilerClip: design

Approved in conversation on 2026-12-31. Items marked **[call]** are Claude's choices, not the user's.

## Intent
An always-on clipper for a gaming PC that is never noticed while running. Replay buffer, recording, library, player and editor in one small exe that looks like Pulse, Hue and Slate. It fails if it costs frames, eats memory in the tray, or loses a moment.

## Approaches
| Voice and laughter | For | Against |
|---|---|---|
| **Matching recorded phrases, loudness, rhythm (picked by the user)** | No extra files, any language, stays in budget | Misses more, laughs above all |
| Optional AI add-on | More accurate | About 45 MB of files, over the memory limit |

| Structure | For | Against |
|---|---|---|
| **One exe, two processes: tray engine, and a window that ends when closed (picked) [call]** | Closing gives back all window memory; the window can never disturb recording | They must talk through window messages |
| One process | Simpler | Windows never gives back all memory of closed interface parts |

| Video | For | Against |
|---|---|---|
| **Windows' own codecs and the graphics card's encoder (picked) [call]** | Nothing to bundle | Plays only what Windows can decode; needs a hardware encoder |
| Bundled FFmpeg | Plays everything | 20 MB or more |

## What it does
- **Buffer:** 5 to 300 s before, 0 to 30 s after a trigger. Encoded video in memory, nothing on disk until saved.
- **Recording:** beside the buffer, from the same encoded video. Audio-only mode. Screenshots as PNG or WebP.
- **Sound tracks [call]:** 1 mix (what Discord plays), 2 PC, 3 microphone.
- **Triggers:** hotkeys, controller, tray, CS2 kills and deaths, recorded phrase, hype, laughter. Each automatic trigger is off, a marker, or a clip.
- **Library:** search, filters for game, tag, favourite, edits, screenshots; inline rename; cleanup that spares favourites and recordings.
- **Player:** any file Windows can decode, frame steps, speed, sound tracks.
- **Editor:** trim, cut out, shrink to 10 or 25 MB, always as a new file.

## Rules
- Tray, paused: under 10 MB active memory, about 0% CPU, tray in under 40 ms.
- Buffering 1080p60: under 25 MB active memory without the buffer, under 0.3% CPU.
- No network except a listener on 127.0.0.1 for CS2, only while that trigger is on, and uploads to the user's own YouTube channel when asked to (added later).
- Never read a game's memory or put anything into its process.
- A recording survives a crash.

## Not included
Crop, text and drawing in the editor; kills in games other than CS2; an encoder on the processor; telemetry.
