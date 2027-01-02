use super::{
    Data, agf,
    campaign::{CG020, CampaignState, DeckCard},
    state::KaitouState,
};
use aoi_assets::aoimy01::{HostOpcode, Instruction, Opcode, Value};
use aoi_core::vm::{
    calc::Vars,
    prng::Random,
    runtime::{Boundary, Stage, VmError, VmHost},
};

/// Verified Kaitou host opcode table (byte -> arity, name).
pub fn opcode(byte: u8) -> Option<HostOpcode> {
    let (arity, name) = match byte {
        0x80 => (2, "@DEFBG"),
        0x81 => (0, "@FRAMEOUT"),
        0x82 => (1, "@WEEKEFFECT"),
        0x83 => (0, "@SUCCEEDLOAD"),
        0x94 => (2, "@RIVALGETAGET"),
        0x95 => (2, "@RIVALGETASET"),
        0x96 => (2, "@RIVALRANKINGGET"),
        0x97 => (2, "@RIVALRANKINGPGET"),
        0x98 => (2, "@RIVALRANKINGPSET"),
        0x99 => (1, "@RIVALRANKINGTOP"),
        0x9a => (1, "@RIVALRANKINGZERO"),
        0x9b => (0, "@RANKINGWND"),
        0x9e => (2, "@BUILDOPENIS"),
        0x9f => (2, "@BUILDFORCESET"),
        0xa0 => (2, "@BUILDBGSET"),
        0xa1 => (1, "@BUILDROUTEVIEW"),
        0xa2 => (2, "@BUILDVIGILGET"),
        0xa3 => (2, "@BUILDVIGILADD"),
        0xa4 => (2, "@BUILDINFOGET"),
        0xa5 => (2, "@BUILDINFOREST"),
        0xa6 => (2, "@BUILDINFOADD"),
        0xa7 => (1, "@BUILDALARM"),
        0xb2 => (1, "@ACTTHIEFDIFF"),
        0xb3 => (1, "@ACTTHIEFRIVAL"),
        0xc6 => (2, "@TREAHAVECHECK"),
        0xc7 => (2, "@TREAGETCHECK"),
        0xc8 => (2, "@TREATYPECOUNTGET"),
        0xc9 => (2, "@TREANUMCOUNTGET"),
        0xca => (2, "@TREACOMBOTYPECOUNTGET"),
        0xcb => (2, "@TREACOMBONUMCOUNTGET"),
        0xd0 => (2, "@DECKIN"),
        0xd1 => (2, "@CARDCOMBOTYPECOUNTGET"),
        0xd2 => (2, "@CARDCOMBONUMCOUNTGET"),
        0xd3 => (2, "@RESCOMBOTYPECOUNTGET"),
        0xd4 => (2, "@RESCOMBONUMCOUNTGET"),
        _ => return None,
    };
    Some(HostOpcode { byte, arity, name })
}

fn count_map(map: &std::collections::BTreeMap<i32, i32>, types_only: bool) -> i32 {
    map.values().filter(|&&n| n > 0).fold(0i32, |acc, &n| {
        acc.saturating_add(if types_only { 1 } else { n })
    })
}

impl VmHost for Data {
    fn on_bg_set(&self, vars: &mut Vars, entry: &str) {
        if let Some(cg) = self
            .tables
            .ex_cgs
            .iter()
            .find(|cg| cg.file.eq_ignore_ascii_case(entry))
            && cg.flag != 0
        {
            vars.set((68, cg.flag), 1);
        }
    }

    fn stage_entry(&self, name: String) -> String {
        agf(name)
    }

    fn execute(
        &self,
        i: &Instruction,
        vars: &mut Vars,
        pending: &mut Stage,
        state: &mut serde_json::Value,
        rng: &mut Random,
    ) -> Result<Option<Boundary>, VmError> {
        let Opcode::Host(h) = i.opcode else {
            return Err(VmError::Invalid("expected host opcode".into()));
        };
        let invalid = || VmError::Invalid(h.name.into());

        let mut kt = if state.is_null() {
            KaitouState::with_tables(&self.tables)
        } else {
            serde_json::from_value::<KaitouState>(state.clone()).map_err(|_| invalid())?
        };
        let stop = execute_typed(self, &mut kt, i, vars, pending, rng)?;
        *state = serde_json::to_value(&kt).map_err(|_| invalid())?;
        Ok(stop)
    }
}

pub(crate) struct TypedHost<'a> {
    data: &'a Data,
    state: std::cell::RefCell<&'a mut KaitouState>,
}

impl<'a> TypedHost<'a> {
    pub(crate) fn new(data: &'a Data, state: &'a mut KaitouState) -> Self {
        Self {
            data,
            state: state.into(),
        }
    }
}

impl VmHost for TypedHost<'_> {
    fn on_bg_set(&self, vars: &mut Vars, entry: &str) {
        self.data.on_bg_set(vars, entry);
    }

    fn stage_entry(&self, name: String) -> String {
        self.data.stage_entry(name)
    }

    fn execute(
        &self,
        i: &Instruction,
        vars: &mut Vars,
        pending: &mut Stage,
        _: &mut serde_json::Value,
        rng: &mut Random,
    ) -> Result<Option<Boundary>, VmError> {
        execute_typed(
            self.data,
            &mut self.state.borrow_mut(),
            i,
            vars,
            pending,
            rng,
        )
    }
}

fn execute_typed(
    data: &Data,
    kt: &mut KaitouState,
    i: &Instruction,
    vars: &mut Vars,
    pending: &mut Stage,
    rng: &mut Random,
) -> Result<Option<Boundary>, VmError> {
    let Opcode::Host(h) = i.opcode else {
        return Err(VmError::Invalid("expected host opcode".into()));
    };
    // @DEFBG consumes both operands during decoding and returns immediately.
    // It has no media reference or stage effect. @BUILDBGSET updates the map.
    if h.byte == 0x80 {
        return Ok(None);
    }
    let args = &i.operands;
    if kt.campaign.buildings.is_empty() && !data.tables.buildings.is_empty() {
        kt.campaign = CampaignState::new(&data.tables);
    }
    let c = &mut kt.campaign;
    let mut stop = None;
    let mut output: Option<i32> = None;

    match h.byte {
        0xa0 => {
            let entry = agf(vars.string(&args[0])).to_ascii_lowercase();
            c.building_bg = entry.clone();
            if matches!(args[1].value, Value::Omitted) || vars.number(&args[1])? != 0 {
                let bg = data.building_background(&entry).entry;
                pending.previous = std::mem::replace(&mut pending.bg, bg);
                pending.pos = (0, 0);
            }
        }
        0x81 => kt.hide_box = true,
        0x82 => {
            pending.effect = h.name.into();
            stop = Some(Boundary::Custom("WeekEffect".into()));
        }
        0x83 => {
            let bonus = vars
                .global
                .get(&CG020)
                .copied()
                .unwrap_or(c.ng_plus_carryover);
            for index in [20, 70] {
                let value = vars.get((2, index)).saturating_add(bonus);
                vars.set((2, index), value);
            }
            c.total_points = c.total_points.saturating_add(bonus);
            c.carryover_points = c.carryover_points.saturating_add(bonus);
        }
        0x94..=0x98 => {
            let id = vars.number(&args[0])?;
            match h.byte {
                0x96 => output = Some(c.ranking_rank_of(id)),
                0x97 if id <= 0 => output = Some(c.season_points),
                0x98 if id <= 0 => {
                    c.season_points = vars.number(&args[1])?.max(0);
                    vars.set((2, 45), c.season_points);
                }
                _ => {
                    let idx = c
                        .rivals
                        .iter()
                        .position(|r| i32::from(r.id) == id)
                        .unwrap_or(c.rivals.len());
                    if let Some(slot) = c.rivals.get_mut(idx) {
                        match h.byte {
                            0x94 => output = Some(c.rival_bonus.get(idx).copied().unwrap_or(0)),
                            0x95 => {
                                if let Some(b) = c.rival_bonus.get_mut(idx) {
                                    *b = i32::from(vars.number(&args[1])? as i16).clamp(-1, 1000);
                                }
                            }
                            0x97 => output = Some(slot.points),
                            0x98 => {
                                // The score occupies the upper 26 bits of the packed ranking word.
                                slot.points = vars.number(&args[1])? & 0x03ff_ffff;
                            }
                            _ => {}
                        }
                    } else if matches!(h.byte, 0x94 | 0x97) {
                        output = Some(0);
                    }
                }
            }
        }
        0x99 | 0x9a => {
            let id = vars.number(&args[0])?;
            let flag = if h.byte == 0x99 { 1 } else { 2 };
            if let Some(slot) = c.rivals.iter_mut().find(|r| i32::from(r.id) == id) {
                slot.override_flag = flag;
            }
        }
        0x9b => stop = Some(Boundary::Custom("RankingWnd".into())),
        0xa1 => {
            // Toggles infiltration route-map overlay visibility
            let v = if matches!(args[0].value, Value::Omitted) {
                1
            } else {
                vars.number(&args[0])?
            };
            c.route_view_visible = v != 0;
        }
        0x9e | 0x9f | 0xa2..=0xa6 => {
            let id = vars.number(&args[0])?;
            let indices: Vec<usize> = if id == -1 && h.byte == 0xa6 {
                (0..c.buildings.len()).collect()
            } else if let Some(index) = c.buildings.iter().position(|b| b.id == id) {
                vec![index]
            } else {
                vec![]
            };
            if matches!(h.byte, 0x9e | 0xa2 | 0xa4 | 0xa5) {
                output = Some(0);
            }
            for idx in indices {
                let b = &mut c.buildings[idx];
                match h.byte {
                    0x9e => output = Some(i32::from(b.is_open())),
                    0x9f if b.open_week < 0 => b.force_open = vars.number(&args[1])?,
                    0xa2 => output = Some(i32::from(b.is_open() && b.vigilance != 0)),
                    0xa3 => {
                        let d = vars.number(&args[1])?;
                        b.add_vigilance(if d != 0 { 3 } else { -100 });
                    }
                    0xa4 => output = Some(b.info),
                    0xa5 => output = Some((b.info_max - b.info).max(0)),
                    0xa6 if id != -1 || b.is_open() => {
                        let d = vars.number(&args[1])?;
                        let _ = b.add_info(d);
                    }
                    _ => {}
                }
            }
        }
        0xa7 => {
            // Increments active raid alarm count by arg0 (default 1)
            let cnt = if matches!(args[0].value, Value::Omitted) {
                1
            } else {
                vars.number(&args[0])?
            };
            if cnt > 0
                && let Some(r) = &mut c.raid
            {
                r.alarms_triggered = r.alarms_triggered.saturating_add(cnt);
            }
        }
        0xb2 => c.raid_diff_mod = vars.number(&args[0])?,
        0xb3 => {
            let rid = vars.number(&args[0])?;
            let target = c
                .raid
                .as_ref()
                .map(|raid| raid.build_id)
                .or(c.target_building);
            let Some(b) = c
                .buildings
                .iter_mut()
                .find(|b| Some(b.id) == target && b.is_open())
            else {
                return Ok(None);
            };
            if rid == 0 || b.rival_id == 0 {
                b.rival_start_week = if rid == 0 { 0 } else { c.week as i32 };
                b.sabotage = 0;
            }
            b.rival_id = rid;
            vars.set((2, 175), rid);
            c.raid_rival_id = rid;
            c.raid_rival_active = rid != 0;
        }
        0xc6 | 0xc7 => {
            // Resolves numeric treasure ID or treasure name string
            let tid = match args[0].value {
                Value::Text(_) => {
                    let name = vars.string(&args[0]);
                    data.tables
                        .treasures
                        .iter()
                        .find(|tr| tr.name == name)
                        .map(|tr| tr.id)
                }
                _ => Some(vars.number(&args[0])?),
            };
            let found = tid.is_some_and(|id| {
                if h.byte == 0xc6 {
                    c.loot_held.contains(&id)
                        || c.trea_slots.iter().any(|s| s.tid == id && s.is_held())
                } else {
                    c.raid
                        .as_ref()
                        .is_some_and(|r| r.collected_treasures.contains(&id))
                }
            });
            output = Some(i32::from(found));
        }
        0xc8 | 0xc9 => {
            let scope = vars.number(&args[0])?;
            let counts = if scope == 0 {
                &c.loot_counts
            } else {
                &c.global_loot_counts
            };
            output = Some(count_map(counts, h.byte == 0xc8));
        }
        0xca | 0xcb => {
            let scope = vars.number(&args[0])?;
            let map = if scope == 0 {
                &c.trea_combo_counts
            } else {
                &c.global_trea_combo_counts
            };
            output = Some(count_map(map, h.byte == 0xca));
        }
        0xd0 => {
            let Some(raid) = &mut c.raid else {
                return Ok(None);
            };
            let card = if matches!(args[0].value, Value::Text(_)) {
                let name = vars.string(&args[0]);
                data.tables.cards.iter().find(|card| card.name == name)
            } else {
                let id = vars.number(&args[0])?;
                data.tables.cards.iter().find(|card| card.id == id)
            };
            let Some(card) = card else { return Ok(None) };
            let count = if matches!(args[1].value, Value::Omitted) {
                1
            } else {
                vars.number(&args[1])?
            };
            for _ in 0..count {
                let power = if card.fixed_power == -100 {
                    rng.aoi_random(1, 5) as i32
                } else {
                    card.fixed_power
                };
                raid.injected_cards += 1;
                raid.deck.push(DeckCard {
                    instance_id: format!("deckin_{}", raid.injected_cards),
                    card_id: card.id,
                    power,
                    enabled: true,
                });
            }
        }
        0xd1 | 0xd2 => {
            let scope = vars.number(&args[0])?;
            let map = if scope == 0 {
                &c.card_combo_counts
            } else {
                &c.global_card_combo_counts
            };
            output = Some(count_map(map, h.byte == 0xd1));
        }
        0xd3 | 0xd4 => {
            let scope = vars.number(&args[0])?;
            let map = if scope == 0 {
                &c.res_combo_counts
            } else {
                &c.global_res_combo_counts
            };
            output = Some(count_map(map, h.byte == 0xd3));
        }
        _ => {
            return Err(VmError::UnimplementedOpcode {
                script: String::new(),
                pc: i.pc,
                opcode: i.opcode,
            });
        }
    }

    if let Some(val) = output
        && let Some(dest) = args.last()
        && let Ok(key) = vars.key(dest)
    {
        vars.set(key, val);
    }
    Ok(stop)
}

#[test]
fn typed_host_keeps_state_across_opcodes_without_using_json() {
    let data = Data::default();
    let mut state = KaitouState::default();
    state.campaign.ng_plus_carryover = 7;
    let before = state.campaign.total_points;
    let mut opaque = serde_json::json!("unused");
    let host = TypedHost::new(&data, &mut state);
    assert_eq!(host.stage_entry("picture".into()), "picture.agf");
    let instruction = Instruction {
        opcode: Opcode::Host(opcode(0x83).unwrap()),
        pc: 0,
        end_pc: 1,
        operands: vec![],
        target: None,
    };
    for _ in 0..2 {
        host.execute(
            &instruction,
            &mut Vars::default(),
            &mut Stage::default(),
            &mut opaque,
            &mut Random::default(),
        )
        .unwrap();
    }
    assert_eq!(state.campaign.total_points, before + 14);
    assert_eq!(opaque, "unused");
}

#[test]
fn background_refresh_and_frame_visibility_are_independent() {
    let mut data = Data::default();
    data.assets.insert(("build".into(), "a.agf".into()));
    data.assets.insert(("ev".into(), "b.agf".into()));
    let mut st = KaitouState::default();
    let mut stage = Stage {
        bg: "old".into(),
        pos: (2, 3),
        ..Default::default()
    };
    stage.portraits.insert(1, ("guest".into(), 1));
    let run = |code: &[u8], st: &mut KaitouState, stage: &mut Stage| {
        for i in aoi_assets::aoimy01::decode_with(code, opcode).unwrap() {
            execute_typed(
                &data,
                st,
                &i,
                &mut Vars::default(),
                stage,
                &mut Random::default(),
            )
            .unwrap();
        }
    };
    run(&[0xa0, 136, 1, b'a', 0, 132, 0], &mut st, &mut stage);
    assert_eq!(stage.bg, "old");
    assert_eq!(stage.pos, (2, 3));
    assert_eq!(
        data.building_background(&st.campaign.building_bg).archive,
        "build"
    );
    run(&[0xa0, 136, 1, b'b', 0, 0, 0x81], &mut st, &mut stage);
    assert_eq!(
        data.building_background(&st.campaign.building_bg).archive,
        "ev"
    );
    assert_eq!(
        (&*stage.previous, &*stage.bg, stage.pos),
        ("old", "b.agf", (0, 0))
    );
    assert_eq!(stage.portraits[&1].file, "guest");
    assert!(st.hide_box && stage.effect.is_empty());
}

#[test]
fn raid_injection_uses_vm_random_only_for_variable_power() {
    use crate::{campaign::RaidState, tables::CardDef};
    let mut data = Data::default();
    data.tables.cards.push(CardDef {
        id: 3,
        fixed_power: -100,
        ..Default::default()
    });
    let mut st = KaitouState::default();
    let mut rng = Random::new(9);
    let mut reference = rng.clone();
    let inject = |st: &mut KaitouState, rng: &mut Random| {
        let code = [0xd0, 130, 0, 0, 0, 3, 0];
        let i = aoi_assets::aoimy01::decode_with(&code, opcode).unwrap();
        execute_typed(
            &data,
            st,
            &i[0],
            &mut Vars::default(),
            &mut Stage::default(),
            rng,
        )
        .unwrap();
    };
    inject(&mut st, &mut rng);
    assert!(st.campaign.deck.is_empty());
    st.campaign.raid = Some(RaidState::default());
    inject(&mut st, &mut rng);
    let first = st.campaign.raid.as_mut().unwrap().deck.pop().unwrap();
    let mut st = KaitouState::from_value(&st.to_value().unwrap()).unwrap();
    inject(&mut st, &mut rng);
    let second = &st.campaign.raid.as_ref().unwrap().deck[0];
    assert_ne!(first.instance_id, second.instance_id);
    assert_eq!(first.power, reference.aoi_random(1, 5) as i32);
    assert_eq!(second.power, reference.aoi_random(1, 5) as i32);
    assert_eq!(rng.mt_next(), reference.mt_next());
}

#[test]
fn alarm_vigilance_and_weekly_rival_modifiers() {
    use crate::{campaign::RaidState, raid::target_difficulty, rules::BuildSlot, tables::RoomDef};
    let mut data = Data::default();
    data.tables.alarm_difficulty = (2, 1);
    data.tables.rooms.push(RoomDef {
        id: 7,
        build_id: 3,
        floor: 1,
        base_diff: 2,
        ..Default::default()
    });
    let mut st = KaitouState::default();
    st.campaign.raid = Some(RaidState {
        build_id: 3,
        floor: 1,
        current_room_id: 7,
        ..Default::default()
    });
    st.campaign.buildings.push(BuildSlot {
        id: 3,
        ..Default::default()
    });
    let mut vars = Vars::default();
    let mut rng = Random::default();
    let mut run = |code: &[u8], st: &mut KaitouState| {
        for i in aoi_assets::aoimy01::decode_with(code, opcode).unwrap() {
            execute_typed(&data, st, &i, &mut vars, &mut Stage::default(), &mut rng).unwrap();
        }
        vars.get((2, 1))
    };
    let diff = |st: &KaitouState| {
        target_difficulty(
            &st.campaign,
            st.campaign.raid.as_ref().unwrap(),
            &data.tables,
        )
    };
    run(&[0xb2, 130, 0, 0, 0, 5], &mut st);
    assert_eq!(diff(&st), 2);
    run(&[0xb3, 130, 255, 255, 255, 255], &mut st);
    assert_eq!(diff(&st), 9);
    run(&[0xa7, 0], &mut st);
    assert_eq!(diff(&st), 11);
    assert_eq!(st.campaign.buildings[0].vigilance, 0);
    assert_eq!(st.campaign.raid.as_ref().unwrap().alarms_triggered, 1);
    assert_eq!(
        run(
            &[
                0xa3, 130, 0, 0, 0, 3, 132, 1, 0xa2, 130, 0, 0, 0, 3, 2, 0, 1
            ],
            &mut st
        ),
        1
    );
    assert_eq!(st.campaign.buildings[0].vigilance, 3);
    run(
        &[0xa3, 130, 0, 0, 0, 3, 132, 0, 0xb3, 130, 0, 0, 0, 0],
        &mut st,
    );
    assert_eq!(st.campaign.buildings[0].vigilance, 0);
    assert!(!st.campaign.raid_rival_active);
    st.campaign.advance_week(&data.tables, &mut vars, &mut rng);
    assert_eq!(st.campaign.raid_diff_mod, 0);
}

#[test]
fn defbg_consumes_operands_without_a_stage_or_media_change() {
    let data = Data::default();
    let mut st = KaitouState::default();
    st.campaign.building_bg = "map.agf".into();
    let mut stage = Stage {
        bg: "old.agf".into(),
        previous: "older.agf".into(),
        pos: (9, 7),
        ..Default::default()
    };
    stage.portraits.insert(1, ("guest".into(), 1));
    let before = serde_json::to_value(&stage).unwrap();
    let code =
        aoi_assets::aoimy01::decode_with(&[0x80, 136, 1, b'x', 0, 130, 0, 0, 0, 1, 0x81], opcode)
            .unwrap();
    assert_eq!(code.len(), 2);
    assert!(
        execute_typed(
            &data,
            &mut st,
            &code[0],
            &mut Vars::default(),
            &mut stage,
            &mut Random::default()
        )
        .unwrap()
        .is_none()
    );
    assert_eq!(serde_json::to_value(stage).unwrap(), before);
    assert_eq!(st.campaign.building_bg, "map.agf");
    let dir = tempfile::tempdir().unwrap();
    let mount = aoi_assets::vfs_mount::Mount::open(dir.path()).unwrap();
    assert_eq!(
        (crate::CONFIG.corpus.reference)(&mount, &code[0]).unwrap(),
        None
    );
}
