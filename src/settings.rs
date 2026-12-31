//! Everything people can change, in one readable text file. The tray and the window both read it.
use crate::gfx::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Theme { /// Window frame and sidebar.
    pub bg: Color, /// Behind the clips.
    pub panel: Color, pub card: Color, pub hover: Color, pub sel: Color, /// Quiet buttons.
    pub btn: Color, pub text: Color, pub dim: Color, pub line: Color, pub accent: Color, pub light: bool }
impl Theme {
    /// The same theme with another accent, darkened where the background is light.
    pub fn accented(mut self, a: Color, dark: f32) -> Theme { self.accent = if self.light { mix(a, 0xff101418, dark) } else { a }; self }
}
pub const THEMES: &[&str] = &["Slate", "Light", "Black", "Forest", "Plum", "Windows"];
pub const ACCENTS: &[(&str, Color)] = &[("Auto", 0xff5fc9c0), ("Blue", 0xff4aa8ff), ("Green", 0xff35c980), ("Orange", 0xffffa94d), ("Red", 0xfff47d76), ("Pink", 0xfff29bd0), ("Violet", 0xffb49bf5), ("White", 0xffe8ebf0)];
/// Does Windows show apps in light colours? The window keeps this current for the theme that follows it.
pub static LIGHT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub const HEIGHTS: &[(&str, u32)] = &[("As on screen", 0), ("1440p", 1440), ("1080p", 1080), ("720p", 720)];
pub const RATES: &[u32] = &[30, 60, 120];
pub const QUALITIES: &[(&str, f64)] = &[("Small files", 0.055), ("Normal", 0.095), ("High", 0.16)];
pub const BEFORE: &[u32] = &[5, 15, 30, 60, 120, 180, 300];
pub const AFTER: &[u32] = &[0, 2, 5, 10, 15, 30];
pub const DAYS: &[u32] = &[0, 7, 14, 30, 90];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, Default)]
pub struct Key { pub vk: u16, pub ctrl: bool, pub shift: bool, pub alt: bool }
const KEYS: &[(&str, u16)] = &[("Enter", 13), ("Tab", 9), ("Pause", 19), ("Escape", 27), ("Space", 32), ("Backspace", 8), ("Delete", 46), ("Insert", 45), ("Left", 37), ("Up", 38), ("Right", 39), ("Down", 40), ("Home", 36), ("End", 35), ("PageUp", 33), ("PageDown", 34), ("Print", 44), ("Scroll", 145), ("Plus", 187), ("Minus", 189), ("Comma", 188), ("Period", 190), ("Num*", 106), ("Num+", 107), ("Num-", 109), ("Num,", 110), ("Num/", 111)];
impl Key {
    pub fn parse(s: &str) -> Option<Key> {
        let mut k = Key::default();
        for p in s.split('+').filter(|p| !p.is_empty()) { match p { "Ctrl" => k.ctrl = true, "Shift" => k.shift = true, "Alt" => k.alt = true, p => k.vk = KEYS.iter().find(|x| x.0 == p).map(|x| x.1)
            .or_else(|| p.strip_prefix("Num").and_then(|n| n.parse::<u16>().ok()).filter(|n| *n < 10).map(|n| 96 + n))
            .or_else(|| p.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)).map(|n| 111 + n))
            .or_else(|| (p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric()).then(|| p.as_bytes()[0].to_ascii_uppercase() as u16))? } }
        (k.vk != 0).then_some(k)
    }
}
impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (on, s) in [(self.ctrl, "Ctrl+"), (self.shift, "Shift+"), (self.alt, "Alt+")] { if on { f.write_str(s)? } }
        match self.vk { v @ 112..=135 => write!(f, "F{}", v - 111), v @ 96..=105 => write!(f, "Num{}", v - 96), v if KEYS.iter().any(|k| k.1 == v) => f.write_str(KEYS.iter().find(|k| k.1 == v).unwrap().0), v @ (48..=57 | 65..=90) => write!(f, "{}", v as u8 as char), v => write!(f, "?{v}") }
    }
}
/// What a key or a controller can do anywhere in Windows.
pub const DEEDS: &[(&str, &str)] = &[("clip", "Save a clip"), ("record", "Start or stop recording"), ("shot", "Take a screenshot"), ("mark", "Set a marker")];
/// What can trigger by itself, and its name in a file.
pub const TRIGGERS: &[(&str, &str, &str)] = &[("kill", "Kill in Counter-Strike 2", "CS2 reports this itself, nothing touches the game"), ("death", "Death in Counter-Strike 2", "From the same report"), ("voice", "Your phrase", "Say what you recorded below"), ("hype", "Hype", "Much louder than you usually are"), ("laugh", "Laughter", "Goes by rhythm, so it misses quiet laughs")];
pub const REACTIONS: &[&str] = &["Off", "Marker", "Clip"];
pub const BUTTONS: &[(&str, u16)] = &[("Up", 1), ("Down", 2), ("Left", 4), ("Right", 8), ("Menu", 0x10), ("View", 0x20), ("LS", 0x40), ("RS", 0x80), ("LB", 0x100), ("RB", 0x200), ("A", 0x1000), ("B", 0x2000), ("X", 0x4000), ("Y", 0x8000)];
pub fn pad_name(m: u16) -> String { BUTTONS.iter().filter(|b| m & b.1 != 0).map(|b| b.0).collect::<Vec<_>>().join("+") }

/// Settings, thumbnails, recorded phrases.
pub fn folder() -> std::path::PathBuf { std::env::var_os("GEILERCLIP_DATA").map(Into::into).unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("GeilerClip")) }

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: usize, pub accent: usize, /// Interface size in percent.
    pub zoom: u32, /// x, y, w, h, maximised
    pub window: [i32; 5],
    /// Windows' name of the screen; empty for the main one.
    pub display: String, pub height: u32, pub fps: u32, pub quality: usize, pub before: u32, pub after: u32,
    /// Fill the buffer as soon as the tray starts.
    pub buffer: bool, pub video: bool, pub pc: bool, pub mic: bool, /// Windows' id of the microphone; empty for the usual one.
    pub mic_id: String, pub webp: bool, pub sound: bool,
    pub keys: [Option<Key>; 4], pub pads: [u16; 4], /// 0 off, 1 marker, 2 clip
    pub triggers: [u8; 5],
    /// Empty: "GeilerClip" in the user's videos.
    pub folder: String, /// Days until clips are cleaned up; 0 never.
    pub days: u32, pub volume: u32,
    /// Programs that are recorded louder or quieter: file name, what people call it, percent.
    pub apps: Vec<(String, String, u32)>,
}
impl Default for Settings {
    fn default() -> Self { Settings { theme: 0, accent: 0, zoom: 100, window: [i32::MIN, 0, 1240, 780, 0], display: String::new(), height: 1080, fps: 60, quality: 1, before: 30, after: 5, buffer: true, video: true, pc: true, mic: true, mic_id: String::new(), webp: false, sound: true,
        keys: ["F9", "Alt+F7", "Alt+F8", "Alt+F6"].map(Key::parse), pads: [0; 4], triggers: [0; 5], folder: String::new(), days: 0, volume: 100, apps: vec![] } }
}
macro_rules! flags { ($m:ident) => { $m!(buffer, video, pc, mic, webp, sound) } }
impl Settings {
    fn file() -> std::path::PathBuf { folder().join("settings.txt") }
    pub fn load() -> Settings { std::fs::read_to_string(Self::file()).map(|s| Self::read(&s)).unwrap_or_default() }
    /// Unknown or damaged lines keep their default.
    pub fn read(s: &str) -> Settings {
        let mut c = Settings::default();
        for (k, v) in s.trim_start_matches('\u{feff}').lines().filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())) {
            macro_rules! set { ($($f:ident),*) => { match k { $(stringify!($f) => c.$f = v == "yes",)* _ => {} } } }
            flags!(set);
            let num = |lo: u32, hi: u32, old: u32| v.parse::<u32>().map_or(old, |v| v.clamp(lo, hi));
            match k {
                "theme" => c.theme = THEMES.iter().position(|t| *t == v).unwrap_or(c.theme), "accent" => c.accent = ACCENTS.iter().position(|t| t.0 == v).unwrap_or(c.accent),
                "quality" => c.quality = QUALITIES.iter().position(|t| t.0 == v).unwrap_or(c.quality),
                "zoom" => c.zoom = num(70, 200, c.zoom), "display" => c.display = v.into(), "mic_id" => c.mic_id = v.into(), "folder" => c.folder = v.into(),
                "height" => c.height = HEIGHTS.iter().map(|h| h.1).find(|h| Ok(*h) == v.parse()).unwrap_or(c.height), "fps" => c.fps = num(10, 240, c.fps),
                "before" => c.before = num(5, 300, c.before), "after" => c.after = num(0, 30, c.after), "days" => c.days = num(0, 3650, c.days), "volume" => c.volume = num(0, 100, c.volume),
                "window" => { let n: Vec<i32> = v.split(' ').filter_map(|x| x.parse().ok()).collect(); if let Ok(n) = <[i32; 5]>::try_from(n) { if n[2] >= 400 && n[3] >= 300 { c.window = n } } }
                _ => {
                    if let Some(a) = k.strip_prefix("app.").filter(|a| !a.is_empty()) { let (n, name) = v.split_once(' ').unwrap_or((v, a)); if let Ok(n) = n.parse() { c.app(a, name, n) } }
                    let deed = |n: &str| DEEDS.iter().position(|d| d.0 == n);
                    if let Some(i) = k.strip_prefix("key.").and_then(deed) { if v == "none" { c.keys[i] = None } else if let Some(k) = Key::parse(v) { c.keys[i] = Some(k) } }
                    if let Some(i) = k.strip_prefix("pad.").and_then(deed) { c.pads[i] = v.split('+').filter_map(|b| BUTTONS.iter().find(|x| x.0 == b)).fold(0, |a, b| a | b.1) }
                    if let Some(i) = k.strip_prefix("on.").and_then(|n| TRIGGERS.iter().position(|t| t.0 == n)) { if let Some(r) = REACTIONS.iter().position(|r| *r == v) { c.triggers[i] = r as u8 } }
                }
            }
        }
        c
    }
    pub fn write(&self) -> String {
        let mut v: Vec<(String, String)> = vec![("theme".into(), THEMES[self.theme].into()), ("accent".into(), ACCENTS[self.accent].0.into()), ("zoom".into(), self.zoom.to_string()), ("window".into(), self.window.map(|v| v.to_string()).join(" ")), ("display".into(), self.display.clone()), ("height".into(), self.height.to_string()), ("fps".into(), self.fps.to_string()), ("quality".into(), QUALITIES[self.quality].0.into()), ("before".into(), self.before.to_string()), ("after".into(), self.after.to_string()), ("mic_id".into(), self.mic_id.clone()), ("folder".into(), self.folder.clone()), ("days".into(), self.days.to_string()), ("volume".into(), self.volume.to_string())];
        macro_rules! all { ($($f:ident),*) => { $(v.push((stringify!($f).into(), if self.$f { "yes" } else { "no" }.into()));)* } }
        flags!(all);
        for (i, d) in DEEDS.iter().enumerate() { v.push((format!("key.{}", d.0), self.keys[i].map_or("none".into(), |k| k.to_string()))); v.push((format!("pad.{}", d.0), pad_name(self.pads[i]))) }
        for (i, t) in TRIGGERS.iter().enumerate() { v.push((format!("on.{}", t.0), REACTIONS[self.triggers[i] as usize].into())) }
        for (a, n, p) in &self.apps { v.push((format!("app.{a}"), format!("{p} {n}"))) }
        std::iter::once("# GeilerClip settings. Delete a line to get its default back.\n".to_string()).chain(v.into_iter().map(|(k, v)| format!("{k} = {v}\n"))).collect()
    }
    /// Writes to a side file first, so a crash can't leave half a file.
    pub fn save(&self) {
        let (f, t) = (Self::file(), folder().join("settings.tmp"));
        let _ = std::fs::create_dir_all(folder());
        if std::fs::write(&t, self.write()).is_ok() { let _ = std::fs::rename(&t, &f); }
    }
    pub fn bitrate(&self, w: u32, h: u32) -> u32 { ((w * h) as f64 * (self.fps as f64 / 60.0).powf(0.7) * 60.0 * QUALITIES[self.quality].1).clamp(1e6, 1e8) as u32 }
    /// Sets how loud a program is recorded; 100 is as it is and needs no entry.
    pub fn app(&mut self, app: &str, name: &str, percent: u32) {
        let p = percent.min(200);
        match self.apps.iter().position(|a| a.0 == app) { Some(i) if p == 100 => { self.apps.remove(i); } Some(i) => self.apps[i].2 = p, None if p != 100 => self.apps.push((app.into(), name.into(), p)), _ => {} }
    }
    pub fn volumes(&self) -> Vec<(String, u32)> { self.apps.iter().map(|a| (a.0.clone(), a.2)).collect() }
    /// Settings the capture has to restart for.
    pub fn capture(&self) -> impl PartialEq + use<> { (self.display.clone(), self.height, self.fps, self.quality, self.video, (self.pc, self.mic, self.mic_id.clone())) }
    pub fn colors(&self) -> Theme {
        let theme = if self.theme == 5 { LIGHT.load(std::sync::atomic::Ordering::Relaxed) as usize } else { self.theme };
        let (bg, panel, card, hover, sel, text, dim, line, light) = match theme {
            1 => (0xffe6e9ee, 0xfff4f6f9, 0xffffffff, 0xffe3e8ef, 0xffcfdcee, 0xff1b2029, 0xff566070, 0xffd3d9e2, true),
            2 => (0xff000000, 0xff0c0d0f, 0xff191b1f, 0xff212429, 0xff30353d, 0xfff2f4f7, 0xffa3aab5, 0xff2c3036, false),
            3 => (0xff1e2522, 0xff262f2b, 0xff313c37, 0xff394640, 0xff47564f, 0xffeef5f0, 0xffafc2b7, 0xff43524b, false),
            4 => (0xff26202b, 0xff302936, 0xff3d3444, 0xff473d50, 0xff564a61, 0xfff6f0f9, 0xffc3b2cd, 0xff54495e, false),
            _ => (0xff232831, 0xff2c323d, 0xff363d4a, 0xff3b4352, 0xff4a5466, 0xfff0f2f6, 0xffbec6d2, 0xff454e5e, false),
        };
        // "Auto" suits each theme.
        let a = match (self.accent, theme) { (0, 3) => 0xff8fd18b, (0, 4) => 0xffc3a6fa, _ => ACCENTS[self.accent].1 };
        Theme { bg, panel, card, hover, sel, btn: if light { 0xffdce1e9 } else { sel }, text, dim, line, light, accent: a }.accented(a, if self.accent == 7 { 0.75 } else { 0.38 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut s = Settings { theme: 2, accent: 5, zoom: 125, fps: 120, before: 60, webp: true, video: false, display: r"\\.\DISPLAY2".into(), folder: r"D:\Clips = best".into(), window: [-5, 6, 700, 800, 1], ..Default::default() };
        s.keys[0] = None; s.keys[1] = Key::parse("Ctrl+Shift+Num5"); s.pads[2] = 0x220; s.triggers = [2, 1, 2, 0, 1];
        s.app("discord", "Discord = Chat", 40); s.app("my game 1.2", "My Game", 999); s.app("spotify", "Spotify", 0); s.app("spotify", "Spotify", 100);
        assert_eq!(s.volumes(), [("discord".to_string(), 40), ("my game 1.2".to_string(), 200)]);
        assert_eq!(Settings::read(&s.write()), s);
        assert_eq!(Settings::read("theme = nope\nzoom=NaN\nwindow = 1 2\nkey.clip = Quatsch\non.kill = maybe\nheight = 7\n===\n"), Settings::default());
        for k in ["F9", "Ctrl+Alt+Print", "Shift+A", "Num0", "Alt+F7"] { assert_eq!(Key::parse(k).unwrap().to_string(), k) }
    }
}
