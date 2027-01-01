use std::{collections::HashMap, io};
#[derive(Default)]
pub struct Translations(HashMap<String, HashMap<String, String>>);
fn unescape(s: &str) -> String {
    let mut chars = s.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                other => {
                    out.push(c);
                    out.extend(other)
                }
            }
        } else {
            out.push(c)
        }
    }
    out
}
impl Translations {
    pub fn parse(data: &str) -> io::Result<Self> {
        let mut t = Self::default();
        let mut lines = data.trim_start_matches('\u{feff}').lines();
        if lines.next() != Some("context\tsource\ttarget") {
            return Err(io::Error::other("invalid TSV header"));
        }
        for l in lines.filter(|l| !l.is_empty()) {
            let mut fields = l.split('\t');
            let (Some(ctx), Some(src), Some(dst), None) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                return Err(io::Error::other("invalid TSV row"));
            };
            if !dst.is_empty()
                && t.0
                    .entry(ctx.into())
                    .or_default()
                    .insert(unescape(src), unescape(dst))
                    .is_some()
            {
                return Err(io::Error::other("duplicate translation"));
            }
        }
        Ok(t)
    }
    fn lookup<'a>(&'a self, key: &str, src: &'a str) -> &'a str {
        self.0
            .get(key)
            .and_then(|m| m.get(src))
            .map_or(src, String::as_str)
    }
    pub fn dialogue<'a>(&'a self, path: &str, end: usize, src: &'a str) -> &'a str {
        self.lookup(&format!("{path}#{end}"), src)
    }
    pub fn label<'a>(&'a self, path: &str, src: &'a str) -> &'a str {
        if path == "ui" || path.is_empty() || path.contains('#') {
            src
        } else {
            self.lookup(path, src)
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn ui<'a>(&'a self, src: &'a str) -> &'a str {
        self.lookup("ui", src)
    }
}
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Style {
    pub size: Option<u16>,
    pub color: Option<u16>,
    pub edge: Option<u16>,
    pub weight: Option<u16>,
    pub underline: bool,
}
#[derive(Debug, Clone)]
pub struct Span {
    pub style: Style,
    pub text: String,
}
fn tag(mut s: &str, style: &Style) -> Option<Style> {
    if s.is_empty() {
        return None;
    }
    let mut next = style.clone();
    while let Some(c) = s.chars().next() {
        s = &s[c.len_utf8()..];
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        let v = s[..n].parse().ok();
        s = &s[n..];
        match c {
            'r' => next = Style::default(),
            's' => next.size = v,
            'c' => next.color = v,
            'k' => next.weight = v,
            'u' => next.underline = v != Some(0),
            'e' => next.edge = v,
            _ => return None,
        }
    }
    Some(next)
}
pub fn spans(mut s: &str) -> Vec<Span> {
    let mut style = Style::default();
    let mut out = vec![];
    let mut text = String::new();
    while let Some(c) = s.chars().next() {
        s = &s[c.len_utf8()..];
        if c == '['
            && let Some((t, tail)) = s.split_once(']')
            && let Some(next) = tag(t, &style)
        {
            if !text.is_empty() {
                out.push(Span {
                    style,
                    text: std::mem::take(&mut text),
                })
            }
            style = next;
            s = tail
        } else {
            text.push(if c == '|' { '\n' } else { c })
        }
    }
    if !text.is_empty() {
        out.push(Span { style, text })
    }
    out
}
pub fn plain(s: &str) -> String {
    spans(s).into_iter().map(|s| s.text).collect()
}
pub enum UiTextId<'a> {
    Skill(&'a str),
    Selection { name: &'a str, zh: bool },
    Overwrite(u8),
    Load(u8),
    Slot(u8),
    Page(u8),
    Empty,
    Corrupt,
}
impl UiTextId<'_> {
    pub fn render(&self) -> String {
        match self {
            Self::Selection { name, zh: true } => format!("确定选择\n「{name}」吗？"),
            Self::Selection { name, zh: false } => format!("「{name}」で\nよろしいですか？"),
            Self::Skill(x) => format!("Confirm skill {x}?"),
            Self::Overwrite(n) => format!("Overwrite slot {n:02}?"),
            Self::Load(n) => format!("Load slot {n:02}?"),
            Self::Slot(n) => format!("Slot {n:02}"),
            Self::Page(n) => format!("Page {n}"),
            Self::Empty => "Empty slot".into(),
            Self::Corrupt => "Unreadable save".into(),
        }
    }
}
#[test]
fn exact() {
    let t =
        Translations::parse("context\tsource\ttarget\na#4\tx\\ny\tz\na\tx\tname\nui\tx\tbutton")
            .unwrap();
    assert_eq!(t.dialogue("a", 4, "x\ny"), "z");
    assert_eq!(t.dialogue("a", 5, "x\ny"), "x\ny");
    assert_eq!(t.dialogue("a", 4, "x"), "x");
    assert_eq!(t.label("b", "x"), "x");
    assert_eq!(t.label("a", "x"), "name");
    assert_eq!(t.ui("x"), "button");
    assert_eq!(plain("[e0rs4]A[rs5c7e0]B[u]C[k1s4]D"), "ABCD")
}
