#[path = "../../aoi-core/tests/support/orbit.rs"]
mod orbit;

use aoi_core::{adapter::Result, profile::Profile, session::SemanticAction};
use aoi_runtime_crux::Session;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn session(dir: &Path) -> Result<Session> {
    Session::new(
        Box::new(orbit::TestScriptTitle::default()),
        Profile::open(dir)?,
        Default::default(),
        Default::default(),
    )
}
fn input(target: &str, value: Value) -> SemanticAction {
    SemanticAction {
        target: target.into(),
        value,
        ..Default::default()
    }
}

#[test]
fn cancellation_stale_completion_and_continuation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut s = session(tmp.path())?;
    let first = s.dispatch(input("films", Value::Null));
    assert!(first.diag.accepted);
    let id = first.view.projection.values["media_request_id"].clone();
    assert!(s.dispatch(input("save", json!("start"))).diag.accepted);
    let second = s.dispatch(input("movie:skip", id.clone()));
    let id2 = second.view.projection.values["media_request_id"].clone();
    assert!(second.diag.accepted && id != id2);
    let stale = s.dispatch(input("movie:complete", id));
    assert!(!stale.diag.accepted);
    assert_eq!(stale.view.screen_rev, second.view.screen_rev);
    let restored = s.dispatch(input("restore", Value::Null));
    assert!(restored.diag.accepted);
    let replacement = restored.view.projection.values["media_request_id"].clone();
    assert_ne!(id2, replacement);
    assert!(!s.dispatch(input("movie:complete", id2)).diag.accepted);
    let mut old = input("movie:complete", replacement.clone());
    old.expected_rev = Some(1);
    assert!(!s.dispatch(old).diag.accepted);
    let next = s.dispatch(input("movie:complete", replacement));
    assert!(next.diag.accepted);
    let end = s.dispatch(input(
        "movie:complete",
        next.view.projection.values["media_request_id"].clone(),
    ));
    assert!(end.diag.accepted);
    assert_eq!(end.view.projection.values["movie_active"], false);
    Ok(())
}

#[test]
fn failed_publish_preserves_slot_view_and_revision_then_retries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut s = session(dir.path())?;
    assert!(s.dispatch(input("films", Value::Null)).diag.accepted);
    assert!(s.dispatch(input("save", json!("before"))).diag.accepted);
    let slot = dir.path().join("slot_00.json");
    let old = fs::read(&slot)?;
    let view = serde_json::to_value(s.observe())?;
    // A directory in place of the global profile makes commit fail after staging.
    let global = dir.path().join("global.json");
    let backup = dir.path().join("backup.json");
    fs::rename(&global, &backup)?;
    fs::create_dir(&global)?;
    let save = input("save", json!("after"));
    let rejected = s.dispatch(save.clone());
    assert!(!rejected.diag.accepted && !rejected.diag.reason.is_empty());
    assert!(rejected.audio.is_empty());
    assert_eq!(view, serde_json::to_value(rejected.view)?);
    assert_eq!(fs::read(&slot)?, old);
    fs::remove_dir(&global)?;
    fs::rename(&backup, &global)?;
    let accepted = s.dispatch(save);
    assert!(accepted.diag.accepted);
    assert_eq!(
        accepted.view.screen_rev,
        view["screen_rev"].as_u64().unwrap() + 1
    );
    assert_eq!(Profile::open(dir.path())?.load(0)?.unwrap().note, "after");
    Ok(())
}

#[cfg(windows)]
#[test]
fn sharing_violation_during_slot_replace_rolls_back_earlier_file() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = tempfile::tempdir()?;
    let mut s = session(tmp.path())?;
    assert!(s.dispatch(input("films", Value::Null)).diag.accepted);
    assert!(s.dispatch(input("save", json!("old"))).diag.accepted);
    let global = tmp.path().join("global.json");
    let slot = tmp.path().join("slot_00.json");
    // Changing whitespace makes an accidental rewrite of the global file visible.
    let mut prior = fs::read(&global)?;
    prior.push(b'\n');
    fs::write(&global, &prior)?;
    let old = fs::read(&slot)?;
    let view = serde_json::to_value(s.observe())?;
    // FILE_SHARE_READ | FILE_SHARE_WRITE allows reading but prevents replacement.
    let locked = fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&slot)?;
    let action = input("save", json!("new"));
    let failed = s.dispatch(action.clone());
    assert!(!failed.diag.accepted, "slot replacement should have failed");
    assert!(failed.audio.is_empty());
    assert_eq!(serde_json::to_value(failed.view)?, view);
    assert_eq!(fs::read(&slot)?, old);
    assert_eq!(fs::read(&global)?, prior);
    drop(locked);
    assert!(s.dispatch(action).diag.accepted);
    assert_ne!(fs::read(&global)?, prior);
    assert_eq!(Profile::open(tmp.path())?.load(0)?.unwrap().note, "new");
    Ok(())
}

#[test]
fn visual_events_invalidate_inputs_without_mutating_other_sessions() -> Result<()> {
    let a = tempfile::tempdir()?;
    let b = tempfile::tempdir()?;
    let mut first = session(a.path())?;
    let second = session(b.path())?;
    let before = first.observe();
    let mut stale = input("films", Value::Null);
    stale.policy_gen = Some(before.policy_gen);
    let after = first.set_translations(Default::default());
    assert_eq!(after.screen_rev, before.screen_rev);
    assert_eq!(after.policy_gen, before.policy_gen + 1);
    assert!(!first.dispatch(stale).diag.accepted);
    let on = first.set_streamer(true);
    assert_eq!(on.screen_rev, before.screen_rev + 1);
    assert!(first.settings().streamer);
    assert!(!second.policy().active);
    assert_eq!(second.observe().policy_gen, before.policy_gen);
    assert_eq!(first.set_streamer(true).screen_rev, on.screen_rev);
    Ok(())
}
