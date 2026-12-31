//! Tools for working on GeilerClip.
use crate::{engine::*, mp4::Meta, ring::*, settings::Settings, video::now};
use std::{path::Path, sync::atomic::Ordering::Relaxed, time::Duration};
/// Captures for some seconds with the current settings and saves everything as one clip.
pub fn capture(secs: u64, to: &str) {
    let set = Settings { before: 300, ..Settings::load() };
    let sh = Shared::new(&set);
    let t = crate::engine::capture(&set, &sh, |n| log(&format!("capture failed: {}", FAILS[n])), |t| log(&format!("heard {t}")));
    std::thread::sleep(Duration::from_secs(secs));
    let end = now() - sh.zero;
    std::thread::sleep(Duration::from_millis(500));
    let r = save(Path::new(to), &sh.heads(), &sh.ring.lock().unwrap().cut(0, end), end, &[(SEC, "marker")], Meta { kind: "clip".into(), game: "Test".into(), marks: vec![] });
    log(&format!("capture: {r:?}, {} pictures left out", sh.late.load(Relaxed)));
    sh.stop.store(true, Relaxed);
    for t in t { let _ = t.join(); }
    log("capture ended");
}
/// One click after exactly a second, to see where the encoder puts it.
pub fn click(to: &str) {
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); let _ = windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0); }
    use crate::{audio::*, mp4::*};
    let mut e = Aac::new(20000).unwrap();
    let (mut data, mut s, mut waits) = (vec![], vec![], vec![]);
    for f in 0..100usize {
        let pcm: Vec<i16> = (0..FRAME).flat_map(|i| { let v = if (48000..48010).contains(&(f * FRAME + i)) { 20000 } else { 0 }; [v, v] }).collect();
        e.feed(&pcm, &mut |d| { s.push(Sample { at: data.len() as u64, size: d.len() as u32, time: s.len() as i64 * 1024, key: true }); data.extend_from_slice(d) }).unwrap();
        if f < 6 { waits.push(s.len()) }
    }
    let mut t = Track { head: e.head("Test"), samples: s, end: 0, plain: true };
    close(&mut t);
    write(Path::new(to), vec![t], &Meta::default(), data.len() as u64, |o| o.write_all(&data)).unwrap();
    log(&format!("click: frames out after 1 to 6 frames in: {waits:?}"));
}
/// from to max-MB(0: none) exact|fast start end [start end ...]
pub fn export(a: &[String]) {
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); let _ = windows::Win32::Media::MediaFoundation::MFStartup(windows::Win32::Media::MediaFoundation::MF_VERSION, 0); }
    let n: Vec<f64> = a[4..].iter().map(|x| x.parse().unwrap()).collect();
    let mb: f64 = a[2].parse().unwrap();
    let j = crate::export::Job { from: a[0].clone().into(), to: a[1].clone().into(), keep: n.chunks_exact(2).map(|c| (c[0], c[1])).collect(), sound: crate::export::Sound::All, max: (mb > 0.0).then_some((mb * 1048576.0) as u64), exact: a[3] == "exact", game: String::new(), marks: vec![] };
    let t = std::time::Instant::now();
    let r = crate::export::run(&j, &Default::default(), &|_| {});
    log(&format!("export {}: {r:?} after {:.2} s", a[1], t.elapsed().as_secs_f32()));
}
/// Pictures of every page with made-up clips, into `shots`.
pub fn shots() {
    use crate::{app::*, gfx::*, library::*};
    use std::{rc::Rc, time::SystemTime};
    let _ = std::fs::create_dir_all("shots");
    let games = ["Counter-Strike 2", "Elden Ring", "Fortnite", "Desktop"];
    let all: Vec<Item> = (0..14u64).map(|i| { let g = games[(i * 7 % 4) as usize]; let k = match i { 2 => Kind::Recording, 4 => Kind::Edit, 6 => Kind::Shot, 9 => Kind::Audio, _ => Kind::Clip }; Item { path: format!("C:\\none\\{i}").into(), name: match i { 0 => "Ace on Mirage".into(), 4 => "Malenia, first try (edit)".into(), _ => format!("{g} 2026-12-{:02} 21-{:02}-11", 31 - i, i * 4) }, kind: k, game: g.into(), secs: if k == Kind::Shot { 0.0 } else { 22.0 + i as f64 * 41.0 }, size: (i + 3) * 9_300_000, time: SystemTime::now() - Duration::from_secs(i * 40000), fav: i % 5 == 0, tags: if i == 0 { vec!["ace".into(), "with friends".into()] } else { vec![] }, link: None, marks: if i == 0 { vec![(3000, "kill".into()), (5200, "kill".into()), (9000, "kill".into()), (15000, "death".into())] } else { vec![] } } }).collect();
    let mut a = App::new(Settings::default());
    a.msg(Msg::Items(all, Notes::default()));
    a.live = Live { run: true, state: ON, held: 30000, rec: 0, keys: 0 };
    let mut c = Canvas::new(Fonts::new().unwrap());
    let mut shot = |a: &mut App, n: &str, w: i32, h: i32, s: f32| {
        c.resize(w, h, s); a.draw(&mut c);
        for (k, (p, w, h)) in std::mem::take(&mut a.want).into_iter().enumerate() { let mut i = Image { w, h, px: (0..w * h).map(|i| mix([0xff24435c, 0xff5c3a24, 0xff2f5c3a, 0xff4a2f5c][k % 4], 0xffc8a070, (i / w) as f32 / h as f32 * 0.7 + (i % w) as f32 / w as f32 * 0.2)).collect() }; crate::shot::round_top(&mut i, 11.0 * s); a.thumbs.insert(p, Some(Rc::new(i))); }
        a.draw(&mut c);
        crate::shot::png(Path::new(&format!("shots/{n}.png")), w as u32, h as u32, &c.px).unwrap()
    };
    a.sel = vec!["C:\\none\\1".into()]; a.mouse = (900.0, 200.0);
    shot(&mut a, "library", 1240, 780, 1.0);
    a.menu_for(700.0, 300.0); shot(&mut a, "menu", 1240, 780, 1.0); a.menu = None;
    a.live.state = ON | REC; a.live.rec = 83000; a.set.theme = 1; shot(&mut a, "light", 1240, 780, 1.0); a.set.theme = 0;
    a.job = Some(("Making it fit 10 MB".into(), 0.4)); shot(&mut a, "small", 600, 460, 1.0); a.job = None;
    a.cmd(Cmd::Tags); shot(&mut a, "tags", 1000, 640, 1.0); a.dialog = None;
    a.cmd(Cmd::Learn); shot(&mut a, "phrase", 1000, 640, 1.0); a.dialog = None;
    a.act(Act::Settings); a.screens = vec![(String::new(), "1  2560 x 1440, main".into()), ("x".into(), "2  1920 x 1080".into())]; a.mics = vec![("Microphone (USB)".into(), "m".into())]; a.apps = vec![("discord".into(), "Discord".into()), ("javaw".into(), "Minecraft".into()), ("spotify".into(), "Spotify".into())]; a.set.app("discord", "Discord", 40); a.set.app("spotify", "Spotify", 0); a.set.app("cs2", "Counter-Strike 2", 150); a.cs2 = Some(false); a.set.triggers = [2, 1, 0, 0, 1]; a.live.keys = 1; a.set.pads[0] = 0x300;
    shot(&mut a, "settings", 1240, 2050, 1.0);
    a.live.keys = 0;
    a.act(Act::Show(Filter::All)); a.open(Path::new("C:\\none\\0"));
    if let Some(v) = &mut a.view { v.names = ["Mix", "PC", "Microphone"].map(String::from).to_vec() }
    a.opened(22.0, (1920, 1080), 3); a.tick(9.4, true); a.set.volume = 70;
    for (t, k) in [(2.1, Cmd::Start), (20.0, Cmd::End), (11.0, Cmd::Split), (14.0, Cmd::Split), (12.0, Cmd::Drop)] { a.view.as_mut().unwrap().at = t; a.cmd(k) }
    a.view.as_mut().unwrap().at = 9.4;
    shot(&mut a, "player", 1240, 780, 1.0); shot(&mut a, "player-small", 640, 460, 1.0); shot(&mut a, "player-large", 1860, 1170, 1.5);
    let mut e = App::new(Settings::default()); e.msg(Msg::Items(vec![], Notes::default())); shot(&mut e, "empty", 1000, 640, 1.0);
}
/// Tries to get a small picture and tells why it didn't work.
pub fn thumb(f: &str) { let t = std::time::Instant::now(); let r = crate::shot::thumb(Path::new(f), 246, 138).map(|i| { let _ = crate::shot::png(Path::new("shots/thumb.png"), i.w as u32, i.h as u32, &i.px); (i.w, i.h) }); log(&format!("thumb {f}: {r:?} {:?}", t.elapsed())); }
/// Puts files on a clipboard and reads them back the way other programs do. Uses a window station of its own, so the user's clipboard stays as it is.
pub fn clipboard() {
    use windows::{core::*, Win32::{System::{DataExchange::*, Ole::CF_HDROP, StationsAndDesktops::*}, UI::{Shell::*, WindowsAndMessaging::*}}};
    unsafe {
        let s = CreateWindowStationW(None, 0, 0x37f, None).unwrap();
        SetProcessWindowStation(s).unwrap();
        let d = CreateDesktopW(w!("d"), None, None, Default::default(), 0x1000_0000, None).unwrap();
        SetThreadDesktop(d).unwrap();
        let h = CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None).unwrap();
        let v = [std::path::PathBuf::from("C:\\a b\\ü 1.mp4"), "C:\\two.png".into()];
        let ok = crate::win::set_clipboard(h, CF_HDROP.0, &crate::win::drop_list(&v));
        OpenClipboard(Some(h)).unwrap();
        let g = HDROP(GetClipboardData(CF_HDROP.0 as u32).unwrap().0);
        let got: Vec<_> = (0..DragQueryFileW(g, u32::MAX, None)).map(|i| { let mut b = [0u16; 300]; let n = DragQueryFileW(g, i, Some(&mut b)) as usize; std::path::PathBuf::from(String::from_utf16_lossy(&b[..n])) }).collect();
        let _ = CloseClipboard();
        log(&format!("clipboard: put {ok}, read back equal {}", got == v));
    }
}
/// How long the lists of the settings page take.
pub fn devices() { unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); } let t = std::time::Instant::now(); let a = crate::shot::screens().len(); let x = t.elapsed(); let b = crate::audio::mics().len(); log(&format!("{a} screens after {x:?}, {b} microphones after {:?}", t.elapsed())); }
/// Starts and stops the capture again and again; a crash shows up here first.
pub fn cycle(n: u32) {
    trace();
    let set = Settings::load();
    let mut first = vec![];
    for i in 0..n {
        let sh = Shared::new(&set);
        let t = crate::engine::capture(&set, &sh, |n| log(&format!("capture failed: {}", FAILS[n])), |_| {});
        // Every other round ends early, the rest wait for the first picture.
        let t0 = std::time::Instant::now();
        while t0.elapsed().as_millis() < if i % 2 == 0 { 350 } else { 5000 } && (i % 2 == 0 || sh.heads.lock().unwrap()[0].is_none()) { std::thread::sleep(Duration::from_millis(5)) }
        if i % 2 == 1 { first.push(t0.elapsed().as_millis()) }
        sh.stop.store(true, Relaxed);
        for t in t { let _ = t.join(); }
    }
    first.sort(); log(&format!("{n} rounds done, first picture after {first:?} ms"));
}
/// Writes where a crash happened: module and offset of the last calls.
pub fn trace() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*const [*const u64; 2]) -> i32) -> usize;
        fn RtlCaptureStackBackTrace(skip: u32, n: u32, out: *mut usize, hash: *mut u32) -> u16;
        fn GetModuleHandleExW(flags: u32, at: usize, out: *mut usize) -> i32;
        fn GetModuleFileNameW(m: usize, b: *mut u16, n: u32) -> u32;
        fn GetCurrentThreadId() -> u32;
    }
    unsafe extern "system" fn on(p: *const [*const u64; 2]) -> i32 {
        let r = (*p)[0];
        if *(r as *const u32) != 0xC0000005 { return 0 }
        let mut v = [0usize; 40];
        let n = RtlCaptureStackBackTrace(0, 40, v.as_mut_ptr(), std::ptr::null_mut()) as usize;
        let name = |a: usize| { let (mut m, mut b) = (0, [0u16; 260]); GetModuleHandleExW(6, a, &mut m); let n = GetModuleFileNameW(m, b.as_mut_ptr(), 260) as usize; format!("{}+{:x}", String::from_utf16_lossy(&b[..n]).rsplit('\\').next().unwrap_or(""), a - m) };
        log(&format!("access violation in thread {} at {}: {}", GetCurrentThreadId(), name(*r.add(2) as usize), v[..n].iter().map(|a| name(*a)).collect::<Vec<_>>().join(" < ")));
        0
    }
    unsafe { AddVectoredExceptionHandler(1, on); }
}
/// Hears one program alone and as part of everything, and writes both: is the time the same?
pub fn align(pid: u32, to: &str) {
    use crate::audio::*;
    unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED); }
    let zero = now();
    let mut v = [Src::open(true, "").unwrap(), Src::app(pid).unwrap()];
    for _ in 0..400 { std::thread::sleep(Duration::from_millis(10)); for s in &mut v { s.poll(0, zero).unwrap() } }
    for (i, s) in v.iter().enumerate() { std::fs::write(format!("{to}{i}.pcm"), s.buf.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>()).unwrap() }
}
/// The programs the settings would list.
pub fn apps() { unsafe { let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED); } let t = std::time::Instant::now(); let v = crate::audio::apps(); log(&format!("single {}, {v:?} after {:?}", crate::audio::single(), t.elapsed())) }
/// Uploads one file and says what came of it. With GEILERCLIP_FAKE set to a port it talks to tools/youtube.py instead of Google.
pub fn upload(p: &str, cancel: bool) {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let r = crate::upload::run(std::path::Path::new(p), "Test <1> \"ä\"", &stop, &|s| log(&format!("step: {s}")), &|x| if cancel && x > 0.3 { stop.store(true, std::sync::atomic::Ordering::Relaxed) });
    log(&format!("upload: {r:?}"));
}
