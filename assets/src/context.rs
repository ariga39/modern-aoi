//! Contextual TSV rows may span several consecutive renderer calls.
use std::{
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
};
mod reflow;
pub use reflow::fitted_pitch;
#[cfg(test)]
mod tests;
pub const HEADER: &str = "context\tsource\ttarget";
pub const MULTILINE: &str = "translation_hit_multiline";

#[derive(Default)]
struct Group {
    starts: HashMap<String, Vec<usize>>,
    ambiguous: bool,
}
struct Row {
    source: Vec<String>,
    target: Vec<String>,
    original: String,
}
#[derive(Default)]
pub struct Table {
    groups: HashMap<String, Group>,
    rows: Vec<Row>,
    generation: usize,
    pub contextual: bool,
    pub invalid: usize,
    pub conflicts: usize,
}
#[derive(Debug, PartialEq)]
pub enum Match<'a> {
    Hit(&'a str, &'static str),
    Miss,
    Stale,
    Ambiguous,
}

fn decode(field: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = field.chars();
    while let Some(c) = chars.next() {
        out.push(match c {
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                '\\' => '\\',
                _ => return None,
            },
            '\0' => return None,
            _ => c,
        });
    }
    Some(out)
}
pub fn escape(field: &str) -> String {
    field
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn valid(key: &str) -> bool {
    if key == "ui" {
        return true;
    }
    let (entry, index) = key
        .split_once('#')
        .map_or((key, None), |(e, i)| (e, Some(i)));
    entry
        .split_once('/')
        .is_some_and(|(b, e)| !b.is_empty() && !e.is_empty() && !e.contains('/'))
        && !entry.contains('@')
        && index.is_none_or(|i| {
            let (id, site) = i.split_once('@').unwrap_or((i, "0"));
            id.parse::<u32>().is_ok() && site.parse::<u32>().is_ok()
        })
}

impl Table {
    pub fn parse(data: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let mut table = Self {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            ..Self::default()
        };
        let mut lines = data
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|s| !s.is_empty())
            .peekable();
        table.contextual = lines.peek() == Some(&HEADER);
        if table.contextual || lines.peek() == Some(&"source\ttarget") {
            lines.next();
        }
        for line in lines {
            if table.insert(line).is_none() {
                table.invalid += 1
            }
        }
        table
    }
    fn insert(&mut self, line: &str) -> Option<()> {
        let fields: Vec<_> = line.split('\t').collect();
        let (key, source, target) = match fields.as_slice() {
            [s, t] if !self.contextual => ("", s.to_string(), t.to_string()),
            [k, s, t] if self.contextual && valid(k) => (*k, decode(s)?, decode(t)?),
            _ => return None,
        };
        let parts: Vec<_> = source.split('\n').collect();
        if parts.iter().any(|s| s.is_empty()) {
            return None;
        }
        let mut output = if parts.len() > 1 && !target.contains('\n') {
            reflow::wrap(&parts, &target)
        } else {
            target
                .split('\n')
                .enumerate()
                .map(|(i, v)| reflow::cell(parts.get(i).copied().unwrap_or_default(), v))
                .collect()
        };
        if output.len() > parts.len() {
            return None;
        }
        output.resize(parts.len(), String::new());
        let group = self.groups.entry(key.to_owned()).or_default();
        let indexed = key.contains('#') && !group.starts.is_empty();
        let candidates = group.starts.entry(parts[0].to_owned()).or_default();
        let row = Row {
            source: parts.into_iter().map(str::to_owned).collect(),
            target: output,
            original: target,
        };
        if let Some(&id) = candidates
            .iter()
            .find(|&&i| self.rows[i].source == row.source)
        {
            if !self.contextual {
                if !row.original.is_empty() {
                    self.rows[id] = row
                }
            } else if self.rows[id].original != row.original {
                group.ambiguous = true;
                self.conflicts += 1;
            }
            return Some(());
        }
        if indexed && candidates.is_empty() {
            group.ambiguous = true;
            self.conflicts += 1;
        }
        candidates.push(self.rows.len());
        self.rows.push(row);
        Some(())
    }
    pub fn has_context(&self, key: &str) -> bool {
        self.groups.contains_key(key)
    }
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
    pub fn count(&self) -> usize {
        self.rows.len()
    }
    pub fn lookup(&self, context: &str, source: &str, plain: &str) -> Match<'_> {
        SequenceState::default().lookup(self, context, source, plain)
    }
}

// Row indices are owned by one immutable table. Never retain a game pointer.
#[derive(Default)]
pub struct SequenceState {
    generation: usize,
    script: Cursor,
    ui: Cursor,
}
#[derive(Default)]
struct Cursor {
    scope: String,
    last: String,
    replay: Option<(usize, usize)>,
    candidates: usize,
    pending: Vec<usize>,
    next: usize,
}
impl SequenceState {
    pub fn ambiguity_count(&mut self, key: &str) -> usize {
        self.cursor(key).candidates
    }
    /// Cancel a skipped or unrenderable call without affecting the other stream.
    pub fn interrupt(&mut self, context: &str) {
        *self.cursor(context) = Cursor::default();
    }
    fn cursor(&mut self, key: &str) -> &mut Cursor {
        if key == "ui" {
            &mut self.ui
        } else {
            &mut self.script
        }
    }
    /// Match a renderer call, retaining only candidates that agree on this output.
    pub fn lookup<'a>(
        &mut self,
        table: &'a Table,
        context: &str,
        source: &str,
        plain: &str,
    ) -> Match<'a> {
        if self.generation != table.generation {
            *self = Self {
                generation: table.generation,
                ..Self::default()
            };
        }
        let mut key = if table.contextual { context } else { "" };
        let state = self.cursor(key);
        loop {
            if let Some(group) = table.groups.get(key) {
                if group.ambiguous {
                    *state = Cursor {
                        candidates: group.starts.values().map(Vec::len).sum::<usize>() + 1,
                        ..Default::default()
                    };
                    return Match::Ambiguous;
                }
                if key == state.scope {
                    if state.last == source
                        && let Some((id, pos)) = state.replay
                    {
                        return Match::Hit(&table.rows[id].target[pos], MULTILINE);
                    }
                    if !state.pending.is_empty() {
                        let pos = state.next;
                        state.pending.retain(|&id| {
                            let expected = &table.rows[id].source[pos];
                            expected == source || expected == plain
                        });
                        if !state.pending.is_empty() {
                            return state.emit(table, key, source, pos);
                        }
                    }
                }
                if source.contains('\n') || plain.contains('\n') {
                    let s_parts: Vec<_> = source.split('\n').collect();
                    let p_parts: Vec<_> = plain.split('\n').collect();
                    let ids = group
                        .starts
                        .get(s_parts[0])
                        .or_else(|| group.starts.get(p_parts[0]));
                    if let Some(ids) = ids {
                        let matched: Vec<_> = ids
                            .iter()
                            .copied()
                            .filter(|&i| {
                                let row = &table.rows[i];
                                !row.original.is_empty()
                                    && (row.source == s_parts || row.source == p_parts)
                            })
                            .collect();
                        if matched.len() == 1 {
                            state.pending.clear();
                            state.replay = None;
                            return Match::Hit(
                                &table.rows[matched[0]].original,
                                match key {
                                    "" => "translation_hit_legacy",
                                    "ui" => "translation_hit_ui",
                                    _ => "translation_hit_context",
                                },
                            );
                        }
                        if matched.len() > 1 {
                            *state = Cursor {
                                candidates: matched.len(),
                                ..Default::default()
                            };
                            return Match::Ambiguous;
                        }
                    }
                    if key.contains('#') {
                        *state = Cursor::default();
                        return Match::Stale;
                    }
                } else if let Some(ids) =
                    group.starts.get(source).or_else(|| group.starts.get(plain))
                {
                    state.pending.clear();
                    state.pending.extend(
                        ids.iter()
                            .copied()
                            .filter(|&i| !table.rows[i].original.is_empty()),
                    );
                    if !state.pending.is_empty() {
                        return state.emit(table, key, source, 0);
                    }
                } else if key.contains('#') {
                    *state = Cursor::default();
                    return Match::Stale;
                }
            }
            if let Some((parent, _)) = key.rsplit_once('@').or_else(|| key.rsplit_once('#')) {
                key = parent
            } else {
                *state = Cursor::default();
                return Match::Miss;
            }
        }
    }
}
impl Cursor {
    fn emit<'a>(&mut self, table: &'a Table, key: &str, source: &str, pos: usize) -> Match<'a> {
        let id = self.pending[0];
        let value = &table.rows[id].target[pos];
        if self
            .pending
            .iter()
            .any(|&i| table.rows[i].target[pos] != *value)
        {
            *self = Self {
                candidates: self.pending.len(),
                ..Default::default()
            };
            return Match::Ambiguous;
        }
        self.next = pos + 1;
        self.pending
            .retain(|&i| table.rows[i].source.len() > self.next);
        if pos > 0 || !self.pending.is_empty() {
            self.scope.clear();
            self.scope.push_str(key);
            self.last.clear();
            self.last.push_str(source);
            self.replay = Some((id, pos));
            Match::Hit(value, MULTILINE)
        } else {
            self.replay = None;
            Match::Hit(
                value,
                match key {
                    "" => "translation_hit_legacy",
                    "ui" => "translation_hit_ui",
                    _ => "translation_hit_context",
                },
            )
        }
    }
}
#[test]
fn scopes_and_conflicts() {
    let t = Table::parse(&format!(
        "{HEADER}\nb/a#1@2\tx\tA\nb/a#1\tx\tB\nb/a\ty\tC\nui\tx\tD\nb/z#3\tx\tE\nb/z#3\tx\tF"
    ));
    for (key, s, expected) in [
        ("b/a#1@2", "x", "A"),
        ("b/a#1@3", "x", "B"),
        ("b/a#2", "y", "C"),
        ("ui", "x", "D"),
    ] {
        assert!(matches!(t.lookup(key,s,s),Match::Hit(v,_) if v==expected));
    }
    assert_eq!(t.lookup("b/a#1@2", "y", "y"), Match::Stale);
    assert_eq!(t.lookup("b/z#3", "x", "x"), Match::Ambiguous);
    assert_eq!(t.lookup("b/b#1", "x", "x"), Match::Miss);
    let multi = Table::parse(&format!("{HEADER}\nui\t第一行\\n第二行\t译文一\\n译文二"));
    assert_eq!(
        multi.lookup("ui", "[rs5c7e0]第一行\n第二行", "第一行\n第二行"),
        Match::Hit("译文一\n译文二", "translation_hit_ui")
    );
    assert_eq!(
        multi.lookup("ui", "[rs5c7e0]第一行\n其它", "第一行\n其它"),
        Match::Miss
    );
}
