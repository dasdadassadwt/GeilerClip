//! The replay buffer: encoded pictures and sound in pieces that each start with a complete picture.
use crate::mp4::*;
use std::{collections::VecDeque, io, path::Path, sync::{mpsc::Sender, Arc}};

/// Ticks per second of all times in here.
pub const SEC: i64 = 10_000_000;
#[derive(Clone, Copy, Debug)]
pub struct Packet { pub track: u8, pub key: bool, pub time: i64, pub at: u32, pub len: u32 }
#[derive(Clone, Default, Debug)]
pub struct Segment { pub start: i64, pub data: Vec<u8>, pub packets: Vec<Packet> }

/// What a running recording is told.
pub enum Rec { Piece(Arc<Segment>), Mark(i64, &'static str) }

#[derive(Default)]
pub struct Ring { done: VecDeque<Arc<Segment>>, open: Segment, /// Ticks to hold.
    pub keep: i64, /// With pictures, only a complete picture starts a new piece.
    pub video: bool, pub marks: VecDeque<(i64, &'static str)>, /// A running recording takes every finished piece.
    pub sink: Option<Sender<Rec>>, last: i64 }
impl Ring {
    pub fn new(keep: i64, video: bool) -> Ring { Ring { keep, video, ..Default::default() } }
    pub fn push(&mut self, track: u8, key: bool, time: i64, data: &[&[u8]]) {
        let fresh = if self.video { track == 0 && key } else { time - self.open.start >= SEC };
        // Sound may come before the first picture has left the encoder. It waits, or it would be missing beside it.
        let waiting = self.video && self.done.is_empty() && !self.open.packets.iter().any(|p| p.track == 0);
        if waiting && track == 0 && !key { return }
        if waiting && fresh { self.open.start = time }
        else if waiting && self.open.packets.first().is_some_and(|p| time - p.time > 5 * SEC) { self.open = Segment::default() }
        else if fresh && !self.open.packets.is_empty() { self.split() }
        if self.open.packets.is_empty() { self.open.start = time }
        let at = self.open.data.len() as u32;
        for d in data { self.open.data.extend_from_slice(d) }
        self.open.packets.push(Packet { track, key, time, at, len: self.open.data.len() as u32 - at });
        self.last = self.last.max(time);
    }
    pub fn split(&mut self) {
        if self.open.packets.is_empty() { return }
        // About as large as the last one, so it rarely has to grow.
        let next = Segment { start: 0, data: Vec::with_capacity(self.open.data.len() * 9 / 8), packets: Vec::with_capacity(self.open.packets.len() + 8) };
        let s = Arc::new(std::mem::replace(&mut self.open, next));
        if let Some(t) = &self.sink { let _ = t.send(Rec::Piece(s.clone())); }
        self.done.push_back(s);
        let old = self.last - self.keep;
        while self.done.get(1).is_some_and(|s| s.start <= old) { self.done.pop_front(); }
        while self.marks.front().is_some_and(|m| m.0 < old - SEC) { self.marks.pop_front(); }
    }
    pub fn mark(&mut self, t: i64, what: &'static str) { self.marks.push_back((t, what)); if let Some(s) = &self.sink { let _ = s.send(Rec::Mark(t, what)); } }
    /// Is there anything to show yet?
    fn begun(&self) -> bool { !self.done.is_empty() || !self.video && !self.open.packets.is_empty() || self.open.packets.iter().any(|p| p.track == 0) }
    pub fn held(&self) -> i64 { if !self.begun() { return 0 } self.done.front().map_or(self.open.start, |s| s.start).max(0).min(self.last).abs_diff(self.last) as i64 }
    pub fn bytes(&self) -> usize { self.done.iter().map(|s| s.data.capacity()).sum::<usize>() + self.open.data.capacity() }
    /// Everything needed to show `from` to `to`; less if there is less.
    pub fn cut(&self, from: i64, to: i64) -> Vec<Arc<Segment>> {
        if !self.begun() { return vec![] }
        let mut v: Vec<Arc<Segment>> = self.done.iter().cloned().collect();
        if !self.open.packets.is_empty() { v.push(Arc::new(self.open.clone())) }
        let a = v.iter().rposition(|s| s.start <= from).unwrap_or(0);
        v.drain(..a);
        // Sound arrives a little later than the pictures it belongs to.
        v.retain(|s| s.start <= to + SEC);
        v
    }
}
pub fn scaled(h: &Head, t: i64) -> i64 { if h.video { t * 9 / 1000 } else { (t * 48 + 5000) / 10000 } }

/// Writes `segs` as one file. Returns its first moment, which marks count from.
pub fn save(path: &Path, heads: &[Head], segs: &[Arc<Segment>], to: i64, marks: &[(i64, &str)], mut meta: Meta) -> io::Result<i64> {
    let zero = segs.first().map(|s| s.start).ok_or(io::ErrorKind::NotFound)?;
    // Half a sound frame is nearest to the first picture.
    let slack = 1024 * SEC / 48000 / 2;
    let wanted = |p: &Packet| p.time >= zero - if heads[p.track as usize].video { 0 } else { slack } && p.time < to;
    let mut tracks: Vec<Track> = heads.iter().map(|h| Track { head: h.clone(), samples: vec![], end: 0, plain: true }).collect();
    let mut at = 0;
    for p in segs.iter().flat_map(|s| &s.packets).filter(|p| wanted(p)) {
        let t = &mut tracks[p.track as usize];
        // Sound frames follow each other without gaps, so counting them is exact.
        let time = if t.head.video { scaled(&t.head, p.time - zero) } else { t.samples.len() as i64 * 1024 };
        t.samples.push(Sample { at, size: p.len, time, key: p.key });
        at += p.len as u64;
    }
    for t in &mut tracks { close(t); if t.head.video { t.end = t.end.max(scaled(&t.head, segs.iter().flat_map(|s| &s.packets).map(|p| p.time).max().unwrap_or(to).min(to) - zero)) } }
    tracks.retain(|t| !t.samples.is_empty());
    if tracks.is_empty() { return Err(io::ErrorKind::NotFound.into()) }
    meta.marks = marks.iter().filter(|m| m.0 >= zero && m.0 <= to).map(|m| (((m.0 - zero) / 10_000) as u32, m.1.to_string())).collect();
    write(path, tracks, &meta, at, |o| { for s in segs { for p in s.packets.iter().filter(|p| wanted(p)) { o.write_all(&s.data[p.at as usize..(p.at + p.len) as usize])? } } Ok(()) })?;
    Ok(zero)
}

/// Writes pieces to disk as they come, until the sender is gone.
pub fn record(rx: std::sync::mpsc::Receiver<Rec>, path: &Path, heads: impl Fn() -> Vec<Head>, meta: &Meta) -> io::Result<()> {
    let slack = 1024 * SEC / 48000 / 2;
    let mut open: Option<(Growing, Vec<Head>, i64)> = None;
    let (mut count, mut early) = ([0i64; 8], vec![]);
    for m in rx {
        match m {
            Rec::Mark(t, w) => match &mut open { Some((g, _, zero)) => g.mark(((t - *zero).max(0) / 10_000) as u32, w)?, None => early.push((t, w)) },
            Rec::Piece(s) => {
                if open.is_none() {
                    let h = heads();
                    let mut g = Growing::new(path, &h, meta)?;
                    for (t, w) in early.drain(..) { g.mark(((t - s.start).max(0) / 10_000) as u32, w)? }
                    open = Some((g, h, s.start));
                }
                let (g, h, zero) = open.as_mut().unwrap();
                let (mut list, mut data) = (Vec::with_capacity(s.packets.len()), Vec::new());
                let whole = s.packets.iter().all(|p| p.time >= *zero - slack);
                for p in s.packets.iter().filter(|p| p.time >= *zero - if h[p.track as usize].video { 0 } else { slack }) {
                    let n = &mut count[p.track as usize];
                    list.push((p.track, p.key, p.len, if h[p.track as usize].video { scaled(&h[p.track as usize], p.time - *zero) } else { *n * 1024 }));
                    *n += 1;
                    if !whole { data.extend_from_slice(&s.data[p.at as usize..(p.at + p.len) as usize]) }
                }
                g.add(if whole { &s.data } else { &data }, &list)?;
            }
        }
    }
    open.ok_or(io::ErrorKind::NotFound)?.0.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::tests::*;
    /// One complete picture a second, `fps` pictures, sound throughout.
    fn filled(secs: i64, fps: i64, keep: i64) -> Ring {
        let mut r = Ring { keep: keep * SEC, video: true, ..Default::default() };
        let (mut v, mut a) = (0, 0);
        while v < secs * fps || a * 1024 < secs * 48000 {
            let (tv, ta) = (v * SEC / fps, a * 1024 * SEC / 48000);
            if v < secs * fps && tv <= ta + SEC / 5 { r.push(0, v % fps == 0, tv, &[&[1; 40], &[2; 10]]); v += 1 } else { r.push(1, true, ta, &[&[3; 20]]); a += 1 }
        }
        r
    }
    #[test]
    fn holds_what_was_asked() {
        let r = filled(100, 60, 30);
        assert!((30 * SEC..32 * SEC).contains(&r.held()), "{}", r.held());
        assert!(r.cut(80 * SEC, 100 * SEC)[0].start == 80 * SEC);
        assert!(r.cut(80 * SEC + 5, 100 * SEC)[0].start == 80 * SEC);
    }
    #[test]
    fn clip_right_after_start() {
        let d = dir("ring");
        let r = filled(3, 60, 30);
        let f = d.join("c.mp4");
        save(&f, &heads(), &r.cut(-27 * SEC, 3 * SEC), 3 * SEC, &[(SEC, "kill"), (99 * SEC, "late")], Meta::default()).unwrap();
        let i = read(&f, true).unwrap();
        assert!((i.secs - 3.0).abs() < 0.05, "{}", i.secs);
        assert_eq!(i.tracks[0].samples.len(), 180);
        assert_eq!(i.meta.unwrap().marks, vec![(1000, "kill".into())]);
        assert!(save(&f, &heads(), &[], 0, &[], Meta::default()).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn sound_before_the_first_picture() {
        let d = dir("early");
        let mut r = Ring::new(30 * SEC, true);
        for i in 0..40 { r.push(1, true, i * 213333, &[&[3; 20]]) }
        assert!(r.held() == 0 && r.cut(0, SEC).is_empty());
        // This picture was taken after 0.2 s, but the encoder needed until now.
        for i in 0..60 { r.push(0, i == 0, SEC / 5 + i * SEC / 60, &[&[1; 40]]) }
        for i in 40..60 { r.push(1, true, i * 213333, &[&[3; 20]]) }
        let f = d.join("c.mp4");
        save(&f, &heads(), &r.cut(0, 2 * SEC), 2 * SEC, &[], Meta::default()).unwrap();
        // 60 frames from 0 to 1.28 s, without those that end before the picture starts.
        assert_eq!(read(&f, true).unwrap().tracks[1].samples.len(), 51);
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn still_screen() {
        let d = dir("still");
        // Only the one picture a second that the capture repeats.
        let r = filled(60, 1, 20);
        let f = d.join("c.mp4");
        save(&f, &heads(), &r.cut(45 * SEC, 55 * SEC), 55 * SEC, &[], Meta::default()).unwrap();
        let i = read(&f, true).unwrap();
        assert_eq!(i.tracks[0].samples.len(), 10);
        assert!((i.secs - 10.0).abs() < 0.05 && (i.tracks[1].secs() - 10.0).abs() < 0.05, "{} {}", i.secs, i.tracks[1].secs());
        std::fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn recording_beside_the_buffer() {
        let d = dir("rec");
        let f = d.join("r.mp4");
        let (tx, rx) = std::sync::mpsc::channel();
        let mut r = filled(5, 60, 30);
        let last = r.last;
        r.sink = Some(tx);
        r.mark(last, "kill");
        // Sound from before the start still trickles in.
        for i in 0..10 { r.push(1, true, last - SEC + i * 213333, &[&[3; 20]]) }
        for i in 0..180 { r.push(0, i % 60 == 0, 5 * SEC + i * SEC / 60, &[&[1; 40]]) }
        r.split(); r.sink = None;
        record(rx, &f, heads, &Meta { kind: "recording".into(), ..Default::default() }).unwrap();
        let i = read(&f, true).unwrap();
        // The second in which it was started belongs to it.
        assert!((i.secs - 4.0).abs() < 0.05, "{}", i.secs);
        assert_eq!(i.meta.unwrap().marks.len(), 1);
        std::fs::remove_dir_all(d).unwrap();
    }
}
