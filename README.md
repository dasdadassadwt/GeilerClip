# GeilerClip

Keeps the last seconds of your screen in memory and saves them when you press a key. Also records, takes screenshots, plays videos and cuts them. One small exe for Windows 10 and 11, no installation, no account. It only goes online when you upload a clip to your own YouTube channel.

## Use

Start `geilerclip.exe`. The window can be closed; the tray icon keeps working. Right-click it for everything important, or to quit.

| Keys | What happens |
|---|---|
| F9 | Saves the last 30 seconds and the 5 after |
| Alt+F7 | Starts or stops a recording, beside the buffer |
| Alt+F8 | Screenshot |
| Alt+F6 | Sets a marker in the clip or recording |

All of them can be changed in the settings, and controller buttons can be added. Clips are in `Videos\GeilerClip`.

**Player:** Space plays, `,` and `.` step through single pictures, `+` and `-` change the speed, F is full screen. Drop any video or picture onto the window, or switch on "Open with GeilerClip" in the settings.

**Cutting:** I and O set start and end, S splits, X removes a part, Ctrl+S saves. The original always stays. Fast cuts begin at a complete picture, up to one second early; "Exact cut" encodes again.

**Sharing:** "Copy" puts the file on the clipboard, ready for Ctrl+V in Discord. "10 MB" and "25 MB" shrink it to fit first.

**Uploading:** the cloud on a clip puts it on your YouTube channel as unlisted and copies the link. The first time, your browser asks you to sign in. The cloud of an uploaded clip copies its link again. Keep the window open until it is done. Everyone with the link can watch; delete videos in YouTube Studio.

**By itself:** kills and deaths in Counter-Strike 2 (reported by the game itself), your own spoken phrase, sudden loudness and laughter can set markers or save clips. Everything is worked out on this PC.

**App volumes:** the settings list every app that has sound. Each can be recorded from 0 to 200%, for example the game at 100% and Discord at 40%. What you hear stays the same, and changes count at once.

## Good to know

- Needs a graphics card with an H.264 encoder: Nvidia, AMD or Intel, about 2013 or newer.
- Protected video such as Netflix stays black. That is up to Windows.
- The phrase is matched by sound, not understood. Laughter goes by rhythm and misses quiet laughs.
- Kills and deaths are only known from CS2.
- App volumes need Windows 10 2004 or newer. While any app differs from 100%, Windows' own sounds are not recorded, and a launcher is left out while its game has another volume. Browser tabs share one volume.
- Settings are in `%LOCALAPPDATA%\GeilerClip`. Problems are written to `log.txt` there.

## Build

Uploading needs your own free keys: create a desktop client for the YouTube Data API v3 in the Google Cloud console and save its JSON file as `youtube.json` next to `Cargo.toml`. Without it everything else works.

`cargo build --release` gives `target/release/geilerclip.exe`. Tests: `sh tools/build.sh test`. The other files in `tools` measure and drive a test copy; they need `GEILERCLIP_DATA` set to a folder of its own, so your real settings stay untouched.
