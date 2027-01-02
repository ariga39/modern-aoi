use super::*;
use aoi_core::{
    blueprint::MediaId,
    session::ListItem,
    vm::runtime::{Boundary, Message, Program, Vm, VmHost},
};
use serde_json::json;
use std::{cell::Cell, collections::BTreeMap};

#[test]
fn audio_regression_streamer_policy_uses_base_channel() {
    let mut policy = StreamerPolicy::default();
    policy.sensitive.insert("se/private.wav".into());
    for source in [None, Some("unit".into())] {
        let cmd = AudioCmd {
            source,
            channel: "voice:5".into(),
            cue: "line.wav".into(),
        };
        policy.toggle(false);
        assert!(cmd.allowed(&policy));
        policy.toggle(true);
        assert!(!cmd.allowed(&policy));
    }
    let mut effect = AudioCmd {
        source: None,
        channel: "se:13".into(),
        cue: "private.wav".into(),
    };
    assert!(!effect.allowed(&policy));
    effect.source = Some("unit".into());
    assert!(effect.allowed(&policy));
}

#[derive(Default)]
struct TestAdapter(Program, Rc<Cell<usize>>);
impl VmHost for TestAdapter {}
impl TitleAdapter for TestAdapter {
    fn program(&self) -> &Program {
        &self.0
    }
    fn begin(&self, _: &mut Vm, _: &str) -> Result<()> {
        Ok(())
    }
    fn classify(&self, _: &mut StreamerPolicy) {}
    fn voice(&self, _: &str) -> Option<String> {
        None
    }
    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        use aoi_core::ui::{controls::SpriteBtn, grid::ScrollPanel, scene::UiComponent};
        if id == "NoBlueprint" {
            return Err("no blueprint".into());
        }
        let panel = ScrollPanel {
            rect: [0, 0, 100, 100],
            row_height: 20,
            list_key: "page".into(),
            item_template: SpriteBtn::new(
                "button",
                MediaId {
                    archive: "art".into(),
                    entry: "icon".into(),
                },
                "select",
            )
            .hover_target("hover")
            .build(0),
        };
        Ok(ScreenBlueprint {
            roles: aoi_core::blueprint::ScreenRoles {
                dialogue_value_key: (id.is_empty() || id == "Reader").then(|| "body".into()),
                ..Default::default()
            },
            screen_id: id.into(),
            canvas: (100, 100),
            nodes: panel.build(0),
        })
    }
    fn project(
        &self,
        p: &Progress,
        profile: &Profile,
        policy: &StreamerPolicy,
        _: &Translations,
    ) -> TitleProjection {
        self.1.set(self.1.get() + 1);
        let mut v = TitleProjection {
            screen_id: p.route.clone(),
            available_actions: ["save", "fail", "invalid", "commit"]
                .map(String::from)
                .into(),
            ..Default::default()
        };
        v.available_actions
            .extend(["select", "hover", "direct"].map(String::from));
        v.available_actions
            .extend(["tick", "advance", "page", "speed", "restore"].map(String::from));
        if matches!(p.boundary, Boundary::Movie(_)) {
            v.available_actions.insert("movie:skip".into());
        } else if matches!(p.boundary, Boundary::Line(_)) {
            v.values.insert("state".into(), json!(p));
        }
        v.values.insert("transient".into(), p.transient.clone());
        v.values
            .insert("runtime".into(), json!(p.runtime::<usize>()));
        v.values
            .insert("auto".into(), json!(profile.global.next_auto));
        v.values.insert("read".into(), json!(profile.global.read));
        v.values.insert("frame".into(), json!(p.elapsed));
        v.values
            .insert("speed".into(), json!(profile.settings.text_speed));
        v.values
            .insert("unlocked".into(), json!(profile.global.unlocked));
        if p.route == "slots" {
            use aoi_core::profile::SlotStatus;
            let start = p.elapsed as u8 * 10;
            for n in start..start + 10 {
                let label = match profile.slot_summary(n) {
                    SlotStatus::Occupied(save) if !policy.notes_hidden() => save.note,
                    SlotStatus::Occupied(_) => "Hidden".into(),
                    SlotStatus::Empty => "Empty".into(),
                    SlotStatus::Corrupt => "Corrupt".into(),
                };
                v.lists
                    .entry("slots".into())
                    .or_default()
                    .push(ListItem::new(n.to_string(), "slot", label));
            }
        }
        let mut disabled = ListItem::new("locked", "test", "");
        disabled.enabled = false;
        v.lists.insert(
            "page".into(),
            vec![disabled, ListItem::new("shown", "test", "")],
        );
        v.lists
            .insert("catalog".into(), vec![ListItem::new("hidden", "test", "")]);
        if (p.route == "invalid" && profile.load(1).unwrap().is_some())
            || profile.global.unlocked.contains("invalid-list")
        {
            v.lists
                .insert("items".into(), vec![ListItem::new("", "test", "")]);
        }
        if matches!(p.route.as_str(), "Reader" | "NoBlueprint") {
            v.values.insert("body".into(), "private".into());
        }
        v
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        _: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        if matches!(
            a.target.as_str(),
            "direct" | "select" | "hover" | "movie:skip"
        ) {
            return Ok(Some(vec![]));
        }
        match a.target.as_str() {
            "save" | "restore" => return Ok(None),
            "speed" => {
                profile.settings.text_speed = 8;
                profile.settings_changed()?;
                return Ok(Some(vec![]));
            }
            "page" => {
                p.route = "slots".into();
                p.elapsed ^= 1;
                return Ok(Some(vec![]));
            }
            "tick" => {
                p.elapsed = (p.elapsed + 1) % 8;
                return Ok(Some(vec![]));
            }
            "advance" => {
                p.elapsed ^= 1;
                p.boundary = Boundary::Line(Message {
                    path: "story".into(),
                    end: 7,
                    text: format!("Line {}", p.elapsed),
                    ..Default::default()
                });
                return Ok(Some(vec![AudioCmd {
                    source: None,
                    channel: "voice".into(),
                    cue: "sample".into(),
                }]));
            }
            _ => {}
        }
        if let Some(mut counter) = p.take_runtime::<usize>() {
            counter += 1;
            p.set_runtime(counter);
        }
        p.checkpoint = Some("hub".into());
        p.route = a.target.clone();
        profile.global.unlocked.insert("item".into());
        profile.flush()?;
        profile.settings.text_speed = 9;
        profile.settings_changed()?;
        profile.delete(0)?;
        profile.delete(3)?;
        assert!(profile.load(0)?.is_none());
        profile.save(1, "new".into(), p)?;
        profile.autosave(p)?;
        if a.target == "fail" {
            return Err("failed".into());
        }
        Ok(Some(vec![AudioCmd {
            source: None,
            channel: "se".into(),
            cue: "saved".into(),
        }]))
    }
}
fn action(target: &str) -> SemanticAction {
    SemanticAction {
        target: target.into(),
        value: json!(1),
        ..Default::default()
    }
}

fn counted(dir: &std::path::Path) -> Result<(Session, Rc<Cell<usize>>)> {
    let adapter = TestAdapter::default();
    let calls = adapter.1.clone();
    let game = Session::new(
        Box::new(adapter),
        Profile::open(dir)?,
        StreamerPolicy {
            hide_notes: true,
            ..Default::default()
        },
        Default::default(),
    )?;
    Ok((game, calls))
}

#[test]
#[ignore = "manual synthetic dispatch measurements"]
fn measure_projection() -> Result<()> {
    for target in ["tick", "advance", "page"] {
        let dir = tempfile::tempdir()?;
        let (mut game, calls) = counted(dir.path())?;
        for _ in 0..20 {
            assert!(game.dispatch(action(target)).diag.accepted);
        }
        calls.set(0);
        let mut times = Vec::new();
        let mut bytes = 0;
        for _ in 0..500 {
            let input = action(target);
            let start = std::time::Instant::now();
            let step = game.dispatch(input);
            times.push(start.elapsed());
            assert!(step.diag.accepted);
            bytes += json!({"view":step.view,"diag":step.diag}).to_string().len();
        }
        times.sort();
        println!(
            "{target} calls={} mean_bytes={} median={:?} p95={:?}",
            calls.get() / 500,
            bytes as f64 / 500.,
            times[249],
            times[474]
        );
    }
    Ok(())
}

#[test]
fn committed_views_match_fresh_projections() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, calls) = counted(dir.path())?;
    for target in ["tick", "advance", "page", "save", "speed", "restore"] {
        calls.set(0);
        let step = game.dispatch(action(target));
        assert!(step.diag.accepted, "{target}: {}", step.diag.reason);
        assert_eq!(calls.get(), 1, "{target}");
        assert_eq!(json!(step.view), json!(game.observe()));
        let fresh = game.bump_visual_gen();
        assert_eq!(calls.get(), 2);
        assert_eq!(fresh.screen_rev, step.view.screen_rev);
        assert_eq!(
            json!(step.view.projection),
            json!(fresh.projection),
            "{target}"
        );
    }
    Ok(())
}

#[test]
fn projection_reuse() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, calls) = counted(dir.path())?;
    calls.set(0);
    let tick = game.dispatch(action("tick"));
    assert_eq!(tick.view.projection.values["frame"], 1);
    assert!(tick.diag.accepted && tick.audio.is_empty());
    assert_eq!(calls.replace(0), 1);
    for input in [
        action("unknown"),
        SemanticAction {
            expected_rev: Some(1),
            ..action("tick")
        },
        SemanticAction {
            policy_gen: Some(99),
            ..action("tick")
        },
        SemanticAction {
            value: json!(0),
            ..action("tick")
        },
    ] {
        let zero = input.value == 0;
        let step = game.dispatch(input);
        assert_eq!(step.diag.accepted, zero);
        assert!(step.audio.is_empty());
        assert_eq!(json!(step.view), json!(tick.view));
        assert_eq!(calls.get(), 0);
    }
    let line = game.dispatch(action("advance"));
    assert_eq!(line.view.projection.values["body"], "Line 0");
    assert_eq!(
        json!(line.audio),
        json!([{"channel":"voice","cue":"sample"}])
    );
    assert_eq!(calls.replace(0), 1);
    let translated = game.set_translations(Translations::parse(
        "context\tsource\ttarget\nstory#7\tLine 0\tTranslated",
    )?);
    assert_eq!(translated.projection.values["body"], "Translated");
    assert_eq!(json!(game.observe()), json!(translated));
    assert_eq!(calls.replace(0), 1);
    let speed = game.dispatch(action("speed"));
    assert_eq!(speed.view.projection.values["speed"], 8);
    assert_eq!(json!(game.observe()), json!(speed.view));
    assert_eq!(calls.get(), 1);
    Ok(())
}

#[test]
fn slot_projection_tracks_saves_policy_and_external_refresh() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, calls) = counted(dir.path())?;
    assert!(game.dispatch(action("advance")).diag.accepted);
    assert!(game.dispatch(action("page")).diag.accepted);
    let progress = game.observe().projection.values["state"].clone();
    let saved = game.dispatch(SemanticAction {
        value: json!("Note"),
        ..action("save")
    });
    assert!(saved.diag.accepted && saved.audio.is_empty());
    assert_eq!(saved.view.projection.lists["slots"][0].label, "Note");
    let disk = Profile::open(dir.path())?;
    assert_eq!(json!(disk.load(0)?.unwrap().progress), progress);
    calls.set(0);
    let hidden = game.set_streamer(true);
    assert_eq!(hidden.projection.lists["slots"][0].label, "Hidden");
    assert_eq!(json!(game.observe()), json!(hidden));
    assert_eq!(calls.replace(0), 1);
    let stale = game.dispatch(SemanticAction {
        policy_gen: Some(saved.view.policy_gen),
        ..action("restore")
    });
    assert!(!stale.diag.accepted && stale.audio.is_empty());
    assert_eq!(json!(stale.view), json!(hidden));
    assert_eq!(calls.get(), 0);
    assert_eq!(
        game.set_streamer(false).projection.lists["slots"][0].label,
        "Note"
    );
    assert_eq!(json!(disk.load(0)?.unwrap().progress), progress);
    std::fs::write(dir.path().join("slot_00.json"), b"{")?;
    let hover = game.dispatch(action("hover"));
    assert!(hover.diag.accepted);
    assert_eq!(hover.view.projection.lists["slots"][0].label, "Note");
    let corrupt = game.bump_visual_gen();
    let slots = &corrupt.projection.lists["slots"];
    assert_eq!(slots[0].label, "Corrupt");
    assert_eq!(slots[1].label, "Empty");
    let rejected = game.dispatch(action("restore"));
    assert!(!rejected.diag.accepted && rejected.audio.is_empty());
    assert_eq!(json!(rejected.view), json!(corrupt));
    assert_eq!(game.observe().projection.values["state"].clone(), progress);
    Ok(())
}

#[test]
fn visual_refresh_rechecks_cached_slots_after_external_corruption() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, _) = counted(dir.path())?;
    assert!(game.dispatch(action("advance")).diag.accepted);
    let disk = Profile::open(dir.path())?;
    disk.save(
        1,
        "External".into(),
        &serde_json::from_value(game.observe().projection.values["state"].clone())?,
    )?;
    let page = game.dispatch(action("page"));
    assert!(page.diag.accepted);
    assert_eq!(page.view.projection.lists["slots"][1].label, "External");
    std::fs::write(dir.path().join("slot_01.json"), b"{")?;
    assert_eq!(
        game.set_streamer(true).projection.lists["slots"][1].label,
        "Hidden"
    );
    assert_eq!(
        game.bump_visual_gen().projection.lists["slots"][1].label,
        "Corrupt"
    );
    disk.delete(1)?;
    assert_eq!(
        game.bump_visual_gen().projection.lists["slots"][1].label,
        "Empty"
    );
    Ok(())
}

#[test]
fn commit_includes_unlocks_merged_from_disk() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, calls) = counted(dir.path())?;
    let effects = game.core.process_event(Event::Input(action("commit")));
    assert_eq!(calls.get(), 2);
    let mut other = Profile::open(dir.path())?;
    other.global.read.insert("story".into());
    other.global.unlocked.insert("external".into());
    other.flush()?;
    game.run(effects)?;
    assert_eq!(calls.get(), 3);
    let view = game.observe();
    assert_eq!(view.projection.values["read"], json!(["story"]));
    assert_eq!(
        view.projection.values["unlocked"],
        json!(["external", "item"])
    );
    assert_eq!(
        json!(game.bump_visual_gen().projection),
        json!(view.projection)
    );
    Ok(())
}

#[test]
fn invalid_merged_projection_is_not_published() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut game, _) = counted(dir.path())?;
    let before = game.core.view();
    let effects = game.core.process_event(Event::Input(action("commit")));
    let mut other = Profile::open(dir.path())?;
    other.global.unlocked.insert("invalid-list".into());
    other.flush()?;
    assert!(matches!(game.run(effects), Err(reason) if reason == "invalid instance id"));
    assert!(Rc::ptr_eq(&before, &game.core.view()));
    Ok(())
}

#[test]
fn movie_request_uses_vm_identity_without_presentation_keys() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let progress = Progress {
        boundary: Boundary::Movie("clip".into()),
        media_request_id: 42,
        ..Default::default()
    };
    let mut session = Session::start(
        Box::new(TestAdapter::default()),
        Profile::open(dir.path())?,
        progress,
        Default::default(),
        Default::default(),
    )?;
    let before = session.observe();
    assert!(!before.projection.values.contains_key("movie_active"));
    assert!(!before.projection.values.contains_key("media_request_id"));
    assert_eq!(session.movie_request_id(), Some(42));
    for value in [json!(41), json!(null), json!("42"), json!(-1)] {
        let step = session.dispatch(SemanticAction {
            value,
            ..action("movie:skip")
        });
        assert!(!step.diag.accepted && step.audio.is_empty());
        assert_eq!(json!(step.view), json!(before));
        assert_eq!(session.movie_request_id(), Some(42));
    }
    assert!(
        session
            .dispatch(SemanticAction {
                value: json!(42),
                ..action("movie:skip")
            })
            .diag
            .accepted
    );
    Ok(())
}

#[test]
fn item_scope_and_availability() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut session = Session::new(
        Box::new(TestAdapter::default()),
        Profile::open(dir.path())?,
        Default::default(),
        Default::default(),
    )?;
    let mut apply = |target: &str, id: &str| {
        session
            .event(Event::Input(SemanticAction {
                target: target.into(),
                item_id: Some(id.into()),
                ..Default::default()
            }))
            .map(|_| ())
    };
    assert_eq!(
        apply("select", "locked").err().unwrap().to_string(),
        "item disabled"
    );
    for action in ["select", "hover"] {
        assert!(apply(action, "hidden").is_err());
        assert!(apply(action, "missing").is_err());
        apply(action, "shown")?;
    }
    apply("direct", "hidden")?;
    Ok(())
}
#[test]
fn action_validation_and_disk_failures_preserve_session() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    profile.flush()?;
    profile.settings_changed()?;
    let adapter = TestAdapter::default();
    let calls = adapter.1.clone();
    let mut progress = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    progress.set_runtime(41usize);
    let mut session = Session::start(
        Box::new(adapter),
        profile,
        progress,
        Default::default(),
        Default::default(),
    )?;
    session.event(Event::Input(action("save")))?;
    let contents = || {
        std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| (e.file_name(), std::fs::read(e.path()).unwrap()))
            .collect::<BTreeMap<_, _>>()
    };
    let before = contents();
    assert_eq!(before.len(), 3);

    for target in ["fail", "invalid", "commit"] {
        if target == "commit" {
            std::fs::create_dir(dir.path().join("slot_03.json"))?;
        }
        calls.set(0);
        let view = json!(session.observe());
        let step = session.dispatch(action(target));
        assert!(!step.diag.accepted && step.audio.is_empty());
        assert_eq!(json!(step.view), view);
        assert_eq!(json!(session.observe()), view);
        assert_eq!(calls.get(), usize::from(target != "fail"));
        assert_eq!(session.observe().projection.values["runtime"], 41);
        assert_eq!(session.observe().screen_rev, 2);
        assert_eq!(session.observe().projection.screen_id, "");
        assert_eq!(
            session.settings().text_speed,
            aoi_core::profile::Settings::default().text_speed
        );
        assert!(session.observe().projection.values["unlocked"] == json!([]));
        assert_eq!(session.observe().projection.values["auto"], 0);
        assert_eq!(contents(), before);
        assert_eq!(
            json!(session.bump_visual_gen().projection),
            json!(step.view.projection)
        );
    }
    Ok(())
}
#[test]
fn dialogue_uses_only_captured_values_after_translation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut progress = Progress::default();
    let mut policy = StreamerPolicy::default();
    use aoi_core::vm::{Instruction, Opcode, Operand, Value as Arg, runtime::Script};
    let vm = &mut progress.vm;
    vm.start("story");
    vm.vars.set((2, 1), -3);
    vm.vars.set((2, 3), 42);
    let code = vec![
        Instruction {
            pc: 0,
            end_pc: 6,
            opcode: Opcode::Text,
            target: None,
            operands: vec![Operand {
                tag: 0,
                value: Arg::Text("&C001& / &C002&".into()),
                indirect: vec![],
            }],
        },
        Instruction {
            pc: 6,
            end_pc: 7,
            opcode: Opcode::Cr,
            target: None,
            operands: vec![],
        },
    ];
    let program = [(
        "story".into(),
        vec![Script {
            path: "story".into(),
            code,
        }],
    )]
    .into();
    let Boundary::Line(line) = vm.run(&program, &TestAdapter::default(), &mut vec![])? else {
        panic!("expected line")
    };
    vm.vars.set((2, 1), 10);
    policy.sensitive.insert(line.id());
    progress.boundary = Boundary::Line(line);
    let mut session = Session::start(
        Box::new(TestAdapter::default()),
        Profile::open(dir.path())?,
        progress,
        policy,
        Translations::parse(
            "context\tsource\ttarget\nstory#7\t&C001& / &C002&\tB=&C002&, A=&C001&, &C003&",
        )?,
    )?;

    assert_eq!(
        session.observe().projection.values["body"],
        "B=0, A=-3, &C003&"
    );
    assert_eq!(
        session.set_streamer(true).projection.values["body"],
        "[Hidden]"
    );
    Ok(())
}

#[test]
fn refresh_preserves_progress() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut progress = Progress::default();
    let line = Message {
        path: "story".into(),
        end: 7,
        text: "Hello".into(),
        ..Default::default()
    };
    progress.history.push(line.clone());
    progress.boundary = Boundary::Line(line);
    progress.transient = serde_json::json!({"nav":["home"],"modal":"save"});
    let before = serde_json::to_value(&progress)?;
    let transient = progress.transient.clone();
    let mut session = Session::start(
        Box::new(TestAdapter::default()),
        Profile::open(dir.path())?,
        progress,
        Default::default(),
        Default::default(),
    )?;
    let view = session.observe();
    let translated = session.set_translations(Translations::parse(
        "context\tsource\ttarget\nstory#7\tHello\tHi",
    )?);
    assert_eq!(translated.projection.values["body"], "Hi");
    assert_eq!(translated.policy_gen, view.policy_gen + 1);
    let refreshed = session.bump_visual_gen();
    assert_eq!(refreshed.policy_gen, view.policy_gen + 2);
    assert_eq!(refreshed.screen_rev, view.screen_rev);
    assert_eq!(refreshed.projection.values["body"], "Hi");
    assert_eq!(refreshed.projection.values["state"], before);
    assert_eq!(refreshed.projection.values["transient"], transient);
    Ok(())
}

#[test]
fn snapshot_filters_adapter_text_and_skips_other_screens() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let line = Message {
        text: "private".into(),
        ..Default::default()
    };
    let mut policy = StreamerPolicy::default();
    policy.sensitive.insert(line.id());
    let open = |route: &str, boundary| {
        Session::start(
            Box::new(TestAdapter::default()),
            Profile::open(dir.path())?,
            Progress {
                route: route.into(),
                boundary,
                ..Default::default()
            },
            policy.clone(),
            Default::default(),
        )
    };
    for route in ["", "Reader", "NoBlueprint", "Options"] {
        let mut session = open(route, Boundary::Line(line.clone()))?;
        let view = session.set_streamer(true);
        if route == "Options" {
            assert!(!view.projection.values.contains_key("body"));
        } else {
            assert_eq!(view.projection.values["body"], "[Hidden]");
        }
    }
    let mut session = open("Options", Boundary::Choices(vec![]))?;
    session.set_streamer(true);
    assert_eq!(
        session
            .dispatch(SemanticAction {
                target: "advance".into(),
                ..Default::default()
            })
            .diag
            .reason,
        "choice required"
    );
    Ok(())
}

#[test]
fn hold_the_real_crux_request_before_disk_io() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (mut session, _) = counted(dir.path())?;
    let before = session.core.view();
    let unchanged = || -> Result<()> {
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    };
    let mut effects = session.core.process_event(Event::Input(action("commit")));
    assert_eq!(effects.len(), 1, "no early audio or presentation");
    let Effect::Persist(req) = effects.pop().unwrap() else {
        panic!("expected persistence")
    };
    let (_, mut handle) = req.split();
    unchanged()?;
    assert!(Rc::ptr_eq(&before, &session.core.view()));
    assert!(matches!(session.event(Event::Invalidate), Err(e) if e=="write pending"));
    assert!(Rc::ptr_eq(&before, &session.core.view()));
    let rejected = session
        .core
        .resolve(&mut handle, Err("unwritable".to_owned()))
        .unwrap();
    assert!(matches!(session.run(rejected),Err(e) if e=="unwritable"));
    assert!(Rc::ptr_eq(&before, &session.core.view()));
    unchanged()?;
    let step = session.dispatch(action("commit"));
    assert!(step.diag.accepted);
    assert_eq!(json!(step.audio), json!([{"channel":"se","cue":"saved"}]));
    assert!(Profile::open(dir.path())?.load(1)?.is_some());
    assert_eq!(session.observe().screen_rev, before.snapshot.screen_rev + 1);
    Ok(())
}
