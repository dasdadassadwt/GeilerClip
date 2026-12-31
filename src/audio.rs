//! What the PC plays and what the microphone hears, on one clock, as AAC.
use crate::{engine::Shared, mp4::{mp4a, Head}, ring::SEC, settings::Settings, video::now};
use std::{mem::ManuallyDrop, ptr::null_mut, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Mutex}, time::Duration};
use windows::{core::*, Win32::{Media::{Audio::*, MediaFoundation::*}, System::Com::*}};

pub const RATE: i64 = 48000;
/// Samples in one AAC frame.
pub const FRAME: usize = 1024;

pub struct Aac { mft: IMFTransform, out: IMFSample, asc: Vec<u8>, n: i64 }
impl Aac {
    pub fn new(bytes_per_sec: u32) -> Result<Aac> {
        unsafe {
            let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER)?;
            let kind = |sub: &GUID| -> Result<IMFMediaType> {
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?; t.SetGUID(&MF_MT_SUBTYPE, sub)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?; t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?; t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                Ok(t)
            };
            let i = kind(&MFAudioFormat_PCM)?;
            i.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?; i.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE as u32 * 4)?;
            mft.SetInputType(0, &i, 0)?;
            let o = kind(&MFAudioFormat_AAC)?;
            o.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes_per_sec)?;
            mft.SetOutputType(0, &o, 0)?;
            // The blob starts with 12 bytes of Microsoft's own; the rest is the AudioSpecificConfig.
            let t = mft.GetOutputCurrentType(0)?;
            let mut b = vec![0u8; t.GetBlobSize(&MF_MT_USER_DATA)? as usize];
            t.GetBlob(&MF_MT_USER_DATA, &mut b, None)?;
            let info = mft.GetOutputStreamInfo(0)?;
            let out = MFCreateSample()?;
            out.AddBuffer(&MFCreateMemoryBuffer(info.cbSize.max(8192))?)?;
            mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            Ok(Aac { mft, out, asc: b.get(12..).unwrap_or(&[0x11, 0x90]).to_vec(), n: 0 })
        }
    }
    pub fn head(&self, name: &str) -> Head { Head { video: false, name: name.into(), scale: RATE as u32, w: 0, h: 0, entry: mp4a(RATE as u32, 2, &self.asc) } }
    /// `pcm`: left and right in turn.
    pub fn feed(&mut self, pcm: &[i16], f: &mut dyn FnMut(&[u8])) -> Result<()> {
        unsafe {
            let n = pcm.len() * 2;
            let b = MFCreateMemoryBuffer(n as u32)?;
            let mut p = null_mut();
            b.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(pcm.as_ptr() as *const u8, p, n);
            b.Unlock()?; b.SetCurrentLength(n as u32)?;
            let s = MFCreateSample()?;
            s.AddBuffer(&b)?; s.SetSampleTime(self.n * SEC / RATE)?; s.SetSampleDuration(pcm.len() as i64 / 2 * SEC / RATE)?;
            self.n += pcm.len() as i64 / 2;
            self.mft.ProcessInput(0, &s, 0)?;
        }
        self.drain(f)
    }
    pub fn end(&mut self, f: &mut dyn FnMut(&[u8])) -> Result<()> { unsafe { self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?; } self.drain(f) }
    fn drain(&mut self, f: &mut dyn FnMut(&[u8])) -> Result<()> {
        unsafe { loop {
            let b = self.out.GetBufferByIndex(0)?;
            b.SetCurrentLength(0)?;
            let mut o = [MFT_OUTPUT_DATA_BUFFER { pSample: ManuallyDrop::new(Some(self.out.clone())), ..Default::default() }];
            let mut st = 0;
            let r = self.mft.ProcessOutput(0, &mut o, &mut st);
            let [o] = o;
            drop(ManuallyDrop::into_inner(o.pSample)); drop(ManuallyDrop::into_inner(o.pEvents));
            match r { Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(()), r => r? }
            let (mut p, mut n) = (null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut n))?;
            if n > 0 { f(std::slice::from_raw_parts(p, n as usize)) }
            b.Unlock()?;
        } }
    }
}

/// Windows' name and id of every microphone.
pub fn mics() -> Vec<(String, String)> {
    use windows::Win32::{Devices::FunctionDiscovery::PKEY_Device_FriendlyName, System::Com::STGM_READ};
    let go = || -> Result<Vec<(String, String)>> { unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let c = e.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        Ok((0..c.GetCount()?).filter_map(|i| { let d = c.Item(i).ok()?; Some((d.OpenPropertyStore(STGM_READ).ok()?.GetValue(&PKEY_Device_FriendlyName).ok()?.to_string(), id(&d).ok()?)) }).collect())
    } };
    go().unwrap_or_default()
}
unsafe fn id(d: &IMMDevice) -> Result<String> { let p = d.GetId()?; let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); Ok(s) }

/// One device. Its sound waits in `buf`, whose first sample belongs to the shared position.
pub struct Src { client: IAudioClient, cap: IAudioCaptureClient, pub buf: Vec<i16>, id: String }
impl Src {
    pub fn device(pc: bool, want: &str) -> Result<IMMDevice> {
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            if !want.is_empty() { if let Ok(d) = e.GetDevice(&HSTRING::from(want)) { if d.GetState()? == DEVICE_STATE_ACTIVE { return Ok(d) } } }
            e.GetDefaultAudioEndpoint(if pc { eRender } else { eCapture }, if pc { eConsole } else { eCommunications })
        }
    }
    pub fn open(pc: bool, want: &str) -> Result<Src> {
        unsafe {
            let d = Self::device(pc, want)?;
            let client: IAudioClient = d.Activate(CLSCTX_ALL, None)?;
            let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
            let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY | if pc { AUDCLNT_STREAMFLAGS_LOOPBACK } else { 0 };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, SEC, 0, &f, None)?;
            let cap = client.GetService()?;
            client.Start()?;
            Ok(Src { client, cap, buf: vec![], id: id(&d)? })
        }
    }
    /// What one program and those it started play. Needs Windows 10 2004.
    pub fn app(pid: u32) -> Result<Src> {
        use windows::Win32::System::{Com::StructuredStorage::*, Variant::VT_BLOB};
        unsafe {
            let mut a = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 { ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS { TargetProcessId: pid, ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE } } };
            // Not dropped: it would try to free `a`.
            let v = ManuallyDrop::new(PROPVARIANT { Anonymous: PROPVARIANT_0 { Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 { vt: VT_BLOB, wReserved1: 0, wReserved2: 0, wReserved3: 0, Anonymous: PROPVARIANT_0_0_0 { blob: BLOB { cbSize: size_of_val(&a) as u32, pBlobData: &mut a as *mut _ as _ } } }) } });
            let (tx, rx) = std::sync::mpsc::channel();
            let done: IActivateAudioInterfaceCompletionHandler = Ready(tx).into();
            let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&*v), &done)?;
            rx.recv_timeout(Duration::from_millis(800)).map_err(|_| Error::from(windows::Win32::Foundation::E_FAIL))?;
            let (mut hr, mut c) = (HRESULT(0), None);
            op.GetActivateResult(&mut hr, &mut c)?;
            hr.ok()?;
            let client: IAudioClient = c.ok_or(Error::from(windows::Win32::Foundation::E_FAIL))?.cast()?;
            let f = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 4, nBlockAlign: 4, wBitsPerSample: 16, cbSize: 0 };
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, SEC, 0, &f, None)?;
            let cap = client.GetService()?;
            client.Start()?;
            Ok(Src { client, cap, buf: vec![], id: String::new() })
        }
    }
    /// Takes what has arrived. `pos` is the position of `buf`'s first sample, `zero` when position 0 was.
    pub fn poll(&mut self, pos: i64, zero: i64) -> Result<()> {
        unsafe {
            while self.cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut fl, mut t) = (null_mut(), 0, 0, 0);
                self.cap.GetBuffer(&mut p, &mut n, &mut fl, None, Some(&mut t))?;
                let at = ((t as i64 - zero) as i128 * RATE as i128 / SEC as i128) as i64;
                let silent = fl & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null();
                let known = fl & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 == 0;
                let new: &[i16] = if silent { &[] } else { std::slice::from_raw_parts(p as *const i16, n as usize * 2) };
                let at = if known { at } else { pos + self.buf.len() as i64 / 2 };
                place(&mut self.buf, pos, at, new, n as usize);
                self.cap.ReleaseBuffer(n)?;
            }
            Ok(())
        }
    }
}
impl Drop for Src { fn drop(&mut self) { unsafe { let _ = self.client.Stop(); } } }
/// Puts `n` samples where the clock says they belong. Small differences are left alone, they are only jitter.
fn place(buf: &mut Vec<i16>, pos: i64, at: i64, new: &[i16], n: usize) {
    let end = pos + buf.len() as i64 / 2;
    let off = at - end;
    let mut skip = 0;
    if off > 960 { buf.resize(buf.len() + (off as usize).min(RATE as usize * 10) * 2, 0) } else if off < -960 { skip = ((-off) as usize).min(n) }
    if new.is_empty() { buf.resize(buf.len() + (n - skip) * 2, 0) } else { buf.extend_from_slice(&new[skip * 2..]) }
}
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(std::sync::mpsc::Sender<()>);
impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl { fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> { let _ = self.0.send(()); Ok(()) } }
/// A program that starts playing shall be heard at once.
#[implement(IAudioSessionNotification)]
struct Newcomer(Arc<AtomicBool>);
impl IAudioSessionNotification_Impl for Newcomer_Impl { fn OnSessionCreated(&self, _: Ref<IAudioSessionControl>) -> Result<()> { self.0.store(true, Relaxed); Ok(()) } }

/// The programs that play on this output: process and file.
fn playing(m: &IAudioSessionManager2) -> Result<Vec<(u32, std::path::PathBuf)>> {
    unsafe {
        let e = m.GetSessionEnumerator()?;
        let mut v: Vec<(u32, std::path::PathBuf)> = vec![];
        for i in 0..e.GetCount()? {
            let Ok(c) = e.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
            // 0 is Windows itself.
            let pid = c.GetProcessId().unwrap_or(0);
            if pid == 0 || c.GetState().is_ok_and(|s| s == AudioSessionStateExpired) || v.iter().any(|x| x.0 == pid) { continue }
            v.push((pid, crate::engine::path_of(pid).unwrap_or_default()));
        }
        Ok(v)
    }
}
fn manager(d: &IMMDevice) -> Result<IAudioSessionManager2> { unsafe { d.Activate(CLSCTX_ALL, None) } }
/// How the settings know a program: its file name without the ending.
fn stem(p: &std::path::Path) -> String { p.file_stem().map_or(String::new(), |s| s.to_string_lossy().to_lowercase()) }
/// Every program with sound at the moment: file name and what people call it.
pub fn apps() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    for (pid, p) in Src::device(true, "").and_then(|d| playing(&manager(&d)?)).unwrap_or_default() {
        let s = stem(&p);
        if !s.is_empty() && s != "geilerclip" && !v.iter().any(|x| x.0 == s) { let n = crate::engine::app_name(pid, &p); v.push((s, n)) }
    }
    v.sort_by_key(|x| x.1.to_lowercase());
    v
}
/// Capturing one single program is possible from Windows 10 2004 on.
pub fn single() -> bool {
    use windows::Win32::System::Registry::*;
    let (mut b, mut n) = ([0u16; 16], 32u32);
    let ok = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), w!("CurrentBuildNumber"), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n)).is_ok() };
    ok && String::from_utf16_lossy(&b).trim_matches('\0').parse::<u32>().is_ok_and(|b| b >= 19041)
}
/// Capturing a program includes those it started, so none may be captured twice.
/// shortcut: a launcher whose game has another volume isn't heard while both have sound; matters if launchers ever play something worth keeping.
fn pick(v: &[(u32, u32)], parent: &dyn Fn(u32) -> Option<u32>) -> Vec<u32> {
    let above = |a: u32, b: u32| { let mut p = b; for _ in 0..64 { match parent(p) { Some(x) if x == a => return true, Some(x) if x != p => p = x, _ => return false } } false };
    let keep: Vec<_> = v.iter().filter(|a| !v.iter().any(|b| b.0 != a.0 && b.1 != a.1 && above(a.0, b.0))).collect();
    keep.iter().filter(|b| b.1 > 0 && !keep.iter().any(|a| a.0 != b.0 && above(a.0, b.0))).map(|b| b.0).collect()
}
fn parents() -> std::collections::HashMap<u32, u32> {
    use windows::Win32::{Foundation::CloseHandle, System::Diagnostics::ToolHelp::*};
    let mut m = std::collections::HashMap::new();
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return m };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(s, &mut e).is_ok();
        while ok { m.insert(e.th32ProcessID, e.th32ParentProcessID); ok = Process32NextW(s, &mut e).is_ok() }
        let _ = CloseHandle(s);
    }
    m
}
/// Volume in percent. Whoever isn't listed is recorded as it is.
fn gain(set: &[(String, u32)], stem: &str) -> u32 { set.iter().find(|s| s.0 == stem).map_or(100, |s| s.1) }
fn add(to: &mut [i16], from: &[i16], percent: u32) { for (a, b) in to.iter_mut().zip(from) { *a = (*a as i32 + *b as i32 * percent as i32 / 100).clamp(-32768, 32767) as i16 } }

struct App { pid: u32, stem: String, src: Src, gone: bool }
/// The programs and the position their sound starts at.
struct Heard { pos: i64, v: Vec<App> }
// Safe: these parts of Windows' sound work from any thread, and a lock keeps the threads apart.
unsafe impl Send for Heard {}
/// Every program on its own, instead of what the output plays as a whole.
struct Apps { m: IAudioSessionManager2, news: IAudioSessionNotification, new: Arc<AtomicBool>, id: String, heard: Arc<Mutex<Heard>>, end: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>>, failed: Vec<u32>, last: Vec<(String, u32)> }
impl Apps {
    fn open(pos: i64, zero: i64) -> Result<Apps> {
        let d = Src::device(true, "")?;
        let (m, new) = (manager(&d)?, Arc::new(AtomicBool::new(true)));
        let news: IAudioSessionNotification = Newcomer(new.clone()).into();
        // Windows only reports newcomers to those who have asked for the list once.
        unsafe { m.RegisterSessionNotification(&news)?; let _ = m.GetSessionEnumerator()?.GetCount(); }
        let (heard, end) = (Arc::new(Mutex::new(Heard { pos, v: vec![] })), Arc::new(AtomicBool::new(false)));
        let (h, e) = (heard.clone(), end.clone());
        // Windows keeps only some 30 ms of a single program, so nothing else may hold this thread up.
        let thread = std::thread::Builder::new().name("programs".into()).stack_size(256 << 10).spawn(move || unsafe {
            use windows::Win32::System::Threading::*;
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = AvSetMmThreadCharacteristicsW(w!("Audio"), &mut 0);
            while !e.load(Relaxed) {
                std::thread::sleep(Duration::from_millis(10));
                let mut h = h.lock().unwrap();
                let pos = h.pos;
                for a in &mut h.v { if !a.gone && a.src.poll(pos, zero).is_err() { a.gone = true } }
            }
        }).ok();
        Ok(Apps { m, news, new, id: unsafe { id(&d)? }, heard, end, thread, failed: vec![], last: vec![] })
    }
    /// Lets go of programs that ended and takes in new ones.
    fn look(&mut self, set: &[(String, u32)], look: bool) -> Result<()> {
        if !self.new.swap(false, Relaxed) && !look && self.last == set { return Ok(()) }
        self.last = set.to_vec();
        let all: Vec<(u32, String)> = playing(&self.m)?.into_iter().map(|(p, f)| (p, stem(&f))).collect();
        let up = parents();
        let want = pick(&all.iter().map(|a| (a.0, gain(set, &a.1))).collect::<Vec<_>>(), &|p| up.get(&p).copied());
        let has: Vec<u32> = { let mut h = self.heard.lock().unwrap(); for a in &mut h.v { a.gone |= !want.contains(&a.pid) } h.v.iter().filter(|a| !a.gone).map(|a| a.pid).collect() };
        for p in want {
            if has.contains(&p) { continue }
            match Src::app(p) {
                Ok(src) => { let stem = all.iter().find(|a| a.0 == p).map_or(String::new(), |a| a.1.clone()); self.heard.lock().unwrap().v.push(App { pid: p, stem, src, gone: false }) }
                Err(e) => if !self.failed.contains(&p) { self.failed.push(p); crate::engine::log(&format!("sound of program {p}: {e}")) },
            }
        }
        Ok(())
    }
    /// Adds the next samples of everybody.
    fn mix(&mut self, to: &mut [i16]) {
        let mut h = self.heard.lock().unwrap();
        h.pos += to.len() as i64 / 2;
        for a in &mut h.v { let n = a.src.buf.len().min(to.len()); add(to, &a.src.buf[..n], gain(&self.last, &a.stem)); a.src.buf.drain(..n); }
        // What was already heard of a program that ended still counts.
        h.v.retain(|a| !a.gone || !a.src.buf.is_empty());
    }
}
impl Drop for Apps { fn drop(&mut self) { unsafe { let _ = self.m.UnregisterSessionNotification(&self.news); } self.end.store(true, Relaxed); if let Some(t) = self.thread.take() { let _ = t.join(); } } }
pub fn names(set: &Settings) -> Vec<&'static str> { match (set.pc, set.mic) { (true, true) => vec!["Mix", "PC", "Microphone"], (true, false) => vec!["PC"], (false, true) => vec!["Microphone"], _ => vec![] } }

/// Hears from Windows when devices come, go, or take over.
#[implement(IMMNotificationClient)]
struct Watch(Arc<AtomicBool>);
impl IMMNotificationClient_Impl for Watch_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> { self.0.store(true, Relaxed); Ok(()) }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> { Ok(()) }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, _: ERole, _: &PCWSTR) -> Result<()> { self.0.store(true, Relaxed); Ok(()) }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &windows::Win32::Foundation::PROPERTYKEY) -> Result<()> { Ok(()) }
}

/// Runs until `sh.stop`. `heard` gets the microphone alone.
pub fn run(set: &Settings, sh: &Arc<Shared>, heard: &mut dyn FnMut(&[i16], i64)) -> Result<()> {
    let names = names(set);
    if names.is_empty() { return Ok(()) }
    let mut encs = names.iter().map(|_| Aac::new(20000)).collect::<Result<Vec<_>>>()?;
    let first = set.video as u8;
    { let mut h = sh.heads.lock().unwrap(); for (i, n) in names.iter().enumerate() { h[first as usize + i] = Some(encs[i].head(n)) } }
    let wants = [set.pc.then_some((true, String::new())), set.mic.then_some((false, set.mic_id.clone()))];
    let mut src: Vec<Option<Src>> = wants.iter().map(|w| w.as_ref().and_then(|w| Src::open(w.0, &w.1).ok())).collect();
    let (mut apps, single): (Option<Apps>, bool) = (None, set.pc && single());
    let changed = Arc::new(AtomicBool::new(false));
    let watch: IMMNotificationClient = Watch(changed.clone()).into();
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    unsafe { devices.RegisterEndpointNotificationCallback(&watch)? }
    let (mut pos, mut out, mut turn) = (0i64, vec![0i64; encs.len()], 0u32);
    let mut bufs = [[0i16; FRAME * 2]; 3];
    while !sh.stop.load(Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        turn += 1;
        let look = changed.swap(false, Relaxed);
        let vols = sh.apps.lock().unwrap().clone();
        let each = single && !vols.is_empty();
        if each {
            src[0] = None;
            let moved = look && apps.as_ref().is_some_and(|a| unsafe { Src::device(true, "").and_then(|d| id(&d)).is_ok_and(|i| i != a.id) });
            if moved || apps.is_none() { apps = Apps::open(pos, sh.zero).ok() }
            if apps.as_mut().is_some_and(|a| a.look(&vols, turn % 20 == 0).is_err()) { apps = None }
        } else if apps.take().is_some() { src[0] = Src::open(true, "").ok() }
        for (i, (s, w)) in src.iter_mut().zip(&wants).enumerate() {
            let Some(w) = w else { continue };
            if i == 0 && each { continue }
            let gone = s.as_mut().is_some_and(|s| s.poll(pos, sh.zero).is_err());
            // Another headset, or Windows switched its usual device: change over.
            let moved = match s { Some(s) => look && unsafe { Src::device(w.0, &w.1).and_then(|d| id(&d)).is_ok_and(|i| i != s.id) }, None => look || turn % 50 == 0 };
            if gone || moved { *s = Src::open(w.0, &w.1).ok(); }
        }
        // What hasn't arrived by now is silence.
        let limit = (now() - sh.zero - SEC * 6 / 100) * RATE / SEC;
        while pos + FRAME as i64 <= limit {
            let mut k = 0;
            let both = set.pc && set.mic;
            if both { bufs[0] = [0; FRAME * 2]; k = 1 }
            for (i, s) in src.iter_mut().enumerate() {
                if wants[i].is_none() { continue }
                bufs[k] = [0; FRAME * 2];
                if let Some(s) = s { let n = s.buf.len().min(FRAME * 2); bufs[k][..n].copy_from_slice(&s.buf[..n]); s.buf.drain(..n); }
                if let (0, Some(a)) = (i, &mut apps) { a.mix(&mut bufs[k]) }
                if i == 1 { heard(&bufs[k], pos * SEC / RATE) }
                if both { let (m, x) = bufs.split_at_mut(k); for (m, x) in m[0].iter_mut().zip(&x[0]) { *m = m.saturating_add(*x) } }
                k += 1;
            }
            pos += FRAME as i64;
            for (i, e) in encs.iter_mut().enumerate() {
                let n = &mut out[i];
                e.feed(&bufs[i], &mut |d| { let t = *n * FRAME as i64 * SEC / RATE; *n += 1; sh.ring.lock().unwrap().push(first + i as u8, true, t, &[d]) })?;
            }
        }
        sh.sound.store(pos * SEC / RATE - 3 * FRAME as i64 * SEC / RATE, Relaxed);
    }
    unsafe { let _ = devices.UnregisterEndpointNotificationCallback(&watch); }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_program_twice() {
        // 1 started 2, 2 started 3; 9 stands alone.
        let up = |p: u32| match p { 2 => Some(1), 3 => Some(2), 9 => Some(9), _ => None };
        let f = |v: &[(u32, u32)]| pick(v, &up);
        assert_eq!(f(&[(1, 100), (3, 100), (9, 50)]), [1, 9]);
        // Different volumes: the game counts, not its launcher.
        assert_eq!(f(&[(1, 100), (3, 40), (9, 0)]), [3]);
        assert_eq!(f(&[(1, 100), (2, 40), (3, 40)]), [2]);
        assert_eq!(f(&[(1, 0), (3, 100)]), [3]);
    }
    #[test]
    fn volumes_add_up() {
        let mut b = [1000i16, -1000, 30000, -30000];
        add(&mut b, &[1000, 1000, 10000, -10000], 50);
        assert_eq!(b, [1500, -500, 32767, -32768]);
        assert_eq!((gain(&[("discord".into(), 0)], "discord"), gain(&[("discord".into(), 0)], "cs2")), (0, 100));
    }
    #[test]
    fn sound_keeps_its_place() {
        let mut b = vec![];
        place(&mut b, 0, 5, &[1; 960], 480);
        assert_eq!(b.len(), 960);
        // The PC was silent for a second: Windows sends nothing at all then.
        place(&mut b, 0, 48480, &[2; 960], 480);
        assert_eq!((b.len(), b[48480 * 2], b[48480 * 2 - 1]), ((48480 + 480) * 2, 2, 0));
        // Twice the same moment, after a device change.
        place(&mut b, 0, 47480, &[3; 960], 480);
        assert_eq!(b.len(), (48480 + 480) * 2);
        place(&mut b, 100_000, 100_000 + 48960, &[], 480);
        assert_eq!(b.len(), (48480 + 960) * 2);
    }
}
