use super::{
    Data, agf,
    campaign::{CampaignState, DeckCard},
    state::KaitouState,
};
use aoi_assets::aoimy01::{HostOpcode, Instruction, Opcode};
use aoi_core::vm::{
    calc::Vars,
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
    fn stage_entry(&self, name: String) -> String {
        agf(name)
    }

    fn execute(
        &self,
        i: &Instruction,
        vars: &mut Vars,
        pending: &mut Stage,
        state: &mut serde_json::Value,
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
        let stop = execute_typed(self, &mut kt, i, vars, pending)?;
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
    fn stage_entry(&self, name: String) -> String {
        self.data.stage_entry(name)
    }

    fn execute(
        &self,
        i: &Instruction,
        vars: &mut Vars,
        pending: &mut Stage,
        _: &mut serde_json::Value,
    ) -> Result<Option<Boundary>, VmError> {
        execute_typed(self.data, &mut self.state.borrow_mut(), i, vars, pending)
    }
}

fn execute_typed(
    data: &Data,
    kt: &mut KaitouState,
    i: &Instruction,
    vars: &mut Vars,
    pending: &mut Stage,
) -> Result<Option<Boundary>, VmError> {
    let Opcode::Host(h) = i.opcode else {
        return Err(VmError::Invalid("expected host opcode".into()));
    };
    let args = &i.operands;
    if kt.campaign.buildings.is_empty() && !data.tables.buildings.is_empty() {
        kt.campaign = CampaignState::new(&data.tables);
    }
    let c = &mut kt.campaign;
    let mut stop = None;
    let mut output: Option<i32> = None;

    match h.byte {
        0x80 | 0xa0 => {
            pending.previous = std::mem::replace(&mut pending.bg, agf(vars.string(&args[0])));
            pending.pos = (0, 0);
        }
        0x81 => pending.effect = h.name.into(),
        0x82 => {
            pending.effect = h.name.into();
            stop = Some(Boundary::Custom("WeekEffect".into()));
        }
        0x83 => {
            // Adds carryover bonus to total and carryover points
            c.total_points = c.total_points.saturating_add(c.ng_plus_carryover);
            c.carryover_points = c.carryover_points.saturating_add(c.ng_plus_carryover);
        }
        0x94..=0x98 => {
            let id = vars.number(&args[0])?;
            match h.byte {
                0x96 => output = Some(c.ranking_rank_of(id)),
                0x97 if id <= 0 => output = Some(c.season_points),
                0x98 if id <= 0 => c.season_points = vars.number(&args[1])?.max(0),
                _ => {
                    let idx = (id - 1) as usize;
                    if let Some(slot) = c.rivals.get_mut(idx) {
                        match h.byte {
                            0x94 => output = Some(c.rival_bonus.get(idx).copied().unwrap_or(0)),
                            0x95 => {
                                if let Some(b) = c.rival_bonus.get_mut(idx) {
                                    *b = vars.number(&args[1])?;
                                }
                            }
                            0x97 => output = Some(slot.points),
                            0x98 => {
                                let cap = data
                                    .tables
                                    .rivals
                                    .get(idx)
                                    .map(|r| r.cap)
                                    .unwrap_or(i32::MAX);
                                slot.points = vars.number(&args[1])?.clamp(0, cap);
                            }
                            _ => {}
                        }
                    } else {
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
            let v = if args.is_empty() {
                1
            } else {
                vars.number(&args[0])?
            };
            c.route_view_visible = v != 0;
        }
        0x9e | 0x9f | 0xa2..=0xa6 => {
            let id = vars.number(&args[0])?;
            let indices: Vec<usize> = if id == -1 {
                (0..c.buildings.len()).collect()
            } else if id > 0 && (id as usize) <= c.buildings.len() {
                vec![(id - 1) as usize]
            } else {
                vec![]
            };
            for idx in indices {
                let b = &mut c.buildings[idx];
                match h.byte {
                    0x9e => output = Some(i32::from(b.is_open())),
                    0x9f => b.force_open = vars.number(&args[1])?,
                    0xa2 => output = Some(b.vigilance),
                    0xa3 => {
                        let d = vars.number(&args[1])?;
                        let _ = b.add_vigilance(d);
                    }
                    0xa4 => output = Some(b.info),
                    0xa5 => output = Some((b.info_max - b.info).max(0)),
                    0xa6 => {
                        let d = vars.number(&args[1])?;
                        let _ = b.add_info(d);
                    }
                    _ => {}
                }
            }
        }
        0xa7 => {
            // Increments active raid alarm count by arg0 (default 1)
            let cnt = if args.is_empty() {
                1
            } else {
                vars.number(&args[0]).unwrap_or(1)
            };
            if cnt > 0
                && let Some(r) = &mut c.raid
            {
                r.alarms_triggered = r.alarms_triggered.saturating_add(cnt);
            }
        }
        0xb2 => c.raid_diff_mod = vars.number(&args[0])?,
        0xb3 => {
            // Stores rival_id into active raid rival slot
            let rid = vars.number(&args[0])?;
            c.raid_rival_id = rid;
            c.raid_rival_active = rid != 0;
        }
        0xc6 | 0xc7 => {
            // Resolves numeric treasure ID or treasure name string
            let tid = match vars.number(&args[0]) {
                Ok(n) if n > 0 => Some(n),
                _ => {
                    let name = vars.string(&args[0]);
                    data.tables
                        .treasures
                        .iter()
                        .find(|tr| tr.name == name)
                        .map(|tr| tr.id)
                }
            };
            let found = tid.is_some_and(|id| {
                if h.byte == 0xc6 {
                    c.loot_held.contains(&id)
                        || c.trea_slots.iter().any(|s| s.tid == id && s.is_held())
                } else {
                    c.loot_ever.contains(&id)
                }
            });
            output = Some(i32::from(found));
        }
        0xc8 | 0xc9 => {
            let scope = vars.number(&args[0]).unwrap_or(0);
            let set = if scope == 0 {
                &c.loot_held
            } else {
                &c.loot_ever
            };
            output = Some(set.len() as i32);
        }
        0xca | 0xcb => {
            let scope = vars.number(&args[0]).unwrap_or(0);
            let map = if scope == 0 {
                &c.trea_combo_counts
            } else {
                &c.global_trea_combo_counts
            };
            output = Some(count_map(map, h.byte == 0xca));
        }
        0xd0 => {
            // Injects `count` copies of card into active raid deck
            let card_id = match vars.number(&args[0]) {
                Ok(n) if n > 0 => n,
                _ => {
                    let name = vars.string(&args[0]);
                    data.tables
                        .cards
                        .iter()
                        .find(|cd| cd.name == name)
                        .map(|cd| cd.id)
                        .unwrap_or(1)
                }
            };
            let count = args
                .get(1)
                .and_then(|a| vars.number(a).ok())
                .unwrap_or(1)
                .max(0) as usize;
            if let Some(r) = &mut c.raid {
                for k in 0..count {
                    let id = format!("deckin_{card_id}_{}_{k}", r.deck.len());
                    r.deck.push(DeckCard {
                        instance_id: id,
                        card_id,
                        power: 3,
                        enabled: true,
                    });
                }
            }
        }
        0xd1 | 0xd2 => {
            let scope = vars.number(&args[0]).unwrap_or(0);
            let map = if scope == 0 {
                &c.card_combo_counts
            } else {
                &c.global_card_combo_counts
            };
            output = Some(count_map(map, h.byte == 0xd1));
        }
        0xd3 | 0xd4 => {
            let scope = vars.number(&args[0]).unwrap_or(0);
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
        )
        .unwrap();
    }
    assert_eq!(state.campaign.total_points, before + 14);
    assert_eq!(opaque, "unused");
}
