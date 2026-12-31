//! Draws the window and notes what can be clicked where. Sizes are logical pixels.
use crate::{app::*, edit::Edit, engine, gfx::*, library::{self, Item, Kind}, settings::{Settings, Theme, pad_name, ACCENTS, AFTER, BEFORE, DAYS, DEEDS, HEIGHTS, QUALITIES, REACTIONS, THEMES, TRIGGERS}};
use std::time::SystemTime;

const DARK: Color = 0xff14181f;
const RED: Color = 0xffe5484d;
/// Text colour that reads on `c`.
fn on(c: Color) -> Color { if luma(c) > 120 { DARK } else { 0xffffffff } }
pub fn bytes(n: f64) -> String {
    let (mut n, mut i) = (n, 0);
    while n >= 999.5 && i < 5 { n /= 1024.0; i += 1 }
    format!("{} {}", if i == 0 || n >= 99.95 { format!("{n:.0}") } else if n >= 9.995 { format!("{n:.1}") } else { format!("{n:.2}") }, ["B", "KB", "MB", "GB", "TB", "PB"][i])
}
/// 1:02 or 1:02:03
pub fn clock(s: f64) -> String { let s = s.max(0.0) as u64; if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) } }
fn fine(s: f64) -> String { format!("{}.{:02}", clock(s), ((s.max(0.0) * 100.0) as u64) % 100) }
fn when(t: SystemTime, now: SystemTime) -> String {
    let (a, n) = (library::local(t), library::local(now));
    let day = std::time::Duration::from_secs(86400);
    if a[..3] == n[..3] { format!("Today {:02}:{:02}", a[3], a[4]) } else if a[..3] == library::local(now - day)[..3] { format!("Yesterday {:02}:{:02}", a[3], a[4]) } else { format!("{:04}-{:02}-{:02}", a[0], a[1], a[2]) }
}
fn icon(f: &Filter) -> char { match f { Filter::All => '\u{E8B2}', Filter::Fav => '\u{E734}', Filter::Rec => '\u{E7C8}', Filter::Edit => '\u{E8C6}', Filter::Shot => '\u{E91B}', Filter::Game(_) => '\u{E7FC}', Filter::Tag(_) => '\u{E8EC}' } }
fn label(f: &Filter) -> &str { match f { Filter::All => "Clips", Filter::Fav => "Favourites", Filter::Rec => "Recordings", Filter::Edit => "Edits", Filter::Shot => "Screenshots", Filter::Game(s) | Filter::Tag(s) => s } }

impl App {
    fn hot(&self, r: Rect) -> bool { r.has(self.mouse.0, self.mouse.1) && self.grab == Grab::None }
    fn add(&mut self, r: Rect, a: Act) { self.hits.push((r, a)) }
    fn tip(&mut self, r: Rect, s: impl Into<String>) { self.tips.push((r, s.into())) }
    /// Button with a label; returns its width.
    fn button(&mut self, c: &mut Canvas, t: &Theme, x: f32, y: f32, h: f32, icon: char, s: &str, a: Act, strong: bool, enabled: bool) -> f32 {
        let w = c.measure(s, 13.5, Font::Text).ceil() + if icon == ' ' { 28.0 } else { 46.0 };
        let r = rect(x, y, w, h);
        let hot = enabled && self.hot(r);
        c.round(r, 8.0, if strong { if hot { mix(t.accent, 0xffffffff, 0.2) } else { t.accent } } else if hot { t.sel } else { t.card });
        let ink = if strong { on(t.accent) } else if enabled { t.text } else { alpha(t.dim, 110) };
        if icon != ' ' { c.icon(icon, rect(x + 10.0, y, 18.0, h), 13.0, ink) }
        c.text(s, rect(x + if icon == ' ' { 14.0 } else { 33.0 }, y, w, h), 13.5, Font::Text, ink);
        if enabled { self.add(r, a) }
        w
    }
    fn field_box(&mut self, c: &mut Canvas, t: &Theme, r: Rect, e: &Edit, size: f32, focused: bool, hint: &str, ink: Color) {
        let i = r;
        let mut e = e.clone();
        if focused { if let Some((x, keep)) = self.caret.take() {
            let w = |c: &Canvas, p: usize| c.measure(&e.text[..p], size, Font::Text);
            let at = x - i.x + (w(c, e.pos) - i.w + 4.0).max(0.0);
            // Between two letters, whichever edge is nearer.
            let ends: Vec<usize> = e.text.char_indices().map(|x| x.0).chain([e.text.len()]).collect();
            let k = ends.partition_point(|&p| w(c, p) < at);
            let k = if k == 0 { 0 } else if k >= ends.len() || at - w(c, ends[k - 1]) < w(c, ends[k]) - at { ends[k - 1] } else { ends[k] };
            let k = if k == *ends.iter().rev().nth(1).unwrap_or(&0) && at >= w(c, e.text.len()) { e.text.len() } else { k };
            e.pos = k;
            if !keep { e.mark = k }
            self.put = Some((e.pos, e.mark))
        } }
        if e.text.is_empty() { c.text(hint, rect(i.x + 1.0, i.y, i.w, i.h), size, Font::Text, t.dim); }
        let at = |c: &Canvas, p: usize| c.measure(&e.text[..p], size, Font::Text);
        let caret = at(c, e.pos);
        let shift = (caret - i.w + 4.0).max(0.0);
        c.clip(Some(i));
        if focused && e.pos != e.mark { let (a, b) = e.range(); let (a, b) = (at(c, a), at(c, b)); c.round(rect(i.x + a - shift, i.y + (i.h - size * 1.6) / 2.0, b - a, size * 1.6), 3.0, alpha(t.accent, 110)) }
        let w = c.measure(&e.text, size, Font::Text) + 8.0;
        c.text(&e.text, rect(i.x - shift, i.y, w.max(i.w), i.h), size, Font::Text, ink);
        if focused && self.active { c.fill(rect(i.x + caret - shift, i.y + (i.h - size * 1.5) / 2.0, 1.5, size * 1.5), t.accent) }
        c.clip(None);
        self.add(r, Act::Field);
    }

    /// Square button with only an icon.
    fn small(&mut self, c: &mut Canvas, t: &Theme, x: f32, y: f32, h: f32, icon: char, tip: &str, a: Act, lit: bool) -> f32 {
        let r = rect(x, y, h + 4.0, h);
        if self.hot(r) { c.round(r, 8.0, t.sel) } else if lit { c.round(r, 8.0, t.card) }
        c.icon(icon, r, 14.0, if lit { t.accent } else { t.text });
        self.add(r, a); self.tip(r, tip);
        h + 4.0
    }
    pub fn draw(&mut self, c: &mut Canvas) {
        let t = self.set.colors();
        let (w, h) = c.size();
        self.hits.clear(); self.tips.clear(); self.want.clear(); self.video = None;
        c.clip(None);
        let mouse = self.mouse;
        // Whatever lies under a menu or dialog must not react.
        if self.menu.is_some() || self.dialog.is_some() { self.mouse = (-9.0, -9.0) }
        c.fill(rect(0.0, 0.0, w, h), t.bg);
        if self.page == Page::Player {
            if !self.full { self.title_bar(c, &t, w) }
            self.player(c, &t, w, h);
        } else {
            self.title_bar(c, &t, w);
            // A narrow window keeps the sidebar as a strip of icons.
            let side = if w < 860.0 { 54.0 } else { 186.0 };
            self.sidebar(c, &t, rect(0.0, 48.0, side, h - 48.0));
            let main = rect(side, 48.0, w - side, h - 48.0);
            c.round4(main, [12.0, 0.0, 0.0, 0.0], t.panel);
            if self.page == Page::Settings { self.settings_page(c, &t, main) } else { self.grid(c, &t, main) }
        }
        c.clip(None);
        self.mouse = mouse;
        if self.menu.is_some() || self.dialog.is_some() { self.hits.clear(); self.tips.clear(); self.video = None }
        if self.dialog.is_some() { self.draw_dialog(c, &t, w, h) }
        if self.menu.is_some() { self.draw_menu(c, &t, w, h) }
        self.draw_toast(c, &t, w, h);
        self.draw_tip(c, &t, w, h);
        self.caret = None;
        if let Some((p, m)) = self.put.take() { if let Some(f) = self.field() { (f.pos, f.mark) = (p, m) } }
    }

    fn title_bar(&mut self, c: &mut Canvas, t: &Theme, w: f32) {
        if self.page == Page::Player {
            let r = rect(8.0, 6.0, 36.0, 36.0);
            if !self.alone { if self.hot(r) { c.round(r, 8.0, t.hover) } c.icon('\u{E72B}', r, 13.0, t.text); self.add(r, Act::Do(Cmd::Back)); self.tip(r, "Back  Esc") } else { c.icon('\u{E8B2}', rect(16.0, 0.0, 22.0, 48.0), 16.0, t.accent) }
            let s = self.view.as_ref().map_or(String::new(), |v| v.path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
            let end = c.text(&s, rect(52.0, 0.0, w - 210.0, 48.0), 14.0, Font::Semi, t.text) + 60.0;
            if let Some(i) = self.view.as_ref().and_then(|v| v.item.clone()) {
                let r = rect(end, 8.0, 32.0, 32.0);
                if r.r() < w - 150.0 { if self.hot(r) { c.round(r, 8.0, t.hover) } c.icon(if i.fav { '\u{E735}' } else { '\u{E734}' }, r, 13.0, if i.fav { t.accent } else { t.dim }); self.add(r, Act::Do(Cmd::Star)); self.tip(r, "Favourite  Ctrl+D") }
                let r = rect(end + 34.0, 8.0, 32.0, 32.0);
                if r.r() < w - 150.0 && online(&i) { if self.hot(r) { c.round(r, 8.0, t.hover) } c.icon('\u{E753}', r, 14.0, if i.link.is_some() { t.accent } else { t.dim }); self.add(r, Act::Do(Cmd::Cloud)); self.tip(r, if i.link.is_some() { "Copy the YouTube link" } else { "Upload to YouTube, unlisted, and copy the link" }) }
            }
        } else {
            c.icon('\u{E8B2}', rect(16.0, 0.0, 22.0, 48.0), 16.0, t.accent);
            c.text("GeilerClip", rect(46.0, 0.0, 100.0, 48.0), 14.0, Font::Semi, t.text);
            let sw = (w * 0.36).clamp(180.0, 440.0);
            let s = rect(((w - sw) / 2.0).min(w - sw - 150.0).max(130.0), 8.0, sw, 32.0);
            let f = self.focus == Focus::Search && self.dialog.is_none();
            c.round(s, 8.0, t.panel);
            if f { c.ring(s, 8.0, 1.5, t.accent) }
            c.icon('\u{E721}', rect(s.x + 8.0, s.y, 22.0, s.h), 13.0, t.dim);
            let e = self.q.clone();
            let more = if e.text.is_empty() { 0.0 } else { 26.0 };
            self.field_box(c, t, rect(s.x + 36.0, s.y, s.w - 46.0 - more, s.h), &e, 13.5, f, "Search names, games, tags", t.text);
            self.hits.pop();
            self.add(s, Act::Search);
            if more > 0.0 { let r = rect(s.r() - 30.0, s.y + 3.0, 26.0, 26.0); if self.hot(r) { c.round(r, 6.0, t.hover) } c.icon('\u{E711}', r, 9.0, t.text); self.add(r, Act::ClearSearch); self.tip(r, "Clear search") }
        }
        for (i, (ch, a)) in [('\u{E921}', Act::Min), (if self.maximised { '\u{E923}' } else { '\u{E922}' }, Act::Max), ('\u{E8BB}', Act::Close)].into_iter().enumerate() {
            let r = rect(w - 138.0 + i as f32 * 46.0, 0.0, 46.0, 36.0);
            let hot = self.hot(r);
            if hot { c.fill(r, if i == 2 { 0xffd13438 } else { t.hover }) }
            c.icon(ch, r, 10.0, if hot && i == 2 { 0xffffffff } else if self.active { t.text } else { t.dim });
            self.add(r, a);
        }
    }

    fn side_item(&mut self, c: &mut Canvas, t: &Theme, q: Rect, ch: char, s: &str, n: Option<usize>, cur: bool, a: Act, tip: &str) {
        let rail = q.w < 60.0;
        if cur { c.round(q, 8.0, t.sel) } else if self.hot(q) { c.round(q, 8.0, t.hover) }
        c.icon(ch, rect(q.x + 8.0, q.y, 22.0, q.h), 15.0, if cur { t.accent } else { t.text });
        if !rail {
            c.text(s, rect(q.x + 40.0, q.y, q.w - 76.0, q.h), 13.5, if cur { Font::Semi } else { Font::Text }, t.text);
            if let Some(n) = n.filter(|n| *n > 0) { c.text_at(&n.to_string(), rect(q.x, q.y, q.w - 10.0, q.h), 12.0, Font::Text, t.dim, 1.0); }
        }
        self.add(q, a);
        if rail || !tip.is_empty() { self.tip(q, if tip.is_empty() { s } else { tip }) }
    }
    fn sidebar(&mut self, c: &mut Canvas, t: &Theme, r: Rect) {
        let rail = r.w < 100.0;
        let lib = self.page == Page::Library;
        let (x, w, step) = (r.x + 8.0, r.w - 16.0, 39.0);
        let count = |me: &App, f: &Filter| { let mut n = 0; for i in &me.all { let hit = match f { Filter::All => true, Filter::Fav => i.fav, Filter::Rec => matches!(i.kind, Kind::Recording | Kind::Audio), Filter::Edit => i.kind == Kind::Edit, _ => i.kind == Kind::Shot }; n += hit as usize } n };
        let mut y = r.y + 6.0;
        for f in [Filter::All, Filter::Fav, Filter::Rec, Filter::Edit, Filter::Shot] {
            let (n, cur) = (count(self, &f), lib && self.filter == f);
            self.side_item(c, t, rect(x, y, w, step - 3.0), icon(&f), label(&f), Some(n), cur, Act::Show(f.clone()), "");
            y += step;
        }
        // Settings and the buffer stay at the bottom; games and tags share what is between.
        let foot = r.b() - step - 5.0;
        self.side_item(c, t, rect(x, foot, w, step - 3.0), '\u{E713}', "Settings", None, self.page == Page::Settings, Act::Settings, "Settings  Ctrl+Comma");
        let s = rect(x, foot - 54.0, w, 48.0);
        let (st, l) = (self.live.state, self.live);
        let (ink, a, b) = if !l.run { (t.dim, "Not running".to_string(), "Open GeilerClip again".to_string()) } else if st >> 8 > 0 { (RED, "Stopped".into(), engine::FAILS[(st >> 8).min(4)].to_string()) } else if st & engine::LOST != 0 { (t.dim, "Waiting for the screen".into(), "Locked or being changed".into()) } else if st & engine::REC != 0 { (RED, format!("Recording {}", clock(l.rec as f64 / 1000.0)), if st & engine::ON != 0 { "Buffer runs too".into() } else { "Buffer is paused".into() }) } else if st & engine::ON != 0 { (0xff35c980, "Ready to clip".into(), format!("Last {} s are kept", (l.held / 1000).min(self.set.before as usize))) } else { (t.dim, "Paused".into(), "Click to start".into()) };
        if s.y > y {
            if self.hot(s) { c.round(s, 8.0, t.hover) }
            c.round(rect(s.x + 14.0, s.y + if rail { 19.0 } else { 11.0 }, 10.0, 10.0), 5.0, ink);
            if !rail { c.text(&a, rect(s.x + 40.0, s.y + 4.0, w - 46.0, 22.0), 13.5, Font::Semi, t.text); c.text(&b, rect(s.x + 40.0, s.y + 24.0, w - 46.0, 18.0), 12.0, Font::Text, t.dim); }
            self.add(s, Act::Do(Cmd::Buffer));
            self.tip(s, if st >> 8 > 0 { b } else if st & engine::ON != 0 { "Click to pause the replay buffer".into() } else { "Click to start the replay buffer".into() });
        }
        if rail { return }
        for tags in [false, true] {
            let v = self.groups(tags);
            let room = ((s.y - y - 34.0) / 33.0) as i32;
            if v.is_empty() || room < 1 { continue }
            y += 8.0;
            c.text(if tags { "Tags" } else { "Games" }, rect(x + 10.0, y, w - 20.0, 24.0), 12.0, Font::Semi, t.dim);
            y += 25.0;
            // Games leave some space for tags.
            let room = if tags || self.groups(true).is_empty() { room } else { (room - 3).max(1) } as usize;
            let show = if v.len() > room { room.saturating_sub(1) } else { v.len() };
            for (n, k) in v.iter().take(show) { let f = if tags { Filter::Tag(n.clone()) } else { Filter::Game(n.clone()) }; let cur = lib && self.filter == f; self.side_item(c, t, rect(x, y, w, 31.0), icon(&f), n, Some(*k), cur, Act::Show(f), ""); y += 33.0 }
            if v.len() > show { self.side_item(c, t, rect(x, y, w, 31.0), '\u{E712}', "More", None, false, Act::More(tags), ""); y += 33.0 }
        }
    }
    /// Title of a page.
    fn heading(&mut self, c: &mut Canvas, t: &Theme, r: Rect, s: &str, sub: &str) {
        let w = c.text(s, rect(r.x + 20.0, r.y + 8.0, r.w * 0.5, 40.0), 19.0, Font::Semi, t.text);
        c.text(sub, rect(r.x + 32.0 + w, r.y + 11.0, (r.w * 0.5 - w).max(0.0), 38.0), 13.0, Font::Text, t.dim);
    }

    // ---- library ----

    fn grid(&mut self, c: &mut Canvas, t: &Theme, r: Rect) {
        let bytes_ = self.rows.iter().map(|r| self.all[*r].size).sum::<u64>();
        let sub = if self.rows.is_empty() { String::new() } else { format!("{}, {}", self.rows.len(), bytes(bytes_ as f64)) };
        let head = label(&self.filter).to_string();
        self.heading(c, t, r, &head, &sub);
        let rec = self.live.state & engine::REC != 0;
        let b = [('\u{E722}', "Screenshot", Cmd::Shot, false, 2), (if rec { '\u{E71A}' } else { '\u{E7C8}' }, if rec { "Stop" } else { "Record" }, Cmd::Record, false, 1), ('\u{E8C6}', "Save clip", Cmd::Clip, true, 0)];
        let mut x = r.r() - 16.0;
        for (i, s, a, strong, k) in b.into_iter().rev() {
            let w = c.measure(s, 13.5, Font::Text).ceil() + 46.0;
            x -= w;
            let can = self.live.run && (k != 0 || self.live.state & (engine::ON | engine::REC) != 0);
            if x > r.x + 190.0 { self.button(c, t, x, r.y + 12.0, 32.0, i, s, Act::Do(a), strong && can, can); if let Some(q) = self.set.keys[k] { self.tip(rect(x, r.y + 12.0, w, 32.0), format!("{s}  {q}")) } }
            x -= 8.0;
        }
        let area = rect(r.x, r.y + 56.0, r.w, r.h - 56.0);
        self.area = area;
        let inner = area.w - 36.0;
        let across = ((inner + 12.0) / 242.0).floor().max(1.0);
        let cw = (inner - 12.0 * (across - 1.0)) / across;
        let th = (cw * 9.0 / 16.0).round();
        let rh = th + 66.0;
        (self.across, self.row_h) = (across as usize, rh);
        self.total = self.rows.len().div_ceil(across as usize) as f32 * rh + 8.0;
        self.wheel(0.0);
        if self.rows.is_empty() { self.empty(c, t, area); return }
        // Thumbnails are made in exactly the size they are shown in.
        let (pw, ph) = ((cw * c.scale).round() as i32, (th * c.scale).round() as i32);
        if self.thumb_w != pw { self.thumbs.clear(); self.thumb_w = pw }
        c.clip(Some(area));
        let now = SystemTime::now();
        let from = (self.scroll / rh) as usize * across as usize;
        let to = self.rows.len().min(from + ((area.h / rh) as usize + 2) * across as usize);
        if self.thumbs.len() > 60 { let near: Vec<_> = self.rows[from.saturating_sub(12)..self.rows.len().min(to + 12)].iter().map(|r| self.all[*r].path.clone()).collect(); self.thumbs.retain(|p, _| near.contains(p)) }
        for i in from..to {
            let it = self.all[self.rows[i]].clone();
            let q = rect(area.x + 16.0 + (i % across as usize) as f32 * (cw + 12.0), area.y + 2.0 + (i / across as usize) as f32 * rh - self.scroll, cw, rh - 12.0);
            self.card(c, t, q, th, i, &it, now, (pw, ph), area);
        }
        self.bar(c, t, area);
    }
    #[allow(clippy::too_many_arguments)]
    fn card(&mut self, c: &mut Canvas, t: &Theme, q: Rect, th: f32, i: usize, it: &Item, now: SystemTime, (pw, ph): (i32, i32), area: Rect) {
        let hot = self.hot(q) && area.has(self.mouse.0, self.mouse.1);
        let sel = self.sel.contains(&it.path);
        c.round(q, 11.0, if sel { t.sel } else if hot { t.hover } else { t.card });
        let p = rect(q.x, q.y, q.w, th);
        match self.thumbs.get(&it.path).cloned() {
            Some(Some(im)) => c.image(&im, p),
            x => { c.round4(p, [11.0, 11.0, 0.0, 0.0], t.bg); c.icon(match it.kind { Kind::Audio => '\u{E8D6}', Kind::Shot => '\u{E91B}', _ => '\u{E8B2}' }, p, 26.0, alpha(t.dim, 90)); if x.is_none() && it.kind != Kind::Audio { self.want.push((it.path.clone(), pw, ph)) } }
        }
        self.add(q.clip(&area), Act::Item(i));
        let plate = |c: &mut Canvas, r: Rect, s: &str| { c.round(r, 6.0, 0xb8000000); c.text_at(s, r, 12.0, Font::Semi, 0xffffffff, 0.5); };
        if it.secs > 0.0 { let s = clock(it.secs); let w = c.measure(&s, 12.0, Font::Semi).ceil() + 12.0; plate(c, rect(p.r() - w - 7.0, p.b() - 27.0, w, 20.0), &s) }
        if !matches!(it.kind, Kind::Clip | Kind::Shot | Kind::Video) { let s = it.kind.label(); let w = c.measure(s, 12.0, Font::Semi).ceil() + 12.0; plate(c, rect(p.x + 7.0, p.b() - 27.0, w, 20.0), s) }
        if hot || it.fav {
            let s = rect(p.r() - 37.0, p.y + 7.0, 30.0, 30.0);
            c.round(s, 8.0, 0xb8000000);
            c.icon(if it.fav { '\u{E735}' } else { '\u{E734}' }, s, 13.0, if it.fav || self.hot(s) { 0xffffc83d } else { 0xffffffff });
            self.add(s.clip(&area), Act::Star(i)); self.tip(s.clip(&area), "Favourite. Never cleaned up  Ctrl+D");
        }
        if (hot || it.link.is_some()) && online(it) {
            let s = rect(p.r() - 71.0, p.y + 7.0, 30.0, 30.0);
            c.round(s, 8.0, 0xb8000000);
            c.icon('\u{E753}', s, 14.0, if it.link.is_some() || self.hot(s) { t.accent } else { 0xffffffff });
            self.add(s.clip(&area), Act::Cloud(i)); self.tip(s.clip(&area), if it.link.is_some() { "Copy the YouTube link" } else { "Upload to YouTube, unlisted, and copy the link" });
        }
        let line = rect(q.x + 12.0, p.b() + 5.0, q.w - 24.0, 24.0);
        if let Some((_, e)) = self.rename.clone().filter(|r| r.0 == it.path) {
            c.round(rect(q.x + 5.0, line.y, q.w - 10.0, 24.0), 6.0, t.bg); c.ring(rect(q.x + 5.0, line.y, q.w - 10.0, 24.0), 6.0, 1.5, t.accent);
            self.field_box(c, t, line, &e, 13.5, true, "", t.text);
            c.clip(Some(area));
        } else { c.text(&it.name, line, 13.5, Font::Semi, t.text); if c.measure(&it.name, 13.5, Font::Semi) > line.w { self.tip(line.clip(&area), it.name.clone()) } }
        let mut s = format!("{}  \u{b7}  {}", when(it.time, now), bytes(it.size as f64));
        for g in &it.tags { s += "  #"; s += g }
        // What happened in it, by first letter of the event.
        for m in ["kill", "death", "voice", "hype", "laugh", "marker"] { let n = it.marks.iter().filter(|x| x.1 == m).count(); if n > 0 { s += &format!("  \u{b7}  {n} {m}{}", if n > 1 && matches!(m, "kill" | "death" | "marker" | "laugh") { "s" } else { "" }) } }
        c.text(&s, rect(line.x, line.b() - 1.0, line.w, 20.0), 12.0, Font::Text, t.dim);
        if sel { c.ring(q, 11.0, 2.0, t.accent) }
    }
    fn empty(&mut self, c: &mut Canvas, t: &Theme, r: Rect) {
        let key = self.set.keys[0].map_or("a key you choose in Settings".into(), |k| k.to_string());
        let (a, b) = if !self.loaded { ("Looking for your clips...", String::new()) } else if !self.q.text.trim().is_empty() { ("Nothing found", String::new()) } else { match self.filter { Filter::All => ("No clips yet", format!("Press {key} in a game or on the desktop to save the last {} seconds.", self.set.before)), Filter::Fav => ("No favourites yet", "The star on a clip puts it here and protects it from being cleaned up.".into()), Filter::Rec => ("No recordings yet", format!("{} starts and stops one. The replay buffer keeps running.", self.set.keys[1].map_or("Record".into(), |k| k.to_string()))), Filter::Edit => ("No edits yet", "Open a clip, cut it, save it. The original always stays.".into()), Filter::Shot => ("No screenshots yet", format!("{} takes one.", self.set.keys[2].map_or("Screenshot".into(), |k| k.to_string()))), _ => ("Nothing here", String::new()) } };
        c.icon(icon(&self.filter), rect(r.x, r.y + r.h * 0.28, r.w, 50.0), 34.0, alpha(t.dim, 130));
        c.text_at(a, rect(r.x + 20.0, r.y + r.h * 0.28 + 58.0, r.w - 40.0, 30.0), 16.0, Font::Semi, t.text, 0.5);
        c.text_at(&b, rect(r.x + 20.0, r.y + r.h * 0.28 + 86.0, r.w - 40.0, 26.0), 13.5, Font::Text, t.dim, 0.5);
    }
    fn bar(&mut self, c: &mut Canvas, t: &Theme, a: Rect) {
        let n = self.total;
        if n <= a.h { return }
        let h = (a.h * a.h / n).max(28.0);
        let y = a.y + self.scroll / n * a.h;
        let track = rect(a.r() - 14.0, a.y, 14.0, a.h);
        let hot = track.has(self.mouse.0, self.mouse.1) || matches!(self.grab, Grab::Bar(_));
        let w = if hot { 8.0 } else { 4.0 };
        c.round(rect(a.r() - 4.0 - w, y + 2.0, w, (h - 4.0).min(a.b() - y - 4.0)), w / 2.0, alpha(t.dim, if hot { 220 } else { 130 }));
        self.add(track, Act::Bar);
    }


    // ---- player and editor ----

    fn player(&mut self, c: &mut Canvas, t: &Theme, w: f32, h: f32) {
        let Some(v) = self.view.take() else { return };
        let top = if self.full { 0.0 } else { 48.0 };
        let pic = v.picture.is_some();
        let tall = if pic { 56.0 } else { 136.0 };
        // In full screen the controls come when the mouse is near them.
        let show = !self.full || self.mouse.1 > h - tall - 20.0 || matches!(self.grab, Grab::Seek(_) | Grab::Volume | Grab::Start | Grab::End);
        let foot = if show { tall } else { 0.0 };
        let stage = rect(0.0, top, w, h - top - foot);
        c.fill(stage, 0xff000000);
        if let Some(im) = &v.picture { c.image(im, stage) }
        else if let Some(e) = &v.error { c.text_at(e, stage, 14.0, Font::Text, 0xffd0d4da, 0.5); }
        else if v.ready && v.size.0 == 0 { c.icon('\u{E8D6}', stage, 60.0, 0xff5a6270) }
        else if v.ready {
            let k = (stage.w / v.size.0 as f32).min(stage.h / v.size.1 as f32);
            let (vw, vh) = (v.size.0 as f32 * k, v.size.1 as f32 * k);
            self.video = Some(rect(stage.x + (stage.w - vw) / 2.0, stage.y + (stage.h - vh) / 2.0, vw, vh));
        }
        if show { self.controls(c, t, rect(0.0, h - foot, w, foot), &v) }
        self.view = Some(v);
    }
    fn controls(&mut self, c: &mut Canvas, t: &Theme, r: Rect, v: &View) {
        c.fill(r, t.bg);
        if v.picture.is_some() {
            let mut x = r.x + 12.0;
            for (i, s, a) in [('\u{E76B}', "Previous  Left", Cmd::Next(-1)), ('\u{E76C}', "Next  Right", Cmd::Next(1))] { x += self.small(c, t, x, r.y + 12.0, 32.0, i, s, Act::Do(a), false) + 2.0 }
            self.share(c, t, r, r.y + 12.0, x, v);
            return;
        }
        // The timeline.
        let l = rect(r.x + 20.0, r.y + 12.0, r.w - 40.0, 30.0);
        self.time = l;
        let secs = v.secs.max(0.001);
        let at = |s: f64| l.x + (s / secs).clamp(0.0, 1.0) as f32 * l.w;
        c.round(l, 7.0, t.card);
        for (i, p) in v.pieces.iter().enumerate() {
            let q = rect(at(p.a) + if i > 0 { 1.0 } else { 0.0 }, l.y, at(p.b) - at(p.a) - if i > 0 { 1.0 } else { 0.0 }, l.h);
            if p.keep { c.round(q, 6.0, mix(t.card, t.accent, 0.42)) } else { c.round(q, 6.0, t.panel) }
        }
        self.add(rect(l.x - 8.0, l.y - 6.0, l.w + 16.0, l.h + 12.0), Act::Seek);
        if let Some(i) = &v.item { for (ms, what) in &i.marks {
            let x = at(*ms as f64 / 1000.0);
            let ink = match what.as_str() { "death" => RED, "kill" => 0xff35c980, _ => 0xffffc83d };
            c.round(rect(x - 1.5, l.y + 3.0, 3.0, l.h - 6.0), 1.5, ink);
            self.tip(rect(x - 6.0, l.y, 12.0, l.h), format!("{}  {}", clock(*ms as f64 / 1000.0), what));
        } }
        if let (Some(a), Some(b)) = (kept(&v.pieces).first().copied(), kept(&v.pieces).last().copied()) {
            for (x, act, tip) in [(at(a.0), Act::Start, "Drag to set the start  I"), (at(b.1), Act::End, "Drag to set the end  O")] {
                let left = act == Act::Start;
                let q = rect(if left { x - 5.0 } else { x - 4.0 }, l.y - 3.0, 9.0, l.h + 6.0);
                let hot = self.hot(q) || self.grab == if left { Grab::Start } else { Grab::End };
                c.round(q, 4.0, if hot { mix(t.accent, 0xffffffff, 0.35) } else { t.accent });
                c.fill(rect(q.x + 4.0, q.y + 11.0, 1.0, q.h - 22.0), on(t.accent));
                self.add(q.inset(-2.0).clip(&r), act); self.tip(q, tip);
            }
        }
        let x = at(v.at);
        c.round(rect(x - 1.5, l.y - 5.0, 3.0, l.h + 10.0), 1.5, t.text);
        // Playing.
        let y = r.y + 52.0;
        let mut x = r.x + 14.0;
        for (i, s, a) in [('\u{E892}', "One picture back  ,", Cmd::Step(false)), (if v.playing { '\u{E769}' } else { '\u{E768}' }, "Play or pause  Space", Cmd::Play), ('\u{E893}', "One picture on  .", Cmd::Step(true))] { x += self.small(c, t, x, y, 34.0, i, s, Act::Do(a), false) + 2.0 }
        let s = format!("{} / {}", fine(v.at), fine(v.secs));
        c.text(&s, rect(x + 8.0, y, 170.0, 34.0), 13.5, Font::Text, t.text);
        x += c.measure("00:00.00 / 00:00.00", 13.5, Font::Text) + 24.0;
        x += self.small(c, t, x, y, 34.0, if self.muted() || self.set.volume == 0 { '\u{E74F}' } else { '\u{E767}' }, "Mute  M", Act::Do(Cmd::Mute), false) + 6.0;
        let b = rect(x, y, 90.0, 34.0);
        self.vol = b;
        let k = if self.muted() { 0.0 } else { self.set.volume as f32 / 100.0 };
        c.round(rect(b.x, b.y + 15.0, b.w, 4.0), 2.0, t.btn); c.round(rect(b.x, b.y + 15.0, b.w * k, 4.0), 2.0, t.accent); c.round(rect(b.x + b.w * k - 6.0, b.y + 11.0, 12.0, 12.0), 6.0, t.accent);
        self.add(b.inset(-6.0), Act::Volume); self.tip(b, format!("Volume {}%  Up and Down", self.set.volume));
        x += 106.0;
        // Which sound is heard, and also saved.
        if v.both() { for (s, on_, a, tip) in [("PC", v.pc, Cmd::Pc, "Sound of the PC. Also counts for what you save or share"), ("Mic", v.mic, Cmd::Mic, "Your microphone. Also counts for what you save or share")] { x += self.chip(c, t, x, y + 2.0, s, on_, Act::Do(a), tip) + 6.0 } }
        else if v.tracks > 1 { x += self.chip(c, t, x, y + 2.0, &format!("Sound {} of {}", v.track + 1, v.tracks), true, Act::Do(Cmd::Track), "Next sound track") + 6.0 }
        let full = rect(r.r() - 52.0, y, 38.0, 34.0);
        self.small(c, t, full.x, y, 34.0, if self.full { '\u{E73F}' } else { '\u{E740}' }, "Full screen  F", Act::Do(Cmd::Full), false);
        let s = format!("{}x", crate::app::RATES[v.rate]);
        let sx = full.x - 126.0;
        if sx > x { let a = self.small(c, t, sx, y, 34.0, '\u{E738}', "Slower  -", Act::Do(Cmd::Rate(-1)), false); let q = rect(sx + a, y, 44.0, 34.0); c.text_at(&s, q, 13.5, Font::Semi, if v.rate == 4 { t.text } else { t.accent }, 0.5); self.add(q, Act::Do(Cmd::Rate(0))); self.tip(q, "Speed. Click for normal  0"); self.small(c, t, q.r(), y, 34.0, '\u{E710}', "Faster  +", Act::Do(Cmd::Rate(1)), false); }
        // Editing.
        let y = r.y + 92.0;
        let mut x = r.x + 14.0;
        let gone = v.pieces.iter().any(|p| !p.keep && v.at >= p.a && v.at < p.b);
        // Short words where there is little room.
        let slim = r.w < 900.0;
        let say = |long: &'static str, short: &'static str| if slim { short } else { long };
        for (i, s, a, tip, can) in [(' ', say("Start here", "Start"), Cmd::Start, "Everything before this picture goes  I", true), (' ', say("End here", "End"), Cmd::End, "Everything after this picture goes  O", true), (' ', "Split", Cmd::Split, "Then remove or bring back single parts  S", true), (' ', if gone { say("Bring back", "Restore") } else { say("Remove part", "Remove") }, Cmd::Drop, "The part under the line  X", v.pieces.len() > 1), ('\u{E7A7}', "", Cmd::Undo, "Undo  Ctrl+Z", !v.undo.is_empty())] {
            if i != ' ' { if can { x += self.small(c, t, x, y, 32.0, i, tip, Act::Do(a), false) + 6.0 } continue }
            let w = self.button(c, t, x, y, 32.0, i, s, Act::Do(a), false, can);
            self.tip(rect(x, y, w, 32.0), tip); x += w + 6.0;
        }
        self.share(c, t, r, y, x, v);
    }
    fn chip(&mut self, c: &mut Canvas, t: &Theme, x: f32, y: f32, s: &str, lit: bool, a: Act, tip: &str) -> f32 {
        let q = rect(x, y, c.measure(s, 13.0, Font::Text).ceil() + 24.0, 30.0);
        c.round(q, 7.0, if lit { t.accent } else if self.hot(q) { t.sel } else { t.card });
        c.text_at(s, q, 13.0, Font::Text, if lit { on(t.accent) } else { t.dim }, 0.5);
        self.add(q, a); self.tip(q, tip);
        q.w
    }
    /// What can be done with the result, from the right.
    fn share(&mut self, c: &mut Canvas, t: &Theme, r: Rect, y: f32, from: f32, v: &View) {
        let mut b: Vec<(char, &str, Cmd, bool, &str)> = vec![(if r.w < 900.0 { ' ' } else { '\u{E8C8}' }, "Copy", Cmd::Copy, v.picture.is_some(), "Copies the original file. Paste it with Ctrl+V  Ctrl+C")];
        if v.picture.is_none() { b.extend([(' ', "10 MB", Cmd::Shrink(10), false, "Copies it, cut as shown, at most 10 MB large"), (' ', "25 MB", Cmd::Shrink(25), false, "Copies it, cut as shown, at most 25 MB large"), (if r.w < 900.0 { ' ' } else { '\u{E74E}' }, if r.w < 900.0 { "Save" } else { "Save edit" }, Cmd::Save, true, "As a new file. The original stays  Ctrl+S")]) } else { b.insert(0, ('\u{E838}', "Show in folder", Cmd::Show, false, "")) }
        let mut x = r.r() - 14.0;
        let changed = v.edited() || v.both() && !(v.pc && v.mic);
        for (i, s, a, strong, tip) in b.into_iter().rev() {
            let w = c.measure(s, 13.5, Font::Text).ceil() + if i == ' ' { 28.0 } else { 46.0 };
            x -= w;
            if x < from { return }
            let can = a != Cmd::Save || changed;
            self.button(c, t, x, y, 32.0, i, s, Act::Do(a), strong && can, can && v.error.is_none());
            if !tip.is_empty() { self.tip(rect(x, y, w, 32.0), tip) }
            x -= 6.0;
        }
        if v.edited() {
            let ex = v.cut_exact();
            let s = if ex { "Exact cut" } else { "Fast cut" };
            let w = c.measure(s, 13.0, Font::Text).ceil() + 24.0;
            if x - w > from { self.chip(c, t, x - w, y + 1.0, s, false, Act::Do(Cmd::Exact), if ex { "Cuts at the very picture. Takes a moment. Click for a fast cut" } else { "Done at once, without loss, but may start up to a second earlier. Click for an exact cut" }); x -= w + 12.0 }
            let s = clock(v.left()); let w = c.measure(&s, 13.0, Font::Text).ceil();
            if x - w > from { c.text(&s, rect(x - w, y, w + 4.0, 32.0), 13.0, Font::Text, t.dim); }
        }
    }

    // ---- settings ----

    fn settings_page(&mut self, c: &mut Canvas, t: &Theme, r: Rect) {
        self.heading(c, t, r, "Settings", "");
        let a = rect(r.x, r.y + 56.0, r.w, r.h - 56.0);
        self.area = a;
        c.clip(Some(a));
        let (x, w) = (a.x + 20.0, (a.w - 48.0).min(760.0));
        let mut y = a.y + 2.0 - self.scroll;
        let head = |c: &mut Canvas, y: &mut f32, s: &str| { *y += 8.0; c.text(s, rect(x, *y, w, 28.0), 13.0, Font::Semi, t.accent); *y += 30.0 };
        // Choices side by side; the row grows when they don't fit.
        let choice = |me: &mut App, c: &mut Canvas, y: &mut f32, s: &str, v: Vec<(String, Act, bool)>| {
            c.text(s, rect(x, *y, 170.0, 34.0), 13.5, Font::Text, t.text);
            let mut bx = x + 180.0;
            for (l, act, cur) in v {
                let bw = (c.measure(&l, 13.0, Font::Text).ceil() + 24.0).min(w - 180.0);
                if bx + bw > x + w { bx = x + 180.0; *y += 36.0 }
                let q = rect(bx, *y + 2.0, bw, 30.0);
                c.round(q, 7.0, if cur { t.accent } else if me.hot(q) { t.sel } else { t.card });
                c.text_at(&l, q.inset(6.0), 13.0, Font::Text, if cur { on(t.accent) } else { t.text }, 0.5);
                if q.meets(&a) { me.add(q.clip(&a), act) }
                bx += bw + 6.0;
            }
            *y += 40.0;
        };
        let flag = |me: &mut App, c: &mut Canvas, y: &mut f32, s: &str, sub: &str, act: Act, on_: bool| {
            let q = rect(x, *y, w, 46.0);
            if me.hot(q) { c.round(rect(q.x - 8.0, q.y, q.w + 16.0, q.h), 8.0, t.hover) }
            c.text(s, rect(x, *y + 4.0, w - 70.0, 20.0), 13.5, Font::Text, t.text);
            c.text(sub, rect(x, *y + 23.0, w - 70.0, 18.0), 12.0, Font::Text, t.dim);
            let b = rect(x + w - 44.0, *y + 12.0, 40.0, 22.0);
            c.round(b, 11.0, if on_ { t.accent } else { t.btn });
            c.round(rect(if on_ { b.r() - 19.0 } else { b.x + 3.0 }, b.y + 3.0, 16.0, 16.0), 8.0, if on_ { on(t.accent) } else { t.dim });
            if q.meets(&a) { me.add(q.clip(&a), act) }
            *y += 50.0;
        };
        let s = self.set.clone();
        let time = |n: u32| if n >= 60 { format!("{} min", n / 60) } else { format!("{n} s") };
        head(c, &mut y, "Replay buffer");
        choice(self, c, &mut y, "Keep before the key", BEFORE.iter().map(|n| (time(*n), Act::Set(Opt::Before(*n)), s.before == *n)).collect());
        choice(self, c, &mut y, "Keep after the key", AFTER.iter().map(|n| (if *n == 0 { "Nothing".into() } else { time(*n) }, Act::Set(Opt::After(*n)), s.after == *n)).collect());
        let bits = self.live_bits(&s);
        c.text(&format!("Needs about {} of memory with these settings, less while little moves.", bytes(bits / 8.0 * (s.before + s.after + 3) as f64)), rect(x + 180.0, y - 6.0, w - 180.0, 20.0), 12.0, Font::Text, t.dim);
        y += 20.0;
        flag(self, c, &mut y, "Start with the tray", "The buffer runs as soon as GeilerClip does", Act::Set(Opt::Buffer), s.buffer);
        head(c, &mut y, "Picture");
        choice(self, c, &mut y, "Record", vec![("Picture and sound".into(), Act::Set(Opt::Video(true)), s.video), ("Only sound".into(), Act::Set(Opt::Video(false)), !s.video)]);
        if s.video {
            if self.screens.len() > 1 { let v = self.screens.clone(); choice(self, c, &mut y, "Screen", v.into_iter().enumerate().map(|(i, (n, l))| { let cur = s.display == n || i == 0 && !self.screens.iter().any(|x| x.0 == s.display); (l, Act::Set(Opt::Display(n)), cur) }).collect()) }
            choice(self, c, &mut y, "Resolution", HEIGHTS.iter().map(|h| (h.0.to_string(), Act::Set(Opt::Height(h.1)), s.height == h.1)).collect());
            choice(self, c, &mut y, "Pictures per second", crate::settings::RATES.iter().map(|f| (f.to_string(), Act::Set(Opt::Fps(*f)), s.fps == *f)).collect());
            choice(self, c, &mut y, "Quality", QUALITIES.iter().enumerate().map(|(i, q)| (q.0.to_string(), Act::Set(Opt::Quality(i)), s.quality == i)).collect());
        }
        choice(self, c, &mut y, "Screenshots", vec![("PNG".into(), Act::Set(Opt::Webp(false)), !s.webp), ("WebP, smaller".into(), Act::Set(Opt::Webp(true)), s.webp)]);
        head(c, &mut y, "Sound");
        flag(self, c, &mut y, "PC sound", "Games, voice chat, music", Act::Set(Opt::Pc), s.pc);
        flag(self, c, &mut y, "Microphone", "On a track of its own, so it can be left out later", Act::Set(Opt::MicOn), s.mic);
        if s.mic && !self.mics.is_empty() { let mut v = vec![("Windows' choice".to_string(), Act::Set(Opt::Mic(String::new())), s.mic_id.is_empty())]; v.extend(self.mics.iter().map(|(n, id)| (n.clone(), Act::Set(Opt::Mic(id.clone())), s.mic_id == *id))); choice(self, c, &mut y, "Which microphone", v) }
        if s.pc && self.single {
            c.text("How loud apps are recorded", rect(x, y + 6.0, w, 20.0), 13.5, Font::Text, t.text);
            c.text("Only changes clips and recordings, not what you hear. Works at once, also during a recording.", rect(x, y + 25.0, w, 18.0), 12.0, Font::Text, t.dim);
            y += 50.0;
            let v = self.volumes();
            if v.is_empty() { c.text("Apps show up here as soon as they play something.", rect(x, y, w, 20.0), 12.5, Font::Text, t.dim); y += 26.0 }
            self.bars.clear();
            for (i, (app, name)) in v.into_iter().enumerate() {
                let p = s.apps.iter().find(|a| a.0 == app).map_or(100, |a| a.2);
                c.text(&name, rect(x, y, 170.0, 34.0), 13.5, Font::Text, t.text);
                let b = rect(x + 186.0, y, 300.0f32.min(w - 300.0).max(80.0), 34.0);
                let k = p as f32 / 200.0;
                c.round(rect(b.x, b.y + 15.0, b.w, 4.0), 2.0, t.btn); c.round(rect(b.x, b.y + 15.0, b.w * k, 4.0), 2.0, t.accent);
                // Where 100 % is.
                c.round(rect(b.x + b.w / 2.0 - 1.0, b.y + 11.0, 2.0, 12.0), 1.0, t.dim);
                c.round(rect(b.x + b.w * k - 6.0, b.y + 11.0, 12.0, 12.0), 6.0, t.accent);
                self.bars.push(b);
                let q = rect(b.x - 8.0, b.y, b.w + 16.0, b.h);
                if q.meets(&a) { self.add(q.clip(&a), Act::App(i)) }
                c.text(&if p == 0 { "Not recorded".into() } else { format!("{p}%") }, rect(b.r() + 16.0, y, 84.0, 34.0), 13.0, Font::Text, if p == 100 { t.dim } else { t.text });
                if p != 100 { let k = rect(b.r() + 100.0, y + 4.0, 26.0, 26.0); if self.hot(k) { c.round(k, 6.0, t.hover) } c.icon('\u{E711}', k, 8.0, t.dim); if k.meets(&a) { self.add(k.clip(&a), Act::Set(Opt::App(app))); self.tip(k.clip(&a), "Back to 100%") } }
                y += 36.0;
            }
            y += 6.0;
        }
        head(c, &mut y, "Keys");
        c.text("Work everywhere in Windows. Click one, then press the new keys.", rect(x, y, w, 20.0), 12.5, Font::Text, t.dim); y += 26.0;
        for (i, d) in DEEDS.iter().enumerate() {
            c.text(d.1, rect(x, y, 170.0, 34.0), 13.5, Font::Text, t.text);
            let mut bx = x + 180.0;
            for pad in [false, true] {
                let wait = self.bind == Some((i, pad));
                let has = if pad { s.pads[i] != 0 } else { s.keys[i].is_some() };
                let l = if wait { if pad { if self.pad != 0 { pad_name(self.pad) } else { "Press buttons...".into() } } else { "Press keys...".into() } } else if pad { if has { pad_name(s.pads[i]) } else { "Controller".into() } } else { s.keys[i].map_or("None".into(), |k| k.to_string()) };
                let q = rect(bx, y + 2.0, 150.0f32.min((w - 250.0) / 2.0), 30.0);
                c.round(q, 7.0, if self.hot(q) { t.sel } else { t.card });
                if wait { c.ring(q, 7.0, 1.5, t.accent) }
                c.text_at(&l, q.inset(4.0), 13.0, if has && !wait { Font::Semi } else { Font::Text }, if has || wait { t.text } else { t.dim }, 0.5);
                if q.meets(&a) { self.add(q.clip(&a), if pad { Act::Pad(i) } else { Act::Key(i) }) }
                bx += q.w + 4.0;
                if has { let k = rect(bx, y + 4.0, 26.0, 26.0); if self.hot(k) { c.round(k, 6.0, t.hover) } c.icon('\u{E711}', k, 8.0, t.dim); if k.meets(&a) { self.add(k.clip(&a), Act::Do(if pad { Cmd::NoPad(i) } else { Cmd::NoKey(i) })); self.tip(k.clip(&a), "Remove") } }
                bx += 34.0;
            }
            y += 36.0;
            if self.live.keys >> i & 1 != 0 && s.keys[i].is_some() { c.text("Another program already uses these keys. Choose others.", rect(x + 180.0, y - 3.0, w - 180.0, 18.0), 12.0, Font::Text, if t.light { 0xffb3261e } else { 0xffff9a90 }); y += 20.0 }
        }
        y += 6.0;
        head(c, &mut y, "By itself");
        for (i, g) in TRIGGERS.iter().enumerate() {
            choice(self, c, &mut y, g.1, REACTIONS.iter().enumerate().map(|(n, l)| (l.to_string(), Act::Set(Opt::Trigger(i, n as u8)), s.triggers[i] == n as u8)).collect());
            c.text(g.2, rect(x + 390.0, y - 40.0, (w - 390.0).max(0.0), 34.0), 12.0, Font::Text, t.dim);
        }
        let mut bx = x + 180.0;
        bx += self.button(c, t, bx, y, 32.0, '\u{E720}', if self.phrase { "Record the phrase again" } else { "Record your phrase" }, Act::Do(Cmd::Learn), false, true) + 8.0;
        if let Some(on_) = self.cs2 { self.button(c, t, bx, y, 32.0, '\u{E7FC}', if on_ { "Connected to CS2" } else { "Connect to CS2" }, Act::Do(Cmd::Cs2), false, !on_); }
        y += 40.0;
        c.text("Your phrase, hype and laughter are only listened for while the buffer runs. Nothing is stored or sent.", rect(x, y, w, 20.0), 12.0, Font::Text, t.dim); y += 26.0;
        head(c, &mut y, "Files");
        c.text("Folder", rect(x, y, 170.0, 34.0), 13.5, Font::Text, t.text);
        let bw = self.button(c, t, x + 180.0, y + 1.0, 32.0, '\u{E838}', "Change", Act::Do(Cmd::Folder), false, true);
        let f = library::folder(&s).to_string_lossy().into_owned();
        c.text(&f, rect(x + 192.0 + bw, y, w - 192.0 - bw, 34.0), 13.0, Font::Text, t.dim); y += 42.0;
        choice(self, c, &mut y, "Clean up clips", DAYS.iter().map(|d| (if *d == 0 { "Never".into() } else { format!("After {d} days") }, Act::Set(Opt::Days(*d)), s.days == *d)).collect());
        c.text("Old clips go to the Recycle Bin. Favourites, tagged clips, recordings, edits and screenshots always stay.", rect(x, y - 4.0, w, 20.0), 12.0, Font::Text, t.dim); y += 24.0;
        if crate::upload::possible() {
            head(c, &mut y, "YouTube");
            c.text("Your channel", rect(x, y, 170.0, 34.0), 13.5, Font::Text, t.text);
            let bw = self.button(c, t, x + 180.0, y + 1.0, 32.0, '\u{E753}', if self.linked { "Unlink" } else { "Link YouTube" }, Act::Do(Cmd::Link), false, true);
            c.text(if self.linked { "Linked" } else { "Not linked" }, rect(x + 192.0 + bw, y, w - 192.0 - bw, 34.0), 13.0, Font::Text, t.dim); y += 40.0;
            for l in wrap(c, "The cloud on a clip uploads it to your channel as unlisted: everyone with the link can watch it. GeilerClip only goes online when you upload, link or unlink. It never sees your password.", w, 12.0) { c.text(&l, rect(x, y, w, 20.0), 12.0, Font::Text, t.dim); y += 18.0 }
            y += 8.0;
        }
        head(c, &mut y, "Windows");
        flag(self, c, &mut y, "Start with Windows", "Only the small tray part, no window", Act::Do(Cmd::Login), self.login);
        flag(self, c, &mut y, "Offer \"Open with GeilerClip\"", "For videos and pictures in Explorer", Act::Do(Cmd::OpenWith), self.open_with);
        flag(self, c, &mut y, "Sound when something is saved", "Two short notes. They can be heard in recordings too", Act::Set(Opt::Sound), s.sound);
        head(c, &mut y, "Look");
        choice(self, c, &mut y, "Theme", THEMES.iter().enumerate().map(|(i, n)| (n.to_string(), Act::Set(Opt::Theme(i)), s.theme == i)).collect());
        choice(self, c, &mut y, "Accent colour", ACCENTS.iter().enumerate().map(|(i, n)| (n.0.to_string(), Act::Set(Opt::Accent(i)), s.accent == i)).collect());
        choice(self, c, &mut y, "Size", vec![("Smaller".into(), Act::Set(Opt::Zoom(-10)), false), (format!("{}%", s.zoom), Act::Set(Opt::Zoom(0)), true), ("Bigger".into(), Act::Set(Opt::Zoom(10)), false)]);
        y += 6.0;
        for l in ["In the library: just type to search.  F2: rename.  Ctrl+T: tags.  Ctrl+D: favourite.  Ctrl+C: copy the file.  Delete: Recycle Bin.", "In the player: Space, comma and full stop for single pictures, I and O for start and end, S to split, X to remove a part, F for full screen."] { for l in wrap(c, l, w, 12.5) { c.text(&l, rect(x, y, w, 20.0), 12.5, Font::Text, t.dim); y += 20.0 } y += 2.0 }
        self.total = y + self.scroll - a.y + 14.0;
        self.wheel(0.0);
        self.bar(c, t, a);
    }
    /// Bits per second the settings lead to at most.
    fn live_bits(&self, s: &Settings) -> f64 { let h = if s.height == 0 { 1440 } else { s.height }; (if s.video { s.bitrate(h * 16 / 9, h) as f64 } else { 0.0 }) + 160_000.0 * match (s.pc, s.mic) { (true, true) => 3.0, (false, false) => 0.0, _ => 1.0 } }

    // ---- on top ----

    fn draw_menu(&mut self, c: &mut Canvas, t: &Theme, w: f32, h: f32) {
        let Some(m) = self.menu.take() else { return };
        let check = m.items.iter().any(|i| i.check.is_some());
        let (rh, left) = (30.0f32.min((h - 16.0) / m.items.len().max(1) as f32), if check { 34.0 } else { 14.0 });
        let mw = m.items.iter().map(|i| c.measure(&i.label, 13.5, Font::Text)).fold(150.0, f32::max) + left + 20.0;
        let mh = m.items.len() as f32 * rh + 10.0;
        let r = rect(m.x.min(w - mw - 6.0).max(4.0), if m.y + mh > h - 4.0 { (m.y - mh).max(4.0) } else { m.y }, mw, mh);
        c.shadow(r, 9.0, 18.0, 90);
        c.round(r, 9.0, t.card);
        c.ring(r, 9.0, 1.0, t.line);
        for (i, it) in m.items.iter().enumerate() {
            let q = rect(r.x + 5.0, r.y + 5.0 + i as f32 * rh, mw - 10.0, rh);
            if it.on && (self.hot(q) || m.at == Some(i)) { c.round(q, 6.0, t.sel) }
            let ink = if it.on { t.text } else { alpha(t.dim, 120) };
            if it.check == Some(true) { c.icon('\u{E73E}', rect(q.x + 4.0, q.y, 22.0, rh), 12.0, t.accent) }
            c.text(&it.label, rect(r.x + left, q.y, mw, rh), 13.5, Font::Text, ink);
            self.add(q, Act::Pick(i));
        }
        self.menu = Some(m);
    }
    fn draw_dialog(&mut self, c: &mut Canvas, t: &Theme, w: f32, h: f32) {
        let Some(mut d) = self.dialog.take() else { return };
        c.fill(rect(0.0, 0.0, w, h), 0x78000000);
        // Behind it nothing may be clicked, but the window can still be moved.
        self.add(rect(0.0, 48.0, w, h), Act::None);
        let dw = 500.0f32.min(w - 24.0);
        let dh = match &d { Dialog::Sure { .. } => 178.0, Dialog::Tags(_) => 176.0, Dialog::Learn { .. } => 218.0 };
        let r = rect((w - dw) / 2.0, ((h - dh) / 2.0).max(50.0), dw, dh);
        c.shadow(r, 13.0, 26.0, 110);
        c.round(r, 13.0, t.panel);
        c.ring(r, 13.0, 1.0, t.line);
        let (title, ok, can) = match &d { Dialog::Sure { title, yes, .. } => (title.clone(), yes.to_string(), true), Dialog::Tags(_) => ("Tags".into(), "Save".into(), true), Dialog::Learn { takes, busy, .. } => ("Your phrase".into(), if *busy { "Listening...".into() } else { format!("Say it, {} of 3", takes.len() + 1) }, !*busy) };
        c.text(&title, rect(r.x + 22.0, r.y + 14.0, dw - 44.0, 32.0), 17.0, Font::Semi, t.text);
        let inner = rect(r.x + 22.0, r.y + 52.0, dw - 44.0, 36.0);
        let lines = |c: &mut Canvas, s: &str, y: f32, ink: Color| for (i, l) in wrap(c, s, inner.w, 13.5).iter().take(4).enumerate() { c.text(l, rect(inner.x, y + i as f32 * 20.0, inner.w, 20.0), 13.5, Font::Text, ink); };
        match &mut d {
            Dialog::Sure { text, .. } => lines(c, text, inner.y, t.dim),
            Dialog::Tags(e) => { c.round(inner, 8.0, t.bg); c.ring(inner, 8.0, 1.5, t.accent); let e = e.clone(); self.field_box(c, t, inner.inset(4.0), &e, 14.0, true, "Separate with commas", t.text) }
            Dialog::Learn { takes, note, .. } => {
                lines(c, "Pick two or three words you wouldn't say by accident. Press the button, then say them within three seconds. Three times in all.", inner.y, t.dim);
                for i in 0..3 { c.round(rect(inner.x + i as f32 * 20.0, inner.y + 72.0, 12.0, 12.0), 6.0, if i < takes.len() { t.accent } else { t.btn }) }
                c.text(note, rect(inner.x + 74.0, inner.y + 66.0, inner.w - 74.0, 24.0), 13.0, Font::Text, t.text);
            }
        }
        let y = r.b() - 50.0;
        let ow = c.measure(&ok, 13.5, Font::Text).ceil() + 28.0;
        self.button(c, t, r.r() - 20.0 - ow, y, 34.0, ' ', &ok, Act::Ok, can, can);
        let cw = c.measure("Cancel", 13.5, Font::Text).ceil() + 28.0;
        self.button(c, t, r.r() - 28.0 - ow - cw, y, 34.0, ' ', "Cancel", Act::Cancel, false, true);
        self.dialog = Some(d);
    }
    fn draw_toast(&mut self, c: &mut Canvas, t: &Theme, w: f32, h: f32) {
        if self.toast.as_ref().is_some_and(|x| x.1.elapsed().as_secs() >= 5) { self.toast = None }
        // Over the video nothing can be drawn, so it sits on the controls there.
        let y = h - if self.page == Page::Player { 48.0 } else { 58.0 };
        if let Some((s, p)) = self.job.clone() {
            let tw = 340.0f32.min(w - 40.0);
            let r = rect((w - tw) / 2.0, y, tw, 40.0);
            c.shadow(r, 10.0, 14.0, 80); c.round(r, 10.0, t.sel);
            c.text(&s, rect(r.x + 18.0, r.y, tw - 110.0, 34.0), 13.5, Font::Text, t.text);
            c.text_at(&format!("{:.0}%", p * 100.0), rect(r.x, r.y, tw - 48.0, 34.0), 13.0, Font::Text, t.dim, 1.0);
            c.round(rect(r.x + 18.0, r.y + 32.0, tw - 36.0, 3.0), 1.5, t.card); c.round(rect(r.x + 18.0, r.y + 32.0, (tw - 36.0) * p.clamp(0.0, 1.0), 3.0), 1.5, t.accent);
            let q = rect(r.r() - 40.0, r.y + 4.0, 28.0, 26.0);
            self.add(r, Act::None);
            if self.hot(q) { c.round(q, 6.0, t.hover) } c.icon('\u{E711}', q, 9.0, t.text); self.add(q, Act::Do(Cmd::CancelJob)); self.tip(q, "Cancel");
            return;
        }
        let Some(s) = self.toast.as_ref().map(|x| x.0.clone()) else { return };
        let tw = (c.measure(&s, 13.5, Font::Text) + 36.0).min(w - 40.0);
        let r = rect((w - tw) / 2.0, y, tw, 38.0);
        c.shadow(r, 10.0, 14.0, 80);
        c.round(r, 10.0, t.sel);
        c.text(&s, rect(r.x + 18.0, r.y, tw - 30.0, 38.0), 13.5, Font::Text, t.text);
    }
    fn draw_tip(&mut self, c: &mut Canvas, t: &Theme, w: f32, h: f32) {
        if self.hover_since.elapsed().as_millis() < 450 || self.grab != Grab::None || self.menu.is_some() { return }
        let Some(s) = self.tips.iter().rev().find(|x| x.0.has(self.mouse.0, self.mouse.1)).map(|x| x.1.clone()) else { return };
        let lines = wrap(c, &s, 560.0f32.min(w - 40.0), 12.5);
        let tw = lines.iter().map(|l| c.measure(l, 12.5, Font::Text)).fold(0.0, f32::max) + 20.0;
        let th = lines.len() as f32 * 18.0 + 10.0;
        let r = rect((self.mouse.0 + 8.0).min(w - tw - 6.0).max(4.0), if self.mouse.1 + 24.0 + th > h { self.mouse.1 - th - 8.0 } else { self.mouse.1 + 20.0 }, tw, th);
        c.shadow(r, 7.0, 10.0, 70);
        c.round(r, 7.0, t.card);
        c.ring(r, 7.0, 1.0, t.line);
        for (i, l) in lines.iter().enumerate() { c.text(l, rect(r.x + 10.0, r.y + 5.0 + i as f32 * 18.0, tw - 10.0, 18.0), 12.5, Font::Text, t.text); }
    }
}
/// Breaks a text into lines at spaces; what has none is cut hard.
fn wrap(c: &Canvas, s: &str, w: f32, size: f32) -> Vec<String> {
    let mut v = vec![String::new()];
    for word in s.split(' ') {
        let last = v.last_mut().unwrap();
        let next = if last.is_empty() { word.to_string() } else { format!("{last} {word}") };
        if c.measure(&next, size, Font::Text) <= w { *last = next; continue }
        if !last.is_empty() { v.push(String::new()) }
        for ch in word.chars() { let l = v.last_mut().unwrap(); l.push(ch); if l.len() % 8 == 0 && c.measure(l, size, Font::Text) > w - 40.0 { if v.len() > 12 { return v } v.push(String::new()) } }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn times() {
        assert_eq!((clock(62.9), clock(3723.0), fine(5.128)), ("1:02".into(), "1:02:03".into(), "0:05.12".into()));
        let now = SystemTime::now();
        assert!(when(now, now).starts_with("Today") && when(SystemTime::UNIX_EPOCH, now).starts_with("19"));
    }
}
