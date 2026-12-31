//! The window: input, painting, clipboard and everything else that needs Windows.
//! Effects run while the app isn't borrowed, because Windows calls back into `proc` during many of them.
use crate::{app::*, engine, export, gfx::*, library::{self, Notes}, player::{Player, MEDIA}, settings::{Key, Settings, LIGHT}, shot, voice};
use std::{cell::RefCell, collections::HashSet, os::windows::ffi::OsStrExt, path::{Path, PathBuf}, sync::{atomic::{AtomicBool, Ordering::Relaxed}, mpsc::{channel, Sender}, Arc, Once}, time::{Duration, Instant}};
use windows::{core::*, Win32::{Foundation::*, Graphics::{Dwm::*, Gdi::*}, Media::MediaFoundation::*, System::{Com::*, DataExchange::*, LibraryLoader::*, Memory::*, Ole::{CF_HDROP, CF_UNICODETEXT}, Registry::*}, UI::{Controls::*, HiDpi::*, Input::{KeyboardAndMouse::*, XboxController::*}, Shell::*, WindowsAndMessaging::*}}};

const RESULT: u32 = WM_APP + 1;
const TIP: usize = 2;
const TOAST: usize = 4;
const TICK: usize = 5;
const POLL: usize = 6;
const PADS: usize = 7;

struct Win { app: App, canvas: Canvas, dirty: bool, last: Option<(Act, bool)>, high: u16, press: bool, light: Option<bool>, player: Option<Player>, child: HWND, shown: Option<RECT>, count: usize, stop: Arc<AtomicBool>, place: Option<WINDOWPLACEMENT>, thumbs: Sender<(PathBuf, i32, i32, f32)>, asked: HashSet<PathBuf>, asked_w: i32 }
thread_local!(static WIN: RefCell<Option<Win>> = const { RefCell::new(None) });
/// Runs `f` on the window's state unless it is in use further up the stack.
fn with<R>(f: impl FnOnce(&mut Win) -> R) -> Option<R> { WIN.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f))) }
fn mf() { static O: Once = Once::new(); O.call_once(|| unsafe { let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE); }); }

unsafe fn refresh(h: HWND) { let _ = InvalidateRect(Some(h), None, false); }
/// After anything that may have changed the app: do what it asked for and draw again.
unsafe fn after(h: HWND) {
    while let Some(o) = with(|w| if w.app.out.is_empty() { None } else { Some(w.app.out.remove(0)) }).flatten() { effect(h, o) }
    let (toast, light) = with(|w| { w.dirty = true; let l = w.app.set.colors().light; (w.app.toast.is_some(), (w.light != Some(l)).then(|| { w.light = Some(l); l })) }).unwrap_or_default();
    if toast { SetTimer(Some(h), TOAST, 5100, None); }
    if let Some(l) = light { let v = !l as i32; let _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const _ as _, 4); }
    refresh(h);
}
fn test() -> bool { std::env::var_os("GEILERCLIP_DATA").is_some() }
unsafe fn put(h: HWND, format: u16, b: &[u8]) -> bool {
    // A test run leaves the user's clipboard alone.
    if test() { return std::fs::write(crate::settings::folder().join("clipboard.bin"), b).is_ok() }
    set_clipboard(h, format, b)
}
pub unsafe fn set_clipboard(h: HWND, format: u16, b: &[u8]) -> bool {
    if !(0..10).any(|_| OpenClipboard(Some(h)).is_ok() || { std::thread::sleep(Duration::from_millis(10)); false }) { return false }
    let go = || -> Result<()> {
        EmptyClipboard()?;
        let g = GlobalAlloc(GMEM_MOVEABLE, b.len())?;
        let p = GlobalLock(g) as *mut u8;
        if p.is_null() { return Err(E_OUTOFMEMORY.into()) }
        std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
        let _ = GlobalUnlock(g);
        SetClipboardData(format as u32, Some(HANDLE(g.0))).map(|_| ())
    };
    let r = go().is_ok();
    let _ = CloseClipboard();
    r
}
/// Files as Explorer puts them there: a short header, then the paths.
pub fn drop_list(v: &[PathBuf]) -> Vec<u8> {
    let mut b: Vec<u8> = [20u32, 0, 0, 0, 1].iter().flat_map(|x| x.to_le_bytes()).collect();
    for p in v { b.extend(p.as_os_str().encode_wide().chain([0]).flat_map(u16::to_le_bytes)) }
    b.extend([0, 0]);
    b
}
unsafe fn clip_text(h: HWND) -> String {
    if OpenClipboard(Some(h)).is_err() { return String::new() }
    let s = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().map(|d| { let g = HGLOBAL(d.0); let p = GlobalLock(g) as *const u16; if p.is_null() { return String::new() } let v = std::slice::from_raw_parts(p, GlobalSize(g) / 2); let s = String::from_utf16_lossy(&v[..v.iter().position(|c| *c == 0).unwrap_or(v.len())]); let _ = GlobalUnlock(g); s }).unwrap_or_default();
    let _ = CloseClipboard();
    s
}

// ---- registry: only what the user switches on ----

fn reg(path: &str, name: &str) -> Option<String> {
    let (mut b, mut n) = ([0u16; 1024], 2048u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()? };
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]))
}
fn reg_set(path: &str, name: &str, v: Option<&str>) -> bool {
    let (p, n) = (HSTRING::from(path), HSTRING::from(name));
    unsafe { match v { Some(v) => { let w: Vec<u16> = v.encode_utf16().chain([0]).collect(); RegSetKeyValueW(HKEY_CURRENT_USER, &p, &n, REG_SZ.0, Some(w.as_ptr() as _), w.len() as u32 * 2).is_ok() } None => RegDeleteKeyValueW(HKEY_CURRENT_USER, &p, &n).is_ok() } }
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const KIND: &str = r"Software\Classes\GeilerClip.Media";
const EXTS: [&str; 16] = ["mp4", "mkv", "mov", "webm", "avi", "wmv", "m4v", "m4a", "mp3", "wav", "png", "webp", "jpg", "jpeg", "gif", "bmp"];
fn exe() -> String { std::env::current_exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default() }
fn login(on: bool) -> bool { reg_set(RUN, "GeilerClip", on.then(|| format!("\"{}\" --tray", exe())).as_deref()) }
fn open_with(on: bool) -> bool {
    let ok = if on { reg_set(KIND, "", Some("GeilerClip")) && reg_set(&format!(r"{KIND}\DefaultIcon"), "", Some(&format!("\"{}\",0", exe()))) && reg_set(&format!(r"{KIND}\shell\open\command"), "", Some(&format!("\"{}\" \"%1\"", exe()))) } else { unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(KIND)).is_ok() } };
    for e in EXTS { reg_set(&format!(r"Software\Classes\.{e}\OpenWithProgids"), "GeilerClip.Media", on.then_some("")); }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None); }
    ok
}
fn cs2() -> Option<PathBuf> { crate::cs2::config_folder(&reg(r"Software\Valve\Steam", "SteamPath")?.replace('/', "\\")) }

// ---- effects ----

fn post(h: isize, m: Msg) { unsafe { let b = Box::into_raw(Box::new(m)); if PostMessageW(Some(HWND(h as _)), RESULT, WPARAM(0), LPARAM(b as isize)).is_err() { drop(Box::from_raw(b)) } } }
fn scan(h: HWND) { let (h, s) = (h.0 as isize, with(|w| w.app.set.clone()).unwrap_or_default()); std::thread::spawn(move || { let n = Notes::load().unwrap_or_default(); post(h, Msg::Items(library::scan(&library::folder(&s), &n), n)) }); }
fn ask(h: HWND, what: usize) -> Option<usize> { let mut r = 0usize; unsafe { (SendMessageTimeoutW(h, engine::ASK, WPARAM(what), LPARAM(0), SMTO_ABORTIFHUNG, 150, Some(&mut r)).0 != 0).then_some(r) } }
fn poll() -> bool {
    let l = engine::find().and_then(|e| Some(Live { run: true, state: ask(e, engine::STATE)?, held: ask(e, engine::HELD)?, rec: ask(e, engine::RECORDED)?, keys: ask(e, engine::KEYS)? })).unwrap_or_default();
    with(|w| { let new = w.app.live != l; w.app.live = l; new }).unwrap_or(false)
}
unsafe fn effect(h: HWND, o: Out) {
    let fail = |s: &str| { with(|w| w.app.say(s)); };
    let player = |f: &dyn Fn(&Player)| { with(|w| if let Some(p) = &w.player { f(p) }); };
    match o {
        Out::Min => { let _ = ShowWindow(h, SW_MINIMIZE); }
        Out::Max => { let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); }
        Out::Close => { let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        Out::Engine(n) => if let Some(e) = engine::find() { let _ = AllowSetForegroundWindow(ASFW_ANY); let _ = PostMessageW(Some(e), engine::CMD, WPARAM(n), LPARAM(0)); },
        Out::Scan => scan(h),
        Out::Open(p) => {
            mf();
            let (child, id) = with(|w| { w.count += 1; (w.child, w.count) }).unwrap_or_default();
            match Player::open(h, child, id, &p) { Ok(p) => { with(|w| w.player = Some(p)); } Err(e) => { with(|w| if let Some(v) = &mut w.app.view { v.error = Some(format!("This file can't be opened ({})", e.message())) }); } }
        }
        Out::Shut => { let p = with(|w| w.player.take()); drop(p); let _ = KillTimer(Some(h), TICK); }
        Out::Play(on) => { player(&|p| p.play(on)); if on { SetTimer(Some(h), TICK, 15, None); } }
        Out::Seek(t, x) => player(&|p| p.seek(t, x)),
        Out::Step(f) => player(&|p| p.step(f)),
        Out::Rate(r) => player(&|p| p.rate(r)),
        Out::Volume(v) => player(&|p| p.volume(v * v)),
        Out::Listen(t) => player(&|p| p.listen(t)),
        Out::Job(j, share) => {
            mf();
            let stop = with(|w| { w.stop = Arc::new(AtomicBool::new(false)); w.stop.clone() }).unwrap_or_default();
            let h = h.0 as isize;
            std::thread::spawn(move || {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if share {
                    // Copies from other days have long been pasted.
                    let d = settings_shared(); let _ = std::fs::create_dir_all(&d);
                    for e in std::fs::read_dir(&d).into_iter().flatten().flatten() { if e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 86400)) { let _ = std::fs::remove_file(e.path()); } }
                }
                let last = std::cell::Cell::new(Instant::now());
                let r = export::run(&j, &stop, &|p| if last.get().elapsed().as_millis() > 60 { last.set(Instant::now()); post(h, Msg::Progress(p)) });
                post(h, Msg::Done(r, j.to, share));
            });
        }
        Out::Upload(p, name) => {
            let stop = with(|w| { w.stop = Arc::new(AtomicBool::new(false)); w.stop.clone() }).unwrap_or_default();
            let h = h.0 as isize;
            std::thread::spawn(move || {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let last = std::cell::Cell::new(Instant::now());
                let r = crate::upload::run(&p, &name, &stop, &|s| post(h, Msg::Step(s.into())), &|x| if last.get().elapsed().as_millis() > 100 { last.set(Instant::now()); post(h, Msg::Progress(x)) });
                post(h, Msg::Online(r, p));
            });
        }
        Out::Link(on) => {
            let stop = with(|w| { w.stop = Arc::new(AtomicBool::new(false)); w.stop.clone() }).unwrap_or_default();
            let h = h.0 as isize;
            std::thread::spawn(move || { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); post(h, Msg::Linked(if on { crate::upload::link(&stop).map(|_| true) } else { crate::upload::unlink().map(|_| false) })) });
        }
        Out::Stop => { with(|w| w.stop.store(true, Relaxed)); }
        Out::Files(v) => if !put(h, CF_HDROP.0, &drop_list(&v)) { fail("The clipboard is in use. Try again") },
        Out::Text(s) => if !put(h, CF_UNICODETEXT.0, &s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<_>>()) { fail("The clipboard is in use. Try again") },
        Out::Reveal(p) => { use std::os::windows::process::CommandExt; if std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn().is_err() { fail("The folder could not be opened") } }
        Out::Recycle(v) => {
            let h = h.0 as isize;
            let s = with(|w| w.app.set.clone()).unwrap_or_default();
            std::thread::spawn(move || {
                // A file that was just playing takes a moment to be let go.
                let left = v.iter().filter(|p| !(0..8).any(|i| { if i > 0 { std::thread::sleep(Duration::from_millis(120)) } !p.exists() || shot::recycle(p) })).count();
                post(h, Msg::Say(if left > 0 { "Something is in use and could not be deleted".into() } else if v.len() == 1 { "Moved to the Recycle Bin".into() } else { format!("{} files moved to the Recycle Bin", v.len()) }));
                let n = Notes::load().unwrap_or_default();
                post(h, Msg::Items(library::scan(&library::folder(&s), &n), n));
            });
        }
        Out::Folder => {
            let go = || -> Result<String> { let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?; d.SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?; d.Show(Some(h))?; let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?; let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); Ok(s) };
            if let Ok(s) = go() { with(|w| w.app.set.folder = s); effect(h, Out::Save); scan(h) }
        }
        Out::Login(on) => { if !login(on) { fail("Windows didn't allow that") } with(|w| w.app.login = reg(RUN, "GeilerClip").is_some()); }
        Out::OpenWith(on) => { if !open_with(on) { fail("Windows didn't allow that") } with(|w| w.app.open_with = reg(KIND, "").is_some()); }
        Out::Cs2 => match cs2() { None => fail("Counter-Strike 2 was not found on this PC"), Some(d) => { let ok = crate::cs2::install(&d).is_ok(); with(|w| { w.app.cs2 = Some(ok); w.app.say(if ok { "Connected. Restart CS2 if it is running" } else { "The file could not be written into CS2's folder" }) }); } },
        Out::Take => {
            let (h, mic) = (h.0 as isize, with(|w| w.app.set.mic_id.clone()).unwrap_or_default());
            std::thread::spawn(move || {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let go = || -> Result<Vec<voice::Frame>> {
                    let zero = crate::video::now();
                    let mut s = crate::audio::Src::open(false, &mic)?;
                    let (mut ear, mut f, mut pos) = (voice::Ear::default(), vec![], 0);
                    let t = Instant::now();
                    while t.elapsed().as_millis() < 3000 { std::thread::sleep(Duration::from_millis(50)); s.poll(pos, zero)?; pos += s.buf.len() as i64 / 2; ear.feed(&s.buf, &mut f); s.buf.clear() }
                    Ok(f)
                };
                match go() { Ok(f) => post(h, Msg::Take(voice::Phrase::take(&f))), Err(_) => { post(h, Msg::Take(None)); post(h, Msg::Say("The microphone can't be used".into())) } }
            });
        }
        Out::Full(on) => {
            let st = GetWindowLongPtrW(h, GWL_STYLE);
            if on {
                let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(h, &mut p);
                with(|w| w.place = Some(p));
                let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
                SetWindowLongPtrW(h, GWL_STYLE, st & !(WS_OVERLAPPEDWINDOW.0 as isize));
                let r = m.rcMonitor;
                let _ = SetWindowPos(h, Some(HWND_TOP), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_FRAMECHANGED);
            } else {
                SetWindowLongPtrW(h, GWL_STYLE, st | WS_OVERLAPPEDWINDOW.0 as isize);
                if let Some(p) = with(|w| w.place.take()).flatten() { let _ = SetWindowPlacement(h, &p); }
                let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
            }
        }
        Out::Devices => {
            let s = shot::screens().into_iter().enumerate().map(|(i, (n, r, main))| (n, format!("{}  {} x {}{}", i + 1, r.right - r.left, r.bottom - r.top, if main { ", main" } else { "" }))).collect();
            let (p, one) = (crate::audio::apps(), crate::audio::single());
            let (m, c) = (crate::audio::mics(), cs2().map(|d| d.join("gamestate_integration_geilerclip.cfg").exists()));
            with(|w| { let a = &mut w.app; (a.screens, a.mics, a.cs2, a.apps, a.single) = (s, m, c, p, one); a.login = reg(RUN, "GeilerClip").is_some(); a.open_with = reg(KIND, "").is_some(); a.phrase = voice::Phrase::exists(); a.linked = crate::upload::linked() });
        }
        Out::Pads(on) => if on { SetTimer(Some(h), PADS, 30, None); } else { let _ = KillTimer(Some(h), PADS); },
        Out::Save => {
            let alone = with(|w| { if w.app.alone { let v = w.app.set.volume; let mut s = Settings::load(); s.volume = v; s.save() } else { w.app.set.save() } w.app.alone }).unwrap_or(true);
            if !alone { effect(h, Out::Engine(engine::RELOAD)) }
        }
    }
}
/// Makes the small pictures, the last one asked for first.
fn thumbs(h: HWND) -> Sender<(PathBuf, i32, i32, f32)> {
    let (tx, rx) = channel::<(PathBuf, i32, i32, f32)>();
    let h = h.0 as isize;
    std::thread::spawn(move || {
        let mut v = vec![];
        loop {
            if v.is_empty() { match rx.recv() { Ok(x) => v.push(x), Err(_) => return } }
            v.extend(rx.try_iter());
            let (p, w, hh, r) = v.pop().unwrap();
            let i = shot::thumb(&p, w, hh).ok().map(|mut i| { shot::round_top(&mut i, r); i });
            post(h, Msg::Thumb(p, w, i));
        }
    });
    tx
}
unsafe fn paint(h: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    with(|w| {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let s = GetDpiForWindow(h) as f32 / 96.0 * w.app.set.zoom as f32 / 100.0;
        if r.right <= 0 || r.bottom <= 0 { return }
        if (w.canvas.w, w.canvas.h, w.canvas.scale) != (r.right, r.bottom, s) { w.canvas.resize(r.right, r.bottom, s); w.dirty = true }
        if w.dirty {
            w.app.maximised = IsZoomed(h).as_bool(); w.app.draw(&mut w.canvas); w.dirty = false;
            if w.asked_w != w.app.thumb_w { w.asked.clear(); w.asked_w = w.app.thumb_w }
            // Asked for once; whatever has left the screen may be asked for again.
            let want = std::mem::take(&mut w.app.want);
            w.asked.retain(|p| want.iter().any(|x| x.0 == *p));
            for (p, a, b) in want { if w.asked.insert(p.clone()) { let _ = w.thumbs.send((p, a, b, 11.0 * s)); } }
        }
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: r.right, biHeight: -r.bottom, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        SetDIBitsToDevice(dc, 0, 0, r.right as u32, r.bottom as u32, 0, 0, 0, r.bottom as u32, w.canvas.px.as_ptr() as _, &bi, DIB_RGB_COLORS);
    });
    let _ = EndPaint(h, &ps);
    place();
}
/// Moves the video to where the app wants it.
unsafe fn place() {
    let Some((child, old, new)) = with(|w| { let s = w.canvas.scale; let r = w.app.video.map(|v| RECT { left: (v.x * s).round() as i32, top: (v.y * s).round() as i32, right: (v.r() * s).round() as i32, bottom: (v.b() * s).round() as i32 }); (w.child, std::mem::replace(&mut w.shown, r), r) }) else { return };
    if old == new { return }
    match new {
        Some(r) => { let (a, b) = (r.right - r.left, r.bottom - r.top); let _ = SetWindowPos(child, None, r.left, r.top, a, b, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW); with(|w| if let Some(p) = &w.player { p.resized(a, b) }); }
        None => { let _ = ShowWindow(child, SW_HIDE); }
    }
}
fn down(k: VIRTUAL_KEY) -> bool { unsafe { GetKeyState(k.0 as i32) < 0 } }
fn at(l: LPARAM) -> (i32, i32) { ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32) }
unsafe fn track(h: HWND, f: TRACKMOUSEEVENT_FLAGS) { let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: f, hwndTrack: h, dwHoverTime: 0 }; let _ = TrackMouseEvent(&mut t); }
/// The video itself. The mouse goes through to the window behind it.
extern "system" fn video(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { match m { WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize), WM_ERASEBKGND => LRESULT(1), _ => unsafe { DefWindowProcW(h, m, w, l) } } }
extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { unsafe { handle(h, m, w, l).unwrap_or_else(|| DefWindowProcW(h, m, w, l)) } }
unsafe fn handle(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let zero = Some(LRESULT(0));
    // Client pixels to the app's units.
    let pos = |l: LPARAM| { let (x, y) = at(l); with(|w| (x as f32 / w.canvas.scale, y as f32 / w.canvas.scale)).unwrap_or((-1.0, -1.0)) };
    let screen = |l: LPARAM| { let (x, y) = at(l); let mut p = POINT { x, y }; let _ = ScreenToClient(h, &mut p); LPARAM((p.x & 0xffff) as isize | (p.y as isize & 0xffff) << 16) };
    let moved = |l: LPARAM| {
        let (x, y) = pos(l);
        let busy = with(|w| {
            // Only repaint when something under the mouse looks different.
            let key = (w.app.hit(x, y), w.app.tips.iter().any(|t| t.0.has(x, y)));
            let tip_open = w.app.hover_since.elapsed().as_millis() >= 450 && w.last.as_ref().is_some_and(|k| k.1);
            let change = w.last.as_ref() != Some(&key) || tip_open || w.app.grab != Grab::None || w.app.mouse.0 < 0.0 || w.app.full;
            w.last = Some(key);
            if (x, y) == w.app.mouse { return false }
            w.app.moved(x, y);
            change
        }).unwrap_or(false);
        SetTimer(Some(h), TIP, 470, None);
        if busy { after(h) }
    };
    match m {
        WM_NCCALCSIZE if w.0 != 0 => {
            if with(|w| w.app.full) == Some(true) { return zero }
            // The app draws its own title bar; the other three borders stay for resizing.
            let p = &mut *(l.0 as *mut NCCALCSIZE_PARAMS);
            let top = p.rgrc[0].top;
            let _ = DefWindowProcW(h, m, w, l);
            p.rgrc[0].top = if IsZoomed(h).as_bool() { let d = GetDpiForWindow(h); top + GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d) } else { top };
            return zero;
        }
        WM_NCHITTEST => {
            let full = with(|w| w.app.full) == Some(true);
            let r = DefWindowProcW(h, m, w, l);
            if full { return Some(LRESULT(HTCLIENT as isize)) }
            if r.0 != HTCLIENT as isize { return Some(r) }
            let c = screen(l);
            if !IsZoomed(h).as_bool() && at(c).1 < 6 { return Some(LRESULT(HTTOP as isize)) }
            let (x, y) = pos(c);
            return Some(LRESULT(with(|w| match w.app.hit(x, y) { Act::Max => HTMAXBUTTON, Act::None if y < 48.0 && w.app.menu.is_none() => HTCAPTION, _ => HTCLIENT }).unwrap_or(HTCLIENT) as isize));
        }
        // Windows shows its snap layouts for this button only if it owns it.
        WM_NCMOUSEMOVE => { track(h, TME_LEAVE | TME_NONCLIENT); moved(screen(l)); if w.0 == HTMAXBUTTON as usize { return zero } return None }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if w.0 == HTMAXBUTTON as usize => { with(|w| w.press = true); return zero }
        WM_NCLBUTTONUP if w.0 == HTMAXBUTTON as usize => { if with(|w| std::mem::take(&mut w.press)) == Some(true) { effect(h, Out::Max) } return zero }
        WM_MOUSEMOVE => { track(h, TME_LEAVE); moved(l); return zero }
        WM_MOUSELEAVE | WM_NCMOUSELEAVE => { with(|w| { w.last = None; w.press = false; if w.app.grab == Grab::None { w.app.mouse = (-1.0, -1.0) } }); after(h) }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => { SetCapture(h); let (x, y) = pos(l); with(|w| w.app.down(x, y, down(VK_SHIFT), down(VK_CONTROL), m == WM_LBUTTONDBLCLK)); after(h) }
        WM_LBUTTONUP => { let (x, y) = pos(l); with(|w| w.app.up_at(x, y)); let _ = ReleaseCapture(); after(h) }
        WM_CAPTURECHANGED => { let (x, y) = with(|w| w.app.mouse).unwrap_or_default(); if with(|w| w.app.grab != Grab::None) == Some(true) { with(|w| w.app.up_at(x, y)); after(h) } }
        WM_RBUTTONUP => { let (x, y) = pos(l); with(|w| { w.app.mouse = (x, y); w.app.right(x, y) }); after(h) }
        WM_MOUSEWHEEL => {
            let d = (w.0 >> 16) as i16 as f32 / 120.0;
            let mut lines = 3u32;
            let _ = SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, Some(&mut lines as *mut _ as _), Default::default());
            with(|w| if down(VK_CONTROL) { w.app.act(Act::Set(Opt::Zoom(if d > 0.0 { 10 } else { -10 }))) } else if w.app.page == Page::Player { w.app.louder((d * 5.0) as i32) } else if w.app.dialog.is_none() { w.app.menu = None; let step = if lines == u32::MAX { w.app.area.h } else { lines as f32 * 32.0 }; w.app.wheel(-d * step) });
            after(h); return zero
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let k = Key { vk: w.0 as u16, ctrl: down(VK_CONTROL), shift: down(VK_SHIFT), alt: down(VK_MENU) };
            // AltGr writes characters such as @ and must not start a command.
            let altgr = k.ctrl && k.alt && down(VK_RMENU);
            if !altgr && with(|w| w.app.key(k)) == Some(true) { after(h); return zero }
            if k.ctrl && !k.alt && k.vk == 86 { let s = clip_text(h); with(|w| w.app.paste(&s)); after(h); return zero }
            let msg = MSG { hwnd: h, message: m, wParam: w, lParam: l, ..Default::default() };
            let _ = TranslateMessage(&msg);
            if m == WM_SYSKEYDOWN { return None }
        }
        WM_CHAR => {
            let c = w.0 as u16;
            with(|w| if (0xd800..0xdc00).contains(&c) { w.high = c } else { let v = if (0xdc00..0xe000).contains(&c) { vec![w.high, c] } else { vec![c] }; for c in char::decode_utf16(v).flatten() { w.app.char(c) } });
            after(h); return zero
        }
        RESULT => { let msg = *Box::from_raw(l.0 as *mut Msg); with(|w| w.app.msg(msg)); after(h); return zero }
        engine::NEWS => { poll(); if w.0 == 1 { scan(h) } after(h); return zero }
        MEDIA => {
            let e = MF_MEDIA_ENGINE_EVENT(w.0 as i32);
            with(|w| {
                let Some(p) = w.player.as_ref().filter(|p| p.id as isize == l.0) else { return };
                match e {
                    MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA => { let (a, b, c) = (p.secs(), p.size(), p.tracks()); w.app.opened(a, b, c) }
                    MF_MEDIA_ENGINE_EVENT_FORMATCHANGE => { let s = p.size(); if let Some(v) = &mut w.app.view { v.size = s } }
                    MF_MEDIA_ENGINE_EVENT_ERROR => { let c = p.error().unwrap_or(E_FAIL); engine::log(&format!("player: {c:?} {}", c.message())); if let Some(v) = &mut w.app.view { v.playing = false; v.error = Some("Windows can't play this file. It may be damaged, or a codec from the Microsoft Store is missing".into()) } }
                    _ => { let (a, on) = (p.at(), !p.paused()); if !p.seeking() && w.app.view.as_ref().is_some_and(|v| v.ready) { w.app.tick(a, on && e != MF_MEDIA_ENGINE_EVENT_ENDED) } }
                }
            });
            after(h); return zero
        }
        WM_TIMER => {
            match w.0 {
                TICK => {
                    let go = with(|w| { let Some(p) = &w.player else { return (false, false) }; let on = !p.paused(); if on && !p.seeking() { let a = p.at(); w.app.tick(a, true) } let idle = w.app.full && w.app.hover_since.elapsed().as_secs() >= 2; if idle && w.app.active { SetCursor(None); } (on, !idle) }).unwrap_or_default();
                    if !go.0 { let _ = KillTimer(Some(h), TICK); }
                    if go.1 { after(h) } else { while let Some(o) = with(|w| w.app.out.pop()).flatten() { effect(h, o) } }
                    return zero
                }
                POLL => { if IsIconic(h).as_bool() { return zero } 
                    let mut new = poll();
                    // Whoever starts to play appears in the settings by itself.
                    if with(|w| w.app.page == Page::Settings && w.app.grab == Grab::None) == Some(true) { let v = crate::audio::apps(); new |= with(|w| std::mem::replace(&mut w.app.apps, v.clone()) != v).unwrap_or(false) }
                    if new { with(|w| w.dirty = true); refresh(h) }
                    return zero
                }
                PADS => { let b = (0..4).find_map(|i| { let mut s = XINPUT_STATE::default(); (XInputGetState(i, &mut s) == 0).then_some(s.Gamepad.wButtons.0) }).unwrap_or(0); with(|w| w.app.pads(b)); after(h); return zero }
                _ => {}
            }
            let _ = KillTimer(Some(h), w.0);
            match w.0 {
                TIP => if with(|w| w.app.tips.iter().any(|t| t.0.has(w.app.mouse.0, w.app.mouse.1))) == Some(true) { with(|w| w.dirty = true); refresh(h) },
                TOAST => { with(|w| w.dirty = true); refresh(h) }
                _ => {}
            }
            return zero
        }
        WM_PAINT => { paint(h); return zero }
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_SETCURSOR if l.0 as u32 & 0xffff == HTCLIENT => {
            let id = with(|w| { let (x, y) = w.app.mouse; match (w.app.grab, w.app.hit(x, y)) { (Grab::Start | Grab::End, _) | (_, Act::Start | Act::End) => IDC_SIZEWE, (_, Act::Search | Act::Field) => IDC_IBEAM, _ => IDC_ARROW } }).unwrap_or(IDC_ARROW);
            SetCursor(LoadCursorW(None, id).ok()); return Some(LRESULT(1))
        }
        // Alt by itself would open a menu this window doesn't have, and swallow the next key. Alt+Space stays.
        WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize && l.0 != 32 => return zero,
        WM_SETTINGCHANGE => { read_light(); after(h) }
        WM_ACTIVATE => { let on = w.0 & 0xffff != 0; with(|w| w.app.active = on); after(h) }
        WM_DROPFILES => {
            let d = HDROP(w.0 as _);
            let mut b = vec![0u16; DragQueryFileW(d, 0, None) as usize + 1];
            let n = DragQueryFileW(d, 0, Some(&mut b)) as usize;
            DragFinish(d);
            let f = PathBuf::from(String::from_utf16_lossy(&b[..n]));
            with(|w| if library::video(&f) || library::picture(&f) { w.app.open(&f) } else { w.app.say("Drop a video, a sound or a picture") });
            let _ = SetForegroundWindow(h);
            after(h); return zero
        }
        WM_SIZE => {
            let small = w.0 == SIZE_MINIMIZED as usize;
            // Nothing to show: give the picture memory back.
            with(|w| if small { w.canvas.resize(0, 0, 1.0); w.canvas.forget(); w.app.thumbs.clear(); w.asked.clear() });
            if !small { refresh(h) }
        }
        WM_DPICHANGED => { let r = &*(l.0 as *const RECT); let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE); return zero }
        WM_GETMINMAXINFO => { let z = with(|w| w.app.set.zoom as i32).unwrap_or(100); let d = GetDpiForWindow(h).max(96) as i32 * z / 100; (*(l.0 as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 560 * d / 96, y: 420 * d / 96 }; return zero }
        WM_ENDSESSION | WM_DESTROY => {
            keep(h);
            if m == WM_DESTROY {
                // Half a file isn't worth keeping, but the thread needs a moment to remove it.
                if with(|w| { w.stop.store(true, Relaxed); w.app.job.is_some() }) == Some(true) { std::thread::sleep(Duration::from_millis(400)) }
                let p = with(|w| w.player.take()); drop(p);
                PostQuitMessage(0); return zero
            }
        }
        _ => {}
    }
    None
}
/// Saves the window's place.
unsafe fn keep(h: HWND) {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let ok = GetWindowPlacement(h, &mut p).is_ok();
    with(|w| { if w.app.alone { return } let p = w.place.unwrap_or(p); let r = p.rcNormalPosition; if ok { w.app.set.window = [r.left, r.top, r.right - r.left, r.bottom - r.top, (p.showCmd == SW_SHOWMAXIMIZED.0 as u32) as i32] } w.app.set.save() });
}
/// Windows' own choice between light and dark apps.
fn read_light() { let mut v = 0u32; let mut n = 4u32; unsafe { let _ = RegGetValueW(HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as _), Some(&mut n)); } LIGHT.store(v == 1, Relaxed) }

/// The library, or with a file just the player.
pub fn run(file: Option<&Path>) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let class = if file.is_some() { w!("GeilerClipPlayer") } else { engine::WINDOW };
        let title = if test() { w!("GeilerClip (test)") } else { w!("GeilerClip") };
        // One library is enough: a second start brings it to the front.
        if file.is_none() { if let Ok(o) = FindWindowW(class, title) { if IsIconic(o).as_bool() { let _ = ShowWindow(o, SW_RESTORE); } let _ = SetForegroundWindow(o); return Ok(()) } }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let i = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(i.into()), PCWSTR(1 as _)).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { style: CS_DBLCLKS, lpfnWndProc: Some(proc), hInstance: i.into(), hIcon: icon, lpszClassName: class, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(video), hInstance: i.into(), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), lpszClassName: w!("GeilerClipVideo"), ..Default::default() });
        let set = Settings::load();
        read_light();
        let [x, y, mut ww, mut wh, max] = set.window;
        // A place on a screen that is gone would hide the window.
        let known = file.is_none() && x != i32::MIN && !MonitorFromRect(&RECT { left: x, top: y, right: x + ww, bottom: y + wh }, MONITOR_DEFAULTTONULL).is_invalid();
        if x == i32::MIN { let d = GetDpiForSystem() as i32; ww = ww * d / 96; wh = wh * d / 96 }
        let h = CreateWindowExW(if test() { WS_EX_ACCEPTFILES | WS_EX_NOACTIVATE } else { WS_EX_ACCEPTFILES }, class, title, WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, if known { x } else { CW_USEDEFAULT }, if known { y } else { CW_USEDEFAULT }, ww, wh, None, None, Some(i.into()), None)?;
        let child = CreateWindowExW(WS_EX_NOPARENTNOTIFY, w!("GeilerClipVideo"), None, WS_CHILD, 0, 0, 16, 16, Some(h), None, Some(i.into()), None)?;
        let mut app = App::new(set);
        app.alone = file.is_some();
        let canvas = Canvas::new(Fonts::new()?);
        WIN.with(|w| *w.borrow_mut() = Some(Win { app, canvas, dirty: true, last: None, high: 0, press: false, light: None, player: None, child, shown: None, count: 0, stop: Default::default(), place: None, thumbs: thumbs(h), asked: HashSet::new(), asked_w: 0 }));
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cyTopHeight: 1, ..Default::default() });
        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
        let mut m = MSG::default();
        if let Some(f) = file { with(|w| w.app.open(f)); } else {
            poll();
            scan(h);
            // The list usually arrives in a few milliseconds; then the window never shows up empty.
            let t = Instant::now();
            while t.elapsed().as_millis() < 40 { if PeekMessageW(&mut m, Some(h), RESULT, RESULT, PM_REMOVE).as_bool() { DispatchMessageW(&m); break } std::thread::sleep(Duration::from_millis(1)); }
            SetTimer(Some(h), POLL, 1000, None);
            // The program may have been moved since it was switched on.
            if reg(RUN, "GeilerClip").is_some_and(|v| v != format!("\"{}\" --tray", exe())) { login(true); }
        }
        after(h);
        // Test windows stay behind whatever the user is doing.
        let _ = ShowWindow(h, if test() { SW_SHOWNOACTIVATE } else if max == 1 && file.is_none() { SW_SHOWMAXIMIZED } else { SW_SHOWNORMAL });
        if !test() { let _ = SetForegroundWindow(h); }
        let _ = UpdateWindow(h);
        while GetMessageW(&mut m, None, 0, 0).as_bool() { DispatchMessageW(&m); }
        WIN.with(|w| *w.borrow_mut() = None);
        Ok(())
    }
}
