use super::*;

fn table(rows: &str) -> Table {
    Table::parse(&format!("{HEADER}\n{rows}"))
}
fn run(source: &[&str], target: &str) -> Vec<String> {
    let t = table(&format!("b/e\t{}\t{}", source.join("\\n"), target));
    assert_eq!((t.invalid, t.conflicts), (0, 0));
    let mut state = SequenceState::default();
    source
        .iter()
        .map(|s| match state.lookup(&t, "b/e", s, s) {
            Match::Hit(z, MULTILINE) => z.to_owned(),
            m => panic!("unexpected {m:?}"),
        })
        .collect()
}
#[test]
fn escapes_and_templates() {
    let text = "a\\n\tb|c";
    let t = table(&format!(
        "ui\t{}\t{}\nb/e\ta\\nb\t",
        escape(text),
        escape(text)
    ));
    assert_eq!(
        t.lookup("ui", text, text),
        Match::Hit(text, "translation_hit_ui")
    );
    assert_eq!(t.lookup("b/e", "a", "a"), Match::Miss);
    assert_eq!(t.count(), 2);
    for row in [
        "ui\tx\\\ty",
        "ui\tx\tz\\",
        "ui\tx\\q\ty",
        "ui\tx\t\\r",
        "ui\tx\\n\ty",
        "b/e\tx\tA\\nB",
        "b/e\tx\\ny\t1\\n2\\n3",
    ] {
        assert_eq!(table(row).invalid, 1, "{row}");
    }
    let legacy = Table::parse("source\ttarget\na\\b\tc\\d");
    assert_eq!(
        legacy.lookup("", "a\\b", ""),
        Match::Hit("c\\d", "translation_hit_legacy")
    );
}
#[test]
fn explicit_and_automatic_slots() {
    assert_eq!(
        run(&["昨日買った", "本を読んだ。"], "我读了昨天买的书。"),
        ["我读了昨天买的书。", ""]
    );
    assert_eq!(
        run(
            &["先生が", "昨日くれた", "手紙を読んだ。"],
            "我读了老师昨天给我的信。"
        ),
        ["我读了老师昨天给我的信。", "", ""]
    );
    assert_eq!(
        run(
            &["彼が", "昨日ここで", "拾った本を", "読んだ。"],
            "我读了他昨天在这里捡到的书。"
        ),
        ["我读了他昨天在这里捡到的书。", "", "", ""]
    );
    assert_eq!(
        run(&["一", "　二", "三", "四"], "「甲\\n乙\\n　丙」"),
        ["「甲", "乙", "　丙」", ""]
    );
    assert_eq!(run(&["a", "b"], "\\n尾"), ["", "尾"]);
}
#[test]
fn kinsoku_and_width() {
    let src = ["a", "b"];
    for c in "。！？、，；：」』”）…".chars() {
        let z = format!("{}{c}后", "字".repeat(23));
        let lines = run(&src, &z);
        assert!(!lines[1].starts_with(c));
        assert_eq!(lines.concat(), z);
    }
    for c in "「『“（".chars() {
        let z = format!("{}{c}后文", "字".repeat(22));
        let lines = run(&src, &z);
        assert!(!lines[0].ends_with(c));
        assert_eq!(lines.concat(), z);
    }
    let z = format!("{}，{}", "甲".repeat(14), "乙".repeat(13));
    assert!(run(&src, &z)[0].ends_with('，'));
    for ch in ["a", "ｶ"] {
        let lines = run(&src, &ch.repeat(47));
        assert_eq!(lines[0], ch.repeat(46));
    }
    assert_eq!(
        run(&[&"あ".repeat(26), "b"], &"字".repeat(27))[0],
        "字".repeat(26)
    );
}
#[test]
fn indent_and_lossless_expansion() {
    for first in ["「", "『", "“", "　"] {
        let z = format!("{first}{}", "字".repeat(60));
        let lines = run(&["a", "　b", "c"], &z);
        assert_eq!(lines[0].chars().count(), 23);
        assert!(
            lines[1..]
                .iter()
                .all(|s| s.starts_with('　') && s.chars().count() <= 23)
        );
        assert_eq!(
            format!("{}{}{}", lines[0], &lines[1][3..], &lines[2][3..]),
            z
        );
    }
    for n in 2..=4 {
        let src = ["一", "二", "三", "四"];
        for len in [47usize, 95, 201, 1001] {
            let z = "文".repeat(len);
            let lines = run(&src[..n], &z);
            assert_eq!(lines.concat(), z);
            assert_eq!(
                lines.iter().map(|s| s.chars().count()).max(),
                Some(23.max(len.div_ceil(n)))
            );
        }
        let z = "「例」。甲，乙（丙）…ABC".repeat(60);
        assert_eq!(run(&src[..n], &z).concat(), z);
    }
}
#[test]
fn candidates_and_conflicts() {
    let row = "b/e\ta\\nb\tA\\nB";
    let t = table(&format!("{row}\n{row}\nb/e\ta\\nc\tA\\nC\nb/e\ta\tA"));
    assert_eq!((t.count(), t.conflicts), (3, 0));
    let mut state = SequenceState::default();
    for (s, z) in [("a", "A"), ("c", "C"), ("a", "A"), ("b", "B")] {
        assert_eq!(state.lookup(&t, "b/e", s, s), Match::Hit(z, MULTILINE));
    }
    for (other, conflicts) in [("a\\nb\tX", 1), ("a\\nc\tX", 0), ("a\tX", 0)] {
        let t = table(&format!("{row}\nb/e\t{other}"));
        assert_eq!(t.conflicts, conflicts);
        assert_eq!(state.lookup(&t, "b/e", "a", "a"), Match::Ambiguous);
        assert_ne!(
            state.lookup(&t, "b/e", "b", "b"),
            Match::Hit("B", MULTILINE)
        );
    }
    let t = table(&format!("{row}\nb/e\ta\\nb\\nc\tA\\nX\\nC"));
    assert_eq!(
        state.lookup(&t, "b/e", "a", "a"),
        Match::Hit("A", MULTILINE)
    );
    assert_eq!(state.lookup(&t, "b/e", "b", "b"), Match::Ambiguous);
    assert_eq!(state.lookup(&t, "b/e", "c", "c"), Match::Miss);
}
#[test]
fn replay_interruption_and_ui() {
    let t = table("b/e\ta\\nb\\nc\tA\\nB\\nC\nb/e\tx\\ny\tX\\nY\nui\tu\tU\nb/f\tb\tother");
    let mut state = SequenceState::default();
    let mut get = |ctx, s| state.lookup(&t, ctx, s, s);
    for (s, z) in [("a", "A"), ("b", "B"), ("c", "C")] {
        assert_eq!(get("b/e", s), Match::Hit(z, MULTILINE));
        assert_eq!(get("ui", "u"), Match::Hit("U", "translation_hit_ui"));
        assert_eq!(get("b/e", s), Match::Hit(z, MULTILINE));
    }
    assert_eq!(get("b/e", "b"), Match::Miss);
    get("b/e", "a");
    assert_eq!(get("b/e", "x"), Match::Hit("X", MULTILINE));
    assert_eq!(get("b/e", "y"), Match::Hit("Y", MULTILINE));
    get("b/e", "a");
    assert_eq!(
        get("b/f", "b"),
        Match::Hit("other", "translation_hit_context")
    );
    assert_eq!(get("b/e", "b"), Match::Miss);
    get("b/e", "a");
    assert_eq!(get("b/e", "c"), Match::Miss);
    assert_eq!(get("b/e", "b"), Match::Miss);
}
