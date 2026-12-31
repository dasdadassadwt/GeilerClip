//! One-line text field.
use crate::settings::Key;
#[derive(Default, Clone, Debug)]
pub struct Edit { pub text: String, pub pos: usize, pub mark: usize, /// Earlier texts, for Ctrl+Z.
    old: Vec<String> }
pub enum Did { Nothing, Moved, Changed, Cut(String), Copy(String), Paste }
impl Edit {
    pub fn new(s: &str) -> Edit { Edit { text: s.into(), pos: s.len(), mark: 0, old: vec![] } }
    pub fn range(&self) -> (usize, usize) { (self.pos.min(self.mark), self.pos.max(self.mark)) }
    pub fn picked(&self) -> &str { let (a, b) = self.range(); &self.text[a..b] }
    pub fn insert(&mut self, s: &str) {
        let (a, b) = self.range();
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        if a == b && s.is_empty() { return }
        if self.old.len() > 50 { self.old.remove(0); }
        self.old.push(self.text.clone());
        self.text.replace_range(a..b, &s);
        self.pos = a + s.len();
        self.mark = self.pos;
    }
    fn left(&self, word: bool) -> usize {
        let mut it = self.text[..self.pos].char_indices().rev().peekable();
        if !word { return it.next().map_or(0, |c| c.0) }
        while it.next_if(|c| !c.1.is_alphanumeric()).is_some() {}
        let mut at = it.peek().map_or(0, |c| c.0);
        while let Some(c) = it.next_if(|c| c.1.is_alphanumeric()) { at = c.0 }
        at
    }
    fn right(&self, word: bool) -> usize {
        let mut it = self.text[self.pos..].char_indices().peekable();
        if !word { return self.text[self.pos..].chars().next().map_or(self.pos, |c| self.pos + c.len_utf8()) }
        while it.next_if(|c| c.1.is_alphanumeric()).is_some() {}
        while it.next_if(|c| !c.1.is_alphanumeric()).is_some() {}
        it.peek().map_or(self.text.len(), |c| self.pos + c.0)
    }
    pub fn key(&mut self, k: Key) -> Did {
        if k.alt { return Did::Nothing }
        let go = |e: &mut Edit, p: usize| { e.pos = p; if !k.shift { e.mark = p } Did::Moved };
        let (a, b) = self.range();
        match k.vk {
            37 => { let p = if a != b && !k.shift { a } else { self.left(k.ctrl) }; go(self, p) }
            39 => { let p = if a != b && !k.shift { b } else { self.right(k.ctrl) }; go(self, p) }
            36 => go(self, 0),
            35 => { let p = self.text.len(); go(self, p) }
            8 | 46 => {
                if k.shift && k.vk == 46 { return Did::Nothing }
                if a == b { self.mark = if k.vk == 8 { self.left(k.ctrl) } else { self.right(k.ctrl) } }
                if self.mark == self.pos { return Did::Moved }
                self.insert(""); Did::Changed
            }
            65 if k.ctrl => { self.mark = 0; self.pos = self.text.len(); Did::Moved }
            67 if k.ctrl && !k.shift => if a != b { Did::Copy(self.picked().into()) } else { Did::Moved },
            88 if k.ctrl => if a != b { let s = self.picked().to_string(); self.insert(""); Did::Cut(s) } else { Did::Moved },
            86 if k.ctrl && !k.shift => Did::Paste,
            // Never the file undo while typing.
            90 if k.ctrl => match self.old.pop() { Some(t) => { self.pos = t.len(); self.mark = self.pos; self.text = t; Did::Changed } None => Did::Moved },
            _ => Did::Nothing,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing() {
        let k = |s: &str| Key::parse(s).unwrap();
        let mut e = Edit::new("grüße an alle");
        e.mark = e.pos;
        e.key(k("Ctrl+Left")); assert_eq!(&e.text[e.pos..], "alle");
        e.key(k("Ctrl+Backspace")); assert_eq!(e.text, "grüße alle");
        e.key(k("Home")); e.key(k("Right")); e.key(k("Right")); e.key(k("Right")); e.key(k("Backspace")); assert_eq!(e.text, "grße alle");
        e.key(k("Ctrl+A")); e.insert("x\ny"); assert_eq!((e.text.as_str(), e.pos), ("xy", 2));
        e.key(k("Delete")); e.key(k("Home")); e.key(k("Backspace")); assert_eq!(e.text, "xy");
        assert!(matches!(e.key(k("Ctrl+V")), Did::Paste));
        e.insert("z"); e.key(k("Ctrl+Z")); assert_eq!(e.text, "xy"); e.key(k("Ctrl+Z")); assert_eq!(e.text, "grße alle");
    }
}
