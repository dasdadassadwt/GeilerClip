//! The part that stays: tray, keys, capture and saving. It draws nothing itself.
use crate::{audio, cs2, library, mp4::{self, Head, Meta}, ring::*, settings::*, video::{self, now}, voice};
use std::{cell::RefCell, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed}, mpsc::{channel, Sender}, Arc, Mutex}, thread::JoinHandle, time::Duration};
use windows::{core::*, Win32::{Foundation::*, Media::{Audio::*, MediaFoundation::*}, Storage::FileSystem::*, System::{Com::*, LibraryLoader::*, SystemInformation::GetLocalTime, Threading::*}, UI::{Input::{KeyboardAndMouse::*, XboxController::*}, Shell::*, WindowsAndMessaging::*}}};

/// Asks for something: a position in `DEEDS`, or one of these.
pub const CMD: u32 = WM_APP + 1;
pub const BUFFER: usize = 10;
pub const RELOAD: usize = 11;
pub const QUIT: usize = 12;
/// Lets go of all keys while the window waits for a new one.
pub const HUSH: usize = 13;
/// Answers at once with what `Ask` names.
pub const ASK: u32 = WM_APP + 2;
pub const STATE: usize = 0;
pub const HELD: usize = 1;
pub const RECORDED: usize = 2;
pub const BYTES: usize = 3;
pub const KEYS: usize = 4;
const TRAY: u32 = WM_APP + 3;
const DONE: u32 = WM_APP + 4;
const AUTO: u32 = WM_APP + 5;
const FAILED: u32 = WM_APP + 6;
/// Sent to the window: 0 something changed, 1 a file was saved, 2 it wasn't.
pub const NEWS: u32 = WM_APP + 10;
pub const CLASS: PCWSTR = w!("GeilerClipEngine");
pub const WINDOW: PCWSTR = w!("GeilerClipWindow");
/// Bits of `STATE`; the reason of a failure is above them.
pub const ON: usize = 1;
pub const REC: usize = 2;
pub const LOST: usize = 4;
pub const FAILS: &[&str] = &["", "This graphics card offers no H.264 encoder", "Windows doesn't let the screen be captured right now", "The sound could not be recorded", "The recording could not be written. Is the disk full?"];

const FIRE: usize = 1;
const PADS: usize = 2;
const TRIM: usize = 3;
const CLEAN: usize = 4;
const HUSHED: usize = 5;

/// What the capture threads and the tray share.
pub type Picture = (u32, u32, Vec<u32>);
pub struct Shared { /// Programs with a volume of their own. Changes count at once.
    pub apps: Mutex<Vec<(String, u32)>>, pub zero: i64, pub stop: Arc<AtomicBool>, pub ring: Mutex<Ring>, /// Pictures first, then sound.
    pub heads: Mutex<[Option<Head>; 4]>, pub shot: Mutex<Option<Sender<Option<Picture>>>>, pub lost: AtomicBool, /// Pictures that were left out because the card was busy.
    pub late: AtomicU32, /// Sound is complete up to here.
    pub sound: AtomicI64 }
impl Shared {
    pub fn new(set: &Settings) -> Arc<Shared> { Arc::new(Shared { apps: Mutex::new(set.volumes()), zero: now(), stop: Default::default(), ring: Mutex::new(Ring::new((set.before + set.after + 3) as i64 * SEC, set.video)), heads: Default::default(), shot: Default::default(), lost: Default::default(), late: Default::default(), sound: AtomicI64::new(0) }) }
    pub fn heads(&self) -> Vec<Head> { self.heads.lock().unwrap().iter().flatten().cloned().collect() }
}
/// Starts picture and sound. `fail` hears which part gave up, `heard` what the microphone set off.
pub fn capture(set: &Settings, sh: &Arc<Shared>, fail: impl Fn(usize) + Send + Clone + 'static, heard: impl Fn(usize) + Send + 'static) -> Vec<JoinHandle<()>> {
    // Costs memory, so only once something is captured.
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| unsafe { let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE); });
    let mut v = vec![];
    let small = |n: &str| std::thread::Builder::new().name(n.into()).stack_size(256 << 10);
    if set.video {
        let (s, h, f) = (set.clone(), sh.clone(), fail.clone());
        v.extend(small("picture").spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if let Err(e) = video::run(&s, &h) { log(&format!("picture: {e}")); f(if e.code() == MF_E_TOPO_CODEC_NOT_FOUND { 1 } else { 2 }) }
        }));
    }
    let (s, h) = (set.clone(), sh.clone());
    v.extend(small("sound").spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let want = |i: usize| s.triggers[i] > 0;
        let mut l = voice::Listener::new(if want(voice::PHRASE) { voice::Phrase::load() } else { None }, want(voice::HYPE), want(voice::LAUGH));
        if let Err(e) = audio::run(&s, &h, &mut |pcm, _| if !l.idle() { l.feed(pcm, &mut |t| heard(t)) }) { log(&format!("sound: {e}")); fail(3) }
    }));
    v
}
pub fn log(s: &str) { use std::io::Write; let _ = std::fs::create_dir_all(folder()); if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(folder().join("log.txt")) { let _ = writeln!(f, "{} {s}", stamp()); } }
pub fn stamp() -> String { let t = unsafe { GetLocalTime() }; format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond) }

struct Recording { start: i64, thread: JoinHandle<()> }
struct Pending { from: i64, to: i64, game: String }
struct Engine { set: Settings, sh: Option<Arc<Shared>>, threads: Vec<JoinHandle<()>>, buffer: bool, rec: Option<Recording>, pending: Option<Pending>, fail: usize, keys: usize, pad: u16, cs2: Option<Arc<AtomicBool>>, taskbar: u32, phrase: Option<std::time::SystemTime> }
thread_local!(static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) });
fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> { ENGINE.with(|e| e.try_borrow_mut().ok().and_then(|mut e| e.as_mut().map(f))) }
unsafe fn post(h: isize, m: u32, w: usize, l: isize) { let _ = PostMessageW(Some(HWND(h as _)), m, WPARAM(w), LPARAM(l)); }
unsafe fn news(what: usize) { if let Ok(w) = FindWindowW(WINDOW, None) { let _ = PostMessageW(Some(w), NEWS, WPARAM(what), LPARAM(0)); } }

/// The program in front, as people call it.
unsafe fn front() -> String {
    let h = GetForegroundWindow();
    let mut pid = 0;
    GetWindowThreadProcessId(h, Some(&mut pid));
    let Some(path) = path_of(pid) else { return "Desktop".into() };
    let stem = path.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned());
    if ["explorer", "geilerclip", "searchhost", "shellexperiencehost", "startmenuexperiencehost", "lockapp"].contains(&stem.to_lowercase().as_str()) { return "Desktop".into() }
    called(h, &path, stem)
}
pub fn path_of(pid: u32) -> Option<PathBuf> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        r.is_ok().then(|| String::from_utf16_lossy(&b[..n as usize]).into())
    }
}
/// The name of any running program.
pub fn app_name(pid: u32, path: &Path) -> String {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL { let f = &mut *(l.0 as *mut (u32, HWND)); let mut p = 0; GetWindowThreadProcessId(h, Some(&mut p)); if p == f.0 && IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 { f.1 = h; return false.into() } true.into() }
    let mut f = (pid, HWND::default());
    unsafe { let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut _ as isize)); called(f.1, path, path.file_stem().map_or(String::new(), |s| s.to_string_lossy().into_owned())) }
}
/// What people call a program, usable as a file name.
unsafe fn called(h: HWND, path: &Path, stem: String) -> String {
    // Engines leave their own name there, or nothing; then the window's title says more.
    let told = describe(&path.to_string_lossy()).filter(|s| !s.is_empty() && !["unrealgame", "bootstrappackagedgame", "unity playback engine", "launcher"].contains(&s.to_lowercase().as_str()) && !["java", "javaw"].contains(&stem.to_lowercase().as_str()));
    let title = || { let mut b = [0u16; 200]; let n = GetWindowTextW(h, &mut b); plain(&String::from_utf16_lossy(&b[..n as usize])) };
    let s = match stem.to_lowercase().as_str() { "cs2" => "Counter-Strike 2".into(), _ => told.unwrap_or_else(|| Some(title()).filter(|t| !t.is_empty()).unwrap_or(stem)) };
    let s: String = s.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) || ['\u{ae}', '\u{2122}'].contains(&c) { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(60).collect::<String>().trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() { "Desktop".into() } else { s }
}
/// "Minecraft* 1.21 - Multiplayer" is Minecraft.
fn plain(title: &str) -> String {
    let s = title.split(" - ").next().unwrap_or("").replace('*', "");
    let mut w: Vec<&str> = s.split_whitespace().collect();
    while w.len() > 1 && w.last().is_some_and(|x| x.starts_with(|c: char| c.is_ascii_digit()) && x.contains('.')) { w.pop(); }
    w.join(" ")
}
unsafe fn describe(path: &str) -> Option<String> {
    let p = HSTRING::from(path);
    let n = GetFileVersionInfoSizeW(&p, None);
    if n == 0 { return None }
    let mut b = vec![0u8; n as usize];
    GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
    let ask = |k: &str| { let (mut q, mut n) = (std::ptr::null_mut(), 0); (VerQueryValueW(b.as_ptr() as _, &HSTRING::from(k), &mut q, &mut n).as_bool() && n > 0).then_some((q, n)) };
    let (t, _) = ask(r"\VarFileInfo\Translation")?;
    let (l, c) = ((t as *const u16).read_unaligned(), (t as *const u16).add(1).read_unaligned());
    let (s, n) = ask(&format!(r"\StringFileInfo\{l:04x}{c:04x}\FileDescription"))?;
    Some(String::from_utf16_lossy(std::slice::from_raw_parts(s as *const u16, n as usize)).trim_matches(['\0', ' ']).to_string())
}
/// A name in the clip folder that is free.
pub fn free(dir: &Path, stem: &str, ext: &str) -> PathBuf { (1..).map(|i| dir.join(if i == 1 { format!("{stem}.{ext}") } else { format!("{stem} ({i}).{ext}") })).find(|p| !p.exists() && !mp4::part(p).exists()).unwrap() }

/// Two short notes, made here so no file is needed.
fn chime(ok: bool) {
    static WAV: [std::sync::OnceLock<Vec<u8>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let w = WAV[ok as usize].get_or_init(|| {
        let n = 22050 * 24 / 100;
        let pcm: Vec<u8> = (0..n).flat_map(|i| { let t = i as f32 / 22050.0; let (f, u) = if t < 0.09 { (if ok { 660.0 } else { 330.0 }, t) } else { (if ok { 990.0 } else { 220.0 }, t - 0.09) }; (((t * f * std::f32::consts::TAU).sin() * (-u * 22.0f32).exp() * (u * 400.0).min(1.0) * 5000.0) as i16).to_le_bytes() }).collect();
        let mut v = b"RIFF".to_vec(); v.extend((36 + pcm.len() as u32).to_le_bytes()); v.extend(b"WAVEfmt "); v.extend(16u32.to_le_bytes());
        for x in [1u16, 1] { v.extend(x.to_le_bytes()) } for x in [22050u32, 44100] { v.extend(x.to_le_bytes()) } for x in [2u16, 16] { v.extend(x.to_le_bytes()) }
        v.extend(b"data"); v.extend((pcm.len() as u32).to_le_bytes()); v.extend(pcm); v
    });
    unsafe { let _ = PlaySoundW(PCWSTR(w.as_ptr() as _), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT); }
}

impl Engine {
    unsafe fn start(&mut self, h: HWND) {
        if self.sh.is_some() { return }
        self.fail = 0;
        let sh = Shared::new(&self.set);
        let w = h.0 as isize;
        let z = sh.zero;
        self.threads = capture(&self.set, &sh, move |n| post(w, FAILED, n, 0), move |t| post(w, AUTO, t, (now() - z) as isize));
        self.sh = Some(sh);
        SetTimer(Some(h), TRIM, 4000, None);
    }
    fn stop(&mut self) {
        let Some(sh) = self.sh.take() else { return };
        { let mut r = sh.ring.lock().unwrap(); r.split(); r.sink = None; }
        sh.stop.store(true, Relaxed);
        for t in self.threads.drain(..) { let _ = t.join(); }
        if let Some(r) = self.rec.take() { let _ = r.thread.join(); }
    }
    /// Runs the capture exactly while something needs it.
    unsafe fn tidy(&mut self, h: HWND) {
        if self.buffer || self.rec.is_some() { self.start(h) } else if self.pending.is_none() { self.stop(); SetTimer(Some(h), TRIM, 500, None); }
        self.icon(h, NIM_MODIFY);
        news(0);
    }
    fn at(&self) -> i64 { self.sh.as_ref().map_or(0, |s| now() - s.zero) }
    /// `why`: what set it off by itself.
    unsafe fn clip(&mut self, h: HWND) {
        let Some(_) = &self.sh else { self.note(h, "Nothing to save", "The replay buffer is paused."); return };
        let t = self.at();
        let (from, to) = (t - self.set.before as i64 * SEC, t + self.set.after as i64 * SEC);
        match &mut self.pending {
            // Another moment while the last one still runs: one longer clip.
            Some(p) if to - p.from <= (self.set.before + self.set.after) as i64 * SEC + SEC => p.to = to,
            p => { let old = p.replace(Pending { from, to, game: front() }); if let Some(o) = old { self.save(h, o) } }
        }
        let left = self.pending.as_ref().map_or(0, |p| p.to - t);
        // Sound and encoder need a moment to deliver the end.
        SetTimer(Some(h), FIRE, (left / 10_000) as u32 + 450, None);
    }
    unsafe fn save(&mut self, h: HWND, p: Pending) {
        let Some(sh) = &self.sh else { return };
        let (segs, marks) = { let r = sh.ring.lock().unwrap(); (r.cut(p.from, p.to), r.marks.iter().copied().collect::<Vec<_>>()) };
        let (heads, dir, video, w) = (sh.heads(), library::folder(&self.set), self.set.video, h.0 as isize);
        std::thread::spawn(move || {
            let meta = Meta { kind: if video { "clip" } else { "audio" }.into(), game: p.game.clone(), marks: vec![] };
            let r = std::fs::create_dir_all(&dir).and_then(|_| save(&free(&dir, &format!("{} {}", p.game, stamp()), if video { "mp4" } else { "m4a" }), &heads, &segs, p.to, &marks, meta));
            if let Err(e) = &r { log(&format!("clip: {e}")) }
            post(w, DONE, r.is_ok() as usize, 0);
        });
    }
    unsafe fn record(&mut self, h: HWND) {
        if let Some(r) = self.rec.take() {
            if let Some(s) = &self.sh { let mut q = s.ring.lock().unwrap(); q.split(); q.sink = None }
            // The thread reports by itself once the file is complete.
            drop(r.thread);
            return self.tidy(h);
        }
        self.start(h);
        let sh = self.sh.clone().unwrap();
        let (tx, rx) = channel();
        sh.ring.lock().unwrap().sink = Some(tx);
        let (game, dir, w, video) = (front(), library::folder(&self.set), h.0 as isize, self.set.video);
        let start = self.at();
        let thread = std::thread::spawn(move || {
            let meta = Meta { kind: "recording".into(), game: game.clone(), marks: vec![] };
            let r = std::fs::create_dir_all(&dir).and_then(|_| record(rx, &free(&dir, &format!("{game} {}", stamp()), if video { "mp4" } else { "m4a" }), || sh.heads(), &meta));
            if let Err(e) = &r { log(&format!("recording: {e}")) }
            post(w, DONE, r.is_ok() as usize + 2, 0);
        });
        self.rec = Some(Recording { start, thread });
        self.tidy(h);
    }
    unsafe fn shot(&mut self, h: HWND) {
        let (sh, set, w, game) = (self.sh.clone().filter(|_| self.set.video), self.set.clone(), h.0 as isize, front());
        std::thread::spawn(move || {
            let live = sh.and_then(|s| { let (tx, rx) = channel(); *s.shot.lock().unwrap() = Some(tx); rx.recv_timeout(Duration::from_millis(500)).ok().flatten() });
            let r = (|| -> Option<()> {
                let (w, h, px) = live.or_else(|| crate::shot::screen(&set.display))?;
                let dir = library::folder(&set);
                std::fs::create_dir_all(&dir).ok()?;
                let f = free(&dir, &format!("{game} {}", stamp()), if set.webp { "webp" } else { "png" });
                if set.webp { std::fs::write(&f, crate::webp::encode(w, h, &px)).ok() } else { crate::shot::png(&f, w, h, &px).ok() }
            })();
            post(w, DONE, r.is_some() as usize, 0);
        });
    }
    unsafe fn trigger(&mut self, h: HWND, i: usize, t: i64) {
        let r = self.set.triggers.get(i).copied().unwrap_or(0);
        if r == 0 { return }
        if let Some(s) = &self.sh { *s.apps.lock().unwrap() = self.set.volumes(); s.ring.lock().unwrap().mark(t.min(self.at()), TRIGGERS[i].0) } else { return }
        if r == 2 { self.clip(h) }
    }
    unsafe fn hotkeys(&mut self, h: HWND) {
        let _ = KillTimer(Some(h), HUSHED);
        self.keys = 0;
        for i in 0..4 {
            for v in 0..4 { let _ = UnregisterHotKey(Some(h), (i * 4 + v) as i32); }
            let Some(k) = self.set.keys[i] else { continue };
            let base = MOD_NOREPEAT | if k.ctrl { MOD_CONTROL } else { Default::default() } | if k.shift { MOD_SHIFT } else { Default::default() } | if k.alt { MOD_ALT } else { Default::default() };
            if RegisterHotKey(Some(h), (i * 4) as i32, base, k.vk as u32).is_err() { self.keys |= 1 << i }
            // Someone who crouches with Ctrl or runs with Shift still wants the clip.
            if (112..=135).contains(&k.vk) && !k.ctrl && !k.shift && !k.alt { for (v, m) in [(1, MOD_CONTROL), (2, MOD_SHIFT), (3, MOD_CONTROL | MOD_SHIFT)] { let taken = self.set.keys.iter().flatten().any(|o| *o == Key { ctrl: v != 2, shift: v != 1, ..k }); if !taken { let _ = RegisterHotKey(Some(h), (i * 4 + v) as i32, base | m, k.vk as u32); } } }
        }
        if self.set.pads.iter().any(|p| *p != 0) { SetTimer(Some(h), PADS, 40, None); } else { let _ = KillTimer(Some(h), PADS); }
        // The listener for CS2 only exists while someone wants to hear from it.
        let want = self.set.triggers[0] > 0 || self.set.triggers[1] > 0;
        if want && self.cs2.is_none() {
            let (stop, w) = (Arc::new(AtomicBool::new(false)), h.0 as isize);
            self.cs2 = Some(stop.clone());
            std::thread::spawn(move || if let Err(e) = cs2::listen(stop, |i| unsafe { post(w, AUTO, i, -1) }) { log(&format!("cs2: {e}")) });
        } else if !want { if let Some(s) = self.cs2.take() { s.store(true, Relaxed); cs2::poke() } }
    }
    unsafe fn pads(&mut self) -> Option<usize> {
        thread_local!(static SEEN: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((4, 0)) });
        let (mut slot, turn) = SEEN.get();
        let mut s = XINPUT_STATE::default();
        // Asking for a controller that isn't there is slow, so that happens rarely.
        if slot > 3 { if turn % 75 == 0 { slot = (0..4).find(|i| XInputGetState(*i, &mut s) == 0).unwrap_or(4) } } else if XInputGetState(slot, &mut s) != 0 { slot = 4 }
        SEEN.set((slot, turn.wrapping_add(1)));
        if slot > 3 { self.pad = 0; return None }
        let (old, b) = (std::mem::replace(&mut self.pad, s.Gamepad.wButtons.0), s.Gamepad.wButtons.0);
        (0..4).filter(|i| { let m = self.set.pads[*i]; m != 0 && b & m == m && old & m != m }).max_by_key(|i| self.set.pads[*i].count_ones())
    }
    fn state(&self) -> usize { self.buffer as usize | (self.rec.is_some() as usize) << 1 | (self.sh.as_ref().is_some_and(|s| s.lost.load(Relaxed)) as usize) << 2 | self.fail << 8 }
    unsafe fn data(&self, h: HWND) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP, uCallbackMessage: TRAY, ..Default::default() };
        let i = if self.rec.is_some() { 4 } else if self.buffer && self.fail == 0 { 3 } else { 2 };
        d.hIcon = LoadImageW(Some(GetModuleHandleW(None).unwrap_or_default().into()), PCWSTR(i as _), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED).map(|h| HICON(h.0)).unwrap_or_default();
        let s = if self.fail > 0 { format!("GeilerClip: {}", FAILS[self.fail]) } else if self.rec.is_some() { "GeilerClip: recording".into() } else if self.buffer { "GeilerClip: ready to clip".into() } else { "GeilerClip: paused".into() };
        put(&mut d.szTip, &s);
        d
    }
    unsafe fn icon(&self, h: HWND, m: NOTIFY_ICON_MESSAGE) { let _ = Shell_NotifyIconW(m, &self.data(h)); }
    unsafe fn note(&self, h: HWND, title: &str, text: &str) { let mut d = self.data(h); d.uFlags |= NIF_INFO; d.dwInfoFlags = NIIF_NOSOUND; put(&mut d.szInfoTitle, title); put(&mut d.szInfo, text); let _ = Shell_NotifyIconW(NIM_MODIFY, &d); }
    unsafe fn deed(&mut self, h: HWND, i: usize) {
        match i {
            0 => self.clip(h), 1 => self.record(h), 2 => self.shot(h),
            3 => { let t = self.at(); if let Some(s) = &self.sh { s.ring.lock().unwrap().mark(t, "marker"); if self.set.sound { chime(true) } } }
            BUFFER => { self.buffer = !self.buffer; self.fail = 0; self.tidy(h) }
            // Back after a while even if the window is gone.
            HUSH => { for i in 0..16 { let _ = UnregisterHotKey(Some(h), i); } let _ = KillTimer(Some(h), PADS); SetTimer(Some(h), HUSHED, 20_000, None); }
            RELOAD => {
                let new = Settings::load();
                let again = new.capture() != self.set.capture() || new.triggers[2..] != self.set.triggers[2..] || voice::Phrase::stamp() != self.phrase;
                self.phrase = voice::Phrase::stamp();
                self.set = new;
                if let Some(s) = &self.sh { s.ring.lock().unwrap().keep = (self.set.before + self.set.after + 3) as i64 * SEC }
                // A running recording keeps its settings until it ends.
                if again && self.rec.is_none() && self.sh.is_some() { self.stop(); self.fail = 0; self.tidy(h) }
                self.hotkeys(h);
                news(0);
            }
            _ => {}
        }
    }
}
fn put(d: &mut [u16], s: &str) { let v: Vec<u16> = s.encode_utf16().take(d.len() - 1).chain([0]).collect(); d[..v.len()].copy_from_slice(&v) }
/// Opens the window in a process of its own.
fn window() { if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).arg("--window").spawn(); } }

unsafe fn menu(h: HWND) {
    let Some((st, keys)) = with(|e| (e.state(), e.set.keys)) else { return };
    let Ok(m) = CreatePopupMenu() else { return };
    let key = |i: usize| keys[i].map_or(String::new(), |k| format!("\t{k}"));
    let on = st & ON != 0;
    let off = if on { MF_STRING } else { MF_STRING | MF_GRAYED };
    for (id, s, f) in [(100, "Open GeilerClip".to_string(), MF_STRING), (0, String::new(), MF_SEPARATOR), (1, format!("Save a clip{}", key(0)), off), (2, format!("{}{}", if st & REC != 0 { "Stop recording" } else { "Start recording" }, key(1)), MF_STRING), (3, format!("Take a screenshot{}", key(2)), MF_STRING), (4, format!("Set a marker{}", key(3)), off), (0, String::new(), MF_SEPARATOR), (1 + BUFFER, if on { "Pause the replay buffer" } else { "Start the replay buffer" }.into(), MF_STRING), (101, "Quit".into(), MF_STRING)] { let _ = AppendMenuW(m, f, id, &HSTRING::from(s)); }
    let _ = SetMenuDefaultItem(m, 100, 0);
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let _ = SetForegroundWindow(h);
    let r = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None).0 as usize;
    let _ = DestroyMenu(m);
    match r { 0 => {} 100 => window(), 101 => { let _ = DestroyWindow(h); } n => { with(|e| e.deed(h, n - 1)); } }
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_HOTKEY => { with(|e| e.deed(h, w.0 / 4)); }
            CMD if w.0 == QUIT => { let _ = DestroyWindow(h); }
            CMD => { with(|e| e.deed(h, w.0)); }
            ASK => return LRESULT(with(|e| match w.0 {
                STATE => e.state() as isize,
                HELD => e.sh.as_ref().map_or(0, |s| (s.ring.lock().unwrap().held() / 10_000) as isize),
                RECORDED => e.rec.as_ref().map_or(0, |r| ((e.at() - r.start) / 10_000) as isize),
                BYTES => e.sh.as_ref().map_or(0, |s| s.ring.lock().unwrap().bytes() as isize),
                KEYS => e.keys as isize,
                _ => 0,
            }).unwrap_or(0)),
            TRAY => match l.0 as u32 & 0xffff { WM_LBUTTONUP => window(), WM_RBUTTONUP => menu(h), _ => {} },
            AUTO => { with(|e| { let t = if l.0 < 0 { e.at() } else { l.0 as i64 }; e.trigger(h, w.0, t) }); }
            FAILED => { with(|e| { let rec = e.rec.is_some(); if w.0 == 3 && e.set.video { e.note(h, "No sound", FAILS[3]) } else { e.stop(); e.buffer = false; e.fail = w.0; e.pending = None; e.tidy(h); e.fail = w.0; e.icon(h, NIM_MODIFY); e.note(h, if rec { "The recording ended" } else { "The replay buffer stopped" }, FAILS[w.0]) } }); }
            DONE => {
                with(|e| {
                    let ok = w.0 & 1 != 0;
                    // The writer ended although nobody stopped it: the disk is full.
                    if w.0 == 2 && e.rec.take().is_some() { e.fail = 4; e.tidy(h); }
                    if e.set.sound { chime(ok) }
                    if !ok { e.note(h, "That could not be saved", "Is there enough space, and does the clip folder still exist?") }
                    e.tidy(h);
                });
                news(if w.0 & 1 != 0 { 1 } else { 2 });
                SetTimer(Some(h), TRIM, 3000, None);
            }
            WM_TIMER => match w.0 {
                FIRE => { let _ = KillTimer(Some(h), FIRE); with(|e| {
                    // The sound may still be on its way; after another second it isn't coming.
                    if let (Some(p), Some(s)) = (&e.pending, &e.sh) { if (e.set.pc || e.set.mic) && s.sound.load(Relaxed) < p.to && e.at() < p.to + SEC * 3 / 2 { SetTimer(Some(h), FIRE, 60, None); return } }
                    if let Some(p) = e.pending.take() { e.save(h, p) } e.tidy(h) }); }
                PADS => { with(|e| if let Some(i) = e.pads() { e.deed(h, i) }); }
                // What starting needed is not needed any more.
                TRIM => { let _ = KillTimer(Some(h), TRIM); let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); }
                HUSHED => { with(|e| e.hotkeys(h)); }
                CLEAN => { SetTimer(Some(h), CLEAN, 6 * 3600 * 1000, None); if let Some(s) = with(|e| e.set.clone()) { if s.days > 0 { std::thread::spawn(move || library::clean(&s, &mut crate::shot::recycle)); } } }
                _ => {}
            },
            WM_ENDSESSION if w.0 != 0 => { with(|e| e.stop()); }
            WM_DESTROY => { with(|e| { if let Some(p) = e.pending.take() { e.save(h, p); std::thread::sleep(Duration::from_millis(600)) } e.stop(); e.icon(h, NIM_DELETE) }); PostQuitMessage(0); }
            // Explorer was restarted and forgot the icon.
            _ if with(|e| e.taskbar) == Some(m) => { with(|e| e.icon(h, NIM_ADD)); }
            _ => return DefWindowProcW(h, m, w, l),
        }
        LRESULT(0)
    }
}
/// The tray's window, if it runs.
pub fn find() -> Option<HWND> { unsafe { FindWindowW(CLASS, title()).ok() } }
/// Tests with their own data folder get a tray of their own.
fn title() -> PCWSTR { if std::env::var_os("GEILERCLIP_DATA").is_some() { w!("GeilerClip (test)") } else { w!("GeilerClip") } }

pub fn run() -> Result<()> {
    unsafe {
        // One tray is enough. The name also keeps two that start together apart.
        let _one = CreateMutexW(None, true, &HSTRING::from(format!("{}-tray", title().to_string().unwrap_or_default())))?;
        if GetLastError() == ERROR_ALREADY_EXISTS { return Ok(()) }
        let i = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: i.into(), lpszClassName: CLASS, ..Default::default() });
        let h = CreateWindowExW(Default::default(), CLASS, title(), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(i.into()), None)?;
        let set = Settings::load();
        let mut e = Engine { buffer: set.buffer, set, sh: None, threads: vec![], rec: None, pending: None, fail: 0, keys: 0, pad: 0, cs2: None, taskbar: RegisterWindowMessageW(w!("TaskbarCreated")), phrase: voice::Phrase::stamp() };
        e.icon(h, NIM_ADD);
        e.hotkeys(h);
        ENGINE.with(|x| *x.borrow_mut() = Some(e));
        // The icon is there; everything slow comes after it.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        with(|e| e.tidy(h));
        std::thread::spawn(move || { let n = Settings::load(); mp4::recover(&library::folder(&n)); });
        SetTimer(Some(h), CLEAN, 60_000, None);
        SetTimer(Some(h), TRIM, 1500, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn titles() { for (a, b) in [("Minecraft* 1.21.4 - Multiplayer (3rd-party Server)", "Minecraft"), ("Minecraft 26.2", "Minecraft"), ("Half-Life 2", "Half-Life 2"), ("Portal", "Portal"), ("", "")] { assert_eq!(super::plain(a), b) } }
}
