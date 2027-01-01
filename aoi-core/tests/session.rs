use aoi_core::{
    adapter::{Result, TitleAdapter},
    profile::{Profile, Progress},
    session::*,
    streamer::StreamerPolicy,
    text::Translations,
    vm::runtime::{Boundary, Program, Vm, VmHost},
};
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
fn open(dir: &std::path::Path) -> Result<GameSession> {
    GameSession::new(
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
    let mut game = GameSession::new(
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
