use super::*;
use aoi_core::ui::contract::validate_blueprint_contract;
use aoi_runtime_crux::Session;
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

fn send(s: &mut Session, target: &str, value: u32, screen: &str) -> TitleProjection {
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
fn cached_load_page_revalidates_on_restore() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mount = fixture(tmp.path())?;
    let profile = Profile::open(tmp.path())?;
    let p = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    profile.save_with_timestamp(0, "memo".into(), &p, Some(1234567890))?;
    fs::write(tmp.path().join("slot_02.json"), b"{")?;
    let mut session = Session::new(
        Box::new(Data::load(&mount)?),
        profile,
        Default::default(),
        Default::default(),
    )?;
    send(&mut session, "logo:skip", 0, "Prologue");
    send(&mut session, "advance", 0, "Title");
    let before = send(&mut session, "title:load", 0, "Load");
    assert_eq!(before.values["note0"], "00  memo");
    assert_eq!(before.values["note1"], "01  ");
    assert_eq!(before.values["note2"], "02  Invalid save");
    let hidden = session.set_streamer(true);
    assert!(!serde_json::to_string(&hidden)?.contains("memo"));
    assert_eq!(
        serde_json::to_value(session.set_streamer(false).projection)?,
        serde_json::to_value(&before)?
    );
    for i in 0..10 {
        fs::write(tmp.path().join(format!("slot_{i:02}.json")), b"{")?;
    }
    let after = send(&mut session, "page:0", 0, "Load");
    assert_eq!(serde_json::to_value(after)?, serde_json::to_value(before)?);
    let restored = session.dispatch(SemanticAction {
        target: "slot:0".into(),
        ..Default::default()
    });
    assert!(!restored.diag.accepted);
    assert!(restored.diag.reason.contains("Corrupt"));
    Ok(())
}

#[test]
fn boot_and_replay() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let m = fixture(tmp.path())?;
    let profile = tempfile::tempdir()?;
    let open = || {
        Session::new(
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
    let open = || -> Result<Session> {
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
        Session::new(Box::new(d), profile, Default::default(), Default::default())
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
    let mut session = Session::new(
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
        for node in screens::blueprint(screen, &Default::default())?.nodes {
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

fn records(schema: &str, rows: &[&[(usize, &str)]]) -> Table {
    let mut bytes = vec![];
    let mut pool = vec![];
    for row in rows {
        for (j, kind) in schema.bytes().enumerate() {
            let cell = row.iter().find(|(col, _)| *col == j).map(|(_, s)| *s);
            let n = if kind == b'S' {
                let off = pool.len() as u32;
                pool.extend(
                    cell.unwrap_or("*")
                        .encode_utf16()
                        .chain([0])
                        .flat_map(|n| (!n).to_le_bytes()),
                );
                off
            } else {
                cell.unwrap_or("0").parse::<i32>().unwrap() as u32
            };
            bytes.extend((!n).to_le_bytes());
        }
    }
    pool.resize(pool.len().max(1).next_multiple_of(4), 255);
    bytes.extend(pool);
    bytes.extend(schema.bytes().map(|b| if b == b'S' { 255 } else { 1 }));
    bytes.extend((schema.len() as u32).to_le_bytes());
    bytes.extend(((schema.len() * rows.len()) as u32).to_le_bytes());
    Table::parse(&bytes).unwrap()
}
const EDGE_RECIPE: &[(usize, &str)] = &[
    (0, "3"),
    (1, "Edge"),
    (2, "1"),
    (8, "2"),
    (9, "21"),
    (12, "Ore"),
    (13, "3"),
    (16, "5"),
    (19, "4"),
];
fn campaign_fixture(root: &Path) -> Result<Data> {
    let mut data = Data::load(&fixture(root)?)?;
    let mut insert = |name: &str, rows: &[&[(usize, &str)]]| {
        let schema = tables::CAMPAIGN.iter().find(|(n, _)| *n == name).unwrap().1;
        data.tables.insert(name.into(), records(schema, rows));
    };
    insert(
        "weapon.obj",
        &[
            &[(0, "2"), (1, "Blade"), (2, "1"), (7, "1"), (19, "5")],
            EDGE_RECIPE,
        ],
    );
    insert(
        "material.obj",
        &[&[(0, "4"), (1, "Ore"), (6, "10"), (7, "1")]],
    );
    insert(
        "skill.obj",
        &[&[
            (0, "5"),
            (1, "Guard"),
            (6, "21"),
            (9, "21"),
            (12, "6"),
            (14, "3"),
            (83, "1"),
        ]],
    );
    insert(
        "item.obj",
        &[&[
            (0, "6"),
            (1, "Tonic"),
            (3, "1"),
            (8, "21"),
            (14, "2"),
            (18, "9"),
            (25, "1"),
            (26, "2"),
            (27, "10"),
        ]],
    );
    insert(
        "unit.obj",
        &[
            &[
                (0, "7"),
                (1, "Scout"),
                (3, "8"),
                (4, "a"),
                (6, "1"),
                (8, "1"),
                (9, "1"),
                (20, "1"),
                (24, "12"),
            ],
            &[(0, "1"), (1, "Leader"), (8, "1"), (9, "1")],
        ],
    );
    insert("succeed.obj", &[&[(0, "F88")]]);
    insert(
        "training.obj",
        &[&[(0, "8"), (1, "Practice"), (3, "11"), (11, "1"), (15, "4")]],
    );
    insert(
        "quest.obj",
        &[&[
            (0, "Test"),
            (1, "10"),
            (2, "890"),
            (3, "1"),
            (4, "3"),
            (5, "92"),
            (6, "891"),
            (7, "15"),
            (8, "Task"),
            (21, "91"),
        ]],
    );
    insert("evntlist.obj", &[&[(1, "101"), (8, "21"), (19, "2")]]);
    insert(
        "numdata.obj",
        &[
            &[
                (0, "100"),
                (2, "10000"),
                (3, "10"),
                (4, "9"),
                (5, "9"),
                (6, "500"),
                (7, "99"),
                (8, "99"),
            ],
            &[(0, "150"), (2, "4"), (3, "2"), (4, "4")],
            &[(0, "210"), (2, "1")],
            &[(0, "600"), (2, "10")],
            &[(0, "230"), (3, "5"), (10, "80")],
            &[(0, "262"), (3, "5"), (10, "3")],
        ],
    );
    data.tables.insert(
        "calendar.obj".into(),
        records(
            "IIIIIIIIIIIIIIIIIIIIIIII",
            &[
                &[(0, "1"), (1, "1"), (2, "4"), (3, "1")],
                &[(0, "2"), (1, "1"), (2, "4"), (3, "2")],
                &[(0, "3"), (1, "1"), (2, "4"), (3, "3")],
            ],
        ),
    );
    data.tables.insert(
        "dungeon.obj".into(),
        records(
            "ISSIIIIIIISSIIIIIS",
            &[&[(0, "9"), (1, "Cave"), (3, "1"), (4, "15"), (5, "1")]],
        ),
    );
    data.tables.insert(
        "dn_0001.obj".into(),
        records(
            "ISIIIIIIIIIIIIIIII",
            &[&[(0, "1000"), (2, "2"), (3, "3")], &[(0, "3"), (4, "42")]],
        ),
    );
    data.media
        .files
        .insert("adv_c01.agf".into(), "chipb".into());
    Ok(data)
}

#[test]
fn strategic_commands() -> Result<()> {
    use Value::{Integer as N, Omitted as O, Text as T, Variable as V};
    let root = tempfile::tempdir()?;
    let d = campaign_fixture(root.path())?;
    let mut vm = Vm::default();
    let mut state = json!({});
    let run = |vm: &mut Vm, s: &mut serde_json::Value, byte, args| {
        d.execute_vm(&command(byte, args), vm, s, &mut vec![])
    };
    vm.vars.set((2, 5), 2);
    vm.vars.set((4, 88), 1);
    for (b, args) in [
        (0x83, vec![N(1)]),
        (0x86, vec![N(1), N(2), N(3)]),
        (0x87, vec![T("Room".into())]),
        (0x8b, vec![T("Blade".into()), N(10)]),
        (0x8d, vec![N(2), O]),
        (0x8c, vec![N(2)]),
        (0x8a, vec![N(2), V(400), V(401)]),
        (0x95, vec![N(6), N(2)]),
        (0x96, vec![N(6), O]),
        (0x94, vec![N(6), V(402), V(403), V(404)]),
        (0x9f, vec![N(4), N(15)]),
        (0x9f, vec![N(4), N(-3)]),
        (0x9e, vec![T("Ore".into()), V(405)]),
        (0xa9, vec![N(5), N(3)]),
        (0xaa, vec![N(5), O]),
        (0xa8, vec![N(5), V(406), V(407)]),
        (0xb2, vec![N(7), N(2), N(4), N(1), V(408)]),
        (0xb3, vec![N(7), V(409), O]),
        (0xb4, vec![V(408)]),
        (0xb3, vec![N(7), V(410), O]),
        (0xd0, vec![N(2), N(4), O, O, O, O]),
        (0xe4, vec![N(30), N(20), O]),
        (0xe5, vec![N(6), O, O]),
        (0x84, vec![]),
    ] {
        run(&mut vm, &mut state, b, args)?;
    }
    assert_eq!(
        (400..411).map(|j| vm.vars.get((2, j))).collect::<Vec<_>>(),
        [3, 5, 2, 2, 3, 7, 2, 3, 1, 1, -1]
    );
    assert_eq!(vm.vars.get((2, 34)), 1);
    assert_eq!(vm.vars.get((2, 226)), 3723);
    run(&mut vm, &mut state, 0x86, vec![N(23), O, O])?;
    assert_eq!(vm.vars.get((2, 30)), 2);
    assert_eq!(vm.vars.get((2, 34)), 2);
    assert_eq!(vm.vars.get((2, 223)), 0);
    assert_eq!(vm.vars.get((2, 103)), 20);
    assert_eq!(state["office_bg"], "room.agf");
    assert_eq!(state["player_picture"], json!([6, 0, 1]));
    assert_eq!(state["campaign"]["warp"], json!([2, 4, 0, 0, -1, 7]));
    assert_eq!(state["campaign"]["materials"]["4"]["received"], 15);
    let mut fresh = Vm::default();
    let mut saved = json!({"carryover":state["saved_carryover"]});
    assert!(matches!(
        run(&mut fresh, &mut saved, 0x88, vec![])?,
        Some(Boundary::Custom(_))
    ));
    run(&mut fresh, &mut saved, 0x85, vec![N(50), O, O, O, O, O, O])?;
    assert_eq!(saved["campaign"]["weapons"]["2"]["level"], 2);
    assert_eq!(saved["campaign"]["materials"]["4"]["count"], 3);
    assert_eq!(fresh.vars.get((4, 88)), 1);
    Ok(())
}

#[test]
fn event_counts_preserve_spare_slots_and_rank_hidden_rows() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut data = campaign_fixture(tmp.path())?;
    let schema = tables::CAMPAIGN
        .iter()
        .find(|(n, _)| *n == "evntlist.obj")
        .unwrap()
        .1;
    data.tables.insert(
        "evntlist.obj".into(),
        records(
            schema,
            &[
                &[(0, "A"), (1, "101"), (8, "41"), (19, "1")],
                &[(0, "A"), (1, "102"), (13, "41")],
                &[(0, "B"), (1, "201"), (18, "41")],
                &[(0, "B"), (1, "202"), (6, "past"), (7, "3")],
                &[(0, "B"), (1, "203"), (8, "41"), (19, "2")],
                &[(0, "B"), (1, "204"), (2, "-1"), (8, "41"), (19, "2")],
                &[(0, "B"), (1, "205"), (8, "41"), (19, "1")],
                &[(0, "B"), (1, "206"), (2, "-1"), (18, "41")],
                &[(0, "G"), (1, "701"), (13, "41"), (18, "41")],
                &[(0, "H"), (1, "801"), (8, "41"), (18, "41")],
            ],
        ),
    );
    let mut p = Progress::default();
    p.vm.vars.set((4, 5), 1);
    p.vm.vars.set((4, 41), 1);
    p.title_state["global_events"] = json!({"past.box/3":{"complete":true}});
    for k in 750..790 {
        p.vm.vars.set((2, k), 99);
    }
    data.event_counts(&mut p);
    for (base, expected) in [
        (750, [2, 1, 0, 101, 99]),
        (755, [4, 2, 1, 204, 99]),
        (760, [0, 0, 0, 0, 99]),
        (780, [1, 0, 1, 0, 99]),
        (785, [1, 1, 0, 801, 99]),
    ] {
        assert_eq!(
            std::array::from_fn(|k| p.vm.vars.get((2, base + k as u16))),
            expected,
            "C{base}"
        );
    }
    Ok(())
}

#[test]
fn carryover_apply_restores_globals_independently_of_minimap() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut data = campaign_fixture(tmp.path())?;
    data.tables.insert(
        "succeed.obj".into(),
        records("S", &[&[(0, "CG7")], &[(0, "FG8")], &[(0, "F88")]]),
    );
    let mut code = vec![
        command(0x88, vec![]),
        op(Opcode::Text, vec![Value::Text("Resume".into())]),
        op(Opcode::Cr, vec![]),
        op(Opcode::Exit, vec![]),
    ];
    for (pc, i) in code.iter_mut().enumerate() {
        i.pc = pc;
        i.end_pc = pc + 1;
    }
    data.program.get_mut("init.box").unwrap()[0].code = code;
    let mut vm = Vm::default();
    vm.vars.set((0x42, 7), 37);
    vm.vars.set((0x44, 8), 1);
    vm.vars.set((4, 88), 1);
    let mut saved = json!({});
    data.save_carryover(&mut vm, &mut saved)?;
    let policy = StreamerPolicy::default();
    for minimap in [0, 1] {
        let dir = tempfile::tempdir()?;
        let mut profile = Profile::open(dir.path())?;
        profile.global.title_global["carryover"] = saved["saved_carryover"].clone();
        profile.global.vars = vm.vars.global.clone();
        let mut p = Progress::default();
        let action = |target: &str, item: Option<&str>| SemanticAction {
            target: target.into(),
            item_id: item.map(str::to_owned),
            ..Default::default()
        };
        data.act(&mut p, &mut profile, &policy, &action("title:start", None))?;
        assert!(matches!(&p.boundary, Boundary::Custom(s) if s=="Carryover"));
        if minimap == 0 {
            data.act(
                &mut p,
                &mut profile,
                &policy,
                &action("manage", Some("option:6")),
            )?;
        }
        profile.global.vars.insert((0x42 << 16) | 7, 2);
        profile.global.vars.remove(&((0x44 << 16) | 8));
        profile.global.vars.insert((0x42 << 16) | 9, 73);
        data.act(
            &mut p,
            &mut profile,
            &policy,
            &action("manage", Some("apply")),
        )?;
        assert!(matches!(p.boundary, Boundary::Line(_)));
        assert_eq!(p.vm.vars.get((4, 6)), minimap);
        assert_eq!(p.vm.vars.get((4, 88)), 1);
        let cold = Profile::open(dir.path())?;
        for (tag, id, expected) in [(0x42, 7, 37), (0x44, 8, 1), (0x42, 9, 73)] {
            let key = (u32::from(tag) << 16) | u32::from(id);
            assert_eq!(p.vm.vars.get((tag, id)), expected);
            assert_eq!(profile.global.vars.get(&key), Some(&expected));
            assert_eq!(cold.global.vars.get(&key), Some(&expected));
        }
    }
    Ok(())
}

fn office_session(root: &Path, profile: &Path) -> Result<Session> {
    dungeon_session(root, profile, Encounter::Exploration)
}

#[derive(Clone, Copy, PartialEq)]
enum Encounter {
    Exploration,
    Single,
    Pair,
    Sweep,
    Tactics,
    Reinforcement,
    Push,
    EnemyPush,
    Recovery,
    Weaken,
    Shove,
    Rise,
    Drop,
    Bomb,
    Counter,
    Parry,
    Jump,
    LineJump,
    WideJump,
    Support,
    Medic,
    Passive,
    Trap,
    Sentinel,
    Summon,
    AutoCure,
    MoveCharge,
    GuardCharge,
    Fatigue,
    Tempo,
    Cliff,
    Uphill,
    HighArea,
    Kite,
    Allies,
    Deferred,
}

fn dungeon_session(root: &Path, profile: &Path, encounter: Encounter) -> Result<Session> {
    use Value::{Integer as N, Omitted as O, Text as T, Variable as V};
    let combat = encounter != Encounter::Exploration;
    let pair = matches!(
        encounter,
        Encounter::Pair | Encounter::Sweep | Encounter::Deferred
    );
    let copies = if encounter == Encounter::Deferred {
        "0"
    } else if pair {
        "2"
    } else {
        "1"
    };
    let mut d = campaign_fixture(root)?;
    d.tables.insert(
        "dn_0001.obj".into(),
        records(
            "ISIIIIIIIIIIIIIIII",
            &[
                &[(0, "1000"), (2, "2"), (3, "3")],
                &[(0, "3"), (4, "42")],
                &[(0, "2"), (4, "43")],
                &[(0, "102"), (4, "5")],
                &[(0, "103"), (4, "6")],
                &[
                    (0, "2000"),
                    (1, "Scout"),
                    (3, "5"),
                    (4, "-1"),
                    (5, "44"),
                    (6, copies),
                    (7, "100"),
                    (8, "4"),
                    (13, "890"),
                    (14, "1"),
                    (15, "1"),
                ],
                &[
                    (0, "2000"),
                    (1, "Scout"),
                    (3, "5"),
                    (5, "44"),
                    (6, copies),
                    (7, "100"),
                    (8, "4"),
                    (13, "890"),
                    (14, "1"),
                    (15, "1"),
                    (16, "-1"),
                ],
            ],
        ),
    );
    let mut text = String::from("VER 100\nPIC 8 9\nPLA 0 -1 -1 -1 -1 -1 -1 -1 -1\n");
    for i in 0..225 {
        let ally = i32::from(i == 112);
        let height = if i == 114 && encounter == Encounter::Rise {
            1
        } else if i == 114 && encounter == Encounter::Drop {
            -2
        } else if i == 97 {
            3
        } else if matches!(
            encounter,
            Encounter::Cliff | Encounter::Uphill | Encounter::HighArea
        ) && i == 127
        {
            2
        } else {
            0
        };
        let gate = if i == 111 { 99 } else { 0 };
        let prop = if i == 113 { 5 } else { 0 };
        let event = i32::from(i == 127);
        let goal = i32::from(i == 98);
        let enemy = match i {
            127 if pair => 4,
            113 => 4,
            114 => 5,
            _ => 0,
        };
        text.push_str(&format!(
            "PT {i} 1 {ally} {enemy} 0 {goal} 1 {height} {prop} 2 {gate} 0 {event}\n"
        ));
    }
    volume(
        &root.join("bmdata.vfs"),
        0,
        &[
            ("bm_01042.txt", text.as_bytes().to_vec()),
            ("bm_01043.txt", text.into_bytes()),
            ("bm_01042.bak", vec![]),
        ],
    )?;
    volume(
        &root.join("bmap.vfs"),
        0,
        &[
            ("bmap0009.agf", vec![]),
            ("b_obj005.agf", vec![]),
            ("b_obj005aa.agf", vec![]),
        ],
    )?;
    let mount = (CONFIG.mount)(root)?;
    d.media = media::Catalog::load(&mount)?;
    d.media.files.insert("adv_c01.agf".into(), "chipb".into());
    for suffix in ["a", "b", "c", "d", "f"] {
        let entry = format!("u001a0{suffix}.agf");
        d.media.files.insert(entry.clone(), "unit".into());
        d.media
            .frames
            .insert(entry, aoi_assets::spani::FrameList::parse(b"2 1 1", 3)?);
    }
    d.maps = battle_map::load(&mount, &d.media)?;
    if combat {
        combat_tables(&mut d, encounter);
    }
    d.program.get_mut("pro.box").unwrap()[0].code =
        std::mem::take(&mut d.program.get_mut("0m0.box").unwrap()[0].code);
    let mut init = vec![op(Opcode::Evntset, vec![N(0), T("0m0.box".into())])];
    for flag in [11, 12, 13, 15, 20, 21, 22, 23, 41, 44, 91] {
        let mut set = op(Opcode::Set, vec![V(flag), N(1)]);
        set.operands[0].tag = 4;
        init.push(set);
    }
    for (slot, key) in [
        (11, 710),
        (12, 711),
        (14, 712),
        (15, 713),
        (16, 717),
        (18, 714),
        (19, 715),
    ] {
        let file = format!("slot{slot}.box");
        init.push(op(Opcode::Evntset, vec![N(slot), T(file.clone())]));
        let mut code = vec![op(Opcode::Set, vec![V(key), N(slot)])];
        if slot == 15 {
            code.push(command(0xb2, vec![N(7), V(203), V(204), N(5), V(716)]));
        }
        if slot == 16 {
            // Count event dispatches separately from the gated room unlock.
            code.push(op(Opcode::Add, vec![V(718), V(718), N(1)]));
            code.push(op(
                Opcode::If,
                vec![Value::Expression("C270 < 1".into()), N(5)],
            ));
            code.push(op(Opcode::Add, vec![V(719), V(719), N(1)]));
            let mut unlock = op(Opcode::Set, vec![V(99), N(1)]);
            unlock.operands[0].tag = 4;
            code.push(unlock);
            if encounter == Encounter::Reinforcement {
                code.push(command(0xb2, vec![N(7), V(203), V(204), N(5), V(716)]));
            }
        }
        if slot == 19 {
            code.push(command(0x9f, vec![N(4), N(1)]));
        }
        code.push(op(Opcode::Exit, vec![]));
        for (i, op) in code.iter_mut().enumerate() {
            op.pc = i;
            op.end_pc = i + 1;
        }
        d.program
            .insert(file.clone(), vec![Script { path: file, code }]);
    }
    if combat {
        init.extend([
            op(Opcode::Set, vec![V(103), N(-20)]),
            command(0x95, vec![N(6), N(1)]),
            command(0x96, vec![N(6), O]),
            command(0xa9, vec![N(5), N(1)]),
            command(0xaa, vec![N(5), O]),
        ]);
    }
    init.extend([
        op(Opcode::Set, vec![V(890), N(1)]),
        command(0x8b, vec![N(2), N(2)]),
        command(0x8d, vec![N(2), O]),
        command(0x8c, vec![N(2)]),
        command(0x9f, vec![N(4), N(6)]),
        command(0xc6, vec![]),
        op(Opcode::Exit, vec![]),
    ]);
    for (file, mut code) in [
        ("init.box", init),
        (
            "0m0.box",
            vec![command(0xc6, vec![]), op(Opcode::Exit, vec![])],
        ),
    ] {
        for (pc, i) in code.iter_mut().enumerate() {
            i.pc = pc;
            i.end_pc = pc + 1;
        }
        d.program.get_mut(file).unwrap()[0].code = code;
    }
    let mut profile = Profile::open(profile)?;
    profile.global.vars.insert((0x44 << 16) | 10, 1);
    Session::new(Box::new(d), profile, Default::default(), Default::default())
}

#[test]
fn dungeon_node_ids_are_valid_godot_names() -> Result<()> {
    let dungeon = screens::blueprint("Dungeon", &Default::default())?;
    for node in dungeon.nodes {
        let spec = serde_json::to_value(node)?;
        let id = spec["id"].as_str().expect("Dungeon node ID");
        assert!(!id.contains([':', '@', '/', '.', '"', '%']), "{id}");
    }
    Ok(())
}

#[test]
fn dungeon_scripts_placement_and_return_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let open = || office_session(root.path(), profile.path());
    let mut s = open()?;
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:start", 0, "Office");
    send(&mut s, "Map", 0, "Map");
    let start = send(&mut s, "enter:1", 0, "Dungeon");
    assert_eq!(start.values["board_return_label"], "Return to town");
    assert_eq!(start.values["board"]["actors"], json!({}));
    let rooms = start.values["board"]["rooms"].as_array().unwrap();
    assert!(rooms.contains(&json!([2, 3, 14, 224])));
    assert!(rooms.contains(&json!([2, 2, -1, 128])));
    let save = |s: &mut Session| -> Result<Progress> {
        send(s, "open:save", 0, "Save");
        send(s, "slot:0", 0, "Save");
        let r = s.dispatch(SemanticAction {
            target: "save:confirm".into(),
            value: json!("Test"),
            ..Default::default()
        });
        assert!(r.diag.accepted, "{}", r.diag.reason);
        Ok(Profile::open(profile.path())?.load(0)?.unwrap().progress)
    };
    let walk = |s: &mut Session, i| {
        for _ in 0..2 {
            let step = s.dispatch(SemanticAction {
                target: "board:select".into(),
                value: json!(battle_map::project(i, 0)),
                ..Default::default()
            });
            assert!(step.diag.accepted, "{}", step.diag.reason);
        }
    };
    walk(&mut s, 127);
    let spawned = save(&mut s)?;
    assert_eq!(flow::number(&spawned, 716), 2);
    assert_eq!(flow::number(&spawned, 270), 1);
    assert_eq!(spawned.title_state["actors"]["2"]["tile"], 114);
    walk(&mut s, 112);

    walk(&mut s, 98);
    let p = save(&mut s)?;
    for (key, value) in [
        (210, 43),
        (228, 1),
        (241, 1),
        (710, 11),
        (711, 12),
        (713, 15),
        (714, 18),
    ] {
        assert_eq!(flow::number(&p, key), value, "counter {key}");
    }
    assert_eq!(p.title_state["actors"]["1"]["tile"], 113);
    assert_eq!(p.title_state["actors"]["1"]["hp"], 12);
    assert_eq!(flow::number(&p, 100), 80);
    assert_eq!(flow::number(&p, 270), 1);
    assert_eq!(flow::number(&p, 242), 12);
    assert_eq!(p.title_state["campaign"]["visits"]["9"], 1);
    drop(s);
    let mut s = open()?;
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:load", 0, "Load");
    let v = send(&mut s, "slot:0", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"], p.title_state["actors"]);
    let rooms = v.values["board"]["rooms"].as_array().unwrap();
    assert!(rooms.contains(&json!([2, 3, 14, 224])));
    assert!(rooms.contains(&json!([2, 2, 14, 224])));
    walk(&mut s, 113);
    let prompt = send(&mut s, "board:return", 0, "Dungeon");
    assert_eq!(prompt.values["board_confirm_label"], "Confirm return");
    assert_eq!(prompt.values["board_cancel_label"], "Cancel");
    let cancelled = send(&mut s, "board:cancel", 0, "Dungeon");
    assert_eq!(cancelled.values["board_return_label"], "Return to town");
    send(&mut s, "board:return", 0, "Dungeon");
    assert!(
        !s.dispatch(SemanticAction {
            target: "board:return".into(),
            ..Default::default()
        })
        .diag
        .accepted
    );
    send(&mut s, "board:confirm", 0, "Office");
    assert!(
        !s.dispatch(SemanticAction {
            target: "board:confirm".into(),
            ..Default::default()
        })
        .diag
        .accepted
    );
    let after = save(&mut s)?;
    assert_eq!(flow::number(&after, 211), 7);
    assert_eq!(flow::number(&after, 712), 14);
    assert_eq!(flow::number(&after, 715), 19);
    assert_eq!(flow::number(&after, 240), 1);
    assert_eq!(after.title_state["campaign"]["materials"]["4"]["count"], 7);
    assert!(after.title_state["actors"].is_null());
    Ok(())
}

#[test]
fn dungeon_board_movement_and_reload() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let open = || office_session(root.path(), profile.path());
    let mut s = open()?;
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:start", 0, "Office");
    send(&mut s, "Map", 0, "Map");
    let v = send(&mut s, "enter:1", 0, "Dungeon");
    let b = &v.values["board"];
    assert_eq!(b["player"], 112);
    assert_eq!(b["id"], 1042);
    assert!(b["background"].is_null());
    let sprites = &b["sprites"];
    assert_eq!(sprites[0]["layers"][0]["entry"], "b_obj005aa.agf");
    assert_eq!(sprites[0]["pos"], json!([58, 407]));
    assert_eq!(sprites[1]["animated"], true);
    assert_eq!(sprites[2]["layers"][0]["entry"], "b_obj005.agf");
    let cost = |i: i32| {
        &b["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["index"] == i)
            .unwrap()["cost"]
    };
    assert!(cost(97).is_null());
    assert!(cost(111).is_null());
    assert_eq!(cost(127), 1);
    assert!(cost(142).is_null());
    assert_eq!(cost(115), 3);
    assert!(cost(116).is_null());
    for expected in [112, 113] {
        let step = s.dispatch(SemanticAction {
            target: "board:select".into(),
            value: json!([58, 435]),
            ..Default::default()
        });
        assert!(step.diag.accepted, "{}", step.diag.reason);
        assert_eq!(step.view.projection.values["board"]["player"], expected);
    }
    send(&mut s, "open:save", 0, "Save");
    send(&mut s, "slot:0", 0, "Save");
    let saved = s.dispatch(SemanticAction {
        target: "save:confirm".into(),
        value: json!("Test"),
        ..Default::default()
    });
    assert!(saved.diag.accepted);
    drop(s);
    let mut s = open()?;
    send(&mut s, "logo:skip", 0, "Title");
    send(&mut s, "title:load", 0, "Load");
    let v = send(&mut s, "slot:0", 0, "Dungeon");
    assert_eq!(v.values["board"]["player"], 113);
    Ok(())
}

#[test]
fn office_day_cold_reload() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut expected = None;
    for _ in 0..2 {
        let profile = tempfile::tempdir()?;
        let open = || office_session(tmp.path(), profile.path());
        let mut s = open()?;
        send(&mut s, "logo:skip", 0, "Title");
        send(&mut s, "title:start", 0, "Office");
        for (page, id, next) in [
            ("Smith", "craft:3", "Office"),
            ("Training", "train:8", "Office"),
            ("Learn", "learn:5", "Learn"),
            ("Skills", "skill:5", "Skills"),
            ("Items", "craft:6", "Office"),
            ("Equipment", "item:6", "Equipment"),
            ("Party", "quests", "Quests"),
            ("Quests", "check", "Quests"),
        ] {
            if page != "Quests" {
                send(&mut s, page, 0, page);
            }
            let step = s.dispatch(SemanticAction {
                target: "manage".into(),
                item_id: Some(id.into()),
                ..Default::default()
            });
            assert!(step.diag.accepted, "{page}: {}", step.diag.reason);
            assert_eq!(step.view.projection.screen_id, next);
            if next != "Office" && id != "quests" {
                send(&mut s, "back", 0, "Office");
            }
        }
        for (j, screen) in ["Office", "Dungeon"].into_iter().enumerate() {
            if j == 1 {
                send(&mut s, "Map", 0, "Map");
                send(&mut s, "enter:1", 0, screen);
            }
            let save = |s: &mut Session, slot: u8| -> Result<serde_json::Value> {
                send(s, "open:save", 0, "Save");
                send(s, &format!("slot:{slot}"), 0, "Save");
                let step = s.dispatch(SemanticAction {
                    target: "save:confirm".into(),
                    value: json!("Test"),
                    ..Default::default()
                });
                assert!(step.diag.accepted, "{}", step.diag.reason);
                Ok(json!(
                    Profile::open(profile.path())?.load(slot)?.unwrap().progress
                ))
            };
            let before = save(&mut s, 0)?;
            drop(s);
            s = open()?;
            send(&mut s, "logo:skip", 0, "Title");
            send(&mut s, "title:load", 0, "Load");
            send(&mut s, "slot:0", 0, screen);
            assert_eq!(save(&mut s, 1)?, before);
            let c = &before["title_state"]["campaign"];
            assert_eq!(c["equipped"], 2);
            assert_eq!(c["weapons"]["3"]["level"], 1);
            assert_eq!(c["materials"]["4"]["count"], 3);
            assert_eq!(c["training"]["8"], 1);
            assert_eq!(c["abilities"][0]["Skill"], 5);
            assert_eq!(c["pack"][1]["Item"], 6);
            let vars = &before["vm"]["vars"]["scenario"];
            assert_eq!(vars[(131072 + 30).to_string()], 4);
            assert_eq!(vars[(131072 + 753).to_string()], 101);
            assert_eq!(vars[(131072 + 50).to_string()], 13);
            assert_eq!(vars[(131072 + 891).to_string()], 1);
            if j == 1 {
                assert_eq!(vars[(131072 + 210).to_string()], 42);
                assert_eq!(c["visits"]["9"], 1);
                if let Some(ref old) = expected {
                    assert_eq!(&before, old);
                }
                expected = Some(before);
            }
        }
    }
    Ok(())
}

#[test]
fn counter_in_dialogue_and_history() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut data = Data::load(&fixture(tmp.path())?)?;
    let mut code = vec![
        op(Opcode::Calc, vec![Value::Text("C725=17".into())]),
        op(Opcode::Text, vec![Value::Text("Score &C725&".into())]),
        op(Opcode::Cr, vec![]),
    ];
    for (pc, i) in code.iter_mut().enumerate() {
        i.pc = pc;
        i.end_pc = pc + 1;
    }
    data.program.get_mut("init.box").unwrap()[0].code = code;
    let mut s = Session::new(
        Box::new(data),
        Profile::open(tmp.path())?,
        Default::default(),
        Default::default(),
    )?;
    send(&mut s, "logo:skip", 0, "Prologue");
    send(&mut s, "advance", 0, "Title");
    assert_eq!(
        send(&mut s, "title:start", 0, "Start").values["message"],
        "Score 17"
    );
    assert_eq!(
        send(&mut s, "open:log", 0, "BackLogWnd").lists["items"][0]
            .label
            .trim(),
        "Score 17"
    );
    Ok(())
}

#[test]
fn combat_table_tags_are_exact_and_column_specific() {
    use aoi_assets::obj::Cell::{Int, Text};
    let mut unit: Vec<_> = (0..62).map(|_| Text("*".into())).collect();
    unit[61] = Text("打撃".into());
    let mut skill: Vec<_> = (0..70).map(|_| Text("*".into())).collect();
    skill[58..=61].fill_with(|| Int(1));
    skill[69] = Text("単体".into());
    assert_eq!(tables::attack_attribute(&skill, &unit), Some(1));
    for (index, tag) in ["斬撃", "打撃", "突刺", "無", "火炎", "冷気", "電撃", "闇"]
        .into_iter()
        .enumerate()
    {
        skill[55] = Text(tag.into());
        assert_eq!(tables::attack_attribute(&skill, &unit), Some(index));
    }
    skill[55] = Text("unknown".into());
    assert_eq!(tables::attack_attribute(&skill, &unit), None);
    for (index, tag) in ["攻撃", "２回攻撃", "３回攻撃", "４回攻撃", "５回攻撃"]
        .into_iter()
        .enumerate()
    {
        skill[37] = Text(tag.into());
        assert_eq!(tables::attack_hits(&skill), Some(index + 1));
    }
    skill[69] = Text("範囲".into());
    assert!(matches!(
        tables::shape(&skill),
        Some(tables::Shape::Diamond)
    ));
    assert_eq!(tables::attack_hits(&skill), Some(5));
    skill[69] = Text("単体".into());
    skill[4] = Text("回復".into());
    skill[5] = Text("本人".into());
    for tag in ["回復", "異常回復"] {
        skill[37] = Text(tag.into());
        assert!(tables::manual_self_heal(&skill));
        assert_eq!(tables::attack_hits(&skill), None);
    }
    skill[37] = Text("自動異常回復".into());
    assert!(!tables::manual_self_heal(&skill));
    skill[37] = Text("回復".into());
    skill[5] = Text("遠隔".into());
    assert!(!tables::manual_self_heal(&skill));
}

fn combat_tables(d: &mut Data, encounter: Encounter) {
    let mut put = |table: &str, rows: &[&[(usize, &str)]]| {
        let schema = tables::CAMPAIGN
            .iter()
            .find(|(n, _)| *n == table)
            .unwrap()
            .1;
        d.tables.insert(table.into(), records(schema, rows));
    };
    let stone_class = if encounter == Encounter::EnemyPush {
        "1"
    } else {
        "3"
    };
    let recovery = encounter == Encounter::Recovery;
    put(
        "unit.obj",
        &[
            &[(0, "1"), (1, "Leader"), (24, "40")],
            &[
                (0, "9"),
                (1, "Stone"),
                (6, stone_class),
                (24, "40"),
                (25, "4"),
                (26, "4"),
                (57, "100"),
                (63, "Roll"),
                (64, "1"),
                (66, "Impact"),
                (67, "1"),
            ],
            &[
                (0, "8"),
                (1, "Ally"),
                (
                    6,
                    match encounter {
                        Encounter::Trap => "5",
                        Encounter::Sentinel => "3",
                        _ => "0",
                    },
                ),
                (24, "10"),
                (11, "10"),
                (25, "4"),
                (26, "4"),
                (
                    28,
                    if matches!(
                        encounter,
                        Encounter::Summon | Encounter::Trap | Encounter::Sentinel
                    ) {
                        "100"
                    } else {
                        "0"
                    },
                ),
                (
                    63,
                    if matches!(encounter, Encounter::Trap | Encounter::Sentinel) {
                        "Venom"
                    } else {
                        "Strike"
                    },
                ),
                (64, "1"),
            ],
            &[
                (0, "7"),
                (1, "Scout"),
                (3, "1"),
                (4, "a"),
                (6, "1"),
                (8, "1"),
                (9, "1"),
                (11, "10"),
                (20, "1"),
                (
                    14,
                    if matches!(
                        encounter,
                        Encounter::Tactics
                            | Encounter::Reinforcement
                            | Encounter::Allies
                            | Encounter::Support
                            | Encounter::Medic
                    ) {
                        "90"
                    } else {
                        "0"
                    },
                ),
                (
                    66,
                    if matches!(
                        encounter,
                        Encounter::Jump | Encounter::LineJump | Encounter::WideJump
                    ) {
                        "Swing"
                    } else if matches!(
                        encounter,
                        Encounter::Tactics
                            | Encounter::Reinforcement
                            | Encounter::Allies
                            | Encounter::Support
                            | Encounter::Medic
                    ) {
                        "Venom"
                    } else {
                        "*"
                    },
                ),
                (67, "1"),
                (68, "100"),
                (24, "12"),
                (25, "4"),
                (26, "4"),
                (
                    27,
                    if matches!(
                        encounter,
                        Encounter::Push
                            | Encounter::Jump
                            | Encounter::LineJump
                            | Encounter::WideJump
                            | Encounter::Shove
                            | Encounter::Rise
                            | Encounter::Drop
                    ) {
                        "500"
                    } else {
                        "200"
                    },
                ),
                (28, "100"),
                (29, "1"),
                (63, "Strike"),
                (64, "1"),
                (65, "100"),
                (75, "11"),
                (76, "6"),
                (77, "Ore"),
                (78, "100"),
            ],
        ],
    );
    put(
        "weapon.obj",
        &[
            &[
                (0, "2"),
                (1, "Blade"),
                (2, "1"),
                (3, "長剣"),
                (5, "100"),
                (19, "5"),
                (44, "Strike"),
                (45, "1"),
                (46, "1"),
                (56, "6"),
                (63, "6"),
                (49, "2"),
            ],
            EDGE_RECIPE,
        ],
    );
    put(
        "item.obj",
        &[&[
            (0, "6"),
            (1, "Tonic"),
            (18, "2"),
            (25, "1"),
            (26, "1"),
            (27, "1"),
            (29, "Heal"),
            (30, "1"),
            (31, "1"),
        ]],
    );
    let mut basic = [
        (0, "9"),
        (1, "Strike"),
        (5, "近接"),
        (12, "2"),
        (37, "攻撃"),
        (38, "100"),
        (39, "100"),
        (40, "100"),
        (55, "打撃"),
        (58, "1"),
        (59, "1"),
        (60, "1"),
        (61, "1"),
        (69, "単体"),
        (76, "200"),
        (77, "200"),
        (78, "100"),
        (79, "100"),
        (80, "100"),
        (81, "100"),
        (83, "1"),
        (32, "6"),
        (34, "5"),
        (46, "100"),
        (47, "100"),
        (48, "100"),
    ];
    if encounter == Encounter::Kite {
        basic[9] = (58, "2");
        basic[10] = (59, "3");
        basic[11] = (60, "2");
        basic[12] = (61, "3");
    }
    let mut skill = basic;
    skill[0] = (0, "5");
    skill[1] = (1, "Swing");
    skill[4] = (37, "２回攻撃");
    for (col, value) in &mut skill {
        if matches!(*col, 32 | 34) {
            *value = "999";
        }
    }
    let mut venom = basic.to_vec();
    venom[0] = (0, "12");
    venom[1] = (1, "Venom");
    venom[4] = (37, "毒");
    venom.extend([(4, "攻撃"), (42, "100"), (43, "2")]);
    if encounter == Encounter::Allies {
        venom[4] = (37, "攻撃");
        venom[5] = (38, "75");
        venom[6] = (39, "75");
        venom[13] = (69, "範囲");
        venom.extend([(71, "0"), (72, "1"), (73, "0"), (74, "1")]);
    }
    if matches!(encounter, Encounter::Support | Encounter::Medic) {
        venom.retain(|(i, _)| !matches!(i, 4 | 37 | 38 | 39));
        venom.extend([
            (4, "回復"),
            (
                37,
                if encounter == Encounter::Medic {
                    "回復"
                } else {
                    "攻撃増加"
                },
            ),
            (56, "味"),
            (38, "8"),
            (39, "8"),
        ]);
    }
    if matches!(encounter, Encounter::Trap | Encounter::Sentinel) {
        venom[4] = (
            37,
            if encounter == Encounter::Trap {
                "自壊速度減少"
            } else {
                "反撃"
            },
        );
        venom.retain(|(i, _)| !matches!(i, 42 | 43 | 76 | 77));
        if encounter == Encounter::Trap {
            venom.retain(|(i, _)| !(58..=61).contains(i));
            venom.extend([(42, "100"), (43, "10")]);
        } else {
            venom.extend([(42, "0"), (43, "100")]);
        }
    }
    let mut sweep = skill.to_vec();
    sweep.push((19, "100"));
    let push = matches!(encounter, Encounter::Push | Encounter::EnemyPush);
    if push || encounter == Encounter::Weaken {
        sweep[4] = (
            37,
            if push {
                "ノックバック"
            } else {
                "各種減少"
            },
        );
        sweep.extend([
            (4, "攻撃"),
            (42, "100"),
            (43, if push { "1" } else { "60" }),
        ]);
    }
    if matches!(encounter, Encounter::Uphill | Encounter::HighArea) {
        sweep[4] = (37, "ノックバック");
        sweep.extend([(4, "攻撃"), (42, "100"), (43, "1")]);
        if encounter == Encounter::Uphill {
            sweep[2] = (5, "遠隔");
            sweep.extend([(63, "-2"), (64, "2"), (65, "-2"), (66, "2")]);
        } else {
            sweep.retain(|(i, _)| !(58..=61).contains(i) && *i != 69);
            sweep.extend([
                (69, "範囲"),
                (70, "全"),
                (71, "1"),
                (72, "1"),
                (73, "1"),
                (74, "1"),
            ]);
        }
    }
    if matches!(
        encounter,
        Encounter::Shove | Encounter::Rise | Encounter::Drop
    ) {
        sweep[4] = (37, "ノックバック攻撃減少");
        sweep.extend([(4, "攻撃"), (42, "100"), (43, "1"), (44, "100"), (45, "60")]);
    }
    if encounter == Encounter::Parry {
        sweep[4] = (37, "パリィ");
        sweep[5] = (38, "1");
        sweep[7] = (40, "4");
    }
    if matches!(
        encounter,
        Encounter::Jump | Encounter::LineJump | Encounter::WideJump
    ) {
        sweep[4] = (37, "飛び込み攻撃");
        sweep[10] = (59, "4");
        sweep[12] = (61, "4");
        if encounter != Encounter::Jump {
            sweep[13] = (
                69,
                if encounter == Encounter::WideJump {
                    "直３"
                } else {
                    "直線"
                },
            );
            sweep.extend([(72, "2"), (74, "2")]);
        }
    }
    if matches!(encounter, Encounter::MoveCharge | Encounter::GuardCharge) {
        sweep[4] = (
            37,
            if encounter == Encounter::MoveCharge {
                "移動時チャージ"
            } else {
                "防御時チャージ"
            },
        );
        sweep[5] = (38, "100");
        sweep[6] = (
            39,
            if encounter == Encounter::MoveCharge {
                "100"
            } else {
                "0"
            },
        );
        sweep[7] = (40, "0");
        sweep.push((41, "150"));
    }
    if encounter == Encounter::Passive {
        sweep[4] = (37, "*");
        sweep.extend([(84, "攻撃力"), (85, "2"), (86, "2")]);
    }
    if encounter == Encounter::Counter {
        sweep[4] = (37, "反撃");
        sweep.push((43, "100"));
    }
    if encounter == Encounter::Sweep {
        sweep.retain(|(i, _)| !(58..=61).contains(i) && *i != 69);
        sweep.extend([(69, "範囲"), (71, "1"), (72, "1"), (73, "1"), (74, "1")]);
    }
    put(
        "skill.obj",
        &[
            &basic,
            &sweep,
            &venom,
            &[
                (0, "13"),
                (1, "Roll"),
                (12, "2"),
                (84, "固定ノックバック"),
                (85, "3"),
                (89, "4"),
            ],
            &[
                (0, "14"),
                (1, "Impact"),
                (12, "2"),
                (37, "飛ばされ攻撃"),
                (46, "150"),
                (47, "150"),
                (48, "100"),
                (60, "1"),
                (61, "1"),
                (38, "100"),
                (39, "100"),
                (40, "100"),
                (55, "打撃"),
                (58, "1"),
                (59, "1"),
                (69, "単体"),
            ],
            &[
                (0, "8"),
                (1, "Heal"),
                (
                    4,
                    if encounter == Encounter::Summon {
                        "召喚"
                    } else if encounter == Encounter::Bomb {
                        "攻撃"
                    } else {
                        "回復"
                    },
                ),
                (
                    5,
                    if encounter == Encounter::Bomb {
                        "遠隔"
                    } else {
                        "本人"
                    },
                ),
                (12, "2"),
                (40, "100"),
                (55, "打撃"),
                (58, "1"),
                (59, "3"),
                (63, "-1"),
                (64, "1"),
                (69, "単体"),
                (
                    37,
                    if encounter == Encounter::Summon {
                        "召喚"
                    } else if encounter == Encounter::AutoCure {
                        "自動異常回復"
                    } else if encounter == Encounter::Fatigue {
                        "疲労耐性"
                    } else if encounter == Encounter::Bomb {
                        "加算攻撃"
                    } else if encounter == Encounter::Tempo {
                        "テンポアップ"
                    } else {
                        "異常回復"
                    },
                ),
                (
                    56,
                    if encounter == Encounter::Summon {
                        "空"
                    } else {
                        "自"
                    },
                ),
                (42, "100"),
                (43, "10"),
                (
                    38,
                    if encounter == Encounter::Summon {
                        "8"
                    } else {
                        "3"
                    },
                ),
                (39, "3"),
            ],
        ],
    );
    put(
        "numdata.obj",
        &[
            &[
                (0, "100"),
                (2, "10000"),
                (3, "10"),
                (4, "9"),
                (5, "9"),
                (6, "500"),
                (7, "10"),
                (8, "20"),
                (10, "99"),
            ],
            &[(0, "21"), (2, "8")],
            &[(0, "22"), (3, "30")],
            &[(0, "23"), (4, "3"), (5, "2")],
            &[(0, "150"), (2, "4"), (3, "2"), (4, "4")],
            &[(0, "210"), (2, "1")],
            &[
                (0, "120"),
                (4, "100"),
                (9, "100"),
                (10, "100"),
                (
                    11,
                    if encounter == Encounter::Fatigue {
                        "50"
                    } else {
                        "100"
                    },
                ),
                (
                    16,
                    if encounter == Encounter::Fatigue {
                        "50"
                    } else {
                        "100"
                    },
                ),
            ],
            &[(0, "112"), (3, "999"), (10, "100"), (16, "100")],
            &[(0, "113")],
            &[(0, "235")],
            &[(0, "236")],
            &[
                (0, "275"),
                (3, "999"),
                (10, if recovery { "90" } else { "10" }),
            ],
            &[
                (0, "276"),
                (3, "999"),
                (10, if recovery { "90" } else { "20" }),
            ],
            &[(0, "121"), (3, "999"), (10, "100"), (16, "100")],
            &[(0, "600"), (2, "10")],
            &[(0, "230")],
            &[(0, "260"), (3, "5"), (10, "200")],
            &[(0, "261"), (3, "5"), (10, "100")],
            &[(0, "262"), (3, "5"), (10, "3")],
            &[(0, "240")],
            &[(0, "250")],
            &[(0, "270")],
            &[(0, "280")],
            &[(0, "281")],
            &[(0, "283")],
            &[(0, "284")],
            &[(0, "285")],
            &[
                (0, "300"),
                (3, if recovery { "25" } else { "0" }),
                (4, if recovery { "50" } else { "0" }),
                (5, "2"),
            ],
        ],
    );
    d.tables.insert(
        "aidata.obj".into(),
        records("IIIIIIIIIIIIIIII", &[&[(1, "20")]]),
    );
}

fn combat_start(root: &Path, profile: &Path) -> Result<Session> {
    start_encounter(root, profile, Encounter::Single)
}

fn start_encounter(root: &Path, profile: &Path, encounter: Encounter) -> Result<Session> {
    let mut game = dungeon_session(root, profile, encounter)?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:start", 0, "Office");
    send(&mut game, "Map", 0, "Map");
    send(&mut game, "enter:1", 0, "Dungeon");
    for _ in 0..2 {
        select(&mut game, 98);
    }
    Ok(game)
}

fn select(game: &mut Session, i: usize) -> TitleProjection {
    let step = game.dispatch(SemanticAction {
        target: "board:select".into(),
        value: json!(battle_map::project(i, 0)),
        ..Default::default()
    });
    assert!(step.diag.accepted, "{}", step.diag.reason);
    step.view.projection
}

fn checkpoint(game: &mut Session, dir: &Path) -> Result<Progress> {
    send(game, "open:save", 0, "Save");
    send(game, "slot:0", 0, "Save");
    let result = game.dispatch(SemanticAction {
        target: "save:confirm".into(),
        value: json!("Test"),
        ..Default::default()
    });
    assert!(result.diag.accepted, "{}", result.diag.reason);
    Ok(Profile::open(dir)?.load(0)?.unwrap().progress)
}

#[test]
fn combat_experience_thresholds_and_bonus_points() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut d = campaign_fixture(root.path())?;
    d.tables.insert(
        "numdata.obj".into(),
        records(
            "ISIIIIIIIIIIIIIIII",
            &[
                &[(0, "100"), (3, "9")],
                &[
                    (0, "220"),
                    (2, "2"),
                    (3, "9"),
                    (9, "9"),
                    (10, "10"),
                    (11, "3"),
                ],
                &[
                    (0, "225"),
                    (2, "2"),
                    (3, "3"),
                    (4, "4"),
                    (5, "5"),
                    (6, "6"),
                    (7, "7"),
                    (8, "8"),
                    (9, "9"),
                    (10, "2"),
                    (11, "4"),
                    (12, "4"),
                    (13, "4"),
                    (14, "4"),
                    (15, "4"),
                    (16, "5"),
                    (17, "7"),
                ],
            ],
        ),
    );
    let mut p = Progress::default();
    p.vm.vars.set((2, 110), 1);
    d.gain_exp(&mut p, 21);
    for (key, n) in [(110, 3), (111, 1), (139, 6), (359, 2)] {
        assert_eq!(flow::number(&p, key), n);
    }
    d.gain_exp(&mut p, 14);
    assert_eq!(flow::number(&p, 110), 3);
    d.gain_exp(&mut p, 1);
    assert_eq!(flow::number(&p, 110), 4);
    assert_eq!(flow::number(&p, 111), 0);

    // The last threshold is 31 EXP. Levels eight and nine have different bonuses.
    for (level, award, remainder, gains, points) in [
        (8, 31, 0, 1, 7),
        (8, 65, 3, 2, 14),
        (9, 30, 30, 0, 0),
        (9, 32, 1, 1, 7),
    ] {
        let mut p = Progress::default();
        p.vm.vars.set((2, 110), level);
        d.gain_exp(&mut p, award);
        for (key, expected) in [(110, 9), (111, remainder), (359, gains), (139, points)] {
            assert_eq!(
                flow::number(&p, key),
                expected,
                "level {level}, award {award}, C{key}"
            );
        }
    }
    Ok(())
}

#[test]
fn combat_overflow_recovery_uses_normal_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Recovery)?;
    select(&mut game, 113);
    send(&mut game, "board:skill", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 279), 1);
    // The raw gauges cap at 200/100. Clearing restores 25% of 20 and 50% of 10.
    for (key, expected) in [
        (104, 20),
        (107, 10),
        (103, 195),
        (106, 95),
        (105, 975),
        (108, 950),
    ] {
        assert_eq!(flow::number(&p, key), expected, "C{key}");
    }
    Ok(())
}

#[test]
fn combat_costs_use_separate_player_limits() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = combat_start(root.path(), profile.path())?;
    select(&mut game, 113);
    send(&mut game, "board:attack", 0, "Dungeon");
    let first = checkpoint(&mut game, profile.path())?;
    assert_eq!(
        (flow::number(&first, 103), flow::number(&first, 106)),
        (0, 5)
    );
    select(&mut game, 113);
    send(&mut game, "board:skill", 0, "Dungeon");
    let last = checkpoint(&mut game, profile.path())?;
    assert_eq!(
        (flow::number(&last, 103), flow::number(&last, 106)),
        (200, 100)
    );
    Ok(())
}

#[test]
fn combat_kill_event_runs_per_action_but_only_last_kill_clears() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Pair)?;
    for _ in 0..3 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let view = select(&mut game, 113);
    assert_eq!(view.values["board"]["actors"].as_object().unwrap().len(), 2);
    send(&mut game, "board:skill", 0, "Dungeon");
    let first = checkpoint(&mut game, profile.path())?;
    for (key, n) in [(270, 1), (273, 1), (279, 0), (718, 1), (719, 0)] {
        assert_eq!(flow::number(&first, key), n, "C{key}");
    }
    assert!(!flow::enabled(&first, 99));
    assert_eq!(flow::number(&first, 100), 32);
    select(&mut game, 127);
    send(&mut game, "board:skill", 0, "Dungeon");
    send(&mut game, "board:wait", 0, "Dungeon");
    let last = checkpoint(&mut game, profile.path())?;
    for (key, n) in [(270, 0), (273, 2), (279, 1), (718, 2), (719, 1)] {
        assert_eq!(flow::number(&last, key), n, "C{key}");
    }
    assert!(flow::enabled(&last, 99));
    // One surviving attacker deals four more damage before the two-point heal.
    assert_eq!(flow::number(&last, 100), flow::number(&first, 100) - 4 + 2);
    Ok(())
}

#[test]
fn combat_move_wait_and_retreat_replay() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = combat_start(root.path(), dir.path())?;
    let p = checkpoint(&mut game, dir.path())?;
    let replay = |game: &mut Session| {
        select(game, 127);
        let moved = select(game, 127);
        assert_eq!(moved.values["board"]["player"], 127);
        let waited = send(game, "board:wait", 0, "Dungeon");
        send(game, "board:return", 0, "Dungeon");
        let office = send(game, "board:confirm", 0, "Office");
        (waited.values, office.values)
    };
    let live = replay(&mut game);
    drop(game);
    let mut cold = resume_encounter(root.path(), dir.path(), Encounter::Single, &p)?;
    assert_eq!(live, replay(&mut cold));
    let end = checkpoint(&mut cold, dir.path())?;
    assert_eq!(flow::number(&end, 273), 0);
    assert_eq!(flow::number(&end, 50), flow::number(&p, 50));
    Ok(())
}

#[test]
fn combat_checkpoint_rewards_and_unlock() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = combat_start(root.path(), profile.path())?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let v = select(&mut game, 113);
    assert!(v.available_actions.contains("board:attack"));
    let v = send(&mut game, "board:attack", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"]["1"]["hp"], 6);
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(flow::number(&p, 100), 39);
    assert_eq!(flow::number(&p, 220), 5);
    assert_eq!(flow::number(&p, 230), 3);
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    select(&mut game, 113);
    let live = send(&mut game, "board:skill", 0, "Dungeon");
    send(&mut game, "board:return", 0, "Dungeon");
    let office = send(&mut game, "board:confirm", 0, "Office");
    drop(game);
    let mut game = dungeon_session(root.path(), profile.path(), Encounter::Single)?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:load", 0, "Load");
    let v = send(&mut game, "slot:0", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"], p.title_state["actors"]);
    assert!(!v.available_actions.contains("board:item"));
    select(&mut game, 113);
    let v = send(&mut game, "board:skill", 0, "Dungeon");
    for key in ["board", "board_log", "board_status"] {
        assert_eq!(v.values[key], live.values[key], "{key}");
    }
    assert_eq!(v.values["board"]["actors"], json!({}));
    assert!(
        v.values["board_log"]
            .as_str()
            .unwrap()
            .contains("Enemy HP -12")
    );
    assert!(
        v.values["board"]["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["index"] == 111 && t["cost"] == 1)
    );
    assert!(
        !game
            .dispatch(SemanticAction {
                target: "board:skill".into(),
                ..Default::default()
            })
            .diag
            .accepted
    );
    send(&mut game, "board:return", 0, "Dungeon");
    let cold = send(&mut game, "board:confirm", 0, "Office");
    assert_eq!(office.values, cold.values);
    let end = checkpoint(&mut game, profile.path())?;
    for (k, n) in [
        (270, 0),
        (273, 1),
        (276, 1),
        (279, 1),
        (111, 11),
        (50, flow::number(&p, 50) + 6),
        (717, 16),
        (715, 19),
    ] {
        assert_eq!(flow::number(&end, k), n, "C{k}");
    }
    assert_eq!(end.title_state["campaign"]["materials"]["4"]["count"], 8);
    Ok(())
}

#[test]
fn defeat_uses_exit_events_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = combat_start(root.path(), profile.path())?;
    for _ in 0..50 {
        let step = game.dispatch(SemanticAction {
            target: "board:wait".into(),
            ..Default::default()
        });
        assert!(step.diag.accepted, "{}", step.diag.reason);
        if step.view.projection.screen_id == "Office" {
            break;
        }
    }
    assert!(
        !game
            .dispatch(SemanticAction {
                target: "board:wait".into(),
                ..Default::default()
            })
            .diag
            .accepted
    );
    let end = checkpoint(&mut game, profile.path())?;
    for (k, n) in [
        (100, 0),
        (102, 0),
        (240, 2),
        (111, 0),
        (712, 0),
        (714, 18),
        (715, 19),
    ] {
        assert_eq!(flow::number(&end, k), n, "C{k}");
    }
    assert_eq!(end.title_state["campaign"]["materials"]["4"]["count"], 7);
    Ok(())
}

#[path = "../tests/m4/mod.rs"]
mod m4;

#[test]
fn combat_area_dispatches_each_kill_and_recovers_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Sweep)?;
    select(&mut game, 113);
    send(&mut game, "board:skill", 0, "Dungeon");
    let p = checkpoint(&mut game, profile.path())?;
    for (key, n) in [(270, 0), (273, 2), (718, 2), (719, 1), (279, 1)] {
        assert_eq!(flow::number(&p, key), n, "C{key}");
    }
    Ok(())
}

#[test]
fn combat_ai_scores_poison_and_resumes_windup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let open = || dungeon_session(root.path(), profile.path(), Encounter::Tactics);
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Tactics)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(p.title_state["actors"]["1"]["pending"], 66);
    drop(game);
    let mut game = open()?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:load", 0, "Load");
    send(&mut game, "slot:0", 0, "Dungeon");
    send(&mut game, "board:wait", 0, "Dungeon");
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(p.title_state["battle"]["effects"]["0"], 2);
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, profile.path())?;
    assert!(p.title_state["battle"]["effects"]["0"].is_null());
    Ok(())
}

fn resume_encounter(
    root: &Path,
    dir: &Path,
    encounter: Encounter,
    p: &Progress,
) -> Result<Session> {
    Profile::open(dir)?.save(0, String::new(), p)?;
    let mut game = dungeon_session(root, dir, encounter)?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:load", 0, "Load");
    send(&mut game, "slot:0", 0, "Dungeon");
    Ok(game)
}

#[test]
fn combat_wait_ticks_existing_poison_until_expiry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let dir = profile.path();
    let mut game = start_encounter(root.path(), dir, Encounter::Tactics)?;
    for _ in 0..3 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let mut p = checkpoint(&mut game, dir)?;
    assert_eq!(flow::number(&p, 100), 36);
    assert_eq!(p.title_state["battle"]["effects"]["0"], 2);
    drop(game);

    // Keep the attacker in recovery so only poison can damage the leader.
    p.title_state["actors"]["1"]["busy"] = json!(1000);
    let mut game = resume_encounter(root.path(), dir, Encounter::Tactics, &p)?;
    for (hp, remaining) in [(32, json!(1)), (28, json!(null)), (28, json!(null))] {
        send(&mut game, "board:wait", 0, "Dungeon");
        let after = checkpoint(&mut game, dir)?;
        assert_eq!(flow::number(&after, 100), hp);
        assert_eq!(after.title_state["battle"]["effects"]["0"], remaining);
    }
    Ok(())
}

#[test]
fn combat_wait_poison_can_defeat_leader() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let dir = profile.path();
    let mut game = combat_start(root.path(), dir)?;
    let mut p = checkpoint(&mut game, dir)?;
    drop(game);
    p.vm.vars.set((2, 100), 4);
    p.vm.vars.set((2, 102), 10);
    p.title_state["battle"]["effects"] = json!({"0":1});
    let mut game = resume_encounter(root.path(), dir, Encounter::Single, &p)?;
    send(&mut game, "board:wait", 0, "Office");
    let end = checkpoint(&mut game, dir)?;
    for (key, value) in [(100, 0), (102, 0), (240, 2), (714, 18), (715, 19)] {
        assert_eq!(flow::number(&end, key), value, "C{key}");
    }
    Ok(())
}

#[test]
fn combat_counter_kill_during_windup_does_not_spend_poison() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let dir = profile.path();
    let mut game = start_encounter(root.path(), dir, Encounter::Counter)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let mut p = checkpoint(&mut game, dir)?;
    drop(game);
    p.title_state["actors"]["1"]["hp"] = json!(6);
    p.title_state["battle"]["effects"] = json!({"0":2});
    let mut game = resume_encounter(root.path(), dir, Encounter::Counter, &p)?;
    select(&mut game, 113);
    send(&mut game, "board:attack", 0, "Dungeon");
    let after = checkpoint(&mut game, dir)?;
    assert_eq!(flow::number(&after, 270), 0);
    assert_eq!(flow::number(&after, 279), 1);
    assert_eq!(flow::number(&after, 100), 38);
    assert_eq!(after.title_state["battle"]["effects"]["0"], 2);
    assert!(after.title_state["battle"]["last"]["attack_9"].is_null());
    Ok(())
}

#[test]
fn combat_counter_charges_and_does_not_recurse() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Counter)?;
    for _ in 0..3 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    assert_reaction_motion(&game.observe().projection, "counter");
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(flow::number(&p, 100), 36);
    assert_eq!(p.title_state["actors"]["1"]["hp"], 6);
    Ok(())
}

#[test]
fn combat_heal_limit_spans_rooms_until_next_dungeon() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = dungeon_session(root.path(), profile.path(), Encounter::Single)?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:start", 0, "Office");
    send(&mut game, "Map", 0, "Map");
    send(&mut game, "enter:1", 0, "Dungeon");
    send(&mut game, "board:item", 0, "Dungeon");
    select(&mut game, 98);
    let view = select(&mut game, 98);
    assert!(!view.available_actions.contains("board:item"));
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(flow::number(&p, 210), 43);
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    send(&mut game, "board:return", 0, "Dungeon");
    send(&mut game, "board:confirm", 0, "Office");
    send(&mut game, "Map", 0, "Map");
    let view = send(&mut game, "enter:1", 0, "Dungeon");
    assert!(view.available_actions.contains("board:item"));
    Ok(())
}

#[test]
fn combat_deferred_deployment_consumes_marker_group_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Deferred)?;
    let p = checkpoint(&mut game, profile.path())?;
    assert_eq!(flow::number(&p, 270), 2);
    assert!(
        p.title_state["deferred_units"]
            .as_object()
            .unwrap()
            .is_empty()
    );
    let mut tiles: Vec<_> = p.title_state["actors"]
        .as_object()
        .unwrap()
        .values()
        .map(|a| a["tile"].as_u64().unwrap())
        .collect();
    tiles.sort();
    assert_eq!(tiles, [113, 127]);
    Ok(())
}

#[test]
fn combat_motion_and_cold_reload() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = combat_start(root.path(), profile.path())?;
    select(&mut game, 113);
    let live = send(&mut game, "board:attack", 0, "Dungeon");
    let sprites = &live.values["board"]["sprites"];
    assert!(
        sprites
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["phase"] == "attack"
                && s["motion"][0]["entry"] == "u001a0f.agf"
                && s["motion"][0]["frames"] == json!([2, 1, 1]))
    );
    checkpoint(&mut game, profile.path())?;
    drop(game);
    let mut game = dungeon_session(root.path(), profile.path(), Encounter::Single)?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:load", 0, "Load");
    let loaded = send(&mut game, "slot:0", 0, "Dungeon");
    assert_eq!(loaded.values["board"]["sprites"], *sprites);
    Ok(())
}

#[test]
fn combat_fixed_push_hurts_blocker_once() -> Result<()> {
    check_impact(Encounter::Push, 0, 116, 8)?;
    check_impact(Encounter::Push, 1, 116, 8)
}

#[test]
fn combat_enemy_push_and_impact_use_level_offset() -> Result<()> {
    check_impact(Encounter::EnemyPush, 0, 116, 8)?;
    check_impact(Encounter::EnemyPush, 1, 117, 6)
}

fn check_impact(encounter: Encounter, bonus: i32, blocker: i32, hp: i32) -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), encounter)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    p.vm.vars.set((2, 501), bonus);
    p.title_state["actors"]["1"]["busy"] = json!(1000);
    p.title_state["actors"]["1"]["tile"] = json!(blocker);
    p.title_state["actors"]["2"] = json!({"unit":9,"tile":113,"facing":1,"hp":40});
    p.title_state["campaign"]["units"]["2"] = json!(9);
    let mut game = resume_encounter(root.path(), dir.path(), encounter, &p)?;
    select(&mut game, 113);
    let v = send(&mut game, "board:skill", 0, "Dungeon");
    let actors = &v.values["board"]["actors"];
    assert_eq!(actors["2"]["tile"], blocker - 1);
    assert_eq!(actors["1"]["hp"], hp);
    Ok(())
}

#[test]
fn combat_displacement_and_combined_debuff() -> Result<()> {
    for encounter in [Encounter::Push, Encounter::Weaken] {
        let root = tempfile::tempdir()?;
        let profile = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), profile.path(), encounter)?;
        select(&mut game, 113);
        send(&mut game, "board:skill", 0, "Dungeon");
        let p = checkpoint(&mut game, profile.path())?;
        let actor = &p.title_state["actors"]["1"];
        if encounter == Encounter::Push {
            assert_eq!(actor["tile"], 114);
            assert!(actor["effects"]["7"].is_null());
        } else {
            assert_eq!(actor["effects"], json!({"1":59,"2":59,"3":59}));
        }
    }
    Ok(())
}

#[test]
fn combat_kill_script_deploys_reinforcement_before_recovery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let profile = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), profile.path(), Encounter::Reinforcement)?;
    for _ in 0..3 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let before = select(&mut game, 113);
    let after = send(&mut game, "board:skill", 0, "Dungeon");
    let enemy = |view: &TitleProjection| {
        view.values["board"]["sprites"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["defeat"].is_object())
            .unwrap()
            .clone()
    };
    let (old, new) = (enemy(&before), enemy(&after));
    assert_eq!(old["slot"], new["slot"]);
    assert_ne!(old["instance"], new["instance"]);
    let p = checkpoint(&mut game, profile.path())?;
    for (key, n) in [(270, 1), (273, 1), (279, 0), (718, 1)] {
        assert_eq!(flow::number(&p, key), n, "C{key}");
    }
    let actor = &p.title_state["actors"][flow::number(&p, 716).to_string()];
    assert_eq!(actor["tile"], 114);
    assert_eq!(actor["hp"], 12);
    assert_eq!(p.title_state["battle"]["effects"]["0"], 1);
    Ok(())
}

fn assert_reaction_motion(view: &TitleProjection, phase: &str) {
    let sprites = view.values["board"]["sprites"].as_array().unwrap();
    let hero = sprites.iter().find(|s| s["slot"] == "0").unwrap();
    assert_eq!(hero["phase"], phase);
    assert_eq!(hero["motion"][0]["frames"], json!([1, 1]));
    assert_eq!(hero["layers"][0]["frames"], json!([2, 1, 1]));
}

#[test]
fn combat_parry_after_cold_windup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Parry)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["actors"]["1"]["pending"], 63);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Parry, &p)?;
    let v = send(&mut game, "board:wait", 0, "Dungeon");
    assert_reaction_motion(&v, "parry");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 100), 40);
    assert_eq!(p.title_state["battle"]["phase"], "parry");
    assert_eq!(
        p.title_state["battle"]["last"]["skill_5"],
        flow::number(&p, 220)
    );
    Ok(())
}

#[test]
fn combat_same_board_refreshes_flags_and_actors_between_queries() -> Result<()> {
    use aoi_maken_domain::{Shape, Skill, Tile};
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Jump)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    let mut data = campaign_fixture(root.path())?;
    let mount = (CONFIG.mount)(root.path())?;
    data.media = media::Catalog::load(&mount)?;
    data.maps = battle_map::load(&mount, &data.media)?;
    let (_, board) = data.board(&p).unwrap();
    let landing = |p: &Progress| {
        let skill = Skill {
            shape: Shape::Single,
            cast: 1..=4,
            radius: 0..=0,
            heights: 0..=0,
            area_height: false,
        };
        board
            .snapshot(&data, p)
            .area(Tile::new(112).unwrap(), Tile::new(110).unwrap(), skill)
            .unwrap()
            .landing()
    };
    p.title_state["actors"]["1"]["tile"] = json!(110);
    assert_eq!(landing(&p), 112);
    p.vm.vars.set((4, 99), 1);
    assert_eq!(landing(&p), 111);
    p.title_state["actors"]["1"]["tile"] = json!(111);
    assert_eq!(landing(&p), 110);
    p.title_state["actors"]["2"] = json!({"tile":110,"hp":1,"unit":8,"summon_level":0});
    assert_eq!(landing(&p), 112);
    p.title_state["actors"]["2"]["hp"] = json!(0);
    assert_eq!(landing(&p), 110);
    Ok(())
}

#[test]
fn combat_jump_both_sides_follow_current_occupancy() -> Result<()> {
    for encounter in [Encounter::Jump, Encounter::LineJump, Encounter::WideJump] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        let mut p = checkpoint(&mut game, dir.path())?;
        drop(game);
        let (target, end, short) = if encounter == Encounter::Jump {
            (115, 114, 113)
        } else {
            (128, 158, 143)
        };
        p.title_state["actors"]["2"] = json!({"unit":8,"tile":end,"hp":12,"busy":1000,"facing":0});
        for (turn, expected) in [(0, short), (1, end), (2, short), (3, end), (4, short)] {
            match turn {
                1 => p.title_state["actors"]["2"]["tile"] = json!(150),
                2 => p.title_state["actors"]["2"]["tile"] = json!(end),
                3 => p.title_state["actors"]["2"]["hp"] = json!(0),
                4 => {
                    p.title_state["actors"]["3"] =
                        json!({"unit":8,"tile":end,"hp":10,"busy":1000,"facing":0,"summon_level":0})
                }
                _ => (),
            }
            for enemy in [false, true] {
                let mut state = p.clone();
                let (player, actor) = if enemy { (target, 112) } else { (112, target) };
                state.vm.vars.set((2, 211), player % 15);
                state.vm.vars.set((2, 212), player / 15);
                let scout = &mut state.title_state["actors"]["1"];
                scout["tile"] = json!(actor);
                scout["busy"] = json!(if enemy { 0 } else { 1000 });
                if enemy {
                    scout["pending"] = json!(66);
                    scout["alert"] = json!(true);
                }
                let mut game = resume_encounter(root.path(), dir.path(), encounter, &state)?;
                let board = if enemy {
                    send(&mut game, "board:wait", 0, "Dungeon")
                } else {
                    select(&mut game, target as usize);
                    send(&mut game, "board:skill", 0, "Dungeon")
                };
                let board = &board.values["board"];
                let landed = if enemy {
                    &board["actors"]["1"]["tile"]
                } else {
                    &board["player"]
                };
                assert_eq!(
                    landed, expected,
                    "enemy={enemy} turn={turn} target={target}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn combat_jump_skips_intermediate_gate_but_rejects_gate_and_goal_landings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Jump)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    // Tile 111 is closed by flag 99. Tile 98 is a room exit.
    for (source, target, expected) in [(112, 109, 110), (112, 110, 112), (96, 99, 97)] {
        p.vm.vars.set((2, 211), source % 15);
        p.vm.vars.set((2, 212), source / 15);
        p.title_state["actors"]["1"]["tile"] = json!(target);
        let mut game = resume_encounter(root.path(), dir.path(), Encounter::Jump, &p)?;
        select(&mut game, target);
        let v = send(&mut game, "board:skill", 0, "Dungeon");
        assert_eq!(v.values["board"]["player"], expected);
    }
    Ok(())
}

#[test]
fn combat_line_jump_keeps_diagonal_targets_column() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::LineJump)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    p.title_state["actors"]["1"]["tile"] = json!(128);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::LineJump, &p)?;
    select(&mut game, 128);
    send(&mut game, "board:skill", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!((flow::number(&p, 211), flow::number(&p, 212)), (8, 10));
    Ok(())
}

#[test]
fn combat_enemy_support_uses_injured_teammate_across_reload() -> Result<()> {
    for encounter in [Encounter::Support, Encounter::Medic] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        let mut p = checkpoint(&mut game, dir.path())?;
        drop(game);
        p.title_state["actors"]["2"] = json!({"unit":7,"tile":114,"facing":1,"hp":5,"busy":1000});
        p.title_state["campaign"]["units"]["2"] = json!(7);
        let mut game = resume_encounter(root.path(), dir.path(), encounter, &p)?;
        for _ in 0..2 {
            send(&mut game, "board:wait", 0, "Dungeon");
        }
        let p = checkpoint(&mut game, dir.path())?;
        assert_eq!(p.title_state["actors"]["1"]["aim"], 2);
        drop(game);
        let mut game = resume_encounter(root.path(), dir.path(), encounter, &p)?;
        let v = send(&mut game, "board:wait", 0, "Dungeon");
        let target = &v.values["board"]["actors"]["2"];
        if encounter == Encounter::Support {
            assert_eq!(target["effects"]["11"], 1);
        } else {
            assert_eq!(target["hp"], 12);
        }
    }
    Ok(())
}

#[test]
fn combat_passive_equipped_attack_bonus() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Passive)?;
    select(&mut game, 113);
    let v = send(&mut game, "board:attack", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"]["1"]["hp"], 4);
    Ok(())
}

#[test]
fn combat_stationary_summons_react_to_contact_or_hit() -> Result<()> {
    for encounter in [Encounter::Trap, Encounter::Sentinel] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        let mut p = checkpoint(&mut game, dir.path())?;
        drop(game);
        p.title_state["actors"]["2"] = json!({"unit":8,"tile":if encounter==Encounter::Trap{113}else{114},"facing":3,"hp":10,"summon_level":0});
        p.title_state["actors"]["1"]["pending"] = json!(63);
        p.title_state["actors"]["1"]["aim"] = json!(2);
        let mut game = resume_encounter(root.path(), dir.path(), encounter, &p)?;
        let v = send(&mut game, "board:wait", 0, "Dungeon");
        let actors = &v.values["board"]["actors"];
        assert_eq!(actors["1"]["hp"], 8);
        if encounter == Encounter::Trap {
            assert_eq!(actors["1"]["effects"]["3"], 9);
            assert!(actors.get("2").is_none());
        } else {
            assert_eq!(actors["2"]["hp"], 6);
        }
    }
    Ok(())
}

#[test]
fn combat_friendly_class_one_summon_does_not_block_last_kill() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Single)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    p.vm.vars.set((2, 100), 20);
    p.title_state["actors"]["1"]["busy"] = json!(1000);
    // Same unit class as the enemy, with a zero-level summon bonus.
    p.title_state["actors"]["2"] = json!({
        "unit":7, "tile":114, "facing":3, "hp":12, "summon_level":0,
        "busy":1000, "effects":{"20":100}
    });
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Single, &p)?;
    select(&mut game, 113);
    send(&mut game, "board:skill", 0, "Dungeon");
    let mut cleared = checkpoint(&mut game, dir.path())?;
    drop(game);
    assert!(cleared.title_state["actors"]["2"]["hp"].as_i64().unwrap() > 0);
    for (key, n) in [(270, 0), (273, 1), (279, 1), (718, 1), (719, 1), (100, 22)] {
        assert_eq!(flow::number(&cleared, key), n, "C{key}");
    }
    assert!(flow::enabled(&cleared, 99));

    cleared.title_state["actors"]["2"]["effects"]["20"] = json!(1);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Single, &cleared)?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let expired = checkpoint(&mut game, dir.path())?;
    assert!(expired.title_state["actors"].get("2").is_none());
    for key in [270, 273, 279, 718, 719, 100] {
        assert_eq!(
            flow::number(&expired, key),
            flow::number(&cleared, key),
            "C{key}"
        );
    }
    Ok(())
}

#[test]
fn combat_summon_empty_tile_and_replay_expiry() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Summon)?;
    assert!(
        !select(&mut game, 113)
            .available_actions
            .contains("board:item")
    );
    assert!(
        select(&mut game, 114)
            .available_actions
            .contains("board:item")
    );
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    let ally = &p.title_state["actors"]["2"];
    assert_eq!(ally["tile"], 114);
    assert_eq!(ally["unit"], 8);
    assert_eq!(ally["effects"]["20"], 100);
    let live = send(&mut game, "board:wait", 0, "Dungeon");
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Summon, &p)?;
    let cold = send(&mut game, "board:wait", 0, "Dungeon");
    assert_eq!(cold.values["board"], live.values["board"]);
    assert_eq!(cold.values["board"]["actors"]["2"]["effects"]["20"], 99);
    let v = send(&mut game, "board:wait", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"]["2"]["pending"], 63);
    let v = send(&mut game, "board:wait", 0, "Dungeon");
    assert_eq!(v.values["board"]["actors"]["1"]["hp"], 8);
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    p.title_state["actors"]["2"]["effects"]["20"] = json!(1);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Summon, &p)?;
    let v = send(&mut game, "board:wait", 0, "Dungeon");
    assert!(v.values["board"]["actors"].get("2").is_none());
    Ok(())
}

#[test]
fn combat_auto_cure_on_lethal_hit_preserves_buffs_and_consumes_use() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::AutoCure)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    p.vm.vars.set((2, 100), 1);
    p.title_state["actors"]["1"]["pending"] = json!(63);
    p.title_state["battle"]["effects"] = json!({"1":9,"11":9});
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::AutoCure, &p)?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 100), 3);
    assert_eq!(p.title_state["battle"]["effects"], json!({"11":8}));
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    Ok(())
}

#[test]
fn combat_auto_cure_cannot_reuse_exhausted_item() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::AutoCure)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    drop(game);
    p.vm.vars.set((2, 100), 1);
    p.title_state["battle"]["effects"] = json!({"0":1});
    p.title_state["battle"]["used"] = json!({"6":1});
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::AutoCure, &p)?;
    send(&mut game, "board:wait", 0, "Office");
    drop(game);
    p.title_state["battle"]["used"] = json!({});
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::AutoCure, &p)?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let saved = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&saved, 100), 3);
    assert_eq!(saved.title_state["battle"]["used"]["6"], 1);
    Ok(())
}

#[test]
fn combat_move_charge_survives_until_next_move() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::MoveCharge)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    select(&mut game, 127);
    select(&mut game, 127);
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["battle"]["charge"]["move"], 100);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::MoveCharge, &p)?;
    select(&mut game, 112);
    let v = select(&mut game, 112);
    assert_eq!(v.values["board"]["player"], 112);
    let after = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&after, 220) - flow::number(&p, 220), 1);
    assert!(after.title_state["battle"]["charge"]["move"].is_null());
    Ok(())
}

#[test]
fn combat_charge_reactions_require_ready_skills() -> Result<()> {
    for encounter in [Encounter::MoveCharge, Encounter::GuardCharge] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        for _ in 0..2 {
            send(&mut game, "board:wait", 0, "Dungeon");
        }
        let mut ready = checkpoint(&mut game, dir.path())?;
        drop(game);
        ready.title_state["battle"]["charge"] = json!({});
        ready.title_state["battle"]["last"]["attack_9"] = json!(flow::number(&ready, 220));
        let mut game = resume_encounter(root.path(), dir.path(), encounter, &ready)?;
        if encounter == Encounter::MoveCharge {
            select(&mut game, 127);
            select(&mut game, 127);
        } else {
            send(&mut game, "board:wait", 0, "Dungeon");
        }
        let p = checkpoint(&mut game, dir.path())?;
        assert_eq!(p.title_state["battle"]["charge"]["attack_9"], 150);
        assert!(p.title_state["battle"]["last"]["skill_5"].is_number());
    }
    Ok(())
}

#[test]
fn combat_fatigue_item_uses_separate_effect() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Fatigue)?;
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["battle"]["effects"]["17"], 10);
    for (protected, initial, hp) in [(true, 5, 6), (false, 5, 9), (false, 0, 8)] {
        let mut state = p.clone();
        state.vm.vars.set((2, 106), initial);
        state.vm.vars.set((2, 108), initial * 10);
        if !protected {
            state.title_state["battle"]["effects"] = json!({});
        }
        let mut g = resume_encounter(root.path(), dir.path(), Encounter::Fatigue, &state)?;
        select(&mut g, 113);
        let v = send(&mut g, "board:attack", 0, "Dungeon");
        assert_eq!(v.values["board"]["actors"]["1"]["hp"], hp);
    }
    Ok(())
}

#[test]
fn combat_jump_lands_before_occupied_target() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Jump)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    p.title_state["actors"]["1"]["tile"] = json!(115);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Jump, &p)?;
    select(&mut game, 115);
    send(&mut game, "board:skill", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 211), 9);
    assert_eq!(p.title_state["actors"]["1"]["hp"], 6);
    Ok(())
}

#[test]
fn combat_tactical_tempo_item_consumes_one_use() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Tempo)?;
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["battle"]["effects"]["19"], 10);
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    Ok(())
}

#[test]
fn combat_tactical_cliff_blocks_attack_and_step_up() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Cliff)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["actors"]["1"]["tile"], 113);
    p.title_state["actors"]["1"]["tile"] = json!(127);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Cliff, &p)?;
    let step = game.dispatch(SemanticAction {
        target: "board:select".into(),
        value: json!(battle_map::project(127, 2)),
        ..Default::default()
    });
    assert!(step.diag.accepted);
    let view = step.view.projection;
    assert_eq!(view.values["board"]["selected"], 127);
    assert!(!view.available_actions.contains("board:attack"));
    let mut p = checkpoint(&mut game, dir.path())?;
    p.title_state["actors"]["1"]["tile"] = json!(115);
    drop(game);
    let game = resume_encounter(root.path(), dir.path(), Encounter::Cliff, &p)?;
    let view = game.observe().projection;
    let tiles = view.values["board"]["tiles"].as_array().unwrap();
    assert!(tiles.iter().find(|t| t["index"] == 127).unwrap()["cost"].is_null());
    Ok(())
}

#[test]
fn combat_tactical_kite_then_windup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Kite)?;
    for _ in 0..3 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let p = checkpoint(&mut game, dir.path())?;
    let actor = &p.title_state["actors"]["1"];
    assert_ne!(actor["tile"], 113);
    assert_eq!(actor["pending"], 63);
    assert_eq!(actor["phase"], "windup");
    Ok(())
}

#[test]
fn combat_tactical_area_prioritizes_two_targets_across_reload() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Allies)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    p.title_state["actors"]["2"] = json!({"unit":8,"tile":127,"facing":1,"hp":10});
    p.title_state["campaign"]["units"]["2"] = json!(8);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Allies, &p)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["actors"]["1"]["pending"], 66);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Allies, &p)?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 100), 37);
    assert_eq!(p.title_state["actors"]["2"]["hp"], 7);
    Ok(())
}

#[test]
fn combat_tactical_separate_shove_and_debuff_parameters() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Shove)?;
    select(&mut game, 113);
    send(&mut game, "board:skill", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    let actor = &p.title_state["actors"]["1"];
    assert_eq!(actor["tile"], 114);
    assert_eq!(actor["effects"]["1"], 59);
    Ok(())
}

#[test]
fn combat_tactical_additive_item_requires_a_target() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Bomb)?;
    assert!(
        !game
            .observe()
            .projection
            .available_actions
            .contains("board:item")
    );
    select(&mut game, 113);
    send(&mut game, "board:item", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["battle"]["used"]["6"], 1);
    assert_eq!(p.title_state["actors"]["1"]["hp"], 3);
    Ok(())
}

#[test]
fn combat_tactical_ranged_limit_and_area_height_flag() -> Result<()> {
    for encounter in [Encounter::Uphill, Encounter::HighArea] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        let mut p = checkpoint(&mut game, dir.path())?;
        p.title_state["actors"]["1"]["tile"] = json!(127);
        drop(game);
        let mut game = resume_encounter(root.path(), dir.path(), encounter, &p)?;
        let step = game.dispatch(SemanticAction {
            target: "board:select".into(),
            value: json!(battle_map::project(127, 2)),
            ..Default::default()
        });
        assert!(step.diag.accepted);
        assert_eq!(step.view.projection.values["board"]["selected"], 127);
        assert_eq!(
            step.view
                .projection
                .available_actions
                .contains("board:skill"),
            encounter == Encounter::Uphill
        );
        if encounter == Encounter::Uphill {
            send(&mut game, "board:skill", 0, "Dungeon");
            let p = checkpoint(&mut game, dir.path())?;
            assert_eq!(p.title_state["actors"]["1"]["hp"], 6);
            assert_eq!(p.title_state["actors"]["1"]["tile"], 127);
        }
    }
    Ok(())
}

#[test]
fn combat_tactical_shove_cannot_climb_but_can_drop_two_levels() -> Result<()> {
    for (encounter, expected) in [(Encounter::Rise, 113), (Encounter::Drop, 114)] {
        let root = tempfile::tempdir()?;
        let dir = tempfile::tempdir()?;
        let mut game = start_encounter(root.path(), dir.path(), encounter)?;
        select(&mut game, 113);
        send(&mut game, "board:skill", 0, "Dungeon");
        let p = checkpoint(&mut game, dir.path())?;
        assert_eq!(p.title_state["actors"]["1"]["tile"], expected);
    }
    Ok(())
}

#[test]
fn combat_tactical_secondary_target_survives_cold_windup() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dir = tempfile::tempdir()?;
    let mut game = start_encounter(root.path(), dir.path(), Encounter::Allies)?;
    let mut p = checkpoint(&mut game, dir.path())?;
    p.title_state["actors"]["1"]["tile"] = json!(115);
    p.title_state["actors"]["2"] = json!({"unit":8,"tile":114,"facing":1,"hp":10});
    p.title_state["campaign"]["units"]["2"] = json!(8);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Allies, &p)?;
    for _ in 0..2 {
        send(&mut game, "board:wait", 0, "Dungeon");
    }
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(p.title_state["actors"]["1"]["aim"], 2);
    assert_eq!(p.title_state["actors"]["1"]["pending"], 63);
    drop(game);
    let mut game = resume_encounter(root.path(), dir.path(), Encounter::Allies, &p)?;
    send(&mut game, "board:wait", 0, "Dungeon");
    let p = checkpoint(&mut game, dir.path())?;
    assert_eq!(flow::number(&p, 100), 40);
    assert_eq!(p.title_state["actors"]["2"]["hp"], 6);
    Ok(())
}
