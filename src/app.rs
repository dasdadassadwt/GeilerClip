//! State and behaviour of the window. No window calls: effects go to `out`, results come in as `Msg`.
use crate::{edit::*, engine, export::{Job, Sound}, gfx::*, library::{self, *}, settings::*, voice::Frame};
use std::{collections::HashMap, path::{Path, PathBuf}, rc::Rc, time::Instant};

#[derive(Clone, PartialEq, Debug)]
pub enum Filter { All, Fav, Rec, Edit, Shot, Game(String), Tag(String) }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page { Library, Settings, Player }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus { List, Search, Rename }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grab { None, Bar(f32), Seek(bool), Start, End, Volume, App(usize) }
#[derive(Clone, PartialEq, Debug)]
pub enum Opt { Theme(usize), Accent(usize), Zoom(i32), Display(String), Height(u32), Fps(u32), Quality(usize), Before(u32), After(u32), Video(bool), Mic(String), Days(u32), Webp(bool), Trigger(usize, u8), Buffer, Pc, MicOn, Sound, App(String) }
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd { Open, Rename, Star, Tags, Copy, Shrink(u32), Show, Delete, Recycle,
    Play, Step(bool), Jump(f64), Rate(i32), Start, End, Split, Drop, Undo, Save, Exact, Pc, Mic, Track, Mute, Full, Back, Next(i32),
    Clip, Record, Shot, Buffer, Folder, Login, OpenWith, Cs2, Learn, Take, NoKey(usize), NoPad(usize), CancelJob, /// Uploads, or gives the link if there is one.
    Cloud, Upload, Link }
#[derive(Clone, PartialEq, Debug)]
pub enum Act { None, Min, Max, Close, Show(Filter), More(bool), Settings, Search, ClearSearch, Field, Item(usize), Star(usize), Cloud(usize), Do(Cmd), Pick(usize), Ok, Cancel, Bar, Set(Opt), Key(usize), Pad(usize), Seek, Start, End, Volume, App(usize) }
/// What the window has to do for the app.
#[derive(Debug)]
pub enum Out { Min, Max, Close, Engine(usize), Scan, Open(PathBuf), Shut, Play(bool), Seek(f64, bool), Step(bool), Rate(f64), Volume(f64), Listen(Option<usize>), Job(Job, bool), Upload(PathBuf, String), Link(bool), Stop, Files(Vec<PathBuf>), Text(String), Reveal(PathBuf), Recycle(Vec<PathBuf>), Folder, Login(bool), OpenWith(bool), Cs2, Take, Full(bool), Devices, Pads(bool), Save }
pub enum Msg { Items(Vec<Item>, Notes), Thumb(PathBuf, i32, Option<Image>), Progress(f32), Done(Result<(), String>, PathBuf, bool), Take(Option<Vec<Frame>>), Say(String), /// What the running job does now.
    Step(String), Linked(Result<bool, String>), Online(Result<(String, bool), String>, PathBuf) }

pub struct Entry { pub label: String, pub act: Act, pub on: bool, pub check: Option<bool> }
pub struct Menu { pub x: f32, pub y: f32, pub items: Vec<Entry>, pub at: Option<usize> }
pub enum Dialog { Sure { title: String, text: String, yes: &'static str, cmd: Cmd }, Tags(Edit), /// Takes so far, and whether one is being recorded.
    Learn { takes: Vec<Vec<Frame>>, busy: bool, note: String } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Piece { pub a: f64, pub b: f64, pub keep: bool }
/// Keeps or drops a stretch of time. Pieces always cover the whole file.
pub fn mark(v: &mut Vec<Piece>, a: f64, b: f64, keep: bool) {
    split(v, a); split(v, b);
    for p in v.iter_mut().filter(|p| p.a >= a - 0.001 && p.b <= b + 0.001) { p.keep = keep }
    // Splits between kept pieces are the user's own, except where this one has just grown.
    let mut i = 1;
    while i < v.len() { if v[i].keep == v[i - 1].keep && (!keep || (v[i].a - b).abs() < 0.002 || (v[i].a - a).abs() < 0.002) { v[i - 1].b = v[i].b; v.remove(i); } else { i += 1 } }
}
pub fn split(v: &mut Vec<Piece>, t: f64) { if let Some(i) = v.iter().position(|p| t > p.a + 0.03 && t < p.b - 0.03) { let p = v[i]; v[i].b = t; v.insert(i + 1, Piece { a: t, ..p }) } }
/// What stays, as few stretches as possible.
pub fn kept(v: &[Piece]) -> Vec<(f64, f64)> { let mut o: Vec<(f64, f64)> = vec![]; for p in v.iter().filter(|p| p.keep) { match o.last_mut() { Some(l) if (l.1 - p.a).abs() < 0.002 => l.1 = p.b, _ => o.push((p.a, p.b)) } } o }

/// The open file.
pub struct View { pub path: PathBuf, pub item: Option<Item>, pub picture: Option<Rc<Image>>, pub secs: f64, pub at: f64, pub playing: bool, pub rate: usize, pub size: (u32, u32), pub names: Vec<String>, pub tracks: usize, pub track: usize, pub pc: bool, pub mic: bool, pub pieces: Vec<Piece>, pub undo: Vec<Vec<Piece>>, pub exact: Option<bool>, pub error: Option<String>, /// Its last picture before a new position was asked for is still showing.
    pub ready: bool }
/// Can this be uploaded? YouTube takes nothing without a picture.
pub fn online(i: &Item) -> bool { crate::upload::possible() && !matches!(i.kind, Kind::Shot | Kind::Audio) && !library::sound(&i.path) }
pub const RATES: [f64; 8] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
impl View {
    pub fn edited(&self) -> bool { self.secs > 0.0 && kept(&self.pieces) != [(0.0, self.secs)] }
    /// PC and microphone can be switched one by one: the file has Mix, PC and Microphone.
    pub fn both(&self) -> bool { self.names == ["Mix", "PC", "Microphone"] }
    pub fn left(&self) -> f64 { kept(&self.pieces).iter().map(|k| k.1 - k.0).sum() }
    pub fn cut_exact(&self) -> bool { self.exact.unwrap_or(self.left() <= 60.0) }
    fn listen(&self) -> Option<usize> { if self.both() { match (self.pc, self.mic) { (true, true) => Some(0), (true, false) => Some(1), (false, true) => Some(2), _ => None } } else if self.pc { Some(self.track) } else { None } }
    fn sound(&self) -> Sound { match self.listen() { None => Sound::None, Some(0) if self.both() || self.tracks < 2 => Sound::All, Some(i) => Sound::One(i) } }
}
#[derive(Default, Clone, Copy, PartialEq)]
pub struct Live { pub run: bool, pub state: usize, pub held: usize, pub rec: usize, pub keys: usize }

pub struct App {
    pub set: Settings, pub out: Vec<Out>, pub page: Page, pub filter: Filter, pub q: Edit, pub focus: Focus, pub all: Vec<Item>, pub notes: Notes, pub rows: Vec<usize>, pub sel: Vec<PathBuf>, pub last: Option<PathBuf>, pub loaded: bool,
    pub rename: Option<(PathBuf, Edit)>, pub menu: Option<Menu>, pub dialog: Option<Dialog>, pub toast: Option<(String, Instant)>, pub job: Option<(String, f32)>,
    pub view: Option<View>, pub alone: bool, pub full: bool, pub live: Live, pub thumbs: HashMap<PathBuf, Option<Rc<Image>>>, pub want: Vec<(PathBuf, i32, i32)>, pub thumb_w: i32,
    pub screens: Vec<(String, String)>, pub mics: Vec<(String, String)>, /// Programs with sound: file name, name.
    pub apps: Vec<(String, String)>, /// Can this Windows tell programs apart?
    pub single: bool, pub bars: Vec<Rect>, pub login: bool, pub open_with: bool, pub cs2: Option<bool>, pub phrase: bool, pub linked: bool, /// Waiting for a new key or button for this deed.
    pub bind: Option<(usize, bool)>, pub pad: u16,
    pub hits: Vec<(Rect, Act)>, pub tips: Vec<(Rect, String)>, pub mouse: (f32, f32), pub hover_since: Instant, pub grab: Grab, pub active: bool, pub maximised: bool, pub scroll: f32, pub total: f32, pub area: Rect, pub across: usize, pub row_h: f32, pub time: Rect, pub vol: Rect, pub video: Option<Rect>,
    pub caret: Option<(f32, bool)>, pub put: Option<(usize, usize)>, before: Vec<Piece>, seen: Instant, muted: bool,
}
impl App {
    pub fn new(set: Settings) -> App {
        App { set, out: vec![], page: Page::Library, filter: Filter::All, q: Edit::default(), focus: Focus::List, all: vec![], notes: Notes::default(), rows: vec![], sel: vec![], last: None, loaded: false, rename: None, menu: None, dialog: None, toast: None, job: None, view: None, alone: false, full: false, live: Live::default(), thumbs: HashMap::new(), want: vec![], thumb_w: 0, screens: vec![], mics: vec![], apps: vec![], single: true, bars: vec![], login: false, open_with: false, cs2: None, phrase: false, linked: false, bind: None, pad: 0,
            hits: vec![], tips: vec![], mouse: (-1.0, -1.0), hover_since: Instant::now(), grab: Grab::None, active: true, maximised: false, scroll: 0.0, total: 0.0, area: rect(0.0, 0.0, 0.0, 0.0), across: 1, row_h: 200.0, time: rect(0.0, 0.0, 1.0, 1.0), vol: rect(0.0, 0.0, 1.0, 1.0), video: None, caret: None, put: None, before: vec![], seen: Instant::now(), muted: false }
    }
    pub fn say(&mut self, s: impl Into<String>) { self.toast = Some((s.into(), Instant::now())) }
    pub fn shows(&self, i: &Item) -> bool { match &self.filter { Filter::All => true, Filter::Fav => i.fav, Filter::Rec => matches!(i.kind, Kind::Recording | Kind::Audio), Filter::Edit => i.kind == Kind::Edit, Filter::Shot => i.kind == Kind::Shot, Filter::Game(g) => i.game == *g, Filter::Tag(t) => i.tags.contains(t) } }
    pub fn build(&mut self) {
        self.rows = (0..self.all.len()).filter(|i| self.shows(&self.all[*i]) && matches(&self.all[*i], &self.q.text)).collect();
        let v = std::mem::take(&mut self.sel);
        self.sel = v.into_iter().filter(|p| self.rows.iter().any(|r| self.all[*r].path == *p)).collect();
    }
    /// Games or tags with how many clips they have, most first.
    pub fn groups(&self, tags: bool) -> Vec<(String, usize)> {
        let mut m: HashMap<&str, usize> = HashMap::new();
        for i in &self.all { if tags { for t in &i.tags { *m.entry(t).or_default() += 1 } } else if !i.game.is_empty() { *m.entry(&i.game).or_default() += 1 } }
        let mut v: Vec<(String, usize)> = m.into_iter().map(|(k, n)| (k.to_string(), n)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }
    pub fn msg(&mut self, m: Msg) {
        match m {
            Msg::Items(v, n) => { let known: Vec<(PathBuf, u64)> = self.all.iter().map(|i| (i.path.clone(), i.size)).collect(); self.thumbs.retain(|p, _| v.iter().any(|i| i.path == *p && known.contains(&(p.clone(), i.size)))); self.all = v; self.notes = n; self.loaded = true; self.build(); if let Some(o) = &mut self.view { o.item = self.all.iter().find(|i| i.path == o.path).cloned() } }
            Msg::Thumb(p, w, i) => if w == self.thumb_w { self.thumbs.insert(p, i.map(Rc::new)); },
            Msg::Progress(p) => if let Some(j) = &mut self.job { j.1 = p },
            Msg::Done(r, to, share) => { self.job = None; match r { Ok(()) if share => { self.out.push(Out::Files(vec![to])); self.say("Copied. Paste it anywhere with Ctrl+V") } Ok(()) => { self.say(format!("Saved as {}", to.file_stem().unwrap_or_default().to_string_lossy())); self.out.push(Out::Scan) } Err(e) => self.say(e) } }
            Msg::Say(s) => self.say(s),
            Msg::Step(s) => if let Some(j) = &mut self.job { j.0 = s },
            Msg::Linked(r) => { self.job = None; self.linked = crate::upload::linked(); match r { Ok(on) => self.say(if on { "Linked. The cloud on a clip uploads it" } else { "Unlinked" }), Err(e) => self.say(e) } }
            Msg::Online(r, p) => {
                self.job = None; self.linked = crate::upload::linked();
                match r {
                    Ok((l, open)) => {
                        if let Some(mut i) = self.all.iter().find(|i| i.path == p).cloned().or_else(|| self.view.as_ref().and_then(|v| v.item.clone()).filter(|i| i.path == p)) { i.link = Some(l.clone()); self.note(&i) }
                        self.say(if open { format!("Link copied: {l}") } else { format!("Uploaded, but YouTube made it private. Change that in YouTube Studio: {l}") });
                        self.out.push(Out::Text(l));
                    }
                    Err(e) => self.say(e),
                }
            }
            Msg::Take(t) => {
                let Some(Dialog::Learn { takes, busy, note }) = &mut self.dialog else { return };
                *busy = false;
                match t { Some(t) => { takes.push(t); *note = String::new() } None => *note = "That was too short or too quiet. Try again".into() }
                if takes.len() < 3 { return }
                match crate::voice::Phrase::new(takes) {
                    Ok(p) => { let ok = p.save().is_ok(); self.dialog = None; self.phrase |= ok; if ok { if self.set.triggers[2] == 0 { self.set.triggers[2] = 2 } self.out.push(Out::Save); self.say("Saved. Say it whenever you want a clip") } else { self.say("It could not be saved") } }
                    Err(i) => { takes.remove(i); *note = "One of them sounded different. Say it once more".into() }
                }
            }
        }
    }

    // ---- the open file ----

    pub fn open(&mut self, p: &Path) {
        if self.view.is_some() { self.out.push(Out::Shut) }
        let item = self.all.iter().find(|i| i.path == p).cloned().or_else(|| library::item(p, &self.notes));
        let pic = library::picture(p);
        let picture = pic.then(|| crate::shot::load(p, 4096).ok().map(Rc::new)).flatten();
        let error = (pic && picture.is_none()).then(|| "Windows can't read this picture".to_string());
        let names = if pic { vec![] } else { crate::mp4::read(p, false).map(|i| i.tracks.into_iter().filter(|t| !t.head.video).map(|t| t.head.name).collect()).unwrap_or_default() };
        self.view = Some(View { path: p.into(), item, picture, secs: 0.0, at: 0.0, playing: !pic, rate: 4, size: (0, 0), names, tracks: 0, track: 0, pc: true, mic: true, pieces: vec![], undo: vec![], exact: None, error, ready: false });
        self.page = Page::Player; self.menu = None; self.rename = None; self.focus = Focus::List;
        if !pic { self.out.push(Out::Open(p.into())) }
    }
    /// The file is known now.
    pub fn opened(&mut self, secs: f64, size: (u32, u32), tracks: usize) {
        let v = self.set.volume as f64 / 100.0;
        let Some(o) = &mut self.view else { return };
        (o.secs, o.size, o.tracks, o.ready) = (secs, size, tracks, true);
        if o.pieces.is_empty() && secs > 0.0 { o.pieces = vec![Piece { a: 0.0, b: secs, keep: true }] }
        let l = o.listen();
        self.out.extend([Out::Volume(v), Out::Listen(l), Out::Play(true)]);
    }
    /// The player's clock moved on.
    pub fn tick(&mut self, at: f64, playing: bool) {
        let Some(o) = &mut self.view else { return };
        o.playing = playing;
        if matches!(self.grab, Grab::Seek(_)) { return }
        o.at = at;
        if !playing || !o.edited() { return }
        if let Some(p) = o.pieces.iter().find(|p| !p.keep && at >= p.a - 0.004 && at < p.b - 0.02) {
            match o.pieces.iter().find(|n| n.keep && n.a >= p.b - 0.002) { Some(n) => { let t = n.a; o.at = t; self.out.push(Out::Seek(t, true)) } None => { o.playing = false; self.out.push(Out::Play(false)) } }
        }
    }
    fn seek(&mut self, t: f64, exact: bool) { if let Some(o) = &mut self.view { o.at = t.clamp(0.0, (o.secs - 0.01).max(0.0)); let t = o.at; self.out.push(Out::Seek(t, exact)) } }
    fn shape(&mut self, f: impl FnOnce(&mut Vec<Piece>)) {
        let Some(o) = &mut self.view else { return };
        if o.pieces.is_empty() { return }
        let old = o.pieces.clone();
        f(&mut o.pieces);
        if kept(&o.pieces).is_empty() { o.pieces = old; return self.say("Something has to stay") }
        if o.pieces != old { o.undo.push(old) }
    }
    fn close_view(&mut self) {
        if self.view.take().is_some() { self.out.push(Out::Shut) }
        if self.full { self.full = false; self.out.push(Out::Full(false)) }
        if self.alone { self.out.push(Out::Close) } else { self.page = Page::Library }
    }
    fn export(&mut self, max: Option<u32>) {
        if self.job.is_some() { return self.say("One at a time. The last one isn't finished") }
        let open = self.page == Page::Player;
        let Some(item) = self.targets().first().cloned().or_else(|| self.view.as_ref().and_then(|v| v.item.clone())) else { return };
        if item.kind == Kind::Shot { self.out.push(Out::Files(vec![item.path])); return self.say("Copied. Paste it anywhere with Ctrl+V") }
        let v = self.view.as_ref().filter(|_| open);
        let plain = v.is_none_or(|v| !v.edited() && v.sound() == Sound::All);
        if let Some(m) = max { if plain && item.size <= (m as u64) << 20 { self.out.push(Out::Files(vec![item.path])); return self.say(format!("It is smaller than {m} MB already. Copied")) } }
        let secs = v.map_or(item.secs, |v| v.secs);
        let keep = v.filter(|v| v.edited()).map(|v| kept(&v.pieces)).unwrap_or(vec![(0.0, secs)]);
        let ext = if item.kind == Kind::Audio || v.is_some_and(|v| v.size.0 == 0) || library::sound(&item.path) { "m4a" } else { "mp4" };
        let to = if let Some(m) = max { crate::engine::free(&settings_shared(), &format!("{} {m} MB", item.name), ext) } else { let dir = library::folder(&self.set); let dir = if item.path.starts_with(&dir) { item.path.parent().map(Path::to_path_buf).unwrap_or(dir) } else { dir }; crate::engine::free(&dir, &format!("{} (edit)", item.name), ext) };
        let j = Job { from: item.path.clone(), to, keep, sound: v.map_or(Sound::All, |v| v.sound()), max: max.map(|m| ((m as u64) << 20) - 1024), exact: v.is_some_and(|v| v.cut_exact()), game: item.game.clone(), marks: item.marks.clone() };
        let what = max.map_or("Saving the edit".to_string(), |m| format!("Making it fit {m} MB"));
        self.job = Some((what, 0.0));
        self.out.push(Out::Job(j, max.is_some()));
    }

    /// `again`: also when it is online already.
    fn upload(&mut self, i: Option<Item>, again: bool) {
        let Some(i) = i else { return };
        if let (Some(l), false) = (&i.link, again) { let l = l.clone(); self.say(format!("Link copied: {l}")); return self.out.push(Out::Text(l)) }
        if self.job.is_some() { return self.say("One at a time. The last one isn't finished") }
        if self.page == Page::Player && self.view.as_ref().is_some_and(|v| v.edited()) { return self.say("Save your cut first, then upload the new file") }
        self.job = Some(("Connecting to YouTube".into(), 0.0));
        self.out.push(Out::Upload(i.path, i.name));
    }

    // ---- library ----

    pub fn targets(&self) -> Vec<Item> {
        if self.page == Page::Player { return self.view.as_ref().and_then(|v| v.item.clone()).into_iter().collect() }
        self.rows.iter().map(|r| &self.all[*r]).filter(|i| self.sel.contains(&i.path)).cloned().collect()
    }
    fn note(&mut self, i: &Item) { if !library::note(i, &mut self.notes) { self.say("That could not be saved") } if let Some(x) = self.all.iter_mut().find(|x| x.path == i.path) { *x = i.clone() } if let Some(v) = self.view.as_mut().filter(|v| v.path == i.path) { v.item = Some(i.clone()) } }
    fn finish_rename(&mut self) {
        let Some((p, e)) = self.rename.take() else { return };
        self.focus = Focus::List;
        let Some(i) = self.all.iter().find(|i| i.path == p).cloned() else { return };
        if e.text.trim() == i.name { return }
        match library::rename(&i, &e.text, &mut self.notes) {
            Ok(n) => { if let Some(t) = self.thumbs.remove(&p) { self.thumbs.insert(n.clone(), t); } if let Some(x) = self.all.iter_mut().find(|x| x.path == p) { x.name = n.file_stem().unwrap_or_default().to_string_lossy().into_owned(); x.path = n.clone() } self.sel = vec![n.clone()]; self.last = Some(n); self.build() }
            Err(e) => self.say(e),
        }
    }
    pub fn menu_for(&mut self, x: f32, y: f32) {
        let t = self.targets();
        let Some(f) = t.first() else { return };
        let (one, vid) = (t.len() == 1, f.kind != Kind::Shot);
        let e = |label: &str, cmd: Cmd, on: bool| Entry { label: label.into(), act: Act::Do(cmd), on, check: None };
        let mut v = vec![e("Open", Cmd::Open, one), e(if one { "Copy file" } else { "Copy files" }, Cmd::Copy, true)];
        if vid { v.extend([e("Copy, at most 10 MB", Cmd::Shrink(10), one), e("Copy, at most 25 MB", Cmd::Shrink(25), one)]) }
        if online(f) { if f.link.is_some() { v.push(e("Copy YouTube link", Cmd::Cloud, one)) } v.push(e(if f.link.is_some() { "Upload to YouTube again" } else { "Upload to YouTube" }, Cmd::Upload, one)) }
        v.extend([e(if f.fav { "Not a favourite any more" } else { "Favourite" }, Cmd::Star, true), e("Tags...", Cmd::Tags, true), e("Rename", Cmd::Rename, one), e("Show in folder", Cmd::Show, one), e("Delete", Cmd::Delete, true)]);
        self.menu = Some(Menu { x, y, items: v, at: None });
    }
    fn more(&mut self, tags: bool) {
        let items = self.groups(tags).into_iter().take(24).map(|(n, c)| { let f = if tags { Filter::Tag(n.clone()) } else { Filter::Game(n.clone()) }; Entry { label: format!("{n}  ({c})"), check: Some(self.filter == f), act: Act::Show(f), on: true } }).collect();
        self.menu = Some(Menu { x: self.mouse.0, y: self.mouse.1, items, at: None });
    }
    pub fn cmd(&mut self, c: Cmd) {
        let t = self.targets();
        let engine = |me: &mut App, n: usize| if me.live.run { me.out.push(Out::Engine(n)) } else { me.say("The tray part isn't running. Open GeilerClip again") };
        match c {
            Cmd::Open => if let Some(i) = t.first() { let p = i.path.clone(); self.open(&p) },
            Cmd::Rename => if let Some(i) = t.first().filter(|_| self.page == Page::Library) { let mut e = Edit::new(&i.name); e.mark = 0; self.rename = Some((i.path.clone(), e)); self.focus = Focus::Rename },
            Cmd::Star => { let on = !t.first().is_some_and(|i| i.fav); for mut i in t { i.fav = on; self.note(&i) } if self.page == Page::Library && self.filter == Filter::Fav { self.build() } }
            Cmd::Tags => if let Some(i) = t.first() { let mut s = i.tags.join(", "); if !s.is_empty() { s += ", " } self.dialog = Some(Dialog::Tags(Edit::new(&s))) },
            Cmd::Copy => if !t.is_empty() { let n = t.len(); self.out.push(Out::Files(t.into_iter().map(|i| i.path).collect())); self.say(if n == 1 { "Copied. Paste it anywhere with Ctrl+V".into() } else { format!("{n} files copied") }) } else if let Some(v) = &self.view { self.out.push(Out::Files(vec![v.path.clone()])) },
            Cmd::Shrink(m) => self.export(Some(m)),
            Cmd::Save => if self.view.as_ref().is_some_and(|v| v.edited() || v.sound() != Sound::All) { self.export(None) } else { self.say("Nothing has been changed yet") },
            Cmd::Show => if let Some(p) = t.first().map(|i| i.path.clone()).or(self.view.as_ref().map(|v| v.path.clone())) { self.out.push(Out::Reveal(p)) },
            Cmd::Delete => if !t.is_empty() {
                let odd = t.len() > 1 || t.iter().any(|i| i.fav);
                if !odd { return self.cmd(Cmd::Recycle) }
                let title = if t.len() > 1 { format!("Delete {} files?", t.len()) } else { "Delete a favourite?".into() };
                self.dialog = Some(Dialog::Sure { title, text: "They go to the Recycle Bin, from where Windows can bring them back.".into(), yes: "Delete", cmd: Cmd::Recycle })
            },
            Cmd::Recycle => { let v: Vec<PathBuf> = t.into_iter().map(|i| i.path).collect(); if v.is_empty() { return } if self.page == Page::Player { self.close_view() } self.out.push(Out::Recycle(v)) }
            Cmd::Play => if let Some(o) = &mut self.view {
                if o.picture.is_some() || !o.ready { return }
                let on = !o.playing;
                if on { if let (Some(f), Some(l)) = (kept(&o.pieces).first().copied(), kept(&o.pieces).last().copied()) { if o.at >= l.1 - 0.05 { self.seek(f.0, true) } } }
                if let Some(o) = &mut self.view { o.playing = on }
                self.out.push(Out::Play(on));
            },
            Cmd::Step(f) => if let Some(o) = self.view.as_mut().filter(|o| o.ready) { if o.playing { o.playing = false; self.out.push(Out::Play(false)) } self.out.push(Out::Step(f)) },
            Cmd::Jump(d) => if let Some(o) = self.view.as_ref().filter(|o| o.ready) { let t = o.at + d; self.seek(t, true) },
            Cmd::Rate(d) => if let Some(o) = &mut self.view { o.rate = if d == 0 { 4 } else { (o.rate as i32 + d).clamp(0, RATES.len() as i32 - 1) as usize }; let r = RATES[o.rate]; self.out.push(Out::Rate(r)) },
            Cmd::Start => if let Some(t) = self.view.as_ref().map(|o| o.at) { self.shape(|v| mark(v, 0.0, t, false)) },
            Cmd::End => if let Some((t, e)) = self.view.as_ref().map(|o| (o.at, o.secs)) { self.shape(|v| mark(v, t, e, false)) },
            Cmd::Split => if let Some(t) = self.view.as_ref().map(|o| o.at) { self.shape(|v| split(v, t)) },
            Cmd::Drop => if let Some(t) = self.view.as_ref().map(|o| o.at) { self.shape(|v| if let Some(p) = v.iter().find(|p| t >= p.a - 0.001 && t < p.b).copied() { if let Some(q) = v.iter_mut().find(|q| q.a == p.a) { q.keep = !p.keep } }) },
            Cmd::Undo => if let Some(o) = &mut self.view { if let Some(p) = o.undo.pop() { o.pieces = p } },
            Cmd::Exact => if let Some(o) = &mut self.view { o.exact = Some(!o.cut_exact()) },
            Cmd::Pc | Cmd::Mic | Cmd::Track => if let Some(o) = &mut self.view { match c { Cmd::Pc => o.pc = !o.pc, Cmd::Mic => o.mic = !o.mic, _ => o.track = (o.track + 1) % o.tracks.max(1) } let l = o.listen(); self.out.push(Out::Listen(l)) },
            Cmd::Mute => { self.muted = !self.muted; let v = if self.muted { 0.0 } else { self.set.volume as f64 / 100.0 }; self.out.push(Out::Volume(v)) }
            Cmd::Full => if self.view.is_some() { self.full = !self.full; self.out.push(Out::Full(self.full)) },
            Cmd::Back => if self.full { self.cmd(Cmd::Full) } else { self.close_view() },
            Cmd::Next(d) => {
                let Some(cur) = self.view.as_ref().map(|v| v.path.clone()) else { return };
                let v: Vec<PathBuf> = if self.alone { let mut v: Vec<PathBuf> = cur.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| library::picture(p) || library::video(p)).collect(); v.sort_by_key(|p| p.to_string_lossy().to_lowercase()); v } else { self.rows.iter().map(|r| self.all[*r].path.clone()).collect() };
                if let Some(p) = v.iter().position(|p| *p == cur).and_then(|i| v.get((i as i32 + d) as usize)) { let p = p.clone(); if !self.alone { self.sel = vec![p.clone()] } self.open(&p) }
            }
            Cmd::Clip => engine(self, 0), Cmd::Record => engine(self, 1), Cmd::Shot => engine(self, 2), Cmd::Buffer => engine(self, engine::BUFFER),
            Cmd::Folder => self.out.push(Out::Folder), Cmd::Login => self.out.push(Out::Login(!self.login)), Cmd::OpenWith => self.out.push(Out::OpenWith(!self.open_with)), Cmd::Cs2 => self.out.push(Out::Cs2),
            Cmd::Learn => self.dialog = Some(Dialog::Learn { takes: vec![], busy: false, note: String::new() }),
            Cmd::Take => if let Some(Dialog::Learn { busy, .. }) = &mut self.dialog { if !*busy { *busy = true; self.out.push(Out::Take) } },
            Cmd::NoKey(i) => { self.set.keys[i] = None; self.out.push(Out::Save) } Cmd::NoPad(i) => { self.set.pads[i] = 0; self.out.push(Out::Save) }
            Cmd::Cloud | Cmd::Upload => self.upload(t.into_iter().next().filter(online), c == Cmd::Upload),
            Cmd::Link => if self.job.is_none() { self.job = Some((if self.linked { "Unlinking" } else { "Sign in with your browser" }.into(), 0.0)); self.out.push(Out::Link(!self.linked)) } else { self.say("One at a time. The last one isn't finished") },
            Cmd::CancelJob => self.out.push(Out::Stop),
        }
    }
    fn option(&mut self, o: Opt) {
        let s = &mut self.set;
        match o {
            Opt::Theme(i) => s.theme = i, Opt::Accent(i) => s.accent = i, Opt::Zoom(0) => s.zoom = 100, Opt::Zoom(d) => s.zoom = (s.zoom as i32 + d).clamp(70, 200) as u32,
            Opt::Display(d) => s.display = d, Opt::Height(h) => s.height = h, Opt::Fps(f) => s.fps = f, Opt::Quality(q) => s.quality = q, Opt::Before(b) => s.before = b, Opt::After(a) => s.after = a,
            Opt::Video(v) => { s.video = v; if !v && !s.pc && !s.mic { s.pc = true } }
            Opt::Mic(m) => s.mic_id = m, Opt::Days(d) => s.days = d, Opt::Webp(w) => s.webp = w, Opt::Trigger(i, r) => { s.triggers[i] = r; if i == 2 && r > 0 && !self.phrase { self.cmd(Cmd::Learn) } if i < 2 && r > 0 && self.cs2 == Some(false) { self.cmd(Cmd::Cs2) } }
            Opt::App(a) => s.app(&a, "", 100),
            Opt::Buffer => s.buffer = !s.buffer, Opt::Sound => s.sound = !s.sound,
            Opt::Pc => { s.pc = !s.pc; if !s.video && !s.pc { s.mic = true } } Opt::MicOn => { s.mic = !s.mic; if !s.video && !s.mic { s.pc = true } }
        }
        self.out.push(Out::Save);
    }
    pub fn go(&mut self, f: Filter) { self.finish_rename(); if self.page == Page::Player { self.close_view() } self.page = Page::Library; self.filter = f; self.scroll = 0.0; self.stop_bind(); self.build() }
    fn stop_bind(&mut self) { if let Some((_, pad)) = self.bind.take() { if pad { self.out.push(Out::Pads(false)) } self.out.push(Out::Engine(engine::RELOAD)) } }
    /// The controller's buttons while waiting for some. The combination counts once it is let go.
    pub fn pads(&mut self, b: u16) { let Some((i, true)) = self.bind else { return }; if b != 0 { self.pad |= b } else if self.pad != 0 { self.set.pads[i] = std::mem::take(&mut self.pad); self.out.push(Out::Save); self.stop_bind() } }
    pub fn act(&mut self, a: Act) {
        match a {
            Act::None | Act::Field | Act::Bar | Act::Item(_) | Act::Seek | Act::Start | Act::End | Act::Volume | Act::App(_) | Act::Min | Act::Close => {}
            Act::Max => self.out.push(Out::Max),
            Act::Show(f) => self.go(f), Act::More(t) => self.more(t),
            Act::Settings => { self.finish_rename(); if self.page == Page::Player { self.close_view() } self.page = Page::Settings; self.scroll = 0.0; self.out.push(Out::Devices) }
            Act::Search => { if self.page != Page::Library { let f = self.filter.clone(); self.go(f) } self.focus = Focus::Search }
            Act::ClearSearch => { self.q = Edit::default(); self.build() }
            Act::Cloud(i) => { let x = self.rows.get(i).map(|r| self.all[*r].clone()); self.upload(x, false) }
            Act::Star(i) => if let Some(mut x) = self.rows.get(i).map(|r| self.all[*r].clone()) { x.fav = !x.fav; self.note(&x); if self.filter == Filter::Fav { self.build() } },
            Act::Do(c) => self.cmd(c), Act::Set(o) => self.option(o),
            Act::Pick(i) => if let Some(m) = self.menu.take() { if let Some(e) = m.items.into_iter().nth(i).filter(|e| e.on) { self.act(e.act) } },
            Act::Key(i) => { self.stop_bind(); self.bind = Some((i, false)); self.out.push(Out::Engine(engine::HUSH)) }
            Act::Pad(i) => { self.stop_bind(); self.pad = 0; self.bind = Some((i, true)); self.out.push(Out::Engine(engine::HUSH)); self.out.push(Out::Pads(true)) }
            Act::Ok => match self.dialog.take() {
                Some(Dialog::Sure { cmd, .. }) => self.cmd(cmd),
                Some(Dialog::Tags(e)) => { let mut v: Vec<String> = vec![]; for t in e.text.split(',').map(str::trim).filter(|t| !t.is_empty()) { if !v.iter().any(|x| x.eq_ignore_ascii_case(t)) { v.push(t.to_string()) } } for mut i in self.targets() { i.tags = v.clone(); self.note(&i) } self.build() }
                Some(d) => { self.dialog = Some(d); self.cmd(Cmd::Take) }
                None => {}
            },
            Act::Cancel => self.dialog = None,
        }
    }

    // ---- input ----

    pub fn field(&mut self) -> Option<&mut Edit> { match (&mut self.dialog, self.focus) { (Some(Dialog::Tags(e)), _) => Some(e), (Some(_), _) => None, (None, Focus::Search) => Some(&mut self.q), (None, Focus::Rename) => self.rename.as_mut().map(|r| &mut r.1), _ => None } }
    fn typed(&mut self) { if self.dialog.is_none() && self.focus == Focus::Search { self.scroll = 0.0; self.build() } }
    pub fn hit(&self, x: f32, y: f32) -> Act { self.hits.iter().rev().find(|h| h.0.has(x, y)).map_or(Act::None, |h| h.1.clone()) }
    fn time_at(&self, x: f32) -> f64 { let s = self.view.as_ref().map_or(0.0, |v| v.secs); ((x - self.time.x) / self.time.w).clamp(0.0, 1.0) as f64 * s }
    /// Programs to show: those with sound now and those with a volume of their own.
    pub fn volumes(&self) -> Vec<(String, String)> {
        let mut v = self.apps.clone();
        v.extend(self.set.apps.iter().filter(|a| !self.apps.iter().any(|x| x.0 == a.0)).map(|a| (a.0.clone(), a.1.clone())));
        v
    }
    fn drag(&mut self, x: f32, y: f32) {
        let t = self.time_at(x);
        match self.grab {
            Grab::None => {}
            Grab::Bar(d) => { let n = self.total; self.scroll = (y - d - self.area.y) / self.area.h * n; self.wheel(0.0) }
            // Every picture on the way would be too many; the exact one comes on letting go.
            Grab::Seek(_) => { if let Some(o) = &mut self.view { o.at = t } if self.seen.elapsed().as_millis() > 45 { self.seen = Instant::now(); self.seek(t, false) } }
            Grab::Start | Grab::End => {
                let start = self.grab == Grab::Start;
                let mut v = self.before.clone();
                let (Some(f), Some(l)) = (kept(&v).first().copied(), kept(&v).last().copied()) else { return };
                if start { let t = t.min(f.1 - 0.05); if t > f.0 { mark(&mut v, 0.0, t, false) } else { mark(&mut v, t, f.0, true) } } else { let t = t.max(l.0 + 0.05); let e = self.view.as_ref().map_or(0.0, |v| v.secs); if t < l.1 { mark(&mut v, t, e, false) } else { mark(&mut v, l.1, t, true) } }
                if let Some(o) = &mut self.view { o.pieces = v; o.at = t }
                if self.seen.elapsed().as_millis() > 45 { self.seen = Instant::now(); self.seek(t, false) }
            }
            Grab::App(i) => if let (Some(b), Some((a, n))) = (self.bars.get(i), self.volumes().get(i)) {
                // Steps of 5, which also makes 100 easy to hit.
                let p = ((x - b.x) / b.w).clamp(0.0, 1.0) * 40.0;
                self.set.app(a, n, p.round() as u32 * 5)
            },
            Grab::Volume => { self.muted = false; self.set.volume = (((x - self.vol.x) / self.vol.w).clamp(0.0, 1.0) * 100.0).round() as u32; self.out.push(Out::Volume(self.set.volume as f64 / 100.0)) }
        }
    }
    pub fn moved(&mut self, x: f32, y: f32) { self.mouse = (x, y); self.hover_since = Instant::now(); if self.grab != Grab::None { self.drag(x, y) } }
    pub fn down(&mut self, x: f32, y: f32, shift: bool, ctrl: bool, double: bool) {
        self.mouse = (x, y);
        let a = self.hit(x, y);
        if self.menu.is_some() && !matches!(a, Act::Pick(_)) { self.menu = None; return }
        if !matches!(a, Act::Key(_) | Act::Pad(_)) { self.stop_bind() }
        if self.dialog.is_none() && a != Act::Field { if self.rename.is_some() { self.finish_rename() } if a != Act::Search { self.focus = Focus::List } }
        match a {
            Act::Field | Act::Search => { if a == Act::Search { self.act(Act::Search) } if double { if let Some(f) = self.field() { f.mark = 0; f.pos = f.text.len() } } else { self.caret = Some((x, shift)) } }
            Act::Item(i) => {
                let Some(p) = self.rows.get(i).map(|r| self.all[*r].path.clone()) else { return };
                if double { self.sel = vec![p.clone()]; return self.open(&p) }
                if ctrl { if self.sel.contains(&p) { self.sel.retain(|x| *x != p) } else { self.sel.push(p.clone()) } }
                else if let (true, Some(l)) = (shift, self.last.as_ref().and_then(|l| self.rows.iter().position(|r| self.all[*r].path == *l))) { self.sel = self.rows[i.min(l)..=i.max(l)].iter().map(|r| self.all[*r].path.clone()).collect(); return }
                else { self.sel = vec![p.clone()] }
                self.last = Some(p);
            }
            Act::Bar => { let n = self.total; let h = (self.area.h * self.area.h / n).max(28.0); let top = self.area.y + self.scroll / n * self.area.h; self.grab = Grab::Bar(if y >= top && y < top + h { y - top } else { h / 2.0 }); self.drag(x, y) }
            Act::Seek => { let on = self.view.as_ref().is_some_and(|v| v.playing); if on { self.out.push(Out::Play(false)) } self.grab = Grab::Seek(on); self.drag(x, y) }
            Act::Start | Act::End => { if let Some(o) = &mut self.view { self.before = o.pieces.clone(); if o.playing { o.playing = false; self.out.push(Out::Play(false)) } } self.grab = if a == Act::Start { Grab::Start } else { Grab::End } }
            Act::Volume => { self.grab = Grab::Volume; self.drag(x, y) }
            // All rows stay while dragging, also one that is back at 100%.
            Act::App(i) => { self.apps = self.volumes(); self.grab = Grab::App(i); self.drag(x, y) }
            Act::None if self.dialog.is_none() && self.page == Page::Library && self.area.has(x, y) && !ctrl => self.sel.clear(),
            Act::None if self.page == Page::Player && self.video.is_some_and(|v| v.has(x, y)) || self.page == Page::Player && self.view.as_ref().is_some_and(|v| v.picture.is_some()) && y > 48.0 => if double { self.cmd(Cmd::Full) } else { self.cmd(Cmd::Play) },
            a => self.act(a),
        }
    }
    pub fn up_at(&mut self, x: f32, y: f32) {
        match self.grab {
            Grab::None => if self.menu.is_none() { match self.hit(x, y) { Act::Min => self.out.push(Out::Min), Act::Close => self.out.push(Out::Close), _ => {} } },
            Grab::Seek(on) => { let t = self.time_at(x); self.grab = Grab::None; self.seek(t, true); if on { self.out.push(Out::Play(true)) } }
            Grab::Start | Grab::End => { let t = self.view.as_ref().map_or(0.0, |v| { let k = kept(&v.pieces); if self.grab == Grab::Start { k.first().map_or(0.0, |k| k.0) } else { k.last().map_or(0.0, |k| k.1 - 0.02) } }); let old = std::mem::take(&mut self.before); if let Some(o) = &mut self.view { if o.pieces != old { o.undo.push(old) } } self.grab = Grab::None; self.seek(t, true) }
            Grab::Volume | Grab::App(_) => self.out.push(Out::Save),
            _ => {}
        }
        self.grab = Grab::None;
    }
    pub fn right(&mut self, x: f32, y: f32) {
        self.menu = None;
        if self.dialog.is_some() { return }
        if let Act::Item(i) | Act::Star(i) = self.hit(x, y) { let p = self.all[self.rows[i]].path.clone(); if !self.sel.contains(&p) { self.sel = vec![p.clone()]; self.last = Some(p) } self.menu_for(x, y) }
    }
    pub fn wheel(&mut self, d: f32) { self.scroll = (self.scroll + d).clamp(0.0, (self.total - self.area.h).max(0.0)) }
    pub fn louder(&mut self, d: i32) { self.muted = false; self.set.volume = (self.set.volume as i32 + d).clamp(0, 100) as u32; self.out.push(Out::Volume(self.set.volume as f64 / 100.0)) }
    pub fn paste(&mut self, s: &str) { if let Some(f) = self.field() { f.insert(s.trim()); self.typed() } }
    pub fn char(&mut self, c: char) {
        if c.is_control() || self.bind.is_some() { return }
        // Typing in the library searches, as in Explorer.
        if self.field().is_none() && self.dialog.is_none() && self.page == Page::Library && self.menu.is_none() && c != ' ' { self.focus = Focus::Search }
        if let Some(f) = self.field() { f.insert(c.encode_utf8(&mut [0; 4])); self.typed() }
    }
    fn walk(&mut self, d: i32, keep: bool) {
        if self.rows.is_empty() { return }
        let at = self.last.as_ref().and_then(|l| self.rows.iter().position(|r| self.all[*r].path == *l));
        let n = at.map_or(0, |a| (a as i32 + d).clamp(0, self.rows.len() as i32 - 1) as usize);
        let p = self.all[self.rows[n]].path.clone();
        if keep { if !self.sel.contains(&p) { self.sel.push(p.clone()) } } else { self.sel = vec![p.clone()] }
        self.last = Some(p);
        let y = (n / self.across.max(1)) as f32 * self.row_h;
        if y < self.scroll { self.scroll = y } else if y + self.row_h > self.scroll + self.area.h { self.scroll = y + self.row_h - self.area.h }
        self.wheel(0.0);
    }
    /// `true` if the key meant something.
    pub fn key(&mut self, k: Key) -> bool {
        if matches!(k.vk, 16..=18 | 91 | 92) { return false }
        if let Some((i, pad)) = self.bind {
            if k.vk == 27 || pad { self.stop_bind(); return true }
            for o in 0..4 { if o != i && self.set.keys[o] == Some(k) { self.set.keys[o] = None } }
            // Letters alone would be gone everywhere else in Windows.
            if !k.ctrl && !k.alt && matches!(k.vk, 8 | 9 | 13 | 32 | 48..=57 | 65..=90) { self.say("Add Ctrl or Alt, or that key can't be typed any more"); return true }
            self.set.keys[i] = Some(k); self.bind = None; self.out.push(Out::Save);
            return true;
        }
        if let Some(m) = &mut self.menu {
            let n = m.items.len();
            match k.vk { 27 => self.menu = None, 38 => m.at = Some(m.at.map_or(n - 1, |a| (a + n - 1) % n)), 40 => m.at = Some(m.at.map_or(0, |a| (a + 1) % n)), 13 => if let Some(a) = m.at { self.act(Act::Pick(a)) }, _ => {} }
            return true;
        }
        if self.dialog.is_some() { match k.vk { 27 => { self.dialog = None; return true } 13 => { self.act(Act::Ok); return true } _ => {} } }
        if let Some(f) = self.field() {
            match f.key(k) { Did::Nothing => {} Did::Moved => return true, Did::Changed => { self.typed(); return true } Did::Cut(s) => { self.out.push(Out::Text(s)); self.typed(); return true } Did::Copy(s) => { self.out.push(Out::Text(s)); return true } Did::Paste => return false }
            match (self.focus, k.vk) { _ if self.dialog.is_some() => return false, (Focus::Rename, 13) => { self.finish_rename(); return true } (Focus::Rename, 27) => { self.rename = None; self.focus = Focus::List; return true } (Focus::Rename, _) => return false, (_, 27) => { if self.q.text.is_empty() { self.focus = Focus::List } else { self.act(Act::ClearSearch) } return true } (_, 13 | 40) => { self.focus = Focus::List; self.last = None; self.walk(0, false); return true } _ => {} }
        }
        if self.dialog.is_some() { return false }
        let c = match (k.ctrl, k.shift, k.alt, k.vk) {
            (true, false, false, 70) => { self.act(Act::Search); if let Some(f) = self.field() { f.mark = 0; f.pos = f.text.len() } return true }
            (true, false, false, 188) => { self.act(Act::Settings); return true }
            (true, false, false, 187 | 107) => { self.option(Opt::Zoom(10)); return true } (true, false, false, 189 | 109) => { self.option(Opt::Zoom(-10)); return true } (true, false, false, 48) => { self.option(Opt::Zoom(0)); return true }
            (true, false, false, 67) => Cmd::Copy, (true, false, false, 84) => Cmd::Tags, (true, false, false, 68) => Cmd::Star, (false, false, false, 46) if self.page == Page::Library => Cmd::Delete,
            _ => {
                if self.page == Page::Player { return self.player_key(k) }
                if self.page != Page::Library { if k.vk == 27 { let f = self.filter.clone(); self.go(f); return true } return false }
                let page = (self.area.h / self.row_h).floor().max(1.0) as i32 * self.across as i32;
                match k.vk { 27 if !self.q.text.is_empty() => self.act(Act::ClearSearch), 37 => self.walk(-1, k.shift), 39 => self.walk(1, k.shift), 38 => self.walk(-(self.across as i32), k.shift), 40 => self.walk(self.across as i32, k.shift), 36 => self.walk(-99999, false), 35 => self.walk(99999, false), 33 => self.walk(-page, false), 34 => self.walk(page, false), 13 | 32 => self.cmd(Cmd::Open), 113 => self.cmd(Cmd::Rename), 116 => self.out.push(Out::Scan), 27 => self.sel.clear(), 65 if k.ctrl => self.sel = self.rows.iter().map(|r| self.all[*r].path.clone()).collect(), _ => return false }
                return true;
            }
        };
        self.cmd(c);
        true
    }
    fn player_key(&mut self, k: Key) -> bool {
        let c = match (k.ctrl, k.vk) {
            (true, 83) => Cmd::Save, (true, 90) => Cmd::Undo, (true, _) => return false,
            (_, 32 | 75) => Cmd::Play, (_, 190) => Cmd::Step(true), (_, 188) => Cmd::Step(false), (_, 37) if self.view.as_ref().is_some_and(|v| v.picture.is_some()) => Cmd::Next(-1), (_, 39) if self.view.as_ref().is_some_and(|v| v.picture.is_some()) => Cmd::Next(1),
            (_, 37) => Cmd::Jump(if k.shift { -1.0 } else { -5.0 }), (_, 39) => Cmd::Jump(if k.shift { 1.0 } else { 5.0 }), (_, 36) => Cmd::Jump(-1e9), (_, 35) => Cmd::Jump(1e9),
            (_, 38) => { self.louder(5); return true } (_, 40) => { self.louder(-5); return true }
            (_, 187 | 107 | 221) => Cmd::Rate(1), (_, 189 | 109 | 219) => Cmd::Rate(-1), (_, 48) => Cmd::Rate(0), (_, 73) => Cmd::Start, (_, 79) => Cmd::End, (_, 83) => Cmd::Split, (_, 88) => Cmd::Drop, (_, 77) => Cmd::Mute, (_, 70 | 122) => Cmd::Full, (_, 27) => Cmd::Back, (_, 33) => Cmd::Next(-1), (_, 34) => Cmd::Next(1), (_, 46) => if self.view.as_ref().is_some_and(|v| v.edited() || v.pieces.len() > 1) { Cmd::Drop } else { Cmd::Delete },
            _ => return false,
        };
        self.cmd(c);
        true
    }
    pub fn muted(&self) -> bool { self.muted }
}
/// Shrunk copies wait here for the clipboard; old ones are removed.
pub fn settings_shared() -> PathBuf { crate::settings::folder().join("shared") }

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;
    fn app() -> App {
        let mut a = App::new(Settings::default());
        let it = |n: &str, k: Kind, g: &str| Item { path: format!("C:\\none\\{n}.mp4").into(), name: n.into(), kind: k, game: g.into(), secs: 10.0, size: 1 << 20, time: SystemTime::now(), fav: false, tags: vec![], link: None, marks: vec![] };
        a.msg(Msg::Items(vec![it("a", Kind::Clip, "CS"), it("b", Kind::Recording, "CS"), it("c", Kind::Shot, "Elden Ring")], Notes::default()));
        a
    }
    #[test]
    fn pieces() {
        let mut v = vec![Piece { a: 0.0, b: 10.0, keep: true }];
        mark(&mut v, 0.0, 2.0, false); mark(&mut v, 8.0, 10.0, false);
        assert_eq!(kept(&v), [(2.0, 8.0)]);
        split(&mut v, 4.0); split(&mut v, 5.0);
        assert_eq!((v.len(), kept(&v)), (5, vec![(2.0, 8.0)]));
        mark(&mut v, 4.0, 5.0, false);
        assert_eq!(kept(&v), [(2.0, 4.0), (5.0, 8.0)]);
        mark(&mut v, 1.0, 2.0, true);
        assert_eq!(kept(&v), [(1.0, 4.0), (5.0, 8.0)]);
        assert!(v[0].a == 0.0 && v.last().unwrap().b == 10.0 && v.windows(2).all(|w| w[0].b == w[1].a));
    }
    #[test]
    fn playing_skips_what_was_cut() {
        let mut a = app();
        a.open(Path::new("C:\\none\\a.mp4")); a.opened(10.0, (64, 48), 1); a.out.clear();
        a.view.as_mut().unwrap().at = 3.0; a.cmd(Cmd::Split); a.view.as_mut().unwrap().at = 6.0; a.cmd(Cmd::Split); a.view.as_mut().unwrap().at = 4.0; a.cmd(Cmd::Drop);
        a.tick(2.0, true); assert!(a.out.is_empty());
        a.tick(3.01, true); assert!(matches!(a.out[..], [Out::Seek(t, true)] if t == 6.0));
        a.out.clear(); a.cmd(Cmd::Save);
        assert!(matches!(&a.out[..], [Out::Job(j, false)] if j.keep == [(0.0, 3.0), (6.0, 10.0)] && j.exact && j.from != j.to));
        a.job = None; a.cmd(Cmd::Undo); a.cmd(Cmd::Undo); a.cmd(Cmd::Undo); assert!(!a.view.as_ref().unwrap().edited());
        // Nothing may be cut away completely.
        a.view.as_mut().unwrap().at = 5.0; a.cmd(Cmd::Drop); assert!(!a.view.as_ref().unwrap().edited());
    }
    #[test]
    fn uploads_once() {
        let mut a = app();
        let i = a.all[0].clone();
        a.upload(Some(i.clone()), false); assert!(matches!(&a.out[..], [Out::Upload(p, _)] if *p == i.path)); assert!(a.job.is_some());
        a.out.clear(); a.upload(Some(i.clone()), false); assert!(a.out.is_empty());
        a.msg(Msg::Step("x".into())); a.msg(Msg::Online(Err("no".into()), i.path.clone())); assert!(a.job.is_none() && a.all[0].link.is_none());
        // Once it is online, the cloud gives the link and uploads nothing.
        let on = Item { link: Some("https://youtu.be/1".into()), ..i };
        a.upload(Some(on.clone()), false); assert!(matches!(&a.out[..], [Out::Text(l)] if l.ends_with("/1")));
        a.out.clear(); a.upload(Some(on), true); assert!(matches!(a.out[..], [Out::Upload(..)]));
    }
    #[test]
    fn app_volumes() {
        let mut a = App::new(Settings::default());
        a.set.app("old", "Old", 50); a.set.app("chat", "Chat", 30);
        a.apps = vec![("game".into(), "Game".into())];
        a.bars = (0..3).map(|i| rect(100.0, i as f32 * 40.0, 200.0, 34.0)).collect();
        a.hits = (0..3).map(|i| (a.bars[i], Act::App(i))).collect();
        // Over 100% and on to 0: always the same program.
        a.down(200.0, 50.0, false, false, false); assert_eq!(a.set.volumes(), [("chat".to_string(), 30)]);
        a.moved(50.0, 50.0); a.out.clear(); a.up_at(50.0, 50.0);
        assert_eq!(a.set.volumes(), [("chat".to_string(), 30), ("old".to_string(), 0)]);
        assert!(matches!(a.out[..], [Out::Save]));
        a.act(Act::Set(Opt::App("chat".into()))); assert_eq!(a.set.apps.len(), 1);
    }
    #[test]
    fn filters_keys_and_typing() {
        let mut a = app();
        a.go(Filter::Game("CS".into())); assert_eq!(a.rows.len(), 2);
        a.go(Filter::Shot); assert_eq!(a.rows.len(), 1);
        a.go(Filter::All); for c in "elden".chars() { a.char(c) } assert_eq!(a.rows.len(), 1);
        a.key(Key::parse("Escape").unwrap()); a.key(Key::parse("Escape").unwrap()); assert_eq!((a.rows.len(), a.focus), (3, Focus::List));
        a.key(Key::parse("Right").unwrap()); a.key(Key::parse("Shift+Right").unwrap()); assert_eq!(a.targets().len(), 2);
        a.act(Act::Key(1)); a.key(Key::parse("F9").unwrap()); assert_eq!((a.set.keys[0], a.set.keys[1]), (None, Key::parse("F9")));
        a.act(Act::Key(0)); a.key(Key::parse("W").unwrap()); assert!(a.set.keys[0].is_none() && a.bind.is_some());
    }
}
