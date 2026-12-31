//! Listens to the microphone without any model: a recorded phrase by its sound, hype by loudness, laughter by rhythm.
use std::{collections::VecDeque, f32::consts::PI, path::PathBuf};

const HOP: usize = 160;
const WIN: usize = 400;
const N: usize = 512;
const MEL: usize = 26;
const DIM: usize = 12;
type Vec12 = [f32; DIM];
/// How a hundredth of a second sounds.
#[derive(Clone, Copy, Debug)]
pub struct Frame { pub c: Vec12, pub db: f32 }

pub struct Ear { left: Vec<f32>, window: Vec<f32>, filters: Vec<(usize, Vec<f32>)>, dct: Vec<[f32; MEL]>, part: (f32, usize) }
impl Default for Ear {
    fn default() -> Self {
        let mel = |f: f32| 2595.0 * (1.0 + f / 700.0).log10();
        let hz = |m: f32| 700.0 * (10f32.powf(m / 2595.0) - 1.0);
        let (a, b) = (mel(120.0), mel(7000.0));
        let edge: Vec<f32> = (0..MEL + 2).map(|i| hz(a + (b - a) * i as f32 / (MEL + 1) as f32) * N as f32 / 16000.0).collect();
        let filters = (0..MEL).map(|m| { let (l, c, r) = (edge[m], edge[m + 1], edge[m + 2]); let s = l.ceil() as usize; (s, (s..=r.floor() as usize).map(|k| { let k = k as f32; if k < c { (k - l) / (c - l) } else { (r - k) / (r - c) }.max(0.0) }).collect()) }).collect();
        Ear { left: vec![], window: (0..WIN).map(|i| 0.54 - 0.46 * (2.0 * PI * i as f32 / (WIN - 1) as f32).cos()).collect(), filters, dct: (1..=DIM).map(|k| std::array::from_fn(|m| (PI * k as f32 * (m as f32 + 0.5) / MEL as f32).cos() * (2.0 / MEL as f32).sqrt())).collect(), part: (0.0, 0) }
    }
}
fn fft(re: &mut [f32; N], im: &mut [f32; N]) {
    let mut j = 0;
    for i in 1..N { let mut b = N >> 1; while j & b != 0 { j ^= b; b >>= 1 } j |= b; if i < j { re.swap(i, j); im.swap(i, j) } }
    let mut len = 2;
    while len <= N {
        let a = -2.0 * PI / len as f32;
        for k in 0..len / 2 {
            let (s, c) = (a * k as f32).sin_cos();
            for i in (k..N).step_by(len) { let q = i + len / 2; let (x, y) = (re[q] * c - im[q] * s, re[q] * s + im[q] * c); (re[q], im[q]) = (re[i] - x, im[i] - y); re[i] += x; im[i] += y }
        }
        len <<= 1;
    }
}
impl Ear {
    /// Stereo at 48 kHz, as it is recorded.
    pub fn feed(&mut self, pcm: &[i16], out: &mut Vec<Frame>) {
        for s in pcm.chunks_exact(2) { self.part.0 += s[0] as f32 + s[1] as f32; self.part.1 += 1; if self.part.1 == 3 { self.left.push(self.part.0 / (6.0 * 32768.0)); self.part = (0.0, 0) } }
        let mut at = 0;
        while at + WIN <= self.left.len() { let f = self.frame(&self.left[at..at + WIN]); out.push(f); at += HOP }
        self.left.drain(..at);
    }
    fn frame(&self, x: &[f32]) -> Frame {
        let db = 10.0 * (x.iter().map(|v| v * v).sum::<f32>() / WIN as f32 + 1e-10).log10();
        // Silence needs no closer look.
        if db < -65.0 { return Frame { c: [0.0; DIM], db } }
        let (mut re, mut im) = ([0.0; N], [0.0; N]);
        for i in 0..WIN { re[i] = (x[i] - if i > 0 { 0.97 * x[i - 1] } else { 0.0 }) * self.window[i] }
        fft(&mut re, &mut im);
        let e: [f32; MEL] = std::array::from_fn(|m| { let (s, w) = &self.filters[m]; (w.iter().enumerate().map(|(i, w)| w * (re[s + i] * re[s + i] + im[s + i] * im[s + i])).sum::<f32>() + 1e-7).ln() });
        Frame { c: std::array::from_fn(|k| self.dct[k].iter().zip(&e).map(|(a, b)| a * b).sum()), db }
    }
}
/// Without what the microphone and the room add to every sound.
fn level(f: &[Frame]) -> Vec<Vec12> {
    let top = f.iter().map(|x| x.db).fold(-99.0, f32::max);
    let loud: Vec<&Frame> = f.iter().filter(|x| x.db > top - 25.0).collect();
    let mean: Vec12 = std::array::from_fn(|k| loud.iter().map(|x| x.c[k]).sum::<f32>() / loud.len().max(1) as f32);
    f.iter().map(|x| std::array::from_fn(|k| x.c[k] - mean[k])).collect()
}
fn far(a: &Vec12, b: &Vec12) -> f32 { a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt() }
/// How differently two sounds go, whatever their speed. `free`: `b` may have something else in front.
fn differ(a: &[Vec12], b: &[Vec12], free: bool) -> f32 {
    if a.is_empty() || b.is_empty() { return f32::MAX }
    let mut row: Vec<(f32, f32)> = vec![(f32::MAX, 1.0); b.len() + 1];
    let mut next = row.clone();
    if free { row.fill((0.0, 0.0)) } else { row[0] = (0.0, 0.0) }
    for x in a {
        next[0] = (f32::MAX, 1.0);
        for (j, y) in b.iter().enumerate() {
            let d = far(x, y);
            let best = [(row[j], 2.0), (row[j + 1], 1.0), (next[j], 1.0)].into_iter().filter(|p| p.0.0 < f32::MAX).map(|((c, n), w)| (c + w * d, n + w)).min_by(|p, q| (p.0 / p.1).total_cmp(&(q.0 / q.1)));
            next[j + 1] = best.unwrap_or((f32::MAX, 1.0));
        }
        std::mem::swap(&mut row, &mut next);
    }
    let l = row[b.len()];
    if l.0 == f32::MAX { f32::MAX } else { l.0 / l.1.max(1.0) }
}

/// The recorded takes of a phrase.
#[derive(Default, Clone)]
pub struct Phrase { takes: Vec<Vec<Vec12>>, limit: f32 }
fn file() -> PathBuf { crate::settings::folder().join("phrase.bin") }
impl Phrase {
    /// Cuts the silence off a take. `None`: too short, too long or too quiet.
    pub fn take(f: &[Frame]) -> Option<Vec<Frame>> {
        let top = f.iter().map(|x| x.db).fold(-99.0, f32::max);
        if top < -50.0 { return None }
        // A single click is not speech: three loud frames in a row.
        let on = |i: usize| f[i..(i + 3).min(f.len())].iter().all(|x| x.db > top - 28.0);
        let (a, b) = ((0..f.len()).find(|i| on(*i))?, (0..f.len().saturating_sub(2)).rfind(|i| on(*i))? + 3);
        (30..=250).contains(&(b - a)).then(|| f[a..b.min(f.len())].to_vec())
    }
    /// `Err`: the take that sounds least like the others.
    pub fn new(takes: &[Vec<Frame>]) -> Result<Phrase, usize> {
        let t: Vec<Vec<Vec12>> = takes.iter().map(|t| level(t)).collect();
        let d = |i: usize| (0..t.len()).filter(|j| *j != i).map(|j| differ(&t[i], &t[j], false)).fold(0.0, f32::max);
        let all: Vec<f32> = (0..t.len()).map(d).collect();
        let worst = (0..t.len()).max_by(|a, b| all[*a].total_cmp(&all[*b])).unwrap_or(0);
        if all[worst] > 5.5 { return Err(worst) }
        Ok(Phrase { limit: (all[worst] * 1.1).clamp(2.4, 4.0), takes: t })
    }
    pub fn load() -> Option<Phrase> {
        let b = std::fs::read(file()).ok()?;
        let mut f = b.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap()));
        let limit = f.next().filter(|l| l.is_finite())?;
        let mut takes = vec![];
        while let Some(n) = f.next() { let mut t = vec![]; for _ in 0..(n as usize).min(300) { let mut c = [0.0; DIM]; for v in &mut c { *v = f.next()? } t.push(c) } takes.push(t) }
        (!takes.is_empty()).then_some(Phrase { takes, limit })
    }
    pub fn save(&self) -> std::io::Result<()> {
        let mut v = vec![self.limit];
        for t in &self.takes { v.push(t.len() as f32); v.extend(t.iter().flatten()) }
        std::fs::create_dir_all(crate::settings::folder())?;
        std::fs::write(file(), v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>())
    }
    /// Changes whenever another phrase is recorded.
    pub fn stamp() -> Option<std::time::SystemTime> { file().metadata().and_then(|m| m.modified()).ok() }
    pub fn exists() -> bool { file().exists() }
    /// Below 1 it was said. The end of `f` is now.
    pub fn score(&self, f: &[Frame]) -> f32 {
        let mut v: Vec<f32> = self.takes.iter().filter_map(|t| { let n = t.len() * 5 / 4; let w = &f[f.len().checked_sub(n).unwrap_or(0)..]; (w.len() >= t.len() * 3 / 4).then(|| differ(t, &level(w), true)) }).collect();
        v.sort_by(f32::total_cmp);
        // Two takes must agree, so one odd take can't set it off.
        v.get(1.min(v.len().saturating_sub(1))).map_or(f32::MAX, |d| d / self.limit)
    }
}

/// Positions in `settings::TRIGGERS`.
pub const PHRASE: usize = 2;
pub const HYPE: usize = 3;
pub const LAUGH: usize = 4;
pub struct Listener { ear: Ear, phrase: Option<Phrase>, hype: bool, laugh: bool, past: VecDeque<Frame>, new: Vec<Frame>, count: usize, /// Decibels: the usual voice, and the room.
    usual: f32, floor: f32, spoken: u32, rest: [usize; 5], peaks: Vec<(usize, Vec12, f32)>, dip: f32 }
impl Listener {
    pub fn new(phrase: Option<Phrase>, hype: bool, laugh: bool) -> Listener { Listener { ear: Ear::default(), phrase, hype, laugh, past: VecDeque::new(), new: vec![], count: 0, usual: -32.0, floor: -60.0, spoken: 0, rest: [0; 5], peaks: vec![], dip: 0.0 } }
    pub fn idle(&self) -> bool { self.phrase.is_none() && !self.hype && !self.laugh }
    pub fn feed(&mut self, pcm: &[i16], f: &mut dyn FnMut(usize)) {
        let mut new = std::mem::take(&mut self.new);
        self.ear.feed(pcm, &mut new);
        for x in new.drain(..) { for t in self.hear(x).into_iter().flatten() { if self.count >= self.rest[t] { self.rest[t] = self.count + 300; f(t) } } }
        self.new = new;
    }
    fn hear(&mut self, x: Frame) -> [Option<usize>; 3] {
        self.count += 1;
        self.past.push_back(x);
        if self.past.len() > 320 { self.past.pop_front(); }
        self.floor += (x.db - self.floor) * if x.db < self.floor { 0.05 } else { 0.0005 };
        let speech = x.db > (self.floor + 12.0).max(-55.0);
        let mean = |n: usize| self.past.iter().rev().take(n).map(|f| f.db).sum::<f32>() / n as f32;
        let loud = self.past.len() > 60 && mean(50) > (self.usual + 9.0).max(-27.0);
        // The usual voice is learned from half a minute of talking, and never from a scream.
        if speech && !loud { self.spoken += 1; self.usual += (x.db - self.usual) * if self.spoken < 500 { 0.01 } else { 0.0005 } }
        let hype = self.hype && loud && self.spoken > 200;
        let laugh = self.laugh && self.rhythm(x, speech);
        let said = self.count % 5 == 0 && self.phrase.is_some() && self.past.iter().rev().take(25).any(|f| f.db > (self.floor + 12.0).max(-50.0)) && { let v = self.past.make_contiguous(); self.phrase.as_ref().unwrap().score(v) < 1.0 };
        [said.then_some(PHRASE), hype.then_some(HYPE), laugh.then_some(LAUGH)]
    }
    /// "Ha ha ha": the same short sound, evenly spaced, with gaps between.
    fn rhythm(&mut self, x: Frame, speech: bool) -> bool {
        let n = self.past.len();
        if n < 12 { return false }
        let e = |i: usize| (0..3).map(|k| self.past[n - 1 - i - k].db).sum::<f32>() / 3.0;
        let mid = e(4);
        self.dip = self.dip.min(mid);
        let top = (0..9).all(|i| e(i) <= mid) && mid > (self.floor + 14.0).max(-50.0);
        if self.peaks.last().is_some_and(|p| self.count - p.0 > 34) { self.peaks.clear() }
        if !top { let _ = (x, speech); return false }
        let c = self.past[n - 6].c;
        let ok = self.peaks.last().is_none_or(|p| { let gap = self.count - p.0; (12..=34).contains(&gap) && mid - self.dip > 6.0 && p.2 - self.dip > 6.0 && far(&p.1, &c) < 6.0 });
        if !ok { self.peaks.clear() }
        self.peaks.push((self.count, c, mid));
        self.dip = mid;
        if self.peaks.len() < 5 { return false }
        let g: Vec<f32> = self.peaks.windows(2).rev().take(4).map(|w| (w[1].0 - w[0].0) as f32).collect();
        let m = g.iter().sum::<f32>() / g.len() as f32;
        g.iter().all(|x| (x - m).abs() < m * 0.3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A buzzing voice with two resonances that move: (seconds, f1, f2, loudness).
    pub fn say(parts: &[(f32, f32, f32, f32)], pitch: f32, speed: f32) -> Vec<i16> {
        let (mut v, mut ph, mut st, mut seed) = (vec![], 0.0f32, [[0.0f32; 2]; 2], 1u32);
        for &(secs, f1, f2, vol) in parts { for _ in 0..(secs / speed * 48000.0) as usize {
            ph += pitch / 48000.0;
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let mut x = if ph >= 1.0 { ph -= 1.0; 1.0 } else { 0.0 } + (seed >> 16) as f32 / 65536.0 * 0.004;
            for (s, f) in st.iter_mut().zip([f1, f2]) { let r = 0.992; let y = x + 2.0 * r * (2.0 * PI * f / 48000.0).cos() * s[0] - r * r * s[1]; *s = [y, s[0]]; x = y * 0.08 }
            let s = (x * vol * 60000.0).clamp(-32000.0, 32000.0) as i16; v.extend([s, s]);
        } }
        v
    }
    const HUSH: (f32, f32, f32, f32) = (0.8, 500.0, 1500.0, 0.0);
    fn frames(p: &[i16]) -> Vec<Frame> { let mut v = vec![]; Ear::default().feed(p, &mut v); v }
    const CLIP: [(f32, f32, f32, f32); 5] = [(0.12, 300.0, 2300.0, 0.7), (0.05, 400.0, 1500.0, 0.05), (0.16, 750.0, 1200.0, 1.0), (0.05, 400.0, 1500.0, 0.05), (0.18, 700.0, 1800.0, 0.8)];
    const OTHER: [(f32, f32, f32, f32); 5] = [(0.18, 700.0, 1100.0, 0.8), (0.14, 500.0, 900.0, 0.9), (0.05, 400.0, 1500.0, 0.05), (0.12, 350.0, 800.0, 1.0), (0.14, 300.0, 2300.0, 0.8)];
    fn heard(l: &mut Listener, p: &[i16]) -> Vec<usize> { let mut v = vec![]; for c in p.chunks(2048) { l.feed(c, &mut |t| v.push(t)) } v }
    #[test]
    fn knows_its_phrase() {
        let mut all = vec![HUSH]; all.extend(CLIP); all.push(HUSH);
        let takes: Vec<Vec<Frame>> = [(120.0, 1.0), (128.0, 1.12), (115.0, 0.92)].iter().map(|(p, s)| Phrase::take(&frames(&say(&all, *p, *s))).unwrap()).collect();
        let p = Phrase::new(&takes).unwrap();
        let mut l = Listener::new(Some(p), false, false);
        let mut other = vec![HUSH]; other.extend(OTHER); other.push(HUSH); other.extend(OTHER.iter().rev()); other.push(HUSH);
        assert_eq!(heard(&mut l, &say(&other, 122.0, 1.0)), vec![] as Vec<usize>);
        assert_eq!(heard(&mut l, &say(&all, 124.0, 1.06)), vec![PHRASE]);
        assert!(Phrase::take(&frames(&say(&[HUSH], 100.0, 1.0))).is_none());
    }
    #[test]
    fn hype_and_laughter() {
        let mut l = Listener::new(None, true, true);
        let talk: Vec<_> = (0..12).flat_map(|i| { let mut v = OTHER.to_vec(); v.push((0.07 + 0.05 * (i * 7 % 5) as f32, 500.0, 1500.0, 0.0)); if i % 2 == 0 { v.reverse() } v }).map(|(a, b, c, d)| (a, b, c, d * 0.15)).collect();
        assert_eq!(heard(&mut l, &say(&talk, 120.0, 1.0)), vec![] as Vec<usize>);
        let ha: Vec<_> = (0..8).flat_map(|_| [(0.1, 700.0, 1300.0, 0.15), (0.1, 700.0, 1300.0, 0.0)]).collect();
        assert_eq!(heard(&mut l, &say(&ha, 200.0, 1.0)), vec![LAUGH]);
        heard(&mut l, &say(&[HUSH], 120.0, 1.0));
        assert_eq!(heard(&mut l, &say(&[(1.0, 800.0, 1500.0, 1.0)], 260.0, 1.0)), vec![HYPE]);
    }
}
