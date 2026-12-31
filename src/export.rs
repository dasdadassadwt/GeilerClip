//! Makes a new file from an old one: cuts, and shrinks to a size. The old file is only ever read.
use crate::{audio::{Aac, FRAME, RATE}, mp4::{self, Head, Meta, Sample, Track}, ring::SEC, video::{pair, Enc, Gpu}};
use std::{fs::File, io::{self, BufReader, BufWriter, Cursor, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering::Relaxed}};
use windows::{core::*, Win32::{Media::MediaFoundation::*, System::Com::StructuredStorage::PROPVARIANT}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sound { All, /// Only this one, counted among the sound tracks.
    One(usize), None }
#[derive(Clone, Debug)]
pub struct Job { pub from: PathBuf, pub to: PathBuf, /// Seconds that stay, in order.
    pub keep: Vec<(f64, f64)>, pub sound: Sound, /// Largest size in bytes.
    pub max: Option<u64>, /// Cut at the very picture, which needs encoding. Otherwise up to a second more stays in front.
    pub exact: bool, pub game: String, pub marks: Vec<(u32, String)> }
pub type Told = std::result::Result<(), String>;
const STOPPED: &str = "Cancelled";

/// How long a file of another program is, in seconds.
fn length(p: &Path) -> Result<f64> {
    unsafe { let r = MFCreateSourceReaderFromURL(&HSTRING::from(p), None)?; Ok(u64::try_from(&r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?)? as f64 / 1e7) }
}
pub fn run(j: &Job, stop: &AtomicBool, progress: &dyn Fn(f32)) -> Told {
    // The library knows no length for files of other programs.
    if j.keep == [(0.0, 0.0)] {
        let s = length(&j.from).map_err(|_| "Windows can't read this file")?;
        if s <= 0.0 { return Err("The length of this file is unknown".into()) }
        return run(&Job { from: j.from.clone(), to: j.to.clone(), keep: vec![(0.0, s)], sound: j.sound, max: j.max, exact: j.exact, game: j.game.clone(), marks: j.marks.clone() }, stop, progress)
    }
    if j.keep.iter().all(|k| k.1 - k.0 < 0.02) { return Err("Nothing would be left".into()) }
    let info = mp4::read(&j.from, true).ok().filter(|i| !i.tracks.is_empty() && i.tracks.iter().all(|t| t.plain && !t.samples.is_empty()));
    let r = match info {
        Some(i) if j.max.is_none() && (!j.exact || clean(&i.tracks, &j.keep)) => copy(j, i.tracks, stop).map_err(|e| if stop.load(Relaxed) { STOPPED.into() } else { format!("The file could not be written: {e}") }),
        _ => encode(j, stop, progress),
    };
    if r.is_err() { let _ = std::fs::remove_file(mp4::part(&j.to)); }
    r
}
/// Do all pieces start at a complete picture anyway?
fn clean(t: &[Track], keep: &[(f64, f64)]) -> bool {
    let Some(v) = t.iter().find(|t| t.head.video) else { return true };
    keep.iter().all(|k| v.samples.iter().any(|s| s.key && (s.time as f64 / v.head.scale as f64 - k.0).abs() < 0.02))
}
fn marks(j: &Job, keep: &[(f64, f64)]) -> Meta {
    let mut m = Meta { kind: "edit".into(), game: j.game.clone(), marks: vec![] };
    for (t, k) in &j.marks { let (s, mut base) = (*t as f64 / 1000.0, 0.0); for p in keep { if s >= p.0 && s < p.1 { m.marks.push((((base + s - p.0) * 1000.0) as u32, k.clone())) } base += p.1 - p.0 } }
    m
}
trait Data: Read + Seek {}
impl<T: Read + Seek> Data for T {}
/// Writes the samples in the order they are played. `at` says where each is in its source.
fn join(to: &Path, src: &mut [Box<dyn Data>], mut tracks: Vec<(usize, Track)>, meta: &Meta, stop: &AtomicBool) -> io::Result<()> {
    // A second of each track at a time, as players like to read.
    let mut order: Vec<(i64, usize, usize)> = tracks.iter().enumerate().flat_map(|(t, x)| x.1.samples.iter().enumerate().map(move |(i, s)| (s.time / x.1.head.scale as i64, t, i))).collect();
    order.sort_unstable();
    let (mut len, mut list) = (0u64, Vec::with_capacity(order.len()));
    for (_, t, i) in order { let k = tracks[t].0; let s = &mut tracks[t].1.samples[i]; list.push((k, s.at, s.size)); s.at = len; len += s.size as u64 }
    mp4::write(to, tracks.into_iter().map(|t| t.1).collect(), meta, len, |o| {
        let mut b = vec![];
        let mut pos = vec![u64::MAX; src.len()];
        for (k, at, n) in list {
            if stop.load(Relaxed) { return Err(io::ErrorKind::Interrupted.into()) }
            if pos[k] != at { src[k].seek(SeekFrom::Start(at))?; }
            b.resize(n as usize, 0);
            src[k].read_exact(&mut b)?;
            o.write_all(&b)?;
            pos[k] = at + n as u64;
        }
        Ok(())
    })
}
/// Takes the pieces as they are, starting at the last complete picture before each.
fn copy(j: &Job, tracks: Vec<Track>, stop: &AtomicBool) -> io::Result<()> {
    let sec = |t: &Track, v: i64| v as f64 / t.head.scale as f64;
    let video = tracks.iter().find(|t| t.head.video);
    let keep: Vec<(f64, f64)> = j.keep.iter().map(|k| (video.map_or(k.0, |v| v.samples.iter().rev().find(|s| s.key && sec(v, s.time) <= k.0 + 0.002).map_or(0.0, |s| sec(v, s.time))), k.1)).collect();
    let mut n = 0;
    let mut out = vec![];
    for t in &tracks {
        if !t.head.video { n += 1; match j.sound { Sound::None => continue, Sound::One(i) if i + 1 != n => continue, _ => {} } }
        let scale = t.head.scale as f64;
        let (mut v, mut base) = (vec![], 0.0f64);
        for k in &keep {
            v.extend(t.samples.iter().filter(|s| { let x = sec(t, s.time); x > k.0 - 0.001 && x < k.1 - 0.001 }).map(|s| Sample { time: s.time + ((base - k.0) * scale).round() as i64, ..s.clone() }));
            base += k.1.min(sec(t, t.end)) - k.0;
        }
        for i in 1..v.len() { v[i].time = v[i].time.max(v[i - 1].time) }
        let mut x = Track { head: t.head.clone(), samples: v, end: 0, plain: true };
        mp4::close(&mut x);
        // A still picture may last longer than the one before it.
        if t.head.video { x.end = x.end.max((base * scale) as i64) }
        if !x.samples.is_empty() { out.push((0, x)) }
    }
    join(&j.to, &mut [Box::new(BufReader::with_capacity(1 << 20, File::open(&j.from)?))], out, &marks(j, &keep), stop)
}

struct Reader { r: IMFSourceReader, i: u32 }
impl Reader {
    /// `nth` track of its kind.
    unsafe fn new(path: &Path, video: bool, nth: usize, g: Option<&Gpu>) -> Result<Option<Reader>> {
        let mut a = None;
        MFCreateAttributes(&mut a, 3)?;
        let a = a.ok_or(windows::Win32::Foundation::E_FAIL)?;
        if let Some(g) = g { a.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &g.man)?; a.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?; a.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?; }
        // From an opened file, since # and % in a name would mean something else in an address.
        let f = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &HSTRING::from(path))?;
        let r = MFCreateSourceReaderFromByteStream(&f, &a)?;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        let want = if video { MFMediaType_Video } else { MFMediaType_Audio };
        let mut n = 0;
        for i in 0.. {
            let Ok(t) = r.GetNativeMediaType(i, 0) else { return Ok(None) };
            if t.GetMajorType()? == want { if n == nth { r.SetStreamSelection(i, true)?; return Ok(Some(Reader { r, i })) } n += 1 }
        }
        Ok(None)
    }
    unsafe fn seek(&self, t: i64) -> Result<()> { self.r.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(t)) }
    unsafe fn next(&self) -> Result<Option<(i64, IMFSample)>> {
        loop {
            let (mut fl, mut t, mut s) = (0u32, 0i64, None);
            self.r.ReadSample(self.i, 0, None, Some(&mut fl), Some(&mut t), Some(&mut s))?;
            if fl & MF_SOURCE_READERF_ERROR.0 as u32 != 0 { return Err(windows::Win32::Foundation::E_FAIL.into()) }
            if let Some(s) = s { return Ok(Some((t, s))) }
            if fl & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 { return Ok(None) }
        }
    }
}
fn ticks(s: f64) -> i64 { (s * SEC as f64) as i64 }

/// One sound track, cut to the sample.
unsafe fn sound(j: &Job, nth: usize, rate: u32, name: &str, stop: &AtomicBool) -> Result<Option<(Track, Vec<u8>)>> {
    let Some(r) = Reader::new(&j.from, false, nth, None)? else { return Ok(None) };
    let t = MFCreateMediaType()?;
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?; t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
    t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?; t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?; t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?; t.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?; t.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE as u32 * 4)?;
    r.r.SetCurrentMediaType(r.i, None, &t)?;
    let mut e = Aac::new(rate)?;
    let (mut data, mut samples, mut pcm) = (vec![], vec![], Vec::<i16>::new());
    let mut take = |d: &[u8]| { samples.push(Sample { at: data.len() as u64, size: d.len() as u32, time: samples.len() as i64 * FRAME as i64, key: true }); data.extend_from_slice(d) };
    for k in &j.keep {
        let len = ((k.1 - k.0) * RATE as f64) as usize * 2;
        let mut done = 0;
        r.seek(ticks(k.0))?;
        while done < len {
            if stop.load(Relaxed) { return Ok(None) }
            let Some((t, s)) = r.next()? else { break };
            let at = ((t - ticks(k.0)) as f64 * RATE as f64 / SEC as f64).round() as i64 * 2;
            let b = s.ConvertToContiguousBuffer()?;
            let (mut p, mut n) = (std::ptr::null_mut(), 0);
            b.Lock(&mut p, None, Some(&mut n))?;
            let v = std::slice::from_raw_parts(p as *const i16, n as usize / 2);
            // Holes become silence, so nothing behind them moves.
            let gap = at - done as i64;
            if gap > 960 { let z = (gap as usize).min(len - done); pcm.resize(pcm.len() + z, 0); done += z }
            let skip = if gap < -960 || done == 0 { (-gap).max(0) as usize } else { 0 };
            if skip < v.len() { let v = &v[skip..]; let v = &v[..v.len().min(len - done)]; pcm.extend_from_slice(v); done += v.len() }
            b.Unlock()?;
            let n = pcm.len() / (FRAME * 2) * FRAME * 2;
            for f in pcm[..n].chunks(FRAME * 2) { e.feed(f, &mut take)? }
            pcm.drain(..n);
        }
        while done < len { let n = (len - done).min(FRAME * 2); pcm.resize(pcm.len() + n, 0); done += n; let n = pcm.len() / (FRAME * 2) * FRAME * 2; for f in pcm[..n].chunks(FRAME * 2) { e.feed(f, &mut take)? } pcm.drain(..n); }
    }
    pcm.resize(FRAME * 2, 0);
    e.feed(&pcm, &mut take)?;
    e.end(&mut take)?;
    let mut t = Track { head: e.head(name), samples, end: 0, plain: true };
    mp4::close(&mut t);
    Ok(Some((t, data)))
}

/// Size and speed that still look good with so few bits.
fn fit(w: u32, h: u32, fps: u32, bits: f64) -> (u32, u32, u32) {
    let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
    let mut last = (w & !1, h & !1, fps);
    for (short, f) in [(9999, 120), (1440, 60), (1080, 60), (1080, 30), (720, 60), (720, 30), (540, 30), (480, 30), (360, 30), (270, 24)] {
        let k = (short as f64 / w.min(h) as f64).min(1.0);
        last = (even(w as f64 * k), even(h as f64 * k), fps.min(f));
        if bits / (last.0 as f64 * last.1 as f64 * (last.2 as f64 / 60.0).powf(0.7) * 60.0) >= 0.045 { break }
    }
    last
}
fn encode(j: &Job, stop: &AtomicBool, progress: &dyn Fn(f32)) -> Told {
    let secs: f64 = j.keep.iter().map(|k| k.1 - k.0).sum();
    let tell = |e: Error| -> String { if stop.load(Relaxed) { STOPPED.into() } else if e.code() == MF_E_TOPO_CODEC_NOT_FOUND { "This graphics card offers no H.264 encoder".into() } else { format!("Windows can't read or convert this file ({})", e.message()) } };
    let disk = |e: io::Error| if stop.load(Relaxed) { STOPPED.to_string() } else { format!("The file could not be written: {e}") };
    unsafe {
        let g = Gpu::new(None).map_err(tell)?;
        let native = match Reader::new(&j.from, true, 0, Some(&g)).map_err(tell)? { Some(r) => { let t = r.r.GetNativeMediaType(r.i, 0).map_err(tell)?; let s = t.GetUINT64(&MF_MT_FRAME_SIZE).map_err(tell)?; let f = t.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(pair(60, 1)); Some(((s >> 32) as u32, s as u32, (((f >> 32) as f64 / (f as u32).max(1) as f64).round() as u32).clamp(24, 120))) } None => None };
        let room = j.max.map(|m| m as f64 * 8.0 * 0.965 / secs);
        let rate = match room { Some(r) if r < 700_000.0 => 12000, Some(_) => 16000, None => 20000 };
        let names = mp4::read(&j.from, false).map(|i| i.tracks.into_iter().filter(|t| !t.head.video).map(|t| t.head.name).collect::<Vec<_>>()).unwrap_or_default();
        let mut tracks = vec![];
        let which: Vec<usize> = match j.sound { Sound::None => vec![], Sound::One(i) => vec![i], Sound::All if j.max.is_some() => vec![0], Sound::All => (0..8).collect() };
        for i in which { match sound(j, i, rate, names.get(i).map_or("Sound", |s| s), stop).map_err(tell)? { Some(t) => tracks.push(t), None => break } if stop.load(Relaxed) { return Err(STOPPED.into()) } }
        let heard: u64 = tracks.iter().map(|t| t.1.len() as u64).sum();
        let meta = marks(j, &j.keep);
        let Some((w, h, fps)) = native else {
            if tracks.is_empty() { return Err("There is nothing to convert in this file".into()) }
            if j.max.is_some_and(|m| heard > m) { return Err("It is too long for that size".into()) }
            let (mut src, mut out): (Vec<Box<dyn Data>>, _) = (vec![], vec![]);
            for (i, (t, d)) in tracks.into_iter().enumerate() { src.push(Box::new(Cursor::new(d))); out.push((i, t)) }
            return join(&j.to, &mut src, out, &meta, stop).map_err(disk);
        };
        let mut bits = match room { Some(r) => r - heard as f64 * 8.0 / secs, None => (w * h) as f64 * (fps as f64 / 60.0).powf(0.7) * 60.0 * 0.13 }.min(6e7);
        // Below this there is nothing left to recognise.
        if bits < 60_000.0 { return Err("It is too long for that size".into()) }
        let tmp = j.to.with_extension("tmp");
        let mut go = || -> Told {
            for turn in 0..4 {
                let (ow, oh, of) = if j.max.is_some() { fit(w, h, fps, bits) } else { (w & !1, h & !1, fps) };
                let v = picture(j, &g, (ow, oh, of), bits as u32, &tmp, stop, &|p| progress(p * if turn == 0 { 1.0 } else { 0.99 })).map_err(tell)?;
                if stop.load(Relaxed) { return Err(STOPPED.into()) }
                let seen = tmp.metadata().map_err(disk)?.len();
                let all = seen + heard + (v.samples.len() + tracks.iter().map(|t| t.0.samples.len()).sum::<usize>()) as u64 * 14 + 4096;
                if let Some(m) = j.max.filter(|m| all > *m) { if turn == 3 { break } bits *= (m as f64 - heard as f64) / (all as f64 - heard as f64) * 0.94; continue }
                let (mut src, mut out): (Vec<Box<dyn Data>>, _) = (vec![Box::new(BufReader::with_capacity(1 << 20, File::open(&tmp).map_err(disk)?))], vec![(0, v)]);
                for (i, (t, d)) in std::mem::take(&mut tracks).into_iter().enumerate() { src.push(Box::new(Cursor::new(d))); out.push((i + 1, t)) }
                return join(&j.to, &mut src, out, &meta, stop).map_err(disk);
            }
            Err("It could not be made that small".into())
        };
        let r = go();
        let _ = std::fs::remove_file(&tmp);
        r
    }
}
/// Decodes, scales and encodes the pieces on the graphics card into one stream.
unsafe fn picture(j: &Job, g: &Gpu, (w, h, fps): (u32, u32, u32), bits: u32, to: &Path, stop: &AtomicBool, progress: &dyn Fn(f32)) -> Result<Track> {
    let fail = |_: io::Error| Error::from(windows::Win32::Foundation::E_FAIL);
    let r = Reader::new(&j.from, true, 0, Some(g))?.ok_or(windows::Win32::Foundation::E_FAIL)?;
    let t = MFCreateMediaType()?;
    // No frame rate here, or the pictures would be converted to an even one.
    t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?; t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?; t.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?; t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
    r.r.SetCurrentMediaType(r.i, None, &t)?;
    let mut e = Enc::new(g, w, h, fps, bits)?;
    let mut o = BufWriter::with_capacity(1 << 20, File::create(to).map_err(fail)?);
    let (mut samples, mut len, mut bad) = (Vec::<Sample>::new(), 0u64, None);
    let mut take = |_: &Enc, key: bool, t: i64, d: &[u8]| { samples.push(Sample { at: len, size: d.len() as u32, time: (t * 9 + 500) / 1000, key }); len += d.len() as u64; if let Err(e) = o.write_all(d) { bad = Some(e) } };
    let total = ticks(j.keep.iter().map(|k| k.1 - k.0).sum());
    let (mut base, mut last, mut key) = (0i64, i64::MIN / 2, 0i64);
    for k in &j.keep {
        let (a, b) = (ticks(k.0), ticks(k.1));
        let mut emit = |s: IMFSample, t: i64| -> Result<()> {
            let at = base + (t - a).max(0);
            if at - last < SEC / fps as i64 * 3 / 4 { return Ok(()) }
            last = at;
            while !e.ready() { e.pump(true, &mut take)? }
            s.SetSampleTime(at)?; s.SetSampleDuration(SEC / fps as i64)?;
            e.feed(&s, at >= key)?;
            if at >= key { key = at + SEC }
            progress(at as f32 / total as f32);
            e.pump(false, &mut take)
        };
        r.seek(a)?;
        // What was on screen when the piece begins may have come long before.
        let (mut before, mut begun) = (None, false);
        while let Some((t, s)) = r.next()? {
            if stop.load(Relaxed) { return Ok(Track::default()) }
            if t < a - 10_000 { before = Some(s); continue }
            if t > a + 50_000 && !begun { if let Some(s) = before.take() { emit(s, a)? } }
            begun = true;
            if t >= b - 10_000 { break }
            emit(s, t)?;
        }
        if !begun { if let Some(s) = before { emit(s, a)? } }
        base += b - a;
    }
    e.end(&mut take)?;
    if let Some(e) = bad { return Err(fail(e)) }
    o.flush().map_err(fail)?;
    drop(o);
    let head: Head = e.head().ok_or(windows::Win32::Foundation::E_FAIL)?;
    Ok(Track { head, samples, end: base * 9 / 1000, plain: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::tests::{dir, heads};
    #[test]
    fn copying_cuts_at_complete_pictures() {
        let d = dir("cut");
        let h = heads();
        // Ten seconds with a complete picture each second; every sample holds its own number.
        let v = Track { head: h[0].clone(), samples: (0..300).map(|i| Sample { at: i * 4, size: 4, time: i as i64 * 3000, key: i % 30 == 0 }).collect(), end: 900000, plain: true };
        let a = Track { head: h[1].clone(), samples: (0..468).map(|i| Sample { at: 1200 + i * 4, size: 4, time: i as i64 * 1024, key: true }).collect(), end: 479232, plain: true };
        let f = d.join("a # 100%.mp4");
        mp4::write(&f, vec![v, a], &Meta::default(), 1200 + 468 * 4, |o| { for i in 0..768u32 { o.write_all(&i.to_be_bytes())? } Ok(()) }).unwrap();
        let old = std::fs::read(&f).unwrap();
        let j = Job { from: f.clone(), to: d.join("b.mp4"), keep: vec![(1.5, 3.0), (7.0, 9.0)], sound: Sound::All, max: None, exact: false, game: "G".into(), marks: vec![(2000, "kill".into()), (5000, "lost".into()), (8000, "death".into())] };
        run(&j, &AtomicBool::new(false), &|_| {}).unwrap();
        let b = std::fs::read(&j.to).unwrap();
        let i = mp4::read(&j.to, true).unwrap();
        let id = |s: &Sample| u32::from_be_bytes(b[s.at as usize..s.at as usize + 4].try_into().unwrap());
        let v = &i.tracks[0];
        assert_eq!(v.samples.iter().map(id).collect::<Vec<_>>(), (30..90).chain(210..270).collect::<Vec<_>>());
        assert_eq!((v.end, v.samples[60].time, v.samples[60].key), (360000, 180000, true));
        // Sound stays with its picture: the first frame at or after 7 s now plays at 2 s.
        let s = i.tracks[1].samples.iter().find(|s| id(s) >= 300 + 328).unwrap();
        assert!((s.time - 96000).abs() < 1024 && i.tracks[1].samples.windows(2).all(|w| w[1].time > w[0].time));
        assert_eq!(i.meta.unwrap(), Meta { kind: "edit".into(), game: "G".into(), marks: vec![(1000, "kill".into()), (3000, "death".into())] });
        assert_eq!(std::fs::read(&f).unwrap(), old);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn small_targets_get_smaller_pictures() {
        assert_eq!(fit(1920, 1080, 60, 12e6), (1920, 1080, 60));
        let (w, h, f) = fit(1920, 1080, 60, 2.6e6); assert!(h <= 1080 && f <= 60 && w % 2 == 0 && (w, h, f) != (1920, 1080, 60));
        assert_eq!(fit(1080, 1920, 60, 1e5), (270, 480, 24));
    }
}
