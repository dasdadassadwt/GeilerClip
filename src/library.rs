//! The clip folder: what is in it, what people noted about it, and tidying up.
use crate::{mp4, settings::{self, Settings}};
use std::{collections::HashMap, path::{Path, PathBuf}, time::{Duration, SystemTime}};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Kind { Clip, Recording, Edit, Audio, Shot, Video }
impl Kind { pub fn label(self) -> &'static str { match self { Kind::Clip => "Clip", Kind::Recording => "Recording", Kind::Edit => "Edit", Kind::Audio => "Sound", Kind::Shot => "Screenshot", Kind::Video => "Video" } } }
#[derive(Clone, Debug)]
pub struct Item { pub path: PathBuf, pub name: String, pub kind: Kind, pub game: String, pub secs: f64, pub size: u64, pub time: SystemTime, pub fav: bool, pub tags: Vec<String>, /// Where it is online.
    pub link: Option<String>, pub marks: Vec<(u32, String)> }

pub fn folder(s: &Settings) -> PathBuf {
    // Parts of Windows refuse forward slashes.
    if !s.folder.is_empty() { return PathBuf::from(s.folder.replace('/', "\\")) }
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    let v = unsafe { SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as _)); PathBuf::from(s) }) };
    v.unwrap_or_else(|_| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Videos")).join("GeilerClip")
}
pub fn picture(p: &Path) -> bool { ext(p, &["png", "webp", "jpg", "jpeg", "bmp", "gif", "tif", "tiff", "ico", "heic", "avif", "jxl"]) }
pub fn video(p: &Path) -> bool { ext(p, &["mp4", "m4a", "mov", "mkv", "webm", "avi", "wmv", "m4v", "mp3", "wav", "flac", "ts", "3gp", "aac", "wma", "ogg", "opus"]) }
/// Files with nothing to see.
pub fn sound(p: &Path) -> bool { ext(p, &["m4a", "mp3", "wav", "flac", "aac", "wma", "ogg", "opus"]) }
fn ext(p: &Path, v: &[&str]) -> bool { p.extension().is_some_and(|e| v.contains(&e.to_string_lossy().to_lowercase().as_str())) }

/// Favourites and tags by file name.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Notes(pub HashMap<String, (bool, Vec<String>)>);
impl Notes {
    fn file() -> PathBuf { settings::folder().join("library.txt") }
    /// `None`: it exists but can't be read right now. Nothing may be deleted then.
    pub fn load() -> Option<Notes> { match std::fs::read_to_string(Self::file()) { Ok(s) => Some(Self::read(&s)), Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Notes::default()), Err(_) => None } }
    fn read(s: &str) -> Notes { Notes(s.lines().filter_map(|l| { let mut p = l.split('\t'); let n = p.next()?; let f = p.next()? == "favourite"; Some((n.to_string(), (f, p.filter(|t| !t.is_empty()).map(String::from).collect()))) }).collect()) }
    fn write(&self) -> String { let mut v: Vec<String> = self.0.iter().filter(|(_, n)| n.0 || !n.1.is_empty()).map(|(k, (f, t))| format!("{k}\t{}\t{}\n", if *f { "favourite" } else { "" }, t.join("\t"))).collect(); v.sort(); v.concat() }
    pub fn save(&self) -> bool {
        let t = settings::folder().join("library.tmp");
        let _ = std::fs::create_dir_all(settings::folder());
        std::fs::write(&t, self.write()).and_then(|_| std::fs::rename(&t, Self::file())).is_ok()
    }
}
/// Year, month, day, hour, minute where the user is.
pub fn local(t: SystemTime) -> [u16; 5] {
    use windows::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::*};
    let n = t.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64 / 100) + 116_444_736_000_000_000;
    let (mut a, mut b) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe { let _ = FileTimeToSystemTime(&FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 }, &mut a); let _ = SystemTimeToTzSpecificLocalTime(None, &a, &mut b); }
    [b.wYear, b.wMonth, b.wDay, b.wHour, b.wMinute]
}
fn key(p: &Path) -> String { p.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()) }

pub fn item(path: &Path, notes: &Notes) -> Option<Item> {
    let pic = picture(path);
    if !pic && !video(path) { return None }
    let m = path.metadata().ok().filter(|m| m.is_file())?;
    let i = if pic || !ext(path, &["mp4", "m4a", "m4v", "mov"]) { None } else { mp4::read(path, false).ok() };
    let name = path.file_stem()?.to_string_lossy().into_owned();
    let secs = i.as_ref().map_or(0.0, |i| i.secs);
    let meta = i.and_then(|i| i.meta);
    let kind = match meta.as_ref().map(|m| m.kind.as_str()) { _ if pic => Kind::Shot, Some("clip") => Kind::Clip, Some("recording") => Kind::Recording, Some("edit") => Kind::Edit, Some("audio") => Kind::Audio, _ => Kind::Video };
    // Screenshots carry the game in their name: "Game 2026-12-31 14-03-22".
    let game = meta.as_ref().map(|m| m.game.clone()).filter(|g| !g.is_empty()).or_else(|| pic.then(|| dated(&name).unwrap_or_default().to_string())).unwrap_or_default();
    let (fav, mut tags) = notes.0.get(&key(path)).cloned().unwrap_or_default();
    // The link is kept among the tags in the file, but isn't one.
    let link = tags.iter().position(|t| t.starts_with(crate::upload::LINK)).map(|i| tags.remove(i));
    Some(Item { path: path.into(), name, kind, game, secs, size: m.len(), time: m.modified().unwrap_or(SystemTime::UNIX_EPOCH), fav, tags, link, marks: meta.map(|m| m.marks).unwrap_or_default() })
}
/// What stands before the date in a name GeilerClip gave.
fn dated(n: &str) -> Option<&str> {
    let n = n.rsplit_once(" (").filter(|x| x.1.ends_with(')')).map_or(n, |x| x.0);
    let cut = n.len().checked_sub(20).filter(|c| n.is_char_boundary(*c))?;
    let (a, b) = n.split_at(cut);
    b.bytes().enumerate().all(|(i, c)| match i { 0 | 11 => c == b' ', 5 | 8 | 14 | 17 => c == b'-', _ => c.is_ascii_digit() }).then_some(a)
}
/// Newest first.
pub fn scan(dir: &Path, notes: &Notes) -> Vec<Item> {
    let mut v: Vec<Item> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| item(&e.path(), notes)).collect();
    v.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.name.cmp(&b.name)));
    v
}
/// Every word must be somewhere: in the name, game, a tag, or the kind.
pub fn matches(i: &Item, q: &str) -> bool { let all = format!("{} {} {} {} {}", i.name, i.game, i.kind.label(), i.tags.join(" "), i.marks.iter().map(|m| m.1.as_str()).collect::<Vec<_>>().join(" ")).to_lowercase(); q.to_lowercase().split_whitespace().all(|w| all.contains(w)) }

/// Clips that are old enough go to the Recycle Bin. Only files GeilerClip made itself as clips; never favourites, tagged ones, recordings, edits or screenshots.
pub fn clean(s: &Settings, gone: &mut dyn FnMut(&Path) -> bool) -> usize {
    let Some(notes) = Notes::load() else { return 0 };
    if s.days == 0 { return 0 }
    old(scan(&folder(s), &notes), s.days, SystemTime::now()).iter().filter(|i| gone(&i.path)).count()
}
fn old(v: Vec<Item>, days: u32, now: SystemTime) -> Vec<Item> {
    let limit = Duration::from_secs(days as u64 * 86400);
    v.into_iter().filter(|i| matches!(i.kind, Kind::Clip | Kind::Audio) && !i.fav && i.tags.is_empty() && now.duration_since(i.time).is_ok_and(|a| a > limit)).collect()
}
/// Renames a file and takes its notes along.
pub fn rename(i: &Item, to: &str, notes: &mut Notes) -> Result<PathBuf, &'static str> {
    let to = to.trim().trim_end_matches('.');
    if to.is_empty() { return Err("A name can't be empty") }
    if to.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']) || to.chars().any(char::is_control) { return Err(r#"A name can't contain < > : " / \ | ? *"#) }
    let mut n = to.to_string();
    if let Some(e) = i.path.extension() { n = format!("{n}.{}", e.to_string_lossy()) }
    let new = i.path.with_file_name(n);
    if new == i.path { return Ok(new) }
    // Only another spelling of the same name may already "exist".
    if new.exists() && new.to_string_lossy().to_lowercase() != i.path.to_string_lossy().to_lowercase() { return Err("There is already a file with that name") }
    std::fs::rename(&i.path, &new).map_err(|_| "The file is in use and can't be renamed")?;
    if let Some(x) = notes.0.remove(&key(&i.path)) { notes.0.insert(key(&new), x); notes.save(); }
    Ok(new)
}
pub fn note(i: &Item, notes: &mut Notes) -> bool { notes.0.insert(key(&i.path), (i.fav, i.tags.iter().chain(&i.link).cloned().collect())); notes.save() }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mp4::tests::dir;
    fn it(name: &str, kind: Kind, days: u64) -> Item { Item { path: name.into(), name: name.into(), kind, game: "Elden Ring".into(), secs: 1.0, size: 1, time: SystemTime::now() - Duration::from_secs(days * 86400), fav: false, tags: vec![], link: None, marks: vec![] } }
    #[test]
    fn cleaning_spares_what_matters() {
        let mut v = vec![it("old", Kind::Clip, 40), it("new", Kind::Clip, 2), it("rec", Kind::Recording, 400), it("edit", Kind::Edit, 400), it("shot", Kind::Shot, 400), it("foreign", Kind::Video, 400), it("fav", Kind::Clip, 400), it("tagged", Kind::Clip, 400)];
        v[6].fav = true; v[7].tags = vec!["best".into()];
        assert_eq!(old(v, 30, SystemTime::now()).iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["old"]);
    }
    #[test]
    fn notes_search_names() {
        let mut n = Notes::default();
        n.0.insert("a b.mp4".into(), (true, vec!["ace".into(), "mit Lena".into()])); n.0.insert("c.mp4".into(), (false, vec!["x".into()])); n.0.insert("empty".into(), (false, vec![]));
        let r = Notes::read(&n.write());
        n.0.remove("empty");
        assert_eq!(r, n);
        let mut i = it("Boss down", Kind::Clip, 0); i.tags = vec!["Malenia".into()];
        assert!(matches(&i, "elden mal") && matches(&i, "") && matches(&i, "clip boss") && !matches(&i, "elden radahn"));
        assert_eq!((dated("Elden Ring 2026-12-31 14-03-22"), dated("Elden Ring 2026-12-31 14-03-22 (2)"), dated("holiday"), dated("ü")), (Some("Elden Ring"), Some("Elden Ring"), None, None));
    }
    #[test]
    fn foreign_and_damaged_files() {
        let d = dir("lib");
        for (n, b) in [("broken.mp4", &b"nonsense"[..]), ("empty.mp4", b""), ("notes.txt", b"x"), ("half.mp4.part", b"x"), ("pic.png", b"no picture"), ("old.mkv", b"x")] { std::fs::write(d.join(n), b).unwrap() }
        std::fs::create_dir(d.join("folder.mp4")).unwrap();
        let v = scan(&d, &Notes::default());
        let mut n: Vec<&str> = v.iter().map(|i| i.name.as_str()).collect(); n.sort();
        assert_eq!(n, ["broken", "empty", "old", "pic"]);
        let mut notes = Notes::default();
        let i = v.iter().find(|i| i.name == "empty").unwrap();
        assert!(rename(i, "broken", &mut notes).is_err() && rename(i, "a/b", &mut notes).is_err() && rename(i, " ", &mut notes).is_err());
        assert_eq!(rename(i, "Empty", &mut notes).unwrap(), d.join("Empty.mp4"));
        std::fs::remove_dir_all(d).unwrap();
    }
}
