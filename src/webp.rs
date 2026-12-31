//! Lossless WebP (VP8L). Windows can read it but not write it.
struct Bits { v: Vec<u8>, acc: u64, n: u32 }
impl Bits {
    fn put(&mut self, x: u32, n: u32) { self.acc |= (x as u64) << self.n; self.n += n; while self.n >= 8 { self.v.push(self.acc as u8); self.acc >>= 8; self.n -= 8 } }
}
/// Code lengths of at most `max` bits for the given counts.
fn lengths(count: &[u32], max: u8) -> Vec<u8> {
    let mut floor = 1;
    loop {
        let mut nodes: Vec<(u64, usize, usize)> = count.iter().filter(|c| **c > 0).map(|c| ((*c).max(floor) as u64, usize::MAX, 0)).collect();
        let syms: Vec<usize> = (0..count.len()).filter(|i| count[*i] > 0).collect();
        let mut out = vec![0u8; count.len()];
        if syms.len() < 2 { for s in syms { out[s] = 1 } return out }
        let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize)>> = nodes.iter().enumerate().map(|(i, n)| std::cmp::Reverse((n.0, i))).collect();
        while heap.len() > 1 { let (a, b) = (heap.pop().unwrap().0, heap.pop().unwrap().0); nodes.push((a.0 + b.0, a.1, b.1)); heap.push(std::cmp::Reverse((a.0 + b.0, nodes.len() - 1))) }
        let mut depth = vec![0u8; nodes.len()];
        for i in (syms.len()..nodes.len()).rev() { let (_, a, b) = nodes[i]; depth[a] = depth[i].saturating_add(1); depth[b] = depth[a] }
        if depth[..syms.len()].iter().all(|d| *d <= max) { for (k, s) in syms.iter().enumerate() { out[*s] = depth[k] } return out }
        // Too deep: make the rare ones less rare.
        floor *= 4;
    }
}
fn codes(len: &[u8]) -> Vec<u32> {
    let mut next = [0u32; 17];
    let mut c = 0;
    for b in 1..=16 { c = (c + if b > 1 { len.iter().filter(|l| **l as usize == b - 1).count() as u32 } else { 0 }) << 1; next[b] = c }
    len.iter().map(|l| if *l == 0 { 0 } else { let v = next[*l as usize]; next[*l as usize] += 1; v.reverse_bits() >> (32 - *l as u32) }).collect()
}
struct Code { len: Vec<u8>, code: Vec<u32> }
impl Code {
    /// Writes the table and returns what is needed to use it.
    fn write(b: &mut Bits, count: &[u32]) -> Code {
        let used: Vec<usize> = (0..count.len()).filter(|i| count[*i] > 0).collect();
        if used.len() <= 2 && used.iter().all(|u| *u < 256) {
            b.put(1, 1); b.put((used.len() == 2) as u32, 1);
            let a = used.first().copied().unwrap_or(0) as u32;
            if a < 2 { b.put(0, 1); b.put(a, 1) } else { b.put(1, 1); b.put(a, 8) }
            if let Some(x) = used.get(1) { b.put(*x as u32, 8) }
            let (mut len, mut code) = (vec![0; count.len()], vec![0; count.len()]);
            if used.len() == 2 { len[used[0]] = 1; len[used[1]] = 1; code[used[1]] = 1 }
            return Code { len, code };
        }
        let len = lengths(count, 15);
        b.put(0, 1);
        // Runs of zeros are short, everything else is written out.
        let (mut seq, mut i) = (vec![], 0);
        while i < len.len() {
            let z = len[i..].iter().take_while(|l| **l == 0).count().min(138);
            if z >= 11 { seq.push((18usize, z as u32 - 11, 7)); i += z } else if z >= 3 { seq.push((17, z as u32 - 3, 3)); i += z } else { seq.push((len[i] as usize, 0, 0)); i += 1 }
        }
        let mut n = [0u32; 19];
        for s in &seq { n[s.0] += 1 }
        let l = lengths(&n, 7);
        const ORDER: [usize; 19] = [17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15];
        let last = ORDER.iter().rposition(|o| l[*o] > 0).unwrap_or(0).max(3) + 1;
        b.put(last as u32 - 4, 4);
        for o in &ORDER[..last] { b.put(l[*o] as u32, 3) }
        b.put(0, 1);
        let c = codes(&l);
        let one = l.iter().filter(|x| **x > 0).count() == 1;
        for (s, x, k) in seq { if !one { b.put(c[s], l[s] as u32) } b.put(x, k) }
        let code = codes(&len);
        // A table with a single code takes no bits at all.
        if used.len() == 1 { return Code { len: vec![0; len.len()], code } }
        Code { len, code }
    }
    fn put(&self, b: &mut Bits, s: usize) { b.put(self.code[s], self.len[s] as u32) }
}
/// Lengths and distances: a symbol and extra bits.
fn prefix(v: u32) -> (usize, u32, u32) { let v = v - 1; if v < 4 { return (v as usize, 0, 0) } let h = 31 - v.leading_zeros(); let s = v >> (h - 1) & 1; ((2 * h + s) as usize, v & ((1 << (h - 1)) - 1), h - 1) }
/// The format can't point further back.
const FAR: usize = (1 << 20) - 120;
enum Tok { Lit(u32), Copy(u32, u32) }
/// One picture inside the file: the real one, or the map of predictors.
fn image(b: &mut Bits, px: &[u32], w: usize, main: bool) {
    b.put(0, 1);
    if main { b.put(0, 1) }
    let mut toks = vec![];
    let hash = |i: usize| ((px[i] as u64 ^ (px[i + 1] as u64) << 21 ^ (px[i + 2] as u64) << 40).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48) as usize;
    let mut seen = vec![u32::MAX; 1 << 16];
    let mut i = 0;
    while i < px.len() {
        let run = |from: usize| (0..4095.min(px.len() - i)).take_while(|k| px[from + k] == px[i + k]).count();
        let mut best = (0, 0);
        if i >= 1 { best = (run(i - 1), 1) }
        if i >= w && best.0 < 4095 { let n = run(i - w); if n > best.0 { best = (n, w) } }
        if i + 2 < px.len() { let h = hash(i); let c = seen[h] as usize; if seen[h] != u32::MAX && best.0 < 64 && i - c <= FAR { let n = run(c); if n > best.0 + 1 { best = (n, i - c) } } seen[h] = i as u32 }
        if best.0 >= 3 { toks.push(Tok::Copy(best.0 as u32, best.1 as u32)); i += best.0 } else { toks.push(Tok::Lit(px[i])); i += 1 }
    }
    // Distances 1 to 120 mean neighbours in a pattern; plain ones start after them.
    let far = |d: u32| if d == 1 { 2 } else if d as usize == w { 1 } else { d + 120 };
    let mut n = [vec![0u32; 280], vec![0; 256], vec![0; 256], vec![0; 256], vec![0; 40]];
    for t in &toks { match *t { Tok::Lit(p) => { n[0][(p >> 8 & 255) as usize] += 1; n[1][(p >> 16 & 255) as usize] += 1; n[2][(p & 255) as usize] += 1; n[3][(p >> 24) as usize] += 1 } Tok::Copy(l, d) => { n[0][256 + prefix(l).0] += 1; n[4][prefix(far(d)).0] += 1 } } }
    let c: Vec<Code> = n.iter().map(|n| Code::write(b, n)).collect();
    for t in &toks { match *t {
        Tok::Lit(p) => { c[0].put(b, (p >> 8 & 255) as usize); c[1].put(b, (p >> 16 & 255) as usize); c[2].put(b, (p & 255) as usize); c[3].put(b, (p >> 24) as usize) }
        Tok::Copy(l, d) => { let (s, x, k) = prefix(l); c[0].put(b, 256 + s); b.put(x, k); let (s, x, k) = prefix(far(d)); c[4].put(b, s); b.put(x, k) }
    } }
}
fn sub(a: u32, b: u32) -> u32 { ((a | 0xff00ff00).wrapping_sub(b & 0x00ff00ff) & 0x00ff00ff | ((a | 0x00ff00ff).wrapping_sub(b & 0xff00ff00)) & 0xff00ff00) & 0xffffffff }
fn part(p: u32, k: u32) -> i32 { (p >> k & 255) as i32 }
/// Left, top, "select", and left plus top minus top left.
fn guess(m: u32, l: u32, t: u32, tl: u32) -> u32 {
    match m {
        1 => l, 2 => t,
        11 => { let d = |a: u32, b: u32| [0, 8, 16, 24].iter().map(|k| (part(a, *k) - part(b, *k)).abs()).sum::<i32>(); if d(t, tl) < d(l, tl) { l } else { t } }
        _ => [0, 8, 16, 24].iter().fold(0, |a, k| a | ((part(l, *k) + part(t, *k) - part(tl, *k)).clamp(0, 255) as u32) << k),
    }
}
const TILE: usize = 5;
pub fn encode(w: u32, h: u32, px: &[u32]) -> Vec<u8> {
    let (uw, uh) = (w as usize, h as usize);
    // Red and blue follow green closely.
    let g: Vec<u32> = px.iter().map(|p| { let v = p >> 8 & 255; p & 0xff00ff00 | ((p >> 16 & 255).wrapping_sub(v) & 255) << 16 | (p & 255).wrapping_sub(v) & 255 | 0xff000000 }).collect();
    let (tw, th) = (uw.div_ceil(1 << TILE), uh.div_ceil(1 << TILE));
    let around = |x: usize, y: usize| { let i = y * uw + x; (g[i - 1], g[i - uw], g[i - uw - 1]) };
    let mut modes = vec![0u32; tw * th];
    for (i, m) in modes.iter_mut().enumerate() {
        let (x0, y0) = ((i % tw) << TILE, (i / tw) << TILE);
        *m = [1, 2, 11, 12].into_iter().min_by_key(|m| {
            let mut s = 0u64;
            for y in (y0.max(1)..(y0 + 32).min(uh)).step_by(3) { for x in (x0.max(1)..(x0 + 32).min(uw)).step_by(2) { let (l, t, tl) = around(x, y); let d = sub(g[y * uw + x], guess(*m, l, t, tl)); s += [0, 8, 16].iter().map(|k| { let v = part(d, *k); v.min(256 - v) as u64 }).sum::<u64>() } }
            s
        }).unwrap();
    }
    let mut r = Vec::with_capacity(g.len());
    for y in 0..uh { for x in 0..uw {
        let p = if x == 0 && y == 0 { 0xff000000 } else if y == 0 { g[x - 1] } else if x == 0 { g[(y - 1) * uw] } else { let (l, t, tl) = around(x, y); guess(modes[(y >> TILE) * tw + (x >> TILE)], l, t, tl) };
        r.push(sub(g[y * uw + x], p));
    } }
    let mut b = Bits { v: vec![0x2f], acc: 0, n: 0 };
    b.put(w - 1, 14); b.put(h - 1, 14); b.put(0, 1); b.put(0, 3);
    b.put(1, 1); b.put(2, 2);
    b.put(1, 1); b.put(0, 2); b.put(TILE as u32 - 2, 3);
    image(&mut b, &modes.iter().map(|m| 0xff000000 | m << 8).collect::<Vec<_>>(), tw, false);
    b.put(0, 1);
    image(&mut b, &r, uw, true);
    if b.n > 0 { b.put(0, 8 - b.n) }
    let d = b.v;
    let pad = d.len() & 1;
    let mut v = b"RIFF".to_vec();
    v.extend((12 + d.len() as u32 + pad as u32).to_le_bytes()); v.extend(b"WEBPVP8L"); v.extend((d.len() as u32).to_le_bytes()); v.extend(&d);
    if pad == 1 { v.push(0) }
    v
}
#[cfg(test)]
mod tests {
    use super::*;
    /// Windows' own reader must see exactly the same picture.
    #[test]
    fn windows_reads_it_back() {
        let d = crate::mp4::tests::dir("webp");
        let mut s = 7u32;
        let mut rnd = || { s = s.wrapping_mul(1664525).wrapping_add(1013904223); s >> 8 };
        for (w, h, kind) in [(1u32, 1u32, 0), (3, 2, 1), (300, 200, 0), (257, 129, 1), (640, 360, 2), (100, 100, 3), (2560, 1440, 4)] {
            let px: Vec<u32> = (0..w * h).map(|i| { let (x, y) = (i % w, i / w); 0xff000000 | match kind { 0 => 0x336699, 1 => rnd() & 0xffffff, 2 => (x / 3 & 255) << 16 | (y / 2 & 255) << 8 | ((x + y) / 5 & 255),
                // The same noise again at the bottom, further away than the format can point.
                4 => if y < 20 || y > 1400 { ((y % 1400) * 2560 + x).wrapping_mul(2654435761) >> 8 } else { x / 40 },
                _ => if (x / 9 + y / 7) % 3 == 0 { 0xffffff } else { rnd() & 0x030303 } } }).collect();
            let f = d.join("a.webp");
            std::fs::write(&f, encode(w, h, &px)).unwrap();
            let i = crate::shot::load(&f, 9999).unwrap();
            assert_eq!((i.w, i.h), (w as i32, h as i32));
            assert!(i.px == px, "{w} x {h}, {kind}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }
}
