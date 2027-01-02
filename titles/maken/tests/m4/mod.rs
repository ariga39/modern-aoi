use super::*;
use aoi_core::adapter::ImportOptions;
use proptest::prelude::*;

fn put(b: &mut [u8], at: usize, n: i32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

fn packed(b: &[u8]) -> Vec<u8> {
    let n = b.len() as i32;
    let mut out = vec![0; 21];
    for (i, v) in [n, n + 21, n, 0, n].into_iter().enumerate() {
        put(&mut out, 4 * i, v);
    }
    out.extend(b);
    out
}

fn archive(row: &mut [u8]) {
    for (i, ch) in "0m0.box".bytes().enumerate() {
        row[i * 2] = ch;
    }
}

#[test]
fn original_profile_round_trip() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mount = gallery_fixture(root.path())?;
    let saves = root.path().join("modern-aoi/saves");
    let original = root.path().join("Maken.sav");
    fs::create_dir(&original)?;
    let open = || -> Result<GameSession> {
        let mut d = Data::load(&mount)?;
        let schema = tables::CAMPAIGN
            .iter()
            .find(|(n, _)| *n == "unit.obj")
            .unwrap()
            .1;
        d.tables.insert(
            "unit.obj".into(),
            records(schema, &[&[(0, "7"), (1, "Scout"), (10, "1")]]),
        );
        GameSession::new(
            Box::new(d),
            Profile::open(&saves)?,
            StreamerPolicy {
                root: root.path().into(),
                ..Default::default()
            },
            Default::default(),
        )
    };
    let mut game = open()?;
    assert_eq!(game.legacy_save_dir().as_ref(), Some(&original));
    let write = |ext: &str, b: &[u8]| fs::write(original.join(format!("Maken{ext}")), b);
    let mut opt = vec![0; 184384];
    put(&mut opt, 0x2c8c0, i32::MAX);
    for flag in [10, 11, 14, 101] {
        opt[0x2ca50 + flag] = 1;
    }
    opt[0x6415] = 3;
    opt[0x641b] = 9;
    opt[0x6466] = 0x48;
    put(&mut opt, 0x29870, 7);
    put(&mut opt, 0x29878, 4);
    put(&mut opt, 0x64d0, 27);
    archive(&mut opt);
    opt[48] = 1;
    opt[0x6400] = 1;
    write(".opt", &packed(&opt))?;
    opt[0x6415] = 1;
    write(".opt2", &packed(&opt))?;
    let mut history = vec![0; 79520];
    archive(&mut history);
    put(&mut history, 48, 64);
    put(&mut history, 52, 71);
    let mut red = b"ARead\0\0\0".to_vec();
    red.extend(1420i32.to_le_bytes());
    red.extend(1i32.to_le_bytes());
    red.extend(packed(&history));
    write(".red", &red)?;
    let mut b = vec![0; 330416];
    let base = 0x25b38;
    for (i, n) in [(0, i32::MAX), (2, 1), (5, 1), (6, 37), (50, 19)] {
        put(&mut b, base + i * 4, n);
    }
    archive(&mut b[32004..]);
    put(&mut b, 0x304b0, 8);
    put(&mut b, 0x304b8, 12);
    put(&mut b, 0x307b0, 9);
    put(&mut b, 0x307b4, 3);
    write("00.dat", &packed(&b))?;
    write("A0.dat", &packed(&b))?;
    write("01.dat", &packed(&b)[..100])?;
    put(&mut b, base + 20, 2);
    write("02.dat", &packed(&b))?;
    put(&mut b, base + 20, 1);
    archive(&mut b);
    b[64] = 1;
    put(&mut b, 32000, 1);
    write("03.dat", &packed(&b))?;
    let options = ImportOptions {
        import_options: true,
        ..Default::default()
    };
    let (report, _) = game.import_legacy_saves(&original, &options)?;
    assert_eq!(report.slots_imported, [0, 100]);
    assert_eq!(
        report
            .slots_skipped
            .iter()
            .map(|s| s.reason.as_str())
            .collect::<Vec<_>>(),
        [
            "invalid_slot_data",
            "unsupported_checkpoint",
            "unsupported_script"
        ]
    );
    assert_eq!(report.read_imported, 1);
    assert_eq!(game.settings().text_speed, 3);
    assert_eq!(game.settings().volumes[0], 60);
    assert_eq!(game.settings().key_bindings.as_ref().unwrap()[0], "Up");
    drop(game);
    let profile = Profile::open(&saves)?;
    assert_eq!(
        profile.global.title_global["carryover"]["counters"]["50"],
        27
    );
    let p = profile.load(0)?.unwrap().progress;
    assert_eq!(flow::number(&p, 50), 19);
    assert_eq!(p.title_state["campaign"]["training"]["8"], 12);
    assert_eq!(p.title_state["campaign"]["visits"]["9"], 3);
    assert_eq!(json!(p), json!(profile.load(100)?.unwrap().progress));
    let mut game = open()?;
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:extra", 0, "ExtraMain");
    for panel in screens::EXTRA {
        let v = send(&mut game, panel, 0, panel);
        assert!(v.lists["items"].iter().any(|i| i.enabled), "{panel}");
        send(&mut game, "back", 0, "ExtraMain");
    }
    for page in [0, 10] {
        let mut game = open()?;
        send(&mut game, "logo:skip", 0, "Title");
        send(&mut game, "title:load", 0, "Load");
        send(&mut game, &format!("page:{page}"), 0, "Load");
        send(&mut game, "slot:0", 0, "Office");
    }
    write(".opt", b"bad")?;
    let (second, _) = game.import_legacy_saves(&original, &options)?;
    assert!(second.slots_imported.is_empty());
    assert_eq!(second.read_imported, 0);
    assert_eq!(second.unlocks_imported, 0);
    assert_eq!(game.settings().text_speed, 1);
    write(".red", &red[..24])?;
    assert!(game.import_legacy_saves(&original, &options).is_err());
    assert_eq!(
        json!(p),
        json!(Profile::open(&saves)?.load(0)?.unwrap().progress)
    );
    Ok(())
}

#[test]
fn playback() -> Result<()> {
    let mut expected = None;
    for _ in 0..2 {
        let root = tempfile::tempdir()?;
        let profile = tempfile::tempdir()?;
        let open = || dungeon_session(root.path(), profile.path(), Encounter::Single);
        let mut game = open()?;
        send(&mut game, "logo:skip", 0, "Title");
        send(&mut game, "title:prologue", 0, "Prologue");
        send(&mut game, "advance", 0, "Title");
        send(&mut game, "title:start", 0, "Office");
        for (panel, id, next) in [
            ("Smith", "craft:3", "Office"),
            ("Training", "train:8", "Office"),
            ("Party", "quests", "Quests"),
            ("Quests", "check", "Quests"),
        ] {
            if panel != "Quests" {
                send(&mut game, panel, 0, panel);
            }
            let step = game.dispatch(SemanticAction {
                target: "manage".into(),
                item_id: Some(id.into()),
                ..Default::default()
            });
            assert!(step.diag.accepted, "{}", step.diag.reason);
            assert_eq!(step.view.projection.screen_id, next);
        }
        send(&mut game, "back", 0, "Office");
        send(&mut game, "Map", 0, "Map");
        send(&mut game, "enter:1", 0, "Dungeon");
        for _ in 0..2 {
            select(&mut game, 98);
        }
        send(&mut game, "board:wait", 0, "Dungeon");
        select(&mut game, 113);
        send(&mut game, "board:attack", 0, "Dungeon");
        select(&mut game, 113);
        send(&mut game, "board:skill", 0, "Dungeon");
        send(&mut game, "board:return", 0, "Dungeon");
        send(&mut game, "board:confirm", 0, "Office");
        let saved = json!(checkpoint(&mut game, profile.path())?);
        drop(game);
        let mut game = open()?;
        send(&mut game, "logo:skip", 0, "Title");
        send(&mut game, "title:load", 0, "Load");
        send(&mut game, "slot:0", 0, "Office");
        assert_eq!(saved, json!(checkpoint(&mut game, profile.path())?));
        if let Some(old) = expected {
            assert_eq!(saved, old);
        }
        expected = Some(saved);
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]
    #[test]
    fn stateful_office(actions in prop::collection::vec(0u8..6, 2..18)) {
        exercise_office(actions)?;
    }
}

fn exercise_office(actions: Vec<u8>) -> std::result::Result<(), TestCaseError> {
    let root = tempfile::tempdir().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let open = || office_session(root.path(), profile.path()).unwrap();
    let mut game = open();
    send(&mut game, "logo:skip", 0, "Title");
    send(&mut game, "title:start", 0, "Office");
    let mut count = 0;
    for action in actions {
        match action {
            0..=2 => {
                let panel = ["Smith", "Party", "Equipment"][action as usize];
                send(&mut game, panel, 0, panel);
                send(&mut game, "back", 0, "Office");
            }
            3 => {
                send(&mut game, "Training", 0, "Training");
                let step = game.dispatch(SemanticAction {
                    target: "manage".into(),
                    item_id: Some("train:8".into()),
                    ..Default::default()
                });
                prop_assert!(step.diag.accepted);
                count += 1;
            }
            4 => {
                let step = game.dispatch(SemanticAction {
                    target: "board:attack".into(),
                    ..Default::default()
                });
                prop_assert!(!step.diag.accepted);
            }
            _ => {
                let saved = checkpoint(&mut game, profile.path()).unwrap();
                prop_assert_eq!(
                    saved.title_state["campaign"]["training"]["8"]
                        .as_i64()
                        .unwrap_or(0),
                    count
                );
                drop(game);
                game = open();
                send(&mut game, "logo:skip", 0, "Title");
                send(&mut game, "title:load", 0, "Load");
                send(&mut game, "slot:0", 0, "Office");
            }
        }
        prop_assert_eq!(game.observe().projection.screen_id, "Office");
    }
    let saved = checkpoint(&mut game, profile.path()).unwrap();
    prop_assert_eq!(
        saved.title_state["campaign"]["training"]["8"]
            .as_i64()
            .unwrap_or(0),
        count
    );
    Ok(())
}
