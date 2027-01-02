use aoi_core::{
    adapter::{Result, TitleAdapter},
    profile::{Profile, Progress},
    session::*,
    streamer::StreamerPolicy,
    text::Translations,
    vm::runtime::{Boundary, Program, Vm, VmHost},
};
use aoi_runtime_crux::Session;
use proptest::prelude::*;
use serde_json::{Value, json};
#[derive(Default)]
struct Fixture(Program);
impl VmHost for Fixture {
    fn execute(
        &self,
        _: &aoi_core::vm::Instruction,
        _: &mut aoi_core::vm::calc::Vars,
        _: &mut aoi_core::vm::runtime::Stage,
        state: &mut Value,
        _: &mut aoi_core::vm::prng::Random,
    ) -> std::result::Result<Option<Boundary>, aoi_core::vm::runtime::VmError> {
        *state = json!(state.as_u64().unwrap_or_default() + 1);
        Ok(Some(Boundary::Custom("step".into())))
    }
}
impl TitleAdapter for Fixture {
    fn program(&self) -> &Program {
        &self.0
    }
    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()> {
        vm.start(route);
        Ok(())
    }
    fn classify(&self, _: &mut StreamerPolicy) {}
    fn voice(&self, _: &str) -> Option<String> {
        None
    }
    fn validate_state(&self, v: &Value) -> Result<()> {
        if v.is_null() || v.is_u64() {
            Ok(())
        } else {
            Err("invalid state".into())
        }
    }
    fn project(
        &self,
        p: &Progress,
        _: &Profile,
        _: &StreamerPolicy,
        _: &Translations,
    ) -> TitleProjection {
        TitleProjection {
            screen_id: "sample".into(),
            values: [("n".into(), p.title_state.clone())].into(),
            available_actions: [
                "save".into(),
                "next".into(),
                "begin".into(),
                "advance".into(),
                "restore".into(),
            ]
            .into(),
            ..Default::default()
        }
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        _: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        if matches!(a.target.as_str(), "begin" | "advance" | "restore") {
            return Ok(None);
        }
        p.title_state = a.value.clone();
        p.boundary = Boundary::Custom("sample".into());
        p.checkpoint = Some("sample".into());
        if a.target == "save" {
            profile.save(0, a.value.as_str().unwrap_or_default().into(), p)?;
        }
        Ok(Some(vec![AudioCmd {
            source: None,
            channel: "voice".into(),
            cue: "sample".into(),
        }]))
    }
}
fn open(dir: &std::path::Path) -> Result<Session> {
    Session::new(
        Box::<Fixture>::default(),
        Profile::open_title(dir, "test")?,
        Default::default(),
        Default::default(),
    )
}
#[test]
fn vm_host_state_survives_boundaries() {
    use aoi_assets::aoimy01::{HostOpcode, Instruction, Opcode};
    use aoi_core::vm::runtime::Script;
    let code = (0..2)
        .map(|pc| Instruction {
            pc,
            end_pc: pc + 1,
            opcode: Opcode::Host(HostOpcode {
                byte: 1,
                arity: 0,
                name: "sample",
            }),
            operands: vec![],
            target: None,
        })
        .collect();
    let script = Script {
        path: "sample".into(),
        code,
    };
    let fixture = Fixture([("sample".into(), vec![script])].into());
    let dir = tempfile::tempdir().unwrap();
    let mut game = Session::new(
        Box::new(fixture),
        Profile::open_title(dir.path(), "sample").unwrap(),
        Default::default(),
        Default::default(),
    )
    .unwrap();
    for (target, n) in [("begin", 1), ("advance", 2)] {
        let step = game.dispatch(SemanticAction {
            target: target.into(),
            value: json!("sample"),
            ..Default::default()
        });
        assert!(step.diag.accepted);
        assert_eq!(step.view.projection.values["n"], n);
    }
}

proptest! {
    #[test]
    fn revisions(events in prop::collection::vec((any::<u16>(),any::<bool>(),any::<bool>()),1..40)) {
        let dir = tempfile::tempdir().unwrap();
        let mut game = open(dir.path()).unwrap();
        for (n, stale, masked) in events {
            let before = game.set_streamer(masked);
            let step = game.dispatch(SemanticAction {
                target: "next".into(),
                expected_rev: Some(before.screen_rev - u64::from(stale)),
                policy_gen: Some(before.policy_gen),
                value: json!(n),
                ..Default::default()
            });
            prop_assert_eq!(step.diag.accepted, !stale);
            prop_assert_eq!(step.audio.len(), usize::from(!masked && !stale));
            prop_assert_eq!(step.view.screen_rev, before.screen_rev + u64::from(!stale));
            prop_assert_eq!(json!(game.observe()), json!(step.view));
            if stale {
                prop_assert_eq!(json!(before), json!(game.observe()));
            }
        }
    }
}
#[test]
fn validated_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let mut game = open(dir.path()).unwrap();
    assert!(
        game.dispatch(SemanticAction {
            target: "save".into(),
            value: json!(42),
            ..Default::default()
        })
        .diag
        .accepted
    );
    assert_eq!(
        open(dir.path()).unwrap().observe().projection.values["n"],
        42
    );
    let profile = Profile::open_title(dir.path(), "test").unwrap();
    let mut p = profile.load(0).unwrap().unwrap().progress;
    p.title_state = json!("corrupt");
    profile.save(0, String::new(), &p).unwrap();
    assert!(open(dir.path()).is_err());
    let before = json!(game.observe());
    let restore = game.dispatch(SemanticAction {
        target: "restore".into(),
        ..Default::default()
    });
    assert!(!restore.diag.accepted);
    assert_eq!(before, json!(game.observe()));
    assert!(
        Profile::open_title(dir.path(), "other")
            .unwrap()
            .load(0)
            .unwrap()
            .is_none()
    );
}

type ObservedProgress = std::rc::Rc<std::cell::RefCell<Progress>>;
struct Timeline(Program, ObservedProgress);
impl VmHost for Timeline {}
impl TitleAdapter for Timeline {
    fn validate_state(&self, v: &Value) -> Result<()> {
        if v.is_null() || v["modal"].is_boolean() {
            Ok(())
        } else {
            Err("invalid modal".into())
        }
    }
    fn program(&self) -> &Program {
        &self.0
    }
    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()> {
        vm.start(route);
        Ok(())
    }
    fn voice(&self, _: &str) -> Option<String> {
        None
    }
    fn classify(&self, s: &mut StreamerPolicy) {
        s.sensitive
            .extend(["se/private", "clip/frame", "sample#6"].map(String::from));
    }
    fn project(
        &self,
        p: &Progress,
        _: &Profile,
        _: &StreamerPolicy,
        _: &Translations,
    ) -> TitleProjection {
        self.1.replace(p.clone());
        let modal = p.title_state["modal"] == true;
        let mut v = TitleProjection {
            screen_id: match p.boundary {
                Boundary::Wait(_) => "wait",
                Boundary::Movie(_) => "movie",
                Boundary::Line(_) => "line",
                _ => "idle",
            }
            .into(),
            modal: modal.then(|| "prompt".into()),
            values: [
                ("elapsed".into(), json!(p.elapsed)),
                ("request".into(), json!(p.media_request_id)),
            ]
            .into(),
            ..Default::default()
        };
        if modal {
            v.available_actions
                .extend(["confirm", "cancel"].map(String::from));
        } else {
            v.available_actions
                .extend(["begin", "save", "restore", "click"].map(String::from));
            match p.boundary {
                Boundary::Wait(_) => v
                    .available_actions
                    .extend(["tick", "advance"].map(String::from)),
                Boundary::Movie(_) => {
                    v.available_actions.insert("movie:complete".into());
                    v.tracks.insert(
                        "movie".into(),
                        aoi_core::blueprint::MediaId {
                            archive: "clip".into(),
                            entry: "frame".into(),
                        },
                    );
                }
                Boundary::Line(_) => {
                    v.available_actions.insert("advance".into());
                }
                _ => {}
            }
        }
        v
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        _: &mut Profile,
        _: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        match a.target.as_str() {
            "click" => p.title_state["modal"] = true.into(),
            "confirm" | "cancel" => {
                p.title_state["modal"] = false.into();
                if a.target == "confirm" {
                    p.title_state["count"] =
                        json!(p.title_state["count"].as_u64().unwrap_or(0) + 1);
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(vec![]))
    }
}

fn timeline(dir: &std::path::Path) -> (Session, ObservedProgress) {
    use aoi_core::vm::{Instruction, Opcode, Operand, Value as Arg, runtime::Script};
    let code = [
        (Opcode::Wait, vec![Arg::Integer(5)]),
        (Opcode::Movie, vec![Arg::Text("frame".into())]),
        (Opcode::Se, vec![Arg::Text("private".into())]),
        (
            Opcode::Name,
            vec![
                Arg::Text("Guide".into()),
                Arg::Text("voice".into()),
                Arg::Omitted,
            ],
        ),
        (Opcode::Text, vec![Arg::Text("Sample".into())]),
        (Opcode::Cr, vec![]),
    ]
    .into_iter()
    .enumerate()
    .map(|(pc, (opcode, args))| Instruction {
        pc,
        end_pc: pc + 1,
        opcode,
        target: None,
        operands: args
            .into_iter()
            .map(|value| Operand {
                tag: 0,
                value,
                indirect: vec![],
            })
            .collect(),
    })
    .collect();
    let script = Script {
        path: "sample".into(),
        code,
    };
    let observed = ObservedProgress::default();
    let game = Session::new(
        Box::new(Timeline(
            [("sample".into(), vec![script])].into(),
            observed.clone(),
        )),
        Profile::open(dir).unwrap(),
        StreamerPolicy {
            root: dir.into(),
            ..Default::default()
        },
        Default::default(),
    )
    .unwrap();
    (game, observed)
}

fn run_session(events: Vec<(u8, bool, u64)>) {
    let dir = tempfile::tempdir().unwrap();
    let (mut game, observed) = timeline(dir.path());
    let mut saved = false;
    let mut send = |target: &str, value: Value, stale: bool, on: bool| {
        let before = game.set_streamer(on);
        let view = &before.projection;
        let id = view.values["request"].as_u64().unwrap();
        if view.screen_id == "movie" {
            assert!(!view.values.contains_key("media_request_id"));
            assert_eq!(game.movie_request_id(), Some(id));
        }
        let ok = !stale
            && view.available_actions.contains(target)
            && (target != "save" || matches!(view.screen_id.as_str(), "movie" | "line"))
            && (target != "restore" || saved)
            && (target != "movie:complete" || value == id);
        let unchanged = (!ok).then(|| json!(*observed.borrow()));
        let step = game.dispatch(SemanticAction {
            target: target.into(),
            value: value.clone(),
            expected_rev: Some(before.screen_rev - u64::from(stale)),
            policy_gen: Some(before.policy_gen),
            ..Default::default()
        });
        assert_eq!(step.diag.accepted, ok, "{target}: {}", step.diag.reason);
        if let Some(old) = unchanged {
            assert_eq!(old, json!(*observed.borrow()));
            assert_eq!(json!(before), json!(step.view));
        }
        if ok && target == "save" {
            saved = true;
        }
        let after = &step.view.projection;
        if ok && matches!(target, "click" | "confirm" | "cancel") {
            assert_eq!(after.modal.is_some(), target == "click");
        }
        if ok && target == "tick" {
            let elapsed = view.values["elapsed"].as_u64().unwrap() + value.as_u64().unwrap();
            assert_eq!(after.screen_id, if elapsed >= 5 { "movie" } else { "wait" });
        }
        if ok && target == "movie:complete" {
            assert_eq!(after.screen_id, "line");
            assert_eq!(step.audio.len(), if on { 0 } else { 2 });
        } else {
            assert!(step.audio.is_empty());
        }
        if on {
            for m in after.tracks.values() {
                assert_eq!(
                    game.policy().resolve(&m.archive, &m.entry, None),
                    aoi_core::streamer::Source::Placeholder
                );
            }
        }
        (
            after.screen_id.clone(),
            after.values["request"].as_u64().unwrap(),
        )
    };
    send("begin", json!("sample"), false, false);
    send("tick", json!(5), false, true);
    let (_, old) = send("save", Value::Null, false, true);
    let (_, new) = send("restore", Value::Null, false, true);
    assert!(new > old);
    send("movie:complete", json!(old), false, true);
    send("movie:complete", json!(new), false, true);
    let (_, id) = send("restore", Value::Null, false, false);
    send("movie:complete", json!(id), false, false);
    send("advance", Value::Null, false, false);
    for target in ["click", "cancel", "click", "confirm"] {
        send(target, Value::Null, false, false);
    }
    for (op, on, n) in events {
        let target = [
            "begin",
            "click",
            "confirm",
            "cancel",
            "advance",
            "tick",
            "movie:complete",
            "save",
            "restore",
            "click",
            "unknown",
        ][op as usize];
        send(
            target,
            if target == "begin" {
                json!("sample")
            } else {
                json!(n)
            },
            op == 9,
            on,
        );
    }
    let (screen, _) = send("cancel", Value::Null, false, false);
    if screen == "wait" {
        assert_eq!(send("tick", json!(5), false, false).0, "movie");
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(1302),
        failure_persistence: None,
        ..ProptestConfig::with_cases(256)
    })]
    #[test]
    fn stateful_session(events in prop::collection::vec((0u8..11, any::<bool>(), 0u64..8), 4..24)) {
        run_session(events);
    }
}

#[test]
fn rejected_wait_save_preserves_the_previous_movie() {
    let dir = tempfile::tempdir().unwrap();
    let (mut game, _) = timeline(dir.path());
    let mut send = |target: &str, value| {
        game.dispatch(SemanticAction {
            target: target.into(),
            value,
            ..Default::default()
        })
    };
    assert!(send("begin", json!("sample")).diag.accepted);
    assert_eq!(send("tick", json!(5)).view.projection.screen_id, "movie");
    assert!(send("save", Value::Null).diag.accepted);
    assert_eq!(
        send("begin", json!("sample")).view.projection.screen_id,
        "wait"
    );
    assert!(!send("save", Value::Null).diag.accepted);
    let restored = send("restore", Value::Null);
    assert!(restored.diag.accepted);
    assert_eq!(restored.view.projection.screen_id, "movie");
}
