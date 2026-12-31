//! Puts a video on the user's YouTube channel, unlisted. The only part that ever goes online, and only when asked to.
use crate::settings;
use std::{io::{Read, Seek, SeekFrom, Write}, net::TcpListener, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering::Relaxed}, time::{Duration, Instant}};
use windows::{core::*, Win32::{Foundation::{LocalFree, HLOCAL}, Networking::WinHttp::*, Security::Cryptography::*, UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL}}};

/// Set by build.rs from youtube.json. Google doesn't treat the second one as a secret in desktop apps.
const ID: &str = env!("YOUTUBE_ID");
const KEY: &str = env!("YOUTUBE_KEY");
const SCOPE: &str = "https://www.googleapis.com/auth/youtube.upload";
pub const LINK: &str = "https://youtu.be/";
/// Google wants multiples of 256 KB.
const PART: usize = 8 << 20;
type Told<T> = std::result::Result<T, String>;
const OFFLINE: &str = "YouTube can't be reached. Check your connection and try again";
const STOPPED: &str = "Cancelled";

pub fn possible() -> bool { !ID.is_empty() }

// ---- the sign-in, readable only by this Windows user ----

fn file() -> PathBuf { settings::folder().join("youtube.bin") }
pub fn linked() -> bool { file().exists() }
fn crypt(b: &[u8], lock: bool) -> Option<Vec<u8>> {
    let i = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as _ };
    let mut o = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if lock { CryptProtectData(&i, w!("GeilerClip"), None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) } else { CryptUnprotectData(&i, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) }.ok()?;
        let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(o.pbData as _)));
        Some(v)
    }
}
fn stored() -> Option<String> { String::from_utf8(crypt(&std::fs::read(file()).ok()?, false)?).ok() }

// ---- web ----

struct H(*mut core::ffi::c_void);
impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { let _ = WinHttpCloseHandle(self.0); } } } }
#[derive(Default)]
struct Answer { code: u32, head: String, body: String }
impl Answer { fn head(&self, n: &str) -> Option<&str> { self.head.lines().find_map(|l| l.split_once(':').filter(|x| x.0.eq_ignore_ascii_case(n)).map(|x| x.1.trim())) } }
/// Test builds talk to a stand-in on this PC when told to.
fn fake() -> Option<u16> { if cfg!(feature = "dev") { std::env::var("GEILERCLIP_FAKE").ok()?.parse().ok() } else { None } }
fn call(verb: &str, url: &str, heads: &str, body: &[u8], sent: &mut dyn FnMut(usize) -> bool) -> Result<Answer> {
    let (host, path) = url.strip_prefix("https://").and_then(|u| u.split_once('/')).ok_or(Error::from(windows::Win32::Foundation::E_INVALIDARG))?;
    let ok = |p: *mut core::ffi::c_void| if p.is_null() { Err(Error::from_thread()) } else { Ok(H(p)) };
    unsafe {
        let s = ok(WinHttpOpen(w!("GeilerClip"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 15000, 15000, 30000, 60000)?;
        let c = ok(match fake() { Some(p) => WinHttpConnect(s.0, w!("127.0.0.1"), p, 0), None => WinHttpConnect(s.0, &HSTRING::from(host), 443, 0) })?;
        let r = ok(WinHttpOpenRequest(c.0, &HSTRING::from(verb), &HSTRING::from(format!("/{path}")), None, None, std::ptr::null(), if fake().is_some() { WINHTTP_OPEN_REQUEST_FLAGS(0) } else { WINHTTP_FLAG_SECURE }))?;
        // 308 means "go on" here, and the sign-in must never follow a redirect elsewhere.
        WinHttpSetOption(Some(r.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&WINHTTP_DISABLE_REDIRECTS.to_le_bytes()))?;
        let h: Vec<u16> = heads.encode_utf16().collect();
        WinHttpSendRequest(r.0, (!h.is_empty()).then_some(&h[..]), None, 0, body.len() as u32, 0)?;
        for b in body.chunks(64 << 10) {
            let mut n = 0;
            WinHttpWriteData(r.0, Some(b.as_ptr() as _), b.len() as u32, &mut n)?;
            if !sent(n as usize) { return Err(windows::Win32::Foundation::E_ABORT.into()) }
        }
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        let mut b = vec![0u16; 16 << 10];
        let mut n = b.len() as u32 * 2;
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_RAW_HEADERS_CRLF, None, Some(b.as_mut_ptr() as _), &mut n, std::ptr::null_mut())?;
        let head = String::from_utf16_lossy(&b[..n as usize / 2]);
        let (mut all, mut b) = (vec![], [0u8; 8192]);
        loop { let mut n = 0; WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?; if n == 0 || all.len() > 1 << 20 { break } all.extend(&b[..n as usize]) }
        Ok(Answer { code, head, body: String::from_utf8_lossy(&all).into_owned() })
    }
}
fn form(url: &str, v: &[(&str, &str)]) -> Result<Answer> { call("POST", url, "Content-Type: application/x-www-form-urlencoded\r\n", pairs(v).as_bytes(), &mut |_| true) }
fn pairs(v: &[(&str, &str)]) -> String { v.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect::<Vec<_>>().join("&") }
fn escape(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn unescape(s: &str) -> String {
    let (b, mut o, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() { match (b[i], b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(x)) => { o.push(x); i += 3 } (c, _) => { o.push(c); i += 1 } } }
    String::from_utf8_lossy(&o).into_owned()
}
fn quote(s: &str) -> String { let mut o = String::from("\""); for c in s.chars() { match c { '"' | '\\' => { o.push('\\'); o.push(c) } c if c.is_control() => o.push(' '), c => o.push(c) } } o + "\"" }
/// The first text value with this name.
/// shortcut: not a JSON reader, escapes stay as they are; enough for ids, tokens and error codes, the only things read here.
fn field(json: &str, name: &str) -> Option<String> {
    let n = format!("\"{name}\"");
    json.match_indices(&n).find_map(|(i, _)| { let r = json[i + n.len()..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?; Some(r[..r.find('"')?].to_string()) })
}

// ---- linking ----

fn base64(b: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    b.chunks(3).flat_map(|c| { let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32; (0..=c.len()).map(move |i| A[(n >> (18 - 6 * i) & 63) as usize] as char) }).collect()
}
fn sha256(b: &[u8]) -> Option<[u8; 32]> { let mut o = [0; 32]; unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut o).is_ok().then_some(o) } }
fn random() -> Option<String> { let mut b = [0; 32]; unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG).is_ok().then(|| base64(&b)) } }
/// What the browser brings back, if it belongs to this attempt: the code, or that the user said no.
fn brought(request: &str, state: &str) -> Option<Option<String>> {
    let q = request.lines().next()?.strip_prefix("GET /?")?.split(' ').next()?;
    let get = |n: &str| q.split('&').find_map(|p| p.split_once('=').filter(|x| x.0 == n).map(|x| unescape(&x.1.replace('+', " "))));
    (get("state")? == state).then(|| get("code"))
}
/// Lets the user sign in with their own browser and keeps what Google hands out. Returns a key for the next hour.
pub fn link(stop: &AtomicBool) -> Told<String> {
    let odd = |_| "Windows didn't allow the sign-in".to_string();
    let l = TcpListener::bind("127.0.0.1:0").map_err(odd)?;
    l.set_nonblocking(true).map_err(odd)?;
    let back = format!("http://127.0.0.1:{}", l.local_addr().map_err(odd)?.port());
    let (Some(proof), Some(state)) = (random(), random()) else { return Err("Windows didn't allow the sign-in".into()) };
    let hash = base64(&sha256(proof.as_bytes()).ok_or("Windows didn't allow the sign-in")?);
    let url = format!("https://accounts.google.com/o/oauth2/v2/auth?{}", pairs(&[("client_id", ID), ("redirect_uri", &back), ("response_type", "code"), ("scope", SCOPE), ("code_challenge", &hash), ("code_challenge_method", "S256"), ("state", &state), ("access_type", "offline"), ("prompt", "consent")]));
    if fake().is_some() { let _ = std::fs::write(settings::folder().join("open.txt"), &url); }
    else if unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(&url), None, None, SW_SHOWNORMAL) }.0 as isize <= 32 { return Err("Your browser could not be opened".into()) }
    let t = Instant::now();
    let code = loop {
        if stop.load(Relaxed) { return Err(STOPPED.into()) }
        if t.elapsed().as_secs() > 300 { return Err("Nobody signed in. Try again when you have a minute".into()) }
        let Ok((mut s, _)) = l.accept() else { std::thread::sleep(Duration::from_millis(50)); continue };
        let _ = s.set_nonblocking(false); let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
        let mut b = [0u8; 8192];
        let mut n = 0;
        while n < b.len() && !b[..n].windows(4).any(|w| w == b"\r\n\r\n") { match s.read(&mut b[n..]) { Ok(k) if k > 0 => n += k, _ => break } }
        let got = brought(&String::from_utf8_lossy(&b[..n]), &state);
        let (status, text) = match &got { Some(Some(_)) => ("200 OK", "Almost done. You can close this tab and go back to GeilerClip."), Some(None) => ("200 OK", "Nothing was linked. You can close this tab."), None => ("404 Not Found", "") };
        let page = format!("<!doctype html><meta charset=utf-8><title>GeilerClip</title><body style=\"font:18px Segoe UI,sans-serif;background:#1e222b;color:#e8eaf0;display:grid;place-items:center;height:90vh\">{text}");
        let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}", page.len());
        match got { Some(Some(c)) => break c, Some(None) => return Err("Google wasn't allowed to link GeilerClip".into()), None => {} }
    };
    let a = form("https://oauth2.googleapis.com/token", &[("client_id", ID), ("client_secret", KEY), ("code", &code), ("code_verifier", &proof), ("grant_type", "authorization_code"), ("redirect_uri", &back)]).map_err(|_| OFFLINE)?;
    let (Some(key), Some(keep)) = (field(&a.body, "access_token"), field(&a.body, "refresh_token")) else { return Err(trouble(&a)) };
    if !field(&a.body, "scope").unwrap_or_default().contains(SCOPE) { return Err("Uploading wasn't ticked at Google. Link again and tick it".into()) }
    let _ = std::fs::create_dir_all(settings::folder());
    crypt(keep.as_bytes(), true).and_then(|b| std::fs::write(file(), b).ok()).ok_or("The sign-in could not be saved")?;
    Ok(key)
}
/// Forgets the sign-in here and at Google.
pub fn unlink() -> Told<()> {
    let t = stored();
    std::fs::remove_file(file()).map_err(|_| "The sign-in could not be removed")?;
    match t.map(|t| form("https://oauth2.googleapis.com/revoke", &[("token", &t)])) { Some(Ok(a)) if a.code < 500 => Ok(()), _ => Err("Forgotten on this PC. To remove it at Google too, open your Google account's connections".into()) }
}
/// A key for the next hour. `None`: the user has to sign in again.
fn renew() -> Told<Option<String>> {
    let Some(t) = stored() else { return Ok(None) };
    let a = form("https://oauth2.googleapis.com/token", &[("client_id", ID), ("client_secret", KEY), ("refresh_token", &t), ("grant_type", "refresh_token")]).map_err(|_| OFFLINE)?;
    if let Some(k) = field(&a.body, "access_token") { return Ok(Some(k)) }
    if field(&a.body, "error").as_deref() == Some("invalid_grant") { let _ = std::fs::remove_file(file()); return Ok(None) }
    Err(trouble(&a))
}

// ---- uploading ----

fn trouble(a: &Answer) -> String {
    let why = field(&a.body, "reason").or_else(|| field(&a.body, "error")).unwrap_or_default();
    crate::engine::log(&format!("youtube: {} {why}", a.code));
    match why.as_str() {
        "youtubeSignupRequired" => "This Google account has no YouTube channel yet. Create one on youtube.com first".into(),
        "uploadLimitExceeded" => "YouTube allows no more uploads on your channel today".into(),
        "quotaExceeded" | "rateLimitExceeded" | "dailyLimitExceeded" => "GeilerClip has used up its uploads for today. Try again tomorrow".into(),
        _ => format!("YouTube refused it ({}{}{why})", a.code, if why.is_empty() { "" } else { ", " }),
    }
}
/// Where Google wants the next byte.
fn next(range: Option<&str>) -> u64 { range.and_then(|r| r.rsplit_once('-')).and_then(|r| r.1.parse::<u64>().ok()).map_or(0, |n| n + 1) }
/// The link, and whether it really is unlisted.
pub fn run(path: &Path, name: &str, stop: &AtomicBool, step: &dyn Fn(&str), progress: &dyn Fn(f32)) -> Told<(String, bool)> {
    let mut f = std::fs::File::open(path).map_err(|_| "The file can't be read")?;
    let len = f.metadata().map_err(|_| "The file can't be read")?.len();
    if len == 0 { return Err("The file is empty".into()) }
    let key = match renew()? { Some(k) => k, None => { step("Sign in with your browser"); link(stop)? } };
    step("Uploading to YouTube");
    let title: String = name.chars().filter(|c| !matches!(c, '<' | '>')).take(100).collect();
    let about = format!("{{\"snippet\":{{\"title\":{}}},\"status\":{{\"privacyStatus\":\"unlisted\"}}}}", quote(if title.trim().is_empty() { "Clip" } else { &title }));
    let auth = format!("Authorization: Bearer {key}\r\n");
    let a = call("POST", "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status&notifySubscribers=false", &format!("{auth}Content-Type: application/json; charset=UTF-8\r\nX-Upload-Content-Type: video/*\r\nX-Upload-Content-Length: {len}\r\n"), about.as_bytes(), &mut |_| true).map_err(|_| OFFLINE)?;
    let to = a.head("Location").filter(|u| a.code == 200 && u.strip_prefix("https://").and_then(|u| u.split('/').next()).is_some_and(|h| h.ends_with(".googleapis.com"))).ok_or_else(|| trouble(&a))?.to_string();
    let (mut at, mut fails, mut ask) = (0u64, 0u32, false);
    let mut b = vec![0u8; PART];
    loop {
        if stop.load(Relaxed) { return Err(STOPPED.into()) }
        let n = if ask { 0 } else { (len - at).min(PART as u64) as usize };
        if n > 0 { f.seek(SeekFrom::Start(at)).and_then(|_| f.read_exact(&mut b[..n])).map_err(|_| "The file can't be read")?; }
        let range = if n == 0 { format!("bytes */{len}") } else { format!("bytes {at}-{}/{len}", at + n as u64 - 1) };
        let mut done = at;
        let r = call("PUT", &to, &format!("{auth}Content-Range: {range}\r\n"), &b[..n], &mut |k| { done += k as u64; progress(done as f32 / len as f32); !stop.load(Relaxed) });
        match r {
            Ok(a) if a.code == 200 || a.code == 201 => { let id = field(&a.body, "id").ok_or("YouTube gave no link. Look in YouTube Studio")?; return Ok((format!("{LINK}{id}"), field(&a.body, "privacyStatus").as_deref() == Some("unlisted"))) }
            Ok(a) if a.code == 308 => { let new = next(a.head("Range")); if new > at { fails = 0 } else if !ask { fails += 1 } at = new.min(len); ask = at == len }
            Ok(a) if a.code < 500 && a.code != 408 && a.code != 429 => return Err(trouble(&a)),
            _ => { fails += 1; ask = true }
        }
        if fails > 5 { return Err("The connection broke off too often. Nothing was published".into()) }
        // Longer after every failure in a row, but quick to cancel.
        if fails > 0 { for _ in 0..(5 << fails) { if stop.load(Relaxed) { return Err(STOPPED.into()) } std::thread::sleep(Duration::from_millis(100)) } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sign_in_pieces() {
        // The example from RFC 7636.
        assert_eq!(base64(&sha256(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap()), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(brought("GET /?state=ab&code=4%2F0x+%2B&scope=y HTTP/1.1\r\nHost: x\r\n", "ab"), Some(Some("4/0x +".into())));
        assert_eq!(brought("GET /?state=ab&error=access_denied HTTP/1.1", "ab"), Some(None));
        assert_eq!(brought("GET /?state=other&code=1 HTTP/1.1", "ab"), None);
        assert_eq!(brought("GET /favicon.ico HTTP/1.1", "ab"), None);
        let c = crypt(b"token", true).unwrap(); assert_ne!(c, b"token"); assert_eq!(crypt(&c, false).unwrap(), b"token");
    }
    #[test]
    fn answers() {
        let j = "{ \"kind\": \"youtube#video\",\n \"id\" : \"dQw4\", \"status\": {\"privacyStatus\":\"unlisted\"} }";
        assert_eq!((field(j, "id").as_deref(), field(j, "privacyStatus").as_deref(), field(j, "error")), (Some("dQw4"), Some("unlisted"), None));
        assert_eq!((next(Some("bytes=0-8388607")), next(None)), (8388608, 0));
        assert_eq!(quote("a \"b\" \\ \n ü"), "\"a \\\"b\\\" \\\\   ü\"");
        assert_eq!(unescape(&escape("ä /&%=")), "ä /&%=");
    }
}
