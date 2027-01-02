#[path = "../../aoi-core/tests/support/orbit.rs"]
mod orbit;
use aoi_core::{
    profile::{Profile, Progress},
    script_rt::{self, SlotInvokeMode, SlotStart},
    session::{SemanticAction, StepResult},
};
use aoi_runtime_crux::Session;
use orbit::TestScriptTitle;
use serde_json::{Value, json};
use std::path::Path;

fn open(root: &Path, id: &str, title: TestScriptTitle) -> Session {
    Session::new(
        Box::new(title),
        Profile::open_title(root, id).unwrap(),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}
fn action(target: &str, value: Value) -> SemanticAction {
    SemanticAction {
        target: target.into(),
        item_id: (target == "choose").then(|| format!("choice_{value}")),
        value,
        ..Default::default()
    }
}
fn send(s: &mut Session, target: &str, value: Value) -> StepResult {
    let step = s.dispatch(action(target, value));
    assert!(step.diag.accepted, "{target}: {}", step.diag.reason);
    step
}
fn reject(s: &mut Session, target: &str, value: Value) -> String {
    let before = json!(s.observe());
    let step = s.dispatch(action(target, value));
    assert!(!step.diag.accepted && step.audio.is_empty());
    assert_eq!(before, json!(step.view));
    step.diag.reason
}
fn field(s: &Session, key: &str) -> Value {
    s.observe().projection.values[key].clone()
}

#[test]
fn initial_audio_is_filtered_after_autoload_and_drained_once() {
    let root = tempfile::tempdir().unwrap();
    let profile = Profile::open(root.path()).unwrap();
    let mut p = Progress {
        boundary: aoi_core::vm::runtime::Boundary::Movie("clip".into()),
        ..Default::default()
    };
    p.vm.bgm = Some(7);
    profile.save(0, String::new(), &p).unwrap();
    let mut session = Session::new(
        Box::<TestScriptTitle>::default(),
        profile,
        aoi_core::streamer::StreamerPolicy {
            active: true,
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    assert_eq!(
        json!(session.take_initial_audio()),
        json!([{"channel":"bgm","cue":"7"}])
    );
    assert!(session.take_initial_audio().is_empty());
}

#[test]
fn wait_and_skip_resume_once() {
    let root = tempfile::tempdir().unwrap();
    for skip in [false, true] {
        let mut s = open(root.path(), "orbit", Default::default());
        send(&mut s, "begin", json!("signal"));
        for n in [0, 4] {
            assert!(send(&mut s, "tick", json!(n)).audio.is_empty());
            assert_eq!(field(&s, "history"), json!([]));
        }
        let step = if skip {
            send(&mut s, "advance", Value::Null)
        } else {
            send(&mut s, "tick", json!(1))
        };
        assert_eq!(step.audio.len(), 1);
        assert_eq!(step.audio[0].cue, "tone.wav");
        send(&mut s, "tick", json!(100));
        assert_eq!(field(&s, "history"), json!(["Signal acquired"]));
    }
}

#[test]
fn nested_wait_restores_local_and_gosub_return_pc() {
    let root = tempfile::tempdir().unwrap();
    let mut s = open(root.path(), "orbit", Default::default());
    send(&mut s, "begin", json!("parent"));
    assert_eq!(field(&s, "local"), 42);
    send(&mut s, "advance", Value::Null);
    send(&mut s, "relay", Value::Null);
    assert_eq!(field(&s, "local"), 7);
    send(&mut s, "tick", json!(4));
    assert_eq!(field(&s, "history"), json!(["Calling"]));
    send(&mut s, "tick", json!(1));
    assert_eq!(field(&s, "caption"), "Relay");
    send(&mut s, "save", json!("nested"));
    let mut s = open(root.path(), "orbit", Default::default());
    send(&mut s, "advance", Value::Null);
    assert_eq!(field(&s, "local"), 42);
    assert_eq!(
        field(&s, "history"),
        json!(["Calling", "Relay", "Returned"])
    );
}

#[test]
fn standalone_guard_first_visit_and_missing_registered_target() {
    let root = tempfile::tempdir().unwrap();
    for missing in [false, true] {
        let mut title = TestScriptTitle::default();
        if missing {
            title.0.remove("guide");
        }
        let mut s = open(root.path(), "orbit", title);
        send(&mut s, "begin", json!("dock"));
        assert_eq!(reject(&mut s, "visit", Value::Null), "locked");
        assert_eq!(field(&s, "history"), json!([]));
        send(&mut s, "enable", Value::Null);
        if missing {
            assert!(reject(&mut s, "visit", Value::Null).contains("missing script"));
            continue;
        }
        send(&mut s, "visit", Value::Null);
        assert_eq!(field(&s, "visits"), 0);
        assert_eq!(
            send(&mut s, "advance", Value::Null)
                .view
                .projection
                .screen_id,
            "Lobby"
        );
        assert_eq!(field(&s, "visits"), 1);
        reject(&mut s, "advance", Value::Null);
        send(&mut s, "visit", Value::Null);
        assert_eq!(field(&s, "visits"), 2);
        assert_eq!(field(&s, "history"), json!(["Welcome"]));
    }
}

#[test]
fn optional_slot_only_allows_absent_registration() {
    let mut p = Progress::default();
    let start = |p: &mut Progress, optional| {
        script_rt::prepare_event_slot(
            &Default::default(),
            p,
            77,
            SlotInvokeMode::Standalone,
            optional,
            "dock",
        )
    };
    assert_eq!(
        start(&mut p, true).unwrap(),
        SlotStart::OptionalUnregistered
    );
    assert!(start(&mut p, false).is_err());
    p.vm.boxes.insert(77, "missing".into());
    assert!(start(&mut p, true).is_err());
}

#[test]
fn choices_write_back_once_and_replay_is_read_only() {
    let root = tempfile::tempdir().unwrap();
    let mut s = open(root.path(), "orbit", Default::default());
    send(&mut s, "begin", json!("vote"));
    reject(&mut s, "advance", Value::Null);
    reject(&mut s, "choose", json!(2));
    send(&mut s, "choose", json!(1));
    assert_eq!(field(&s, "global"), 1);
    send(&mut s, "choose", json!(1));
    assert_eq!(field(&s, "caption"), "Far");
    reject(&mut s, "choose", json!(0));
    assert_eq!(field(&s, "vote"), 1);
    send(&mut s, "save", json!("vote"));
    let mut s = open(root.path(), "orbit", Default::default());
    assert_eq!(field(&s, "global"), 1);
    send(&mut s, "advance", Value::Null);
    let read = field(&s, "read");
    assert_eq!(read, json!(["vote#7"]));
    send(&mut s, "replay", Value::Null);
    send(&mut s, "choose", json!(0));
    assert_eq!(field(&s, "vote"), 0);
    assert_eq!(field(&s, "caption"), "Echo");
    assert_eq!(field(&s, "global"), 1);
    assert_eq!(field(&s, "read"), read);
}

#[test]
fn consecutive_movies_reject_late_completions() {
    let root = tempfile::tempdir().unwrap();
    for action in ["movie:complete", "movie:skip"] {
        let mut s = open(root.path(), "orbit", Default::default());
        send(&mut s, "begin", json!("films"));
        let first = field(&s, "media_request_id");
        send(&mut s, action, first.clone());
        let second = field(&s, "media_request_id");
        assert_ne!(first, second);
        send(&mut s, "tick", json!(100));
        assert!(reject(&mut s, "movie:complete", first).contains("stale"));
        reject(&mut s, "movie:skip", json!("invalid"));
        reject(&mut s, "movie:complete", Value::Null);
        assert_eq!(s.movie_request_id(), second.as_u64());
        assert_eq!(field(&s, "history"), json!([]));
        send(&mut s, "movie:complete", second);
        assert_eq!(field(&s, "history"), json!(["Credits"]));
    }
}

#[test]
fn independent_profiles_share_rules_and_isolate_slot_zero() {
    let root = tempfile::tempdir().unwrap();
    for id in ["orbit", "lunar"] {
        let mut s = open(root.path(), id, Default::default());
        send(&mut s, "begin", json!("signal"));
        send(&mut s, "tick", json!(4));
        assert_eq!(field(&s, "caption"), "");
        send(&mut s, "tick", json!(1));
        assert_eq!(field(&s, "caption"), "Signal acquired");
        send(&mut s, "advance", Value::Null);
        send(&mut s, "advance", Value::Null);
        send(&mut s, "begin", json!("films"));
        let first = field(&s, "media_request_id");
        send(&mut s, "movie:skip", first.clone());
        reject(&mut s, "movie:complete", first);
        let second = field(&s, "media_request_id");
        send(&mut s, "movie:complete", second);
        send(&mut s, "advance", Value::Null);
        send(&mut s, "begin", json!("vote"));
        let index = usize::from(id == "orbit");
        send(&mut s, "choose", json!(index));
        send(&mut s, "choose", json!(index));
        send(&mut s, "save", json!(id));
        send(&mut s, "advance", Value::Null);
        if index == 0 {
            send(&mut s, "advance", Value::Null);
        }
        reject(&mut s, "begin", json!("invalid"));
    }
    for (id, line) in [("orbit", "Far"), ("lunar", "Near")] {
        let profile = Profile::open_title(root.path(), id).unwrap();
        assert_eq!(profile.load(0).unwrap().unwrap().note, id);
        let s = open(root.path(), id, Default::default());
        assert_eq!(field(&s, "caption"), line);
    }
}

#[test]
fn legacy_progress_defaults_request_counter() {
    let mut old = json!(Progress::default());
    old.as_object_mut().unwrap().remove("media_request_id");
    assert_eq!(
        serde_json::from_value::<Progress>(old)
            .unwrap()
            .media_request_id,
        0
    );
}

#[test]
fn restore_does_not_reissue_a_live_movie_id() {
    let root = tempfile::tempdir().unwrap();
    let mut s = open(root.path(), "orbit", Default::default());
    send(&mut s, "begin", json!("signal"));
    send(&mut s, "tick", json!(5));
    send(&mut s, "save", json!("before"));
    for _ in 0..2 {
        send(&mut s, "advance", Value::Null);
    }
    send(&mut s, "begin", json!("films"));
    let old = field(&s, "media_request_id");
    send(&mut s, "restore", Value::Null);
    for _ in 0..2 {
        send(&mut s, "advance", Value::Null);
    }
    send(&mut s, "begin", json!("films"));
    reject(&mut s, "movie:complete", old);
}

#[test]
fn restored_movie_gets_a_fresh_request_above_both_ids() {
    let root = tempfile::tempdir().unwrap();
    let mut s = open(root.path(), "orbit", Default::default());
    send(&mut s, "begin", json!("films"));
    let saved = field(&s, "media_request_id");
    send(&mut s, "save", json!("first film"));
    assert_eq!(field(&s, "media_request_id"), saved);
    send(&mut s, "movie:complete", saved.clone());
    let live = field(&s, "media_request_id");
    assert!(live.as_u64().unwrap() > saved.as_u64().unwrap());
    send(&mut s, "restore", Value::Null);
    let fresh = field(&s, "media_request_id");
    assert!(fresh.as_u64().unwrap() > live.as_u64().unwrap());
    send(&mut s, "tick", json!(10));
    assert_eq!(field(&s, "media_request_id"), fresh);
    reject(&mut s, "movie:complete", saved.clone());
    reject(&mut s, "movie:skip", live);
    send(&mut s, "movie:complete", fresh.clone());
    let next = field(&s, "media_request_id");
    assert!(next.as_u64().unwrap() > fresh.as_u64().unwrap());
    send(&mut s, "movie:complete", next);
    assert_eq!(field(&s, "caption"), "Credits");

    let mut cold = open(root.path(), "orbit", Default::default());
    let reloaded = field(&cold, "media_request_id");
    assert!(reloaded.as_u64().unwrap() > saved.as_u64().unwrap());
    reject(&mut cold, "movie:complete", saved);
    send(&mut cold, "movie:skip", reloaded);
}

#[test]
fn streamer_filters_roles_and_archive_independently_of_bus() {
    let root = tempfile::tempdir().unwrap();
    let mut s = open(root.path(), "orbit", Default::default());
    s.set_streamer(true);
    let step = send(&mut s, "receive", Value::Null);
    assert!(step.audio.is_empty());
    assert_eq!(field(&s, "operator"), "[Hidden]");
    assert!(send(&mut s, "advance", Value::Null).audio.is_empty());
    assert_eq!(field(&s, "caption"), "[Hidden]");
    send(&mut s, "advance", Value::Null);
    assert_eq!(field(&s, "caption"), "Next");
    s.set_streamer(false);
    assert_eq!(field(&s, "operator"), "Pilot");
}
