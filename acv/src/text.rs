//! Translate only verified UTF-16 fields. Keep pointers stable for deferred use.
use crate::hooks::vm::{self, Route};
use crate::{
    diagnostics, hd,
    script::{self, Context},
    tick,
};
use aoi_assets::context::{MULTILINE, Match, SequenceState, Table};
thread_local! {static SEQUENCE:std::cell::RefCell<SequenceState>=std::cell::RefCell::default();}
use std::{
    collections::{HashMap, VecDeque},
    sync::{LazyLock, Mutex},
};

static MAP: LazyLock<Option<Table>> = LazyLock::new(|| {
    if !hd() && !crate::harness::enabled() {
        return None;
    }
    let data = std::fs::read_to_string(crate::config::get().text_map.as_ref()?).ok()?;
    let t = Table::parse(&data);
    (t.contextual && t.invalid == 0 && t.conflicts == 0 && !data.contains('\0')).then_some(t)
});
pub fn face() -> Option<u32> {
    static FONT: LazyLock<Option<Vec<u16>>> = LazyLock::new(|| {
        let name = crate::config::get().font.as_ref()?;
        let units: Vec<_> = name.trim().encode_utf16().chain([0]).collect();
        (2..=32).contains(&units.len()).then_some(units)
    });
    FONT.as_ref().map(|f| f.as_ptr() as u32)
}
pub fn font_args(
    face: Option<u32>,
    width: u32,
    charset: u32,
    quality: u32,
    name: u32,
) -> (u32, u32, u32, u32) {
    if let Some(p) = face {
        // Preserve height and metrics buffers. Grayscale coverage works in a mask.
        (0, 1, 4, p)
    } else {
        (width, charset, quality, name)
    }
}
pub(crate) fn style(s: &str) -> Option<&str> {
    let (inner, rest) = s.strip_prefix('[')?.split_once(']')?;
    if inner.is_empty() || inner.len() > 128 {
        return None;
    }
    let mut chars = inner.chars().peekable();
    while let Some(k) = chars.next() {
        match k {
            'u' if chars.peek().is_none() => {}
            'r' if chars.peek().is_some_and(|v| matches!(v, 's' | 'S')) => {}
            's' | 'S' | 'f' | 'c' | 'e' | 'K' | 'r' | 'l' | 'L' => {
                if !chars.next()?.is_ascii_digit() {
                    return None;
                }
                while chars.next_if(char::is_ascii_digit).is_some() {}
            }
            _ => return None,
        }
    }
    Some(rest)
}
pub(crate) fn split(s: &str) -> (&str, &str) {
    let mut body = s;
    while let Some(rest) = style(body) {
        body = rest
    }
    (&s[..s.len() - body.len()], body)
}
pub fn context(_source: &str) -> Context {
    if vm::route() == Route::Ui {
        return Context::Entry("ui".into());
    }
    routed(script::current())
}
fn routed(entry: Context) -> Context {
    match (vm::route(), entry) {
        (Route::Dialogue(pc), Context::Entry(k)) => Context::Entry(format!("{k}#{pc}")),
        (_, other) => other,
    }
}
static HISTORY: Mutex<VecDeque<(String, String)>> = Mutex::new(VecDeque::new());
thread_local! {static BACKLOG:std::cell::RefCell<SequenceState>=std::cell::RefCell::default();}
// Supply a smaller native size before PgsvTd computes glyphs and advances.
// Only explicit dialogue sizes have a known mapping to logical pixels.
fn formatted(prefix: &str, body: &str, target: &str) -> String {
    if let Some((first, tail)) = prefix.split_once(']')
        && let Some(Some(pitch)) = aoi_assets::dialogue_tag(&prefix[..=first.len()])
        && !target.contains('[')
    {
        let size = aoi_assets::context::fitted_pitch(body, target, pitch);
        if size < pitch
            && let Some((_, edge)) = first.split_once('e')
        {
            return format!("{}S{size}e{edge}]{tail}{target}", &first[..3]);
        }
    }
    format!("{prefix}{target}")
}
#[test]
fn fitted_native_style() {
    let target = "甲".repeat(30);
    assert_eq!(
        formatted("[f9S30e0u]", "乙", &target),
        format!("[f9S23e0u]{target}")
    );
    assert_eq!(
        formatted("[s2c7]", "乙", &target),
        format!("[s2c7]{target}")
    );
}
fn translate(table: Option<&Table>, ctx: &Context, source: &str) -> Option<String> {
    let (prefix, body) = split(source);
    let ui = matches!(ctx,Context::Entry(k) if k=="ui");
    let replay = !ui && vm::route() == Route::Replay;
    let sequence = if replay { &BACKLOG } else { &SEQUENCE };
    if replay
        && matches!(ctx, Context::Entry(_))
        && let Some((_, target)) = HISTORY
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(raw, _)| raw == body)
    {
        let result = formatted(prefix, body, target);
        if result.encode_utf16().count() <= 2047 {
            sequence.with_borrow_mut(|s| s.interrupt(""));
            tick!(translation_hit_context);
            return Some(result);
        }
    }
    if !matches!(ctx, Context::Entry(_)) {
        sequence.with_borrow_mut(|s| s.interrupt(""));
    }
    let key = match ctx {
        Context::Unknown => {
            diagnostics::text("context_unresolved", "unknown", source, None);
            tick!(context_unresolved);
            return None;
        }
        Context::Ambiguous(count) => {
            diagnostics::text("context_ambiguous", "archive", source, Some(*count));
            tick!(context_ambiguous);
            return None;
        }
        Context::Entry(s) => s,
    };
    tick!(context_resolved);
    let miss = || {
        if key != "ui" || vm::route() == Route::Ui {
            diagnostics::text("translation_miss", key, source, None)
        }
        None
    };
    let Some(table) = table.filter(|t| t.contextual) else {
        return miss();
    };
    let found = sequence.with_borrow_mut(|state| state.lookup(table, key, source, body));
    let key = key.as_str();
    match found {
        Match::Hit(value, metric) => {
            let (target_tags, target) = split(value);
            if !target_tags.is_empty() && prefix != target_tags {
                diagnostics::text("translation_rejected", key, source, None);
                sequence.with_borrow_mut(|s| s.interrupt(key));
                return None;
            }
            let suppressed = metric == MULTILINE && target.is_empty();
            let target = if suppressed { "\u{3000}" } else { target };
            let result = formatted(prefix, body, target);
            if result.encode_utf16().count() > 2047 {
                diagnostics::text("translation_rejected", key, source, None);
                sequence.with_borrow_mut(|s| s.interrupt(key));
                return None;
            }
            if metric == MULTILINE {
                tick!(translation_hit_multiline);
                if suppressed {
                    tick!(translation_suppressed_lines);
                }
            }
            if key == "ui" {
                tick!(translation_hit_ui);
            } else {
                tick!(translation_hit_context);
            }
            if !ui && matches!(vm::route(), Route::Dialogue(_)) {
                let mut history = HISTORY.lock().unwrap();
                if history.len() == 256 {
                    history.pop_front();
                }
                history.push_back((body.to_owned(), target.to_owned()));
            }
            Some(result)
        }
        Match::Stale => {
            diagnostics::text("translation_stale_source", key, source, None);
            tick!(translation_stale_source);
            None
        }
        Match::Ambiguous => {
            let count = sequence.with_borrow_mut(|s| s.ambiguity_count(key));
            diagnostics::text("context_ambiguous", key, source, Some(count));
            tick!(context_ambiguous);
            None
        }
        Match::Miss => miss(),
    }
}
pub fn replacement(source: &str, ctx: &Context) -> Option<u32> {
    static OWNED: LazyLock<Mutex<HashMap<String, Box<[u16]>>>> = LazyLock::new(Default::default);
    let text = translate(MAP.as_ref(), ctx, source)?;
    let mut pool = OWNED.lock().unwrap();
    let p = pool
        .entry(text.clone())
        .or_insert_with(|| text.encode_utf16().chain([0]).collect());
    Some(p.as_ptr() as u32)
}
#[test]
fn scopes_tags_and_stock() {
    let t = Table::parse(
        "context\tsource\ttarget\na.box/a.txt\tはい\t同意\nb.box/b.txt\tはい\t确认\nui\t[rs5c7e0]戻る\t返回",
    );
    let a = Context::Entry("a.box/a.txt".into());
    let b = Context::Entry("b.box/b.txt".into());
    for prefix in ["[f9s6e0u]", "[f9S30e0u]", "[f9S30e0u][f9e0u]"] {
        let s = format!("{prefix}はい");
        assert_eq!(translate(Some(&t), &a, &s), Some(format!("{prefix}同意")));
        assert_eq!(translate(Some(&t), &b, &s), Some(format!("{prefix}确认")));
        assert!(translate(None, &a, &s).is_none());
        assert!(translate(Some(&t), &Context::Ambiguous(2), &s).is_none());
    }
    assert!(translate(Some(&t), &a, "いいえ").is_none());
    let s = "[rs5c7e0]戻る";
    assert_eq!(
        vm::simulate(Route::Ui, || translate(Some(&t), &context(s), s)).as_deref(),
        Some("[rs5c7e0]返回")
    );
    for route in [Route::Replay, Route::Dialogue(1), Route::Entry] {
        vm::simulate(route, || {
            assert!(translate(Some(&t), &a, s).is_none());
            assert!(translate(Some(&t), &Context::Unknown, s).is_none());
            assert!(translate(Some(&t), &Context::Ambiguous(2), s).is_none());
        });
    }
    assert_eq!(font_args(None, 52, 128, 0, 9), (52, 128, 0, 9));
    assert_eq!(font_args(Some(10), 52, 128, 0, 9), (0, 1, 4, 10));
}

#[test]
fn tagged_lines_preserve_indentation() {
    let ctx = Context::Entry("pro.box/pro.txt".into());
    for (tag, line, translation) in [
        ("[f9s6e0u]", "　北の空は晴れた。", "　北边的天空放晴了。"),
        ("[f9S30e0u]", "　気温を記録しよう。", "　记下气温吧。"),
        ("[f9S30e0u]", "　風速はゼロ。", "　风速为零。"),
    ] {
        let source = format!("{tag}{line}");
        let target = format!("{tag}{translation}");
        let t = Table::parse(&format!(
            "context\tsource\ttarget\npro.box/pro.txt\t{line}\t{translation}"
        ));
        assert_eq!((t.invalid, t.conflicts), (0, 0));
        assert_eq!(translate(Some(&t), &ctx, &source), Some(target));
        assert!(translate(Some(&t), &ctx, &source.replace('　', " ")).is_none());
    }
}

#[test]
fn only_indexed_drift_is_stale() {
    use std::sync::atomic::Ordering::Relaxed;
    let stale = &crate::counters::translation_stale_source;
    let before = stale.load(Relaxed);
    let t =
        Table::parse("context\tsource\ttarget\nui\tx\tA\nb/e\tx\tB\nb/e#1\tx\tC\nb/e#2@3\tx\tD");
    for (key, count) in [
        ("ui", 0),
        ("b/e", 0),
        ("b/e#9", 0),
        ("b/e#1", 1),
        ("b/e#2@3", 2),
    ] {
        assert!(translate(Some(&t), &Context::Entry(key.into()), "y").is_none());
        assert_eq!(stale.load(Relaxed), before + count);
    }
}

#[test]
fn event_lines_are_entry_specific() {
    let lines = [
        ("観測員", "观测员"),
        ("「雨雲が見えます。", "「能看到雨云。"),
        ("　傘を持ってください」", "　请带上伞」"),
    ];
    let mut map = String::from("context\tsource\ttarget");
    for (line, target) in lines {
        map.push_str(&format!("\nev0100.box/ev0101.txt\t{line}\t{target}"));
    }
    let table = Table::parse(&map);
    let ctx = Context::Entry("ev0100.box/ev0101.txt".into());
    for (line, target) in lines {
        let source = format!("[f9S30e0u]{line}");
        assert_eq!(
            translate(Some(&table), &ctx, &source),
            Some(format!("[f9S30e0u]{target}"))
        );
        assert!(
            translate(
                Some(&table),
                &Context::Entry("ev0100.box/ev0107.txt".into()),
                &source
            )
            .is_none()
        );
    }
}

#[test]
fn reflow_and_shared_opener() {
    let ctx = Context::Entry("pro.box/pro.txt".into());
    let lines = [
        "　昨夜、山頂の観測所から届いた新しい天気予",
        "　報によれば、明日の午後には谷を覆っている",
        "　霧がすっかり晴れるそうだ。",
    ];
    let z = "　据昨晚山顶观测站发来的最新天气预报，笼罩山谷的浓雾明天下午就会彻底散去。";
    let t = Table::parse(&format!(
        "context\tsource\ttarget\npro.box/pro.txt\t{}\t{z}",
        lines.join("\\n")
    ));
    let mut output = Vec::new();
    for line in lines {
        let result = translate(Some(&t), &ctx, &format!("[f9s6e0u]{line}")).unwrap();
        output.push(result.strip_prefix("[f9s6e0u]").unwrap().to_owned());
    }
    assert!(output[1].starts_with('　'));
    assert_eq!(output[2], "　");
    assert_eq!(
        format!("{}{}", output[0], output[1].trim_start_matches('　')),
        z
    );
    let t = Table::parse(
        "context\tsource\ttarget\npro.box/pro.txt\t「班長。\\nいいですか」\t「班长。\\n可以吗？」\npro.box/pro.txt\t「班長。\\nもう\\n帰ります」\t「班长。\\n我要回去了。」\npro.box/pro.txt\t「班長。\\n今日は\\n何を\\nしますか」\t「班长。\\n今天做什么？」",
    );
    for (tail, expected) in [
        (&["いいですか」"][..], "可以吗？」"),
        (&["もう", "帰ります」"][..], "我要回去了。」"),
        (&["今日は", "何を", "しますか」"][..], "今天做什么？」"),
    ] {
        let get = |s: &str| translate(Some(&t), &ctx, &format!("[f9S30e0u]{s}")).unwrap();
        assert_eq!(get("「班長。"), "[f9S30e0u]「班长。");
        assert_eq!(get(tail[0]), format!("[f9S30e0u]{expected}"));
        for line in &tail[1..] {
            assert_eq!(get(line), "[f9S30e0u]　");
        }
    }
}

#[test]
fn rejected_opener_does_not_suppress_the_next_line() {
    let t = Table::parse("context\tsource\ttarget\nb/e\tone\\ntwo\t[s3]combined");
    let ctx = Context::Entry("b/e".into());
    assert!(translate(Some(&t), &ctx, "[f9]one").is_none());
    assert!(translate(Some(&t), &ctx, "[f9]two").is_none());
}
