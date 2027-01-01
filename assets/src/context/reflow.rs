//! Break only between legal CJK characters. Widths are half-width units.
use unicode_width::UnicodeWidthChar;

const CLOSE: &str = "。！？、，；：」』”）…";
const OPEN: &str = "「『“（";
fn width(c: char) -> usize {
    c.width_cjk().unwrap_or(1)
}

struct Cut {
    byte: usize,
    units: usize,
    preferred: bool,
}

pub fn fitted_pitch(source: &str, target: &str, pitch: usize) -> usize {
    let widest = |s: &str| {
        s.split('|')
            .map(|line| line.chars().map(width).sum::<usize>())
            .max()
            .unwrap_or(0)
    };
    let available = widest(source).max(46);
    let needed = widest(target);
    if needed <= available {
        return pitch;
    }
    (pitch.saturating_mul(available) / needed)
        .max(16)
        .min(pitch)
}
pub(super) fn wrap(source: &[&str], text: &str) -> Vec<String> {
    wrap_width(source, text, 46)
}
pub(super) fn cell(source: &str, target: &str) -> String {
    if !source.contains('|') || target.contains(['|', '[']) {
        return target.to_owned();
    }
    let rows: Vec<_> = source.split('|').collect();
    wrap_width(&rows, target, 4).join("|")
}
fn wrap_width(source: &[&str], text: &str, min: usize) -> Vec<String> {
    let slots = source.len();
    let indent = if source.get(1).is_some_and(|s| s.starts_with('　'))
        && text.starts_with(['「', '『', '“', '　'])
    {
        "　"
    } else {
        ""
    };
    let extra = if indent.is_empty() { 0 } else { 2 };
    let mut cuts = vec![Cut {
        byte: 0,
        units: 0,
        preferred: false,
    }];
    let mut total = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        total += width(c);
        if let Some(&(_, next)) = chars.peek()
            && (OPEN.contains(c) || CLOSE.contains(next))
        {
            continue;
        }
        cuts.push(Cut {
            byte: i + c.len_utf8(),
            units: total,
            preferred: CLOSE.contains(c) || c == '—',
        });
    }
    let mut budget = source
        .iter()
        .map(|s| s.chars().map(width).sum::<usize>())
        .max()
        .unwrap()
        .max(min)
        .max(total.div_ceil(slots));
    // Pack continuation lines backwards. The earliest feasible suffix bounds
    // each forward break, so a preferred punctuation cut never loses text.
    let last = cuts.len() - 1;
    let mut suffix = Vec::new();
    let mut fits = |limit: usize| {
        suffix.clear();
        let mut end = last;
        while cuts[end].units > limit {
            if suffix.len() == slots - 1 {
                return false;
            }
            let min = cuts[end].units - (limit - extra);
            let start = cuts[..end].partition_point(|c| c.units < min);
            if start == end {
                return false;
            }
            suffix.push(start);
            end = start;
        }
        true
    };
    let mut high = total.max(budget);
    while budget < high {
        let mid = budget + (high - budget) / 2;
        if fits(mid) {
            high = mid
        } else {
            budget = mid + 1
        }
    }
    fits(budget);
    let mut lines = Vec::new();
    let mut start = 0;
    while start < last {
        let cap = cuts[start].units + budget - if start == 0 { 0 } else { extra };
        let far = cuts.partition_point(|c| c.units <= cap) - 1;
        let end = if far == last {
            last
        } else {
            let min = suffix.pop().unwrap();
            (min..=far)
                .rev()
                .find(|&i| cuts[i].preferred)
                .unwrap_or(far)
        };
        let mut line = String::from(if start == 0 { "" } else { indent });
        line.push_str(&text[cuts[start].byte..cuts[end].byte]);
        lines.push(line);
        start = end;
    }
    lines
}

#[test]
fn cell_breaks() {
    assert_eq!(cell("甲乙|丙丁", "一二三四"), "一二|三四");
    assert_eq!(cell("甲乙|丙丁", "一|二三四"), "一|二三四");
    assert_eq!(wrap(&["甲"], &"乙".repeat(40)), ["乙".repeat(40)]);
}

#[test]
fn proportional_overflow() {
    assert_eq!(fitted_pitch("甲", &"乙".repeat(30), 30), 23);
    assert_eq!(fitted_pitch("甲", &"乙".repeat(23), 30), 30);
    let lines = wrap(&["甲", "乙"], &"丙".repeat(56));
    assert_eq!(lines.concat(), "丙".repeat(56));
    assert_eq!(fitted_pitch("甲", &lines[0], 28), 23);
}
