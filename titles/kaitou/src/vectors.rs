use super::{Data, host};
use aoi_core::{
    adapter::TitleAdapter,
    vm::{
        calc::Vars,
        runtime::{Boundary, Program, Script, Stage, Vm},
    },
};

#[test]
fn pe_calc() {
    let mut v = Vars::default();
    for (s, x) in [
        ("1+2*3", 7),
        ("(1+2)*3", 9),
        ("10-3-2", 5),
        ("2+3*4-5/2", 12),
        ("20/3", 6),
        ("-20/3", -6),
        ("20/-3", -6),
        ("-20%3", -2),
        ("20%-3", 2),
        ("10/0", 10),
        ("10%0", 10),
        ("5&3", 1),
        ("5|2", 7),
        ("5^3", 6),
        ("~0", -1),
        ("!0", 1),
        ("!5", 0),
        ("- -5", 5),
        ("3==3", 1),
        ("3!=3", 0),
        ("3<5", 1),
        ("5<=5", 1),
        ("5>3", 1),
        ("3>=5", 0),
        ("1&&2", 1),
        ("1&&0", 0),
        ("0||2", 1),
        ("0||0", 0),
        ("1+2==3&&4*2>7", 1),
        ("1|2==3", 1),
        ("5&3==1", 0),
        ("5&3!=0", 1),
        ("0==0&&1!=2||0", 1),
        ("1<2<3", 1),
        ("3>2>1", 0),
        ("1 1", 1),
        ("0 0", 1),
        ("1 0", 0),
        ("0 1", 0),
        ("5 5", 1),
        ("5 6", 0),
        ("F100 on\t", 0),
        ("F035 off\t", 1),
        ("F100=YES", 1),
        ("F100 on\t", 1),
        ("F035=ON", 1),
        ("F035 off\t", 0),
        ("1<<3", 1),
        ("1+2<<1", 0),
        ("16>>2", 1),
        ("8>>1+1", 1),
        ("ON", 1),
        ("YES", 1),
        ("OFF", 0),
        ("NO", 0),
        ("CL2=3", 3),
        ("CG1[CL2]+=5", 5),
        ("G4", 5),
        ("CP1=FG1=FL3=no", 0),
    ] {
        assert_eq!(v.eval(s), Ok(x), "{s}");
    }
}

#[test]
fn portrait_and_voice() {
    let mut data = Data::default();
    let mut stage = Stage::default();
    data.assets.insert(("kao".into(), "ka01a001.agf".into()));
    data.assets.insert(("voice".into(), "test.aog".into()));
    data.voices.insert(9, vec!["!test".into()]);
    data.faces.insert("Guest".into(), vec!["ta01a".into()]);
    stage.portraits.insert(1, ("ta01a001.agf".into(), 4));
    assert_eq!(
        data.face("Guest", &stage.portraits).as_deref(),
        Some("ka01a001.agf")
    );
    assert_eq!(data.voice("9").as_deref(), Some("test.aog"));
}

#[test]
fn loop_and_ranking_host_opcode_boundaries() {
    let code = [
        0x20, 2, 0, 1, 130, 0, 0, 0, 3, 0, 0, 130, 0, 0, 0, 22, 0x24, 130, 0, 0, 0, 0, 0x9b,
    ];
    assert!(aoi_assets::aoimy01::decode(&code).is_err());
    let p = Program::from([(
        "demo.box".into(),
        vec![Script {
            path: "demo.box/a".into(),
            code: aoi_assets::aoimy01::decode_with(&code, host::opcode).unwrap(),
        }],
    )]);
    let mut vm = Vm::default();
    vm.start("demo.box");
    let res = vm.run(&p, &Data::default(), &mut vec![]);
    assert!(matches!(res, Ok(Boundary::Custom(ref s)) if s == "RankingWnd"));
    assert_eq!(vm.vars.get((2, 1)), 3);
}

#[test]
fn raid_host_commands_and_count_scopes() {
    use super::{
        campaign::RaidState,
        state::KaitouState,
        tables::{CardDef, TreasureDef},
    };
    use aoi_core::vm::runtime::VmHost;
    let mut data = Data::default();
    data.tables.treasures.push(TreasureDef {
        desc: String::new(),
        growth_points: 1,
        id: 7,
        name: "Gem".into(),
        points: 9,
        category: "test".into(),
        rank: 1,
        seasons: [1; 6],
        placement_tags: "*".into(),
        placement_rank: 1,
        redistribute: true,
    });
    data.tables.cards.push(CardDef {
        id: 8,
        name: "Key".into(),
        fixed_power: 4,
        ..Default::default()
    });
    let mut state = KaitouState::default();
    let c = &mut state.campaign;
    c.raid = Some(RaidState {
        build_id: 1,
        collected_treasures: vec![7, 9],
        ..Default::default()
    });
    c.buildings.push(super::rules::BuildSlot {
        id: 1,
        ..Default::default()
    });
    c.loot_counts = [(7, 3)].into();
    c.global_loot_counts = [(7, 5), (9, 2)].into();
    c.ng_plus_carryover = 17;
    c.loot_held.insert(7);
    c.loot_ever.extend([7, 9]);
    c.trea_combo_counts = [(1, 2)].into();
    c.global_trea_combo_counts = [(1, 3), (2, 1)].into();
    c.card_combo_counts = [(1, 5)].into();
    c.global_card_combo_counts = [(1, 6), (2, 1)].into();
    c.res_combo_counts = [(1, 8)].into();
    c.global_res_combo_counts = [(1, 9), (2, 1)].into();
    let mut json = state.to_value().unwrap();
    let mut rng = aoi_core::vm::prng::Random::new(42);
    let mut run = |code: &[u8]| {
        let instructions = aoi_assets::aoimy01::decode_with(code, host::opcode).unwrap();
        let mut vars = Vars::default();
        vars.set((2, 1), -1);
        for i in instructions {
            data.execute(&i, &mut vars, &mut Stage::default(), &mut json, &mut rng)
                .unwrap();
        }
        vars.get((2, 1))
    };
    run(&[
        0x83, 0xa1, 130, 0, 0, 0, 1, 0xa7, 130, 0, 0, 0, 3, 0xb3, 130, 0, 0, 0, 4,
    ]);
    for op in [0xc6, 0xc7] {
        assert_eq!(run(&[op, 130, 0, 0, 0, 7, 2, 0, 1]), 1);
        assert_eq!(run(&[op, 136, 3, b'G', 0, b'e', 0, b'm', 0, 2, 0, 1]), 1);
        assert_eq!(run(&[op, 130, 0, 0, 0, 9, 2, 0, 1]), i32::from(op == 0xc7));
    }
    for (op, local, global) in [
        (0xc8, 1, 2),
        (0xc9, 3, 7),
        (0xca, 1, 2),
        (0xcb, 2, 4),
        (0xd1, 1, 2),
        (0xd2, 5, 7),
        (0xd3, 1, 2),
        (0xd4, 8, 10),
    ] {
        for (scope, expected) in [(0, local), (3, global)] {
            assert_eq!(run(&[op, 130, 0, 0, 0, scope, 2, 0, 1]), expected);
        }
    }
    run(&[0xd0, 136, 3, b'K', 0, b'e', 0, b'y', 0, 130, 0, 0, 0, 2]);
    run(&[0xd0, 130, 0, 0, 0, 6, 130, 0, 0, 0, 1]);
    let c = KaitouState::from_value(&json).unwrap().campaign;
    assert_eq!((c.total_points, c.carryover_points), (17, 17));
    assert!(c.route_view_visible && c.raid_rival_active);
    assert_eq!(c.raid_rival_id, 4);
    let raid = c.raid.unwrap();
    assert_eq!(raid.alarms_triggered, 3);
    assert_ne!(raid.deck[0].instance_id, raid.deck[1].instance_id);
    assert!(raid.deck.iter().all(|card| card.power == 4));
    assert_eq!(
        raid.deck
            .iter()
            .map(|card| card.card_id)
            .collect::<Vec<_>>(),
        [8, 8]
    );
}
