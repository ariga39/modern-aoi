use super::*;
use aoi_core::{session::GameSession, ui::contract::validate_blueprint_contract};
use std::{fs, path::Path};

fn volume(path: &Path, part: u8, files: &[(&str, Vec<u8>)]) -> io::Result<()> {
    let list = path.extension().unwrap() == "vfl";
    let size = 23 * files.len();
    let mut b = vec![0; 24 + size];
    b[..4].copy_from_slice(if list { b"VL\0\x02" } else { b"VF\0\x02" });
    b[4] = files.len() as u8;
    b[6] = 23;
    b[8..12].copy_from_slice(&(size as u32).to_le_bytes());
    for (i, (name, _)) in files.iter().enumerate() {
        let pos = 16 + i * 23;
        let offset = (b.len() - 24 - size) / 2;
        b[pos..pos + 4].copy_from_slice(&(offset as u32).to_le_bytes());
        b.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    }
    let units = (b.len() - 24 - size) / 2;
    b[16 + size..20 + size].copy_from_slice(&(units as u32).to_le_bytes());
    for (i, (_, data)) in files.iter().enumerate() {
        let pos = 16 + i * 23;
        let start = b.len() as u32;
        b[pos + 10..pos + 14].copy_from_slice(&start.to_le_bytes());
        for j in [14, 18] {
            b[pos + j..pos + j + 4].copy_from_slice(&(data.len() as u32).to_le_bytes());
        }
        b[pos + 22] = part;
        if !list {
            b.extend(data);
        }
    }
    let end = b.len() as u32;
    b[12..16].copy_from_slice(&end.to_le_bytes());
    fs::write(path, b)
}

fn script(encoded: &[u8]) -> Vec<u8> {
    let mut b: Vec<_> = "AOIMY01\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    b.resize(64, 0);
    b[19] = 1;
    b[24] = b'A';
    b[59] = 64;
    b[63] = encoded.len() as u8;
    b.extend(encoded);
    b
}
fn matrix(schema: &str) -> Vec<u8> {
    let mut b = vec![255; 4 * schema.len()];
    b.extend([255; 4]);
    b.extend(schema.bytes().map(|c| if c == b'S' { 255 } else { 1 }));
    for _ in 0..2 {
        b.extend((schema.len() as u32).to_le_bytes());
    }
    b
}
fn fixture(dir: &Path) -> io::Result<Mount> {
    // An event named "a" points to entry zero of the synthetic script.
    let mut events = matrix("SSI");
    let pool: Vec<_> = "a\x000m0.box\0"
        .encode_utf16()
        .flat_map(|v| (!v).to_le_bytes())
        .collect();
    events.splice(12..16, pool);
    events[4..8].copy_from_slice(&(!4u32).to_le_bytes());
    volume(
        &dir.join("obj.vfs"),
        0,
        &[
            ("evntbox.obj", events),
            ("dungeon.obj", matrix("ISSIIIIIIISSIIIIIS")),
            ("calendar.obj", matrix("IIIIIIIIIIIIIIIIIIIIIIII")),
            ("excg.obj", matrix("SIII")),
            ("exevnta.obj", matrix("SIIISISISS")),
            ("exevntb.obj", matrix("SIIISISISS")),
            // Encoded event call and exit.
            (
                "pro.box",
                script(&[162, 8, 241, 70, 86, 183, 8, 214, 48, 130, 239]),
            ),
            ("init.box", script(&[206, 2, 15, 248, 169, 77, 248])),
        ],
    )?;
    let base = [("0m0.box", script(&[180]))];
    volume(&dir.join("box.vfl"), b'A', &base)?;
    volume(&dir.join("boxA.vfs"), b'A', &base)?;
    // The override supplies one message, "A", followed by an exit.
    volume(
        &dir.join("up2.vfs"),
        0,
        &[
            ("0m0.box", script(&[206, 2, 15, 248, 169, 77, 248])),
            ("extra.bin", vec![3]),
        ],
    )?;
    (CONFIG.mount)(dir)
}

#[test]
fn load_and_validate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let m = fixture(tmp.path())?;
    assert_eq!(m.origin("box", "0m0.box"), m.origin("up2", "0m0.box"));
    assert_eq!(m.read("up2", "extra.bin")?, [3]);
    let data = Data::load(&m)?;
    assert_eq!(data.program.len(), 3);
    assert_eq!(data.tables.len(), 6);
    assert!(data.validate_state(&json!({"screen":"Title"})).is_err());
    assert!(data.validate_state(&json!("unknown")).is_err());
    let mut profile = Profile::open(tmp.path())?;
    let mut progress = Progress::default();
    for target in ["logo:skip", "advance", "title:start"] {
        data.apply_action(
            &mut progress,
            &mut profile,
            &Default::default(),
            &SemanticAction {
                target: target.into(),
                ..Default::default()
            },
        )?;
        data.validate_state(&progress.title_state)?;
        assert!(progress.vm.valid_for(data.program()));
        if target == "logo:skip" {
            assert!(matches!(progress.boundary, Boundary::Line(_)));
        } else if target == "advance" {
            assert!(profile.save(0, String::new(), &progress).is_err());
        }
    }
    assert!(matches!(progress.boundary, Boundary::Line(_)));
    assert!(profile.load(100)?.is_some());
    assert!(profile.load(0)?.is_none());
    volume(
        &tmp.path().join("up3.vfs"),
        0,
        &[("dungeon.obj", matrix("S"))],
    )?;
    assert!(Data::load(&(CONFIG.mount)(tmp.path())?).is_err());
    Ok(())
}

fn send(s: &mut GameSession, target: &str, value: u32, screen: &str) -> TitleProjection {
    let r = s.dispatch(SemanticAction {
        target: target.into(),
        value: json!(value),
        ..Default::default()
    });
    assert!(r.diag.accepted, "{}", r.diag.reason);
    let v = r.view.projection;
    assert_eq!(v.screen_id, screen);
    let bp = s.blueprint(screen).unwrap();
    assert_eq!(bp.canvas, (1280, 720));
    assert!(validate_blueprint_contract(&bp, &v).is_empty());
    assert!(!v.available_actions.contains("save"));
    v
}

#[test]
fn boot_and_replay() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let m = fixture(tmp.path())?;
    let profile = tempfile::tempdir()?;
    let open = || {
        GameSession::new(
            Box::new(Data::load(&m)?),
            Profile::open(profile.path())?,
            Default::default(),
            Default::default(),
        )
    };
    let mut s = open()?;
    assert_eq!(s.observe().projection.screen_id, "Logo");
    assert_eq!(s.take_initial_audio()[0].cue, "logo.wav");
    assert_eq!(
        send(&mut s, "tick", FRAME_TICKS, "Logo").values["logo_frame"],
        1
    );
    assert_eq!(
        send(&mut s, "logo:skip", 0, "Prologue").values["message"],
        "A"
    );
    assert!(
        !s.dispatch(SemanticAction {
            target: "save".into(),
            ..Default::default()
        })
        .diag
        .accepted
    );
    send(&mut s, "advance", 0, "Title");
    let mut s = open()?;
    send(&mut s, "tick", LOGO_TICKS, "Title");
    send(&mut s, "title:prologue", 0, "Prologue");
    send(&mut s, "advance", 0, "Title");
    send(&mut s, "title:start", 0, "Start");
    send(&mut s, "open:log", 0, "BackLogWnd");
    send(&mut s, "back", 0, "Start");
    send(&mut s, "open:option", 0, "OptionWnd");
    send(&mut s, "OptionSound", 0, "OptionSound");
    send(&mut s, "mute:0", 0, "OptionSound");
    send(&mut s, "OptionKey", 0, "OptionKey");
    send(&mut s, "bind:6", 0, "OptionKey");
    assert!(
        s.dispatch(SemanticAction {
            target: "keyconfig:rebind:6".into(),
            value: json!("Z"),
            ..Default::default()
        })
        .diag
        .accepted
    );
    send(&mut s, "back", 0, "Start");
    send(&mut s, "open:save", 0, "Save");
    send(&mut s, "slot:0", 0, "Save");
    assert!(
        s.dispatch(SemanticAction {
            target: "save:confirm".into(),
            value: json!("Test"),
            ..Default::default()
        })
        .diag
        .accepted
    );
    drop(s);
    let mut s = open()?;
    assert!(s.settings().muted[0]);
    assert_eq!(s.settings().key_bindings.as_ref().unwrap()[6], "Z");
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:load", 0, "Load");
    assert_eq!(send(&mut s, "slot:0", 0, "Start").values["message"], "A");
    send(&mut s, "advance", 0, "Title");
    assert_eq!(send(&mut s, "title:quit", 0, "Title").feedback, "quit");
    Ok(())
}

use aoi_core::vm::{Instruction, Operand, runtime::VmHost};

fn op(opcode: Opcode, args: Vec<Value>) -> Instruction {
    Instruction {
        pc: 0,
        end_pc: 1,
        opcode,
        target: None,
        operands: args
            .into_iter()
            .map(|value| Operand {
                tag: match value {
                    Value::Variable(_) => 2,
                    Value::Text(_) => 0x88,
                    Value::Omitted => 0,
                    _ => 0x82,
                },
                value,
                indirect: vec![],
            })
            .collect(),
    }
}
fn command(byte: u8, args: Vec<Value>) -> Instruction {
    let code = host::opcode(byte).unwrap();
    assert_eq!(args.len(), code.arity);
    op(Opcode::Host(code), args)
}

#[test]
fn host_state_and_audio() -> Result<()> {
    use Value::{Integer as N, Omitted as O, Text as T, Variable as V};
    let dir = tempfile::tempdir()?;
    let data = Data::load(&fixture(dir.path())?)?;
    let mut vm = Vm::default();
    vm.bgm = Some(7);
    let mut state = json!({});
    let mut audio = vec![];
    for i in [
        command(0x43, vec![V(0)]),
        command(
            0x80,
            vec![N(10), T("alternate".into()), T("Scene.AGF".into())],
        ),
        command(
            0x54,
            vec![
                T("Actor".into()),
                N(12),
                N(-1),
                N(10),
                N(0),
                N(0),
                N(100),
                N(5),
                N(6),
                N(100),
                N(2),
            ],
        ),
        command(
            0x55,
            vec![T("Layer.AgF".into()), N(6), O, O, O, O, O, O, O, O, O],
        ),
        command(0x77, vec![N(1), N(1), N(0), N(-1), T("A".into())]),
        command(0x76, vec![V(1), N(1), N(0), N(0), T("0M0".into())]),
        command(0x76, vec![V(2), N(1), N(1), N(-1), T("a".into())]),
        command(0x87, vec![T("Office.AGF".into())]),
        command(0x81, vec![]),
    ] {
        data.execute_vm(&i, &mut vm, &mut state, &mut audio)?;
    }
    assert_eq!(vm.vars.get((2, 0)), 7);
    assert_eq!(vm.vars.get((2, 1)), 1);
    assert_eq!(vm.vars.get((2, 2)), 0);
    assert_eq!(vm.stage.bg, "scene.agf");
    assert_eq!(vm.stage.portraits[&2].file, "actor.agf");
    assert_eq!(vm.stage.portraits[&2].z, 3);
    assert_eq!(vm.stage.portraits[&6].file, "layer.agf");
    assert_eq!(state["transforms"]["2"][5], 6);
    assert_eq!(state["office_bg"], "office.agf");
    assert_eq!(state["frame_out"], true);
    let moving = command(
        0x55,
        vec![
            T("Layer".into()),
            N(6),
            O,
            N(10),
            N(-32),
            N(8),
            N(80),
            N(32),
            N(0),
            N(100),
            N(2),
        ],
    );
    assert!(matches!(
        data.execute_vm(&moving, &mut vm, &mut state, &mut audio)?,
        Some(Boundary::Wait(4))
    ));
    assert_eq!(host::pose(&state, 6, 0), [-32, 8, 80]);
    assert_eq!(host::pose(&state, 6, 2), [0, 4, 90]);
    assert_eq!(host::pose(&state, 6, 4), [32, 0, 100]);
    for (byte, slot) in [(0x58, 2), (0x59, -1)] {
        data.execute_vm(
            &command(byte, vec![N(slot), O, O, O, O, O, O, O, O]),
            &mut vm,
            &mut state,
            &mut audio,
        )?;
        assert_eq!(vm.stage.portraits.len(), if byte == 0x58 { 2 } else { 0 });
    }
    Ok(())
}

fn row(schema: &str, cells: &[&str]) -> Vec<u8> {
    let mut data = matrix(schema);
    let mut pool = vec![];
    for (i, (kind, value)) in schema.bytes().zip(cells).enumerate() {
        let number = if kind == b'S' {
            let offset = pool.len() as u32;
            pool.extend(
                value
                    .encode_utf16()
                    .chain([0])
                    .flat_map(|n| (!n).to_le_bytes()),
            );
            offset
        } else {
            value.parse::<i32>().unwrap() as u32
        };
        data[4 * i..4 * i + 4].copy_from_slice(&(!number).to_le_bytes());
    }
    pool.resize(pool.len().next_multiple_of(4), 255);
    data.splice(schema.len() * 4..schema.len() * 4 + 4, pool);
    data
}

fn gallery_fixture(root: &Path) -> io::Result<Mount> {
    fixture(root)?;
    volume(
        &root.join("up110.vfs"),
        0,
        &[
            ("excg.obj", row("SIII", &["picture.agf", "101", "0", "1"])),
            (
                "exevnta.obj",
                row(
                    "SIIISISISS",
                    &[
                        "Demo",
                        "1",
                        "-1",
                        "1",
                        "*",
                        "0",
                        "0m0.box",
                        "0",
                        "picture.agf",
                        "*",
                    ],
                ),
            ),
            ("se999.wav", vec![1]),
            ("picture.agf", vec![2]),
        ],
    )?;
    volume(
        &root.join("bgm.vfs"),
        0,
        &[
            ("bgm.asd", b"[ASTD_1]\nFile = sample.ogg\n".to_vec()),
            ("sample.ogg", vec![1]),
        ],
    )?;
    volume(&root.join("chipb.vfs"), 0, &[("hlp_c00.agf", vec![2])])?;
    volume(&root.join("ev.vfs"), 0, &[("picture.agf", vec![5])])?;
    volume(&root.join("sam.vfs"), 0, &[("picture.agf", vec![3])])?;
    volume(&root.join("voice.vfs"), 0, &[("test.aog", vec![4])])?;
    (CONFIG.mount)(root)
}

#[test]
fn extra_select_checks_current_access() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&gallery_fixture(tmp.path())?)?;
    let mut profile = Profile::open(tmp.path())?;
    let mut policy = StreamerPolicy::default();
    for active in [false, true] {
        if active {
            profile.global.vars.insert((0x44 << 16) | 101, 1);
            profile.global.title_global["events"]["0m0.box/0"]["started"] = json!(true);
        }
        for panel in ["ExtraCG", "ExtraEvnt"] {
            let items = data.extras(panel, &profile, &StreamerPolicy::default());
            assert_eq!(items[0].enabled, active);
        }
        policy.active = active;
        for (panel, id) in [
            ("ExtraCG", "picture.agf"),
            ("ExtraEvnt", "0m0.box/0"),
            ("ExtraEvnt", "0m0.box/99"),
            ("ExtraSound", "999"),
        ] {
            let mut p = Progress {
                route: "Title".into(),
                transient: json!({"panel":panel}),
                ..Default::default()
            };
            let action = SemanticAction {
                target: "extra:select".into(),
                item_id: Some(id.into()),
                ..Default::default()
            };
            assert!(
                data.act(&mut p, &mut profile, &policy, &action).is_err(),
                "{panel} {id} active={active}"
            );
            assert_eq!(p.route, "Title");
            assert_eq!(p.transient["panel"], panel);
        }
    }
    Ok(())
}

#[test]
fn load_keeps_live_media_watermark() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&fixture(tmp.path())?)?;
    let mut profile = Profile::open(tmp.path())?;
    let mut p = Progress::default();
    let policy = StreamerPolicy::default();
    let action = |target: &str| SemanticAction {
        target: target.into(),
        ..Default::default()
    };
    data.act(&mut p, &mut profile, &policy, &action("title:start"))?;
    profile.save(0, String::new(), &p)?;
    p.media_request_id = 7;
    data.act(&mut p, &mut profile, &policy, &action("open:load"))?;
    data.act(&mut p, &mut profile, &policy, &action("slot:0"))?;
    assert_eq!(p.media_request_id, 7);
    Ok(())
}

#[test]
fn gallery_movie_and_policy() -> Result<()> {
    use Value::{Integer as N, Omitted as O, Text as T};
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mount = gallery_fixture(root)?;
    let open = || -> Result<GameSession> {
        let mut d = Data::load(&mount)?;
        d.tables.insert(
            "voice.obj".into(),
            Table::parse(&row("ISS", &["1", "Example", "!test"]))?,
        );
        let mut code = vec![
            op(Opcode::Bgset, vec![T("Picture.AGF".into()), N(10)]),
            command(0x82, vec![N(0), N(1), O, O]),
            op(Opcode::Se, vec![N(999)]),
            op(Opcode::Text, vec![T("Example".into())]),
            op(Opcode::Cr, vec![]),
            op(Opcode::Movie, vec![T("demo.dat".into())]),
            op(Opcode::Exit, vec![]),
        ];
        for (pc, i) in code.iter_mut().enumerate() {
            i.pc = pc;
            i.end_pc = pc + 1;
        }
        d.program.get_mut("0m0.box").unwrap()[0].code = code;
        let mut profile = Profile::open(root)?;
        profile.global.vars.insert((0x44 << 16) | 11, 1);
        GameSession::new(Box::new(d), profile, Default::default(), Default::default())
    };
    let mut s = open()?;
    let result = s.dispatch(SemanticAction {
        target: "logo:skip".into(),
        ..Default::default()
    });
    assert!(result.diag.accepted, "{}", result.diag.reason);
    assert_eq!(result.view.projection.tracks["bg"].archive, "up110");
    assert!(
        result
            .audio
            .iter()
            .any(|c| c.channel == "voice" && c.cue == "!test")
    );
    assert!(
        result
            .audio
            .iter()
            .any(|c| c.source.as_deref() == Some("up110") && c.cue == "se999.wav")
    );
    let movie = send(&mut s, "advance", 0, "Prologue");
    assert_eq!(movie.values["movie_file"], "demo.dat");
    send(&mut s, "movie:skip", 1, "Title");
    drop(s);
    let mut s = open()?;
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:extra", 0, "ExtraMain");
    let gallery = send(&mut s, "ExtraCG", 0, "ExtraCG");
    let item = &gallery.lists["items"][0];
    assert!(item.enabled);
    assert_eq!(item.thumbnail.as_ref().unwrap().archive, "sam");
    send(&mut s, "back", 0, "ExtraMain");
    let events = send(&mut s, "ExtraEvnt", 0, "ExtraEvnt");
    let replay = s.dispatch(SemanticAction {
        target: "extra:select".into(),
        item_id: Some(events.lists["items"][0].instance_id.clone()),
        ..Default::default()
    });
    assert_eq!(replay.view.projection.screen_id, "Replay");
    send(&mut s, "advance", 0, "Replay");
    send(&mut s, "movie:complete", 1, "ExtraEvnt");
    s.set_streamer(true);
    let hidden = send(&mut s, "back", 0, "ExtraMain");
    assert!(hidden.tracks.is_empty());
    send(&mut s, "back", 0, "Title");
    let result = s.dispatch(SemanticAction {
        target: "title:prologue".into(),
        ..Default::default()
    });
    assert_eq!(result.view.projection.values["message"], "[Hidden]");
    assert!(!result.audio.iter().any(|c| c.channel == "voice"));
    Ok(())
}

#[test]
fn extended_portrait_slots() -> Result<()> {
    use Value::{Integer as N, Omitted as O, Text as T};
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&fixture(tmp.path())?)?;
    let mut vm = Vm::default();
    let mut state = json!({});
    for (opcode, pos, z, expected) in [
        (0x54, 9, O, Some(9)),
        (0x55, 19, N(3), Some(3)),
        (0x55, 9, N(-1), Some(0)),
        (0x55, -1, N(3), None),
    ] {
        data.execute_vm(
            &command(
                opcode,
                vec![T("Test".into()), N(pos), z, O, O, O, O, O, O, O, O],
            ),
            &mut vm,
            &mut state,
            &mut vec![],
        )?;
        assert_eq!(
            vm.pending_stage()
                .portraits
                .get(&9)
                .map(|portrait| portrait.z),
            expected
        );
    }
    Ok(())
}

#[test]
fn speaker_uses_script_label_in_dialogue_and_history() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&fixture(tmp.path())?)?;
    let profile = Profile::open(tmp.path())?;
    let policy = StreamerPolicy::default();
    let tr = Translations::parse(
        "context\tsource\ttarget\nscene.box\tActor\tGuide\nscene.box#5\tHello\tWelcome",
    )?;
    let line = aoi_core::vm::runtime::Message {
        path: "scene.box".into(),
        end: 5,
        speaker: "Actor".into(),
        text: "Hello".into(),
        ..Default::default()
    };
    let mut p = Progress {
        route: "Start".into(),
        boundary: Boundary::Line(line.clone()),
        history: vec![line],
        ..Default::default()
    };
    let adv = data.view(&p, &profile, &policy, &tr);
    assert_eq!(adv.values["speaker"], "Guide");
    assert_eq!(adv.values["has_speaker"], true);
    p.transient = json!({"panel":"BackLogWnd"});
    assert_eq!(
        data.view(&p, &profile, &policy, &tr).lists["items"][0].label,
        "Guide Welcome"
    );
    Ok(())
}

#[test]
fn streamer_hides_music_and_manual() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&gallery_fixture(tmp.path())?)?;
    let mut profile = Profile::open(tmp.path())?;
    let mut policy = StreamerPolicy::default();
    data.classify(&mut policy);
    let mut p = Progress {
        route: "Title".into(),
        ..Default::default()
    };
    for active in [false, true] {
        policy.active = active;
        p.transient = json!({"panel":"Manual"});
        let manual = data.view(&p, &profile, &policy, &Translations::default());
        assert_eq!(manual.tracks.contains_key("page"), !active);
        p.transient = json!({"panel":"ExtraSound"});
        let items = data.extras("ExtraSound", &profile, &policy);
        assert_eq!(
            items[0].label,
            if active { "[Hidden]" } else { "sample.ogg" }
        );
        assert_eq!(items[0].enabled, !active);
        let action = SemanticAction {
            target: "extra:select".into(),
            item_id: Some(items[0].instance_id.clone()),
            ..Default::default()
        };
        assert_eq!(
            data.act(&mut p, &mut profile, &policy, &action).is_ok(),
            !active
        );
    }
    assert!(policy.masked("ev/picture.agf"));
    assert!(policy.masked("sam/picture.agf"));
    assert!(policy.masked("up110/picture.agf"));
    Ok(())
}

#[test]
fn playback_modes_preserve_panel_and_hidden_box() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let data = Data::load(&fixture(tmp.path())?)?;
    let mut session = GameSession::new(
        Box::new(data),
        Profile::open(tmp.path())?,
        Default::default(),
        Default::default(),
    )?;
    send(&mut session, "logo:skip", 0, "Prologue");
    send(&mut session, "ui:hide_box", 0, "Prologue");
    for (target, auto, skip) in [
        ("ui:auto", true, false),
        ("ui:skip", false, true),
        ("ui:skip", false, false),
    ] {
        let v = send(&mut session, target, 0, "Prologue");
        assert_eq!(v.values["show_message_box"], false);
        assert_eq!(v.values["auto_mode"], auto);
        assert_eq!(v.values["skip_mode"], skip);
    }
    send(&mut session, "open:log", 0, "BackLogWnd");
    for target in ["ui:auto", "ui:skip", "ui:skip"] {
        send(&mut session, target, 0, "BackLogWnd");
    }
    Ok(())
}

#[test]
fn selected_option_cells_stay_selected() -> Result<()> {
    use aoi_core::blueprint::{CropMode, NodeKind};
    for (screen, count) in [("OptionWnd", 4), ("OptionText", 17)] {
        let mut checked = 0;
        for node in screens::blueprint(screen)?.nodes {
            if let NodeKind::SpriteButton {
                crop:
                    CropMode::ButtonStates {
                        rows: 3,
                        cells,
                        active: Some(active),
                        ..
                    },
                ..
            } = node
            {
                let frames =
                    |c: aoi_core::blueprint::ButtonCells| [c.idle, c.hover, c.pressed, c.disabled];
                assert_eq!(frames(cells), [0, 1, 2, 0]);
                assert_eq!(frames(active.cells), [2; 4]);
                checked += 1;
            }
        }
        assert_eq!(checked, count);
    }
    Ok(())
}
