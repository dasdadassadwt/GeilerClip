//! Writes and reads MP4 files. Sample descriptions are kept as they are, so copying works for any codec.
use std::{fs::{self, File}, io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write}, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq)]
pub struct Sample { pub at: u64, pub size: u32, /// In the track's own time scale.
    pub time: i64, pub key: bool }
/// What a player must know about a track before its first sample.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Head { pub video: bool, pub name: String, pub scale: u32, pub w: u32, pub h: u32, /// The complete box inside `stsd`.
    pub entry: Vec<u8> }
#[derive(Clone, Debug, Default)]
pub struct Track { pub head: Head, pub samples: Vec<Sample>, /// Where the last sample ends.
    pub end: i64, /// Shown in the order they are stored.
    pub plain: bool }
impl Track { pub fn secs(&self) -> f64 { self.end as f64 / self.head.scale.max(1) as f64 } }

/// What GeilerClip notes inside a file. Everything else about a clip can change and lives in the library.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta { pub kind: String, pub game: String, /// Milliseconds and what happened.
    pub marks: Vec<(u32, String)> }
impl Meta {
    pub fn write(&self) -> String {
        let one = |s: &str| s.replace(['\n', '\r'], " ");
        let mut s = format!("kind={}\ngame={}\n", one(&self.kind), one(&self.game));
        for (t, k) in &self.marks { s += &format!("mark={t} {}\n", one(k)) }
        s
    }
    pub fn read(s: &str) -> Meta {
        let mut m = Meta::default();
        for (k, v) in s.lines().filter_map(|l| l.split_once('=')) {
            match k { "kind" => m.kind = v.into(), "game" => m.game = v.into(), "mark" => if let Some((t, k)) = v.split_once(' ').and_then(|(t, k)| Some((t.parse().ok()?, k))) { m.marks.push((t, k.into())) }, _ => {} }
        }
        m
    }
}

fn boxed(name: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let n = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut v = Vec::with_capacity(n);
    v.extend((n as u32).to_be_bytes()); v.extend(name);
    for p in parts { v.extend(*p) }
    v
}
fn words(v: &[u32]) -> Vec<u8> { v.iter().flat_map(|x| x.to_be_bytes()).collect() }
const MATRIX: [u32; 9] = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000];

/// H.264 description from its two parameter sets.
pub fn avc1(w: u32, h: u32, sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut c = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
    c.extend((sps.len() as u16).to_be_bytes()); c.extend(sps); c.push(1); c.extend((pps.len() as u16).to_be_bytes()); c.extend(pps);
    let mut e = vec![0u8; 78];
    e[7] = 1;
    e[24..26].copy_from_slice(&(w as u16).to_be_bytes()); e[26..28].copy_from_slice(&(h as u16).to_be_bytes());
    e[29] = 0x48; e[33] = 0x48; e[41] = 1; e[75] = 24; e[76] = 0xff; e[77] = 0xff;
    // BT.709, video range: what the graphics card is told to produce.
    let colr = boxed(b"colr", &[b"nclx", &[0, 1, 0, 1, 0, 1, 0]]);
    boxed(b"avc1", &[&e, &boxed(b"avcC", &[&c]), &colr])
}
/// AAC description from its AudioSpecificConfig.
pub fn mp4a(rate: u32, channels: u16, asc: &[u8]) -> Vec<u8> {
    let tag = |t: u8, b: &[u8]| { let mut v = vec![t, b.len() as u8]; v.extend(b); v };
    let mut dec = vec![0x40, 0x15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; dec.extend(tag(5, asc));
    let mut es = vec![0, 0, 0]; es.extend(tag(4, &dec)); es.extend(tag(6, &[2]));
    let mut e = vec![0u8; 28];
    e[7] = 1; e[17] = channels as u8; e[19] = 16; e[24..28].copy_from_slice(&(rate << 16).to_be_bytes());
    boxed(b"mp4a", &[&e, &boxed(b"esds", &[&[0; 4], &tag(3, &es)])])
}

fn trak(id: u32, t: &Track) -> Vec<u8> {
    let (h, s) = (&t.head, &t.samples);
    let ms = (t.end.max(0) as u64 * 1000 / h.scale.max(1) as u64) as u32;
    let mut k = words(&[if h.video || id <= 2 { 7 } else { 6 }, 0, 0, id, 0, ms, 0, 0]);
    k.extend([0, 0]); k.extend(if h.video { [0, 0] } else { [0, 1] }); k.extend(if h.video { [0u8; 4] } else { [1, 0, 0, 0] });
    k.extend(words(&MATRIX)); k.extend(words(&[h.w << 16, h.h << 16]));
    let mut mdhd = words(&[1 << 24, 0, 0, 0, 0, h.scale]); mdhd.extend((t.end.max(0) as u64).to_be_bytes()); mdhd.extend([0x55, 0xc4, 0, 0]);
    let mut hdlr = words(&[0, 0]); hdlr.extend(if h.video { b"vide" } else { b"soun" }); hdlr.extend([0; 12]); hdlr.extend(h.name.as_bytes()); hdlr.push(0);
    let media = if h.video { boxed(b"vmhd", &[&words(&[1, 0, 0])]) } else { boxed(b"smhd", &[&words(&[0, 0])]) };
    let dinf = boxed(b"dinf", &[&boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])])]);
    let mut stts: Vec<(u32, u32)> = vec![];
    for (i, x) in s.iter().enumerate() {
        let d = (s.get(i + 1).map_or(t.end, |n| n.time) - x.time).max(0) as u32;
        match stts.last_mut() { Some(l) if l.1 == d => l.0 += 1, _ => stts.push((1, d)) }
    }
    let table = |v: Vec<u32>, n: usize| { let mut b = words(&[0, n as u32]); b.extend(words(&v)); b };
    // Samples that follow each other in the file form one chunk.
    let (mut chunks, mut per): (Vec<u64>, Vec<u32>) = (vec![], vec![]);
    let mut next = u64::MAX;
    for x in s { if x.at == next { *per.last_mut().unwrap() += 1 } else { chunks.push(x.at); per.push(1) } next = x.at + x.size as u64 }
    let mut stsc = vec![];
    for (i, n) in per.iter().enumerate() { if i == 0 || per[i - 1] != *n { stsc.extend([i as u32 + 1, *n, 1]) } }
    let mut co = words(&[0, chunks.len() as u32]); for c in &chunks { co.extend(c.to_be_bytes()) }
    let mut stsz = words(&[0, 0, s.len() as u32]); for x in s { stsz.extend(x.size.to_be_bytes()) }
    let keys: Vec<u32> = s.iter().enumerate().filter(|x| x.1.key).map(|x| x.0 as u32 + 1).collect();
    let stss = if h.video { boxed(b"stss", &[&table(keys.clone(), keys.len())]) } else { vec![] };
    let n = stsc.len() / 3;
    let stbl = boxed(b"stbl", &[&boxed(b"stsd", &[&words(&[0, 1]), &h.entry]), &boxed(b"stts", &[&table(stts.iter().flat_map(|x| [x.0, x.1]).collect(), stts.len())]), &stss, &boxed(b"stsc", &[&table(stsc, n)]), &boxed(b"stsz", &[&stsz]), &boxed(b"co64", &[&co])]);
    let minf = boxed(b"minf", &[&media, &dinf, &stbl]);
    let udta = boxed(b"udta", &[&boxed(b"name", &[h.name.as_bytes()])]);
    boxed(b"trak", &[&boxed(b"tkhd", &[&k]), &boxed(b"mdia", &[&boxed(b"mdhd", &[&mdhd]), &boxed(b"hdlr", &[&hdlr]), &minf]), &udta])
}
fn moov(tracks: &[Track], meta: &Meta) -> Vec<u8> {
    let ms = tracks.iter().map(|t| (t.secs() * 1000.0) as u32).max().unwrap_or(0);
    let mut h = words(&[0, 0, 0, 1000, ms, 0x10000, 0x1000000, 0, 0]); h.extend(words(&MATRIX)); h.extend([0; 24]); h.extend(words(&[tracks.len() as u32 + 1]));
    let mut b = boxed(b"mvhd", &[&h]);
    for (i, t) in tracks.iter().enumerate() { b.extend(trak(i as u32 + 1, t)) }
    b.extend(boxed(b"udta", &[&boxed(b"gclp", &[meta.write().as_bytes()])]));
    boxed(b"moov", &[&b])
}
fn ftyp() -> Vec<u8> { boxed(b"ftyp", &[b"isom", &[0, 0, 2, 0], b"isomiso2avc1mp41"]) }

/// The name a file has until it is complete.
pub fn part(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(".part"); s.into() }
fn index(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(".index"); s.into() }

/// Writes a finished file with the description in front, so it starts at once everywhere.
/// `tracks` hold offsets that count from the first byte of the data; `data` writes exactly `len` bytes.
pub fn write(path: &Path, mut tracks: Vec<Track>, meta: &Meta, len: u64, data: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    let f = ftyp();
    let base = (f.len() + moov(&tracks, meta).len() + 16) as u64;
    for t in &mut tracks { for s in &mut t.samples { s.at += base } }
    let tmp = part(path);
    let go = || -> io::Result<()> {
        let mut o = BufWriter::with_capacity(1 << 18, File::create(&tmp)?);
        o.write_all(&f)?; o.write_all(&moov(&tracks, meta))?;
        o.write_all(&words(&[1]))?; o.write_all(b"mdat")?; o.write_all(&(len + 16).to_be_bytes())?;
        data(&mut o)?;
        o.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        fs::rename(&tmp, path)
    };
    go().inspect_err(|_| { let _ = fs::remove_file(&tmp); })
}

/// A recording grows on disk together with a list of its samples, so a crash loses at most the last second.
pub struct Growing { path: PathBuf, data: File, index: File }
const MARK: u8 = 0x7f;
impl Growing {
    pub fn new(path: &Path, heads: &[Head], meta: &Meta) -> io::Result<Growing> {
        let mut data = File::create(part(path))?;
        data.write_all(&ftyp())?; data.write_all(&words(&[1]))?; data.write_all(b"mdat")?; data.write_all(&[0; 8])?;
        let mut ix = Vec::new();
        let mut put = |b: &[u8]| { ix.extend((b.len() as u32).to_le_bytes()); ix.extend(b) };
        put(meta.write().as_bytes());
        put(&[heads.len() as u8]);
        for h in heads { put(&[h.video as u8]); put(h.name.as_bytes()); put(&words(&[h.scale, h.w, h.h])); put(&h.entry) }
        let mut index = File::create(index(path))?;
        index.write_all(&ix)?;
        Ok(Growing { path: path.into(), data, index })
    }
    /// `list`: track, key, size, time in the track's scale.
    pub fn add(&mut self, data: &[u8], list: &[(u8, bool, u32, i64)]) -> io::Result<()> {
        self.data.write_all(data)?;
        let mut v = Vec::with_capacity(list.len() * 13);
        for (t, k, n, at) in list { v.push(t | (*k as u8) << 7); v.extend(n.to_le_bytes()); v.extend(at.to_le_bytes()) }
        self.index.write_all(&v)
    }
    pub fn mark(&mut self, ms: u32, what: &str) -> io::Result<()> {
        let mut v = vec![MARK]; v.extend((what.len() as u32).to_le_bytes()); v.extend((ms as i64).to_le_bytes()); v.extend(what.as_bytes());
        self.index.write_all(&v)
    }
    pub fn finish(self) -> io::Result<()> { let p = self.path.clone(); drop(self); finish(&p) }
}
/// Completes a recording from what is on disk; also after a crash.
pub fn finish(path: &Path) -> io::Result<()> {
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let ix = fs::read(index(path))?;
    let mut p = 0;
    let mut take = |ix: &[u8]| -> io::Result<Vec<u8>> { let n = u32::from_le_bytes(ix.get(p..p + 4).ok_or_else(bad)?.try_into().unwrap()) as usize; let v = ix.get(p + 4..p + 4 + n).ok_or_else(bad)?.to_vec(); p += 4 + n; Ok(v) };
    let mut meta = Meta::read(&String::from_utf8_lossy(&take(&ix)?));
    let n = *take(&ix)?.first().ok_or_else(bad)?;
    let mut tracks = vec![];
    for _ in 0..n {
        let video = take(&ix)?.first() == Some(&1);
        let name = String::from_utf8_lossy(&take(&ix)?).into_owned();
        let d = take(&ix)?;
        let g = |i: usize| d.get(i * 4..i * 4 + 4).map_or(0, |b| u32::from_be_bytes(b.try_into().unwrap()));
        tracks.push(Track { head: Head { video, name, scale: g(0).max(1), w: g(1), h: g(2), entry: take(&ix)? }, samples: vec![], end: 0, plain: true });
    }
    let mut f = fs::OpenOptions::new().read(true).write(true).open(part(path))?;
    let start = ftyp().len() as u64 + 16;
    let (have, mut at) = (f.metadata()?.len(), start);
    while let Some(r) = ix.get(p..p + 13) {
        p += 13;
        let (size, time) = (u32::from_le_bytes(r[1..5].try_into().unwrap()), i64::from_le_bytes(r[5..13].try_into().unwrap()));
        if r[0] == MARK { let Some(s) = ix.get(p..p + size as usize) else { break }; meta.marks.push((time as u32, String::from_utf8_lossy(s).into_owned())); p += size as usize; continue }
        if at + size as u64 > have { break }
        tracks.get_mut((r[0] & 0x7f) as usize).ok_or_else(bad)?.samples.push(Sample { at, size, time, key: r[0] & 0x80 != 0 });
        at += size as u64;
    }
    tracks.retain(|t| !t.samples.is_empty());
    if tracks.is_empty() { drop(f); let _ = fs::remove_file(part(path)); let _ = fs::remove_file(index(path)); return Err(bad()) }
    for t in &mut tracks { close(t) }
    f.seek(SeekFrom::Start(start - 8))?; f.write_all(&(at - start + 16).to_be_bytes())?;
    f.set_len(at)?; f.seek(SeekFrom::Start(at))?; f.write_all(&moov(&tracks, &meta))?;
    f.sync_all()?;
    drop(f);
    fs::rename(part(path), path)?;
    fs::remove_file(index(path))
}
/// The last sample lasts as long as the one before it.
pub fn close(t: &mut Track) { let n = t.samples.len(); t.end = match n { 0 => 0, 1 => t.samples[0].time + t.head.scale as i64 / 30, _ => 2 * t.samples[n - 1].time - t.samples[n - 2].time } }
/// Completes everything a crash left behind.
pub fn recover(folder: &Path) -> usize {
    fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| { let p = e.path(); let s = p.to_str()?.strip_suffix(".index")?.to_string(); finish(Path::new(&s)).ok() }).count()
}

// ---- reading ----

fn kids(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let (mut v, mut p) = (vec![], 0);
    while p + 8 <= b.len() {
        let mut n = u32::from_be_bytes(b[p..p + 4].try_into().unwrap()) as usize;
        let mut h = 8;
        if n == 1 && p + 16 <= b.len() { n = u64::from_be_bytes(b[p + 8..p + 16].try_into().unwrap()) as usize; h = 16 } else if n == 0 { n = b.len() - p }
        if n < h || n > b.len() - p { break }
        v.push((b[p + 4..p + 8].try_into().unwrap(), &b[p + h..p + n]));
        p += n;
    }
    v
}
fn find<'a>(b: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> { path.iter().try_fold(b, |b, n| kids(b).into_iter().find(|k| &k.0 == *n).map(|k| k.1)) }
fn w32(b: &[u8], i: usize) -> Option<u32> { Some(u32::from_be_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?)) }
fn w64(b: &[u8], i: usize) -> Option<u64> { Some(u64::from_be_bytes(b.get(i..i.checked_add(8)?)?.try_into().ok()?)) }

#[derive(Debug, Default, Clone)]
pub struct Info { pub secs: f64, pub meta: Option<Meta>, pub tracks: Vec<Track> }
/// `samples`: also read where every picture and sound is.
pub fn read(path: &Path, samples: bool) -> io::Result<Info> {
    let bad = || io::Error::from(io::ErrorKind::InvalidData);
    let mut f = BufReader::with_capacity(4096, File::open(path)?);
    let len = f.get_ref().metadata()?.len();
    let mut p = 0u64;
    loop {
        if p + 8 > len { return Err(bad()) }
        f.seek(SeekFrom::Start(p))?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8])?;
        let (mut n, mut head) = (u32::from_be_bytes(h[..4].try_into().unwrap()) as u64, 8);
        if n == 1 { f.read_exact(&mut h[8..])?; n = u64::from_be_bytes(h[8..].try_into().unwrap()); head = 16 } else if n == 0 { n = len - p }
        if n < head || n > len - p { return Err(bad()) }
        if &h[4..8] == b"moov" {
            if n > 200 << 20 { return Err(bad()) }
            let mut b = vec![0; (n - head) as usize];
            f.read_exact(&mut b)?;
            return parse(&b, samples).ok_or_else(bad);
        }
        p += n;
    }
}
fn parse(b: &[u8], samples: bool) -> Option<Info> {
    let mvhd = find(b, &[b"mvhd"])?;
    let (scale, dur) = if mvhd.first() == Some(&1) { (w32(mvhd, 20)?, w64(mvhd, 24)?) } else { (w32(mvhd, 12)?, w32(mvhd, 16)? as u64) };
    let meta = find(b, &[b"udta", b"gclp"]).map(|m| Meta::read(&String::from_utf8_lossy(m)));
    let mut tracks = vec![];
    for (_, t) in kids(b).into_iter().filter(|k| &k.0 == b"trak") { if let Some(t) = track(t, samples) { tracks.push(t) } }
    Some(Info { secs: dur as f64 / scale.max(1) as f64, meta, tracks })
}
fn track(b: &[u8], samples: bool) -> Option<Track> {
    let mdhd = find(b, &[b"mdia", b"mdhd"])?;
    let (scale, dur) = if mdhd.first() == Some(&1) { (w32(mdhd, 20)?, w64(mdhd, 24)?) } else { (w32(mdhd, 12)?, w32(mdhd, 16)? as u64) };
    let video = match find(b, &[b"mdia", b"hdlr"])?.get(8..12)? { b"vide" => true, b"soun" => false, _ => return None };
    let name = find(b, &[b"udta", b"name"]).map(|n| String::from_utf8_lossy(n).into_owned()).unwrap_or_default();
    let tk = find(b, &[b"tkhd"])?;
    let (w, h) = (w32(tk, tk.len().checked_sub(8)?)? >> 16, w32(tk, tk.len() - 4)? >> 16);
    let st = find(b, &[b"mdia", b"minf", b"stbl"])?;
    let sd = find(st, &[b"stsd"])?;
    let mut t = Track { head: Head { video, name, scale: scale.max(1), w, h, entry: sd.get(8..)?.to_vec() }, samples: vec![], end: dur as i64, plain: find(st, &[b"ctts"]).is_none() && w32(sd, 4)? == 1 };
    if !samples { return Some(t) }
    let sz = find(st, &[b"stsz"])?;
    let (same, n) = (w32(sz, 4)?, w32(sz, 8)? as usize);
    if n > 1 << 26 || same == 0 && sz.len() < 12 + n * 4 { return None }
    let keys: Option<Vec<u32>> = find(st, &[b"stss"]).map(|s| s.get(8..).unwrap_or(&[]).chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap())).collect());
    t.samples = (0..n).map(|i| Sample { at: 0, size: if same > 0 { same } else { w32(sz, 12 + i * 4).unwrap_or(0) }, time: 0, key: keys.is_none() }).collect();
    for k in keys.into_iter().flatten() { if let Some(s) = t.samples.get_mut((k as usize).wrapping_sub(1)) { s.key = true } }
    let (tts, mut i, mut time) = (find(st, &[b"stts"])?, 0, 0i64);
    for c in tts.get(8..)?.chunks_exact(8) { for _ in 0..w32(c, 0)? { let Some(s) = t.samples.get_mut(i) else { break }; s.time = time; time += w32(c, 4)? as i64; i += 1 } }
    let chunks: Vec<u64> = match find(st, &[b"co64"]) { Some(c) => c.get(8..)?.chunks_exact(8).map(|c| u64::from_be_bytes(c.try_into().unwrap())).collect(), None => find(st, &[b"stco"])?.get(8..)?.chunks_exact(4).map(|c| u32::from_be_bytes(c.try_into().unwrap()) as u64).collect() };
    let sc: Vec<(usize, u32)> = find(st, &[b"stsc"])?.get(8..)?.chunks_exact(12).map(|c| (w32(c, 0).unwrap_or(0) as usize, w32(c, 4).unwrap_or(0))).collect();
    let (mut i, mut k) = (0, 0);
    for (c, at) in chunks.iter().enumerate() {
        while sc.get(k + 1).is_some_and(|s| s.0 <= c + 1) { k += 1 }
        let mut at = *at;
        for _ in 0..sc.get(k)?.1 { let Some(s) = t.samples.get_mut(i) else { break }; s.at = at; at += s.size as u64; i += 1 }
    }
    (i == n).then_some(t)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    pub fn dir(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("geilerclip-test-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    pub fn heads() -> Vec<Head> { vec![Head { video: true, name: "Video".into(), scale: 90000, w: 64, h: 48, entry: avc1(64, 48, &[0x67, 100, 0, 30, 1], &[0x68, 1, 2]) }, Head { video: false, name: "Mix".into(), scale: 48000, w: 0, h: 0, entry: mp4a(48000, 2, &[0x11, 0x90]) }] }
    #[test]
    fn round_trip() {
        let d = dir("mp4");
        let h = heads();
        let mk = |h: &Head, n: i64, step: i64, at: u64, size: u32| Track { head: h.clone(), samples: (0..n).map(|i| Sample { at: at + i as u64 * size as u64, size, time: i * step, key: !h.video || i % 4 == 0 }).collect(), end: n * step, plain: true };
        let t = vec![mk(&h[0], 10, 1500, 0, 100), mk(&h[1], 8, 1024, 1000, 20)];
        let m = Meta { kind: "clip".into(), game: "Elden = Ring".into(), marks: vec![(1200, "kill".into())] };
        let f = d.join("a.mp4");
        write(&f, t.clone(), &m, 1160, |o| o.write_all(&[7; 1160])).unwrap();
        let i = read(&f, true).unwrap();
        assert_eq!(i.meta, Some(m));
        assert_eq!(i.tracks.len(), 2);
        for (a, b) in i.tracks.iter().zip(&t) {
            assert_eq!((&a.head, a.end, a.plain), (&b.head, b.end, true));
            let base = a.samples[0].at - b.samples[0].at;
            for (x, y) in a.samples.iter().zip(&b.samples) { assert_eq!((x.at - base, x.size, x.time, x.key), (y.at, y.size, y.time, y.key)) }
        }
        assert!(!part(&f).exists());
        // Damaged files end in an error, never in a panic.
        let b = fs::read(&f).unwrap();
        for n in (0..b.len()).step_by(7) { let g = d.join("b.mp4"); fs::write(&g, &b[..n]).unwrap(); let _ = read(&g, true); let mut x = b.clone(); x[n] ^= 0xff; fs::write(&g, &x).unwrap(); let _ = read(&g, true); }
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn a_crash_keeps_the_recording() {
        let d = dir("crash");
        let f = d.join("r.mp4");
        let mut g = Growing::new(&f, &heads(), &Meta { kind: "recording".into(), ..Default::default() }).unwrap();
        for s in 0..3i64 { g.add(&[s as u8; 300], &[(0, true, 200, s * 90000), (1, true, 100, s * 1024)]).unwrap(); }
        g.mark(1500, "kill").unwrap();
        // The list arrived on disk, the data didn't.
        g.add(&[9; 50], &[(0, true, 200, 270000)]).unwrap();
        drop(g);
        assert_eq!(recover(&d), 1);
        let i = read(&f, true).unwrap();
        assert_eq!((i.tracks[0].samples.len(), i.tracks[1].samples.len(), i.tracks[0].end), (3, 3, 270000));
        assert_eq!(i.meta.unwrap().marks, vec![(1500, "kill".to_string())]);
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        fs::remove_dir_all(d).unwrap();
    }
}
