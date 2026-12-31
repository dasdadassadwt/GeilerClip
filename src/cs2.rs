//! Counter-Strike 2 reports kills and deaths itself ("game state integration"). This listens on this PC only.
use std::{io::{Read, Write}, net::{TcpListener, TcpStream}, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc}, time::Duration};

const PORT: u16 = 47823;
/// The value at `path`, as it is written.
fn json<'a>(s: &'a str, path: &[&str]) -> Option<&'a str> {
    let b = s.as_bytes();
    fn white(b: &[u8], mut i: usize) -> usize { while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) { i += 1 } i }
    fn text(b: &[u8], i: usize) -> Option<usize> { let mut j = i + 1; loop { match b.get(j)? { b'\\' => j += 2, b'"' => return Some(j + 1), _ => j += 1 } } }
    fn skip(b: &[u8], i: usize) -> Option<usize> {
        match b.get(i)? {
            b'"' => text(b, i),
            b'{' | b'[' => { let (mut n, mut j) = (0, i); loop { match b.get(j)? { b'"' => { j = text(b, j)?; continue } b'{' | b'[' => n += 1, b'}' | b']' => { n -= 1; if n == 0 { return Some(j + 1) } } _ => {} } j += 1 } }
            _ => Some((i..b.len()).find(|j| matches!(b[*j], b',' | b'}' | b']') || b[*j].is_ascii_whitespace()).unwrap_or(b.len())),
        }
    }
    let mut i = white(b, 0);
    let Some((first, rest)) = path.split_first() else { return s.get(i..skip(b, i)?).map(|v| v.trim_matches('"')) };
    if b.get(i) != Some(&b'{') { return None }
    i = white(b, i + 1);
    while b.get(i) == Some(&b'"') {
        let e = text(b, i)?;
        let k = s.get(i + 1..e - 1)?;
        i = white(b, e);
        if b.get(i) != Some(&b':') { return None }
        i = white(b, i + 1);
        let e = skip(b, i)?;
        if k == *first { return json(s.get(i..e)?, rest) }
        i = white(b, e);
        if b.get(i) == Some(&b',') { i = white(b, i + 1) }
    }
    None
}
/// Counts of the owner; reports about a watched teammate don't count.
#[derive(Default)]
struct Score { last: Option<(u32, u32)> }
impl Score {
    /// New kills and deaths.
    fn read(&mut self, s: &str, token: &str) -> (bool, bool) {
        if token.is_empty() || json(s, &["auth", "token"]) != Some(token) { return (false, false) }
        let me = json(s, &["provider", "steamid"]);
        if me.is_none() || json(s, &["player", "steamid"]) != me { return (false, false) }
        let n = |k| json(s, &["player", "match_stats", k]).and_then(|v| v.parse::<u32>().ok());
        let (Some(k), Some(d)) = (n("kills"), n("deaths")) else { self.last = None; return (false, false) };
        let old = self.last.replace((k, d));
        old.map_or((false, false), |o| (k > o.0, d > o.1))
    }
}
fn body(s: &mut TcpStream) -> Option<String> {
    let _ = s.set_read_timeout(Some(Duration::from_secs(1)));
    let (mut v, mut b) = (vec![], [0; 4096]);
    loop {
        let n = s.read(&mut b).ok().filter(|n| *n > 0)?;
        v.extend_from_slice(&b[..n]);
        if v.len() > 1 << 18 { return None }
        if let Some(e) = v.windows(4).position(|w| w == b"\r\n\r\n") {
            let len = String::from_utf8_lossy(&v[..e]).lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok())?;
            if v.len() >= e + 4 + len { let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"); return String::from_utf8(v[e + 4..e + 4 + len].to_vec()).ok() }
        }
    }
}
fn token_file() -> std::path::PathBuf { crate::settings::folder().join("cs2.txt") }
/// Ends when `stop` is set and `poke` was called. `f` gets 0 for a kill, 1 for a death.
pub fn listen(stop: Arc<AtomicBool>, f: impl Fn(usize)) -> std::io::Result<()> {
    let token = std::fs::read_to_string(token_file()).unwrap_or_default();
    let l = TcpListener::bind(("127.0.0.1", PORT))?;
    let mut score = Score::default();
    for s in l.incoming() {
        if stop.load(Relaxed) { break }
        let Some(b) = s.ok().and_then(|mut s| body(&mut s)) else { continue };
        let (k, d) = score.read(&b, token.trim());
        if k { f(0) } if d { f(1) }
    }
    Ok(())
}
pub fn poke() { let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], PORT).into(), Duration::from_millis(200)); }

/// Folder for CS2's own config files, looked up in Steam's list of libraries.
pub fn config_folder(steam: &str) -> Option<std::path::PathBuf> {
    let list = std::fs::read_to_string(std::path::Path::new(steam).join("steamapps/libraryfolders.vdf")).unwrap_or_default();
    let paths = list.lines().filter_map(|l| l.trim().strip_prefix("\"path\"").map(|p| p.trim().trim_matches('"').replace("\\\\", "\\")));
    std::iter::once(steam.to_string()).chain(paths).map(|p| std::path::Path::new(&p).join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg")).find(|p| p.is_dir())
}
/// Puts the one small file into CS2's folder that switches the reports on.
pub fn install(cfg: &std::path::Path) -> std::io::Result<()> {
    use std::hash::{BuildHasher, Hasher};
    let mut t = std::fs::read_to_string(token_file()).unwrap_or_default().trim().to_string();
    if t.is_empty() { t = (0..2).map(|_| format!("{:016x}", std::hash::RandomState::new().build_hasher().finish())).collect(); std::fs::create_dir_all(crate::settings::folder())?; std::fs::write(token_file(), &t)?; }
    std::fs::write(cfg.join("gamestate_integration_geilerclip.cfg"), format!("\"GeilerClip\"\n{{\n  \"uri\" \"http://127.0.0.1:{PORT}\"\n  \"timeout\" \"1.0\"\n  \"buffer\" \"0.1\"\n  \"throttle\" \"0.1\"\n  \"heartbeat\" \"60.0\"\n  \"auth\" {{ \"token\" \"{t}\" }}\n  \"data\" {{ \"provider\" \"1\" \"player_id\" \"1\" \"player_match_stats\" \"1\" }}\n}}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kills_and_deaths() {
        let m = |who: &str, k: u32, d: u32, t: &str| format!(r#"{{ "provider": {{"name":"a \" }} b","steamid":"7"}}, "list":[1,{{"x":2}}], "player": {{ "steamid": "{who}", "match_stats": {{"kills": {k}, "assists":0,"deaths":{d} }} }}, "auth": {{"token":"{t}"}} }}"#);
        let mut s = Score::default();
        assert_eq!(s.read(&m("7", 3, 1, "t"), "t"), (false, false));
        assert_eq!(s.read(&m("7", 4, 1, "t"), "t"), (true, false));
        assert_eq!(s.read(&m("8", 9, 9, "t"), "t"), (false, false));
        assert_eq!(s.read(&m("7", 5, 1, "x"), "t"), (false, false));
        assert_eq!(s.read(&m("7", 4, 2, "t"), "t"), (false, true));
        // A new match starts at zero.
        assert_eq!(s.read(&m("7", 0, 0, "t"), "t"), (false, false));
        for n in 0..m("7", 1, 1, "t").len() { s.read(&m("7", 1, 1, "t")[..n], "t"); }
    }
}
