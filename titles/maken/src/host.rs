use aoi_assets::aoimy01::HostOpcode;
use aoi_core::{
    adapter::serde_json,
    vm::{
        Instruction, Opcode, Value,
        runtime::{Boundary, Portrait, Vm, VmError, VmHost},
    },
};

pub fn opcode(byte: u8) -> Option<HostOpcode> {
    let (name, arity) = match byte {
        0x43 => ("@BGMT", 1),
        0x54 => ("@CHSETEX", 11),
        0x55 => ("@CHSETEXO", 11),
        0x58 => ("@CHCLSEX", 9),
        0x59 => ("@CHCLSEXO", 9),
        0x76 => ("@EVREAD", 5),
        0x77 => ("@EVREADSET", 5),
        0x80 => ("@DEFBG", 3),
        0x81 => ("@FRAMEOUT", 0),
        0x82 => ("@VOICE", 4),
        0x83 => ("@TURNADD", 1),
        0x84 => ("@SUCSAVE", 0),
        0x85 => ("@SUCLOAD", 7),
        0x86 => ("@TIMEADD", 3),
        0x87 => ("@OFFICEBG", 1),
        0x88 => ("@SUCSCR", 0),
        0x8a => ("@WEAPONSTATE", 3),
        0x8b => ("@WEAPONLVSET", 2),
        0x8c => ("@WEAPONEQUIP", 1),
        0x8d => ("@WEAPONCARRY", 2),
        0x94 => ("@ITEMSTATE", 4),
        0x95 => ("@ITEMLVSET", 2),
        0x96 => ("@ITEMCARRY", 2),
        0x9e => ("@MATERIALNUM", 2),
        0x9f => ("@MATERIALADD", 2),
        0xa8 => ("@SKILLSTATE", 3),
        0xa9 => ("@SKILLLVSET", 2),
        0xaa => ("@SKILLCARRY", 2),
        0xb2 => ("@UNITSET", 5),
        0xb3 => ("@UNITSEARCH", 3),
        0xb4 => ("@UNITDEL", 1),
        0xc6 => ("@QUESTCHECK", 0),
        0xd0 => ("@DUNWARP", 6),
        0xe4 => ("@PLSTATESET", 3),
        0xe5 => ("@PLPICSET", 3),
        _ => return None,
    };
    Some(HostOpcode { byte, name, arity })
}

use aoi_assets::obj::Cell;
use serde_json::json;

pub fn image(name: &str) -> String {
    let mut file = name.to_ascii_lowercase();
    if !file.is_empty() && !file.contains('.') {
        file.push_str(".agf");
    }
    file
}

fn motion_ticks(transform: &[i32; 8]) -> u32 {
    let distance = (1..4)
        .map(|i| transform[i].abs_diff(transform[i + 3]))
        .max()
        .unwrap_or(0);
    distance.div_ceil((transform[7].max(1) as u32).saturating_mul(8))
}

pub fn pose(state: &serde_json::Value, slot: i32, elapsed: u32) -> [i64; 3] {
    let t = &state["transforms"][slot.to_string()];
    let duration = if state["motion_slot"] == slot {
        state["motion_ticks"].as_u64().unwrap_or(0) as u32
    } else {
        0
    };
    let remaining = duration.saturating_sub(elapsed);
    std::array::from_fn(|i| {
        let end = t[i + 4].as_i64().unwrap_or(if i == 2 { 100 } else { 0 });
        let start = t[i + 1].as_i64().unwrap_or(end);
        end + (start - end) * i64::from(remaining) / i64::from(duration.max(1))
    })
}

impl VmHost for super::Data {
    fn stage_entry(&self, name: String) -> String {
        image(&name)
    }
    fn event_mark(
        &self,
        state: &mut serde_json::Value,
        archive: &str,
        entry: usize,
        finished: bool,
    ) {
        if entry < 64 {
            let id = format!("{archive}/{entry}");
            let flag = if finished { "complete" } else { "started" };
            for bank in ["events", "global_events"] {
                state[bank][&id][flag] = json!(true);
            }
        }
    }
    fn present_on_line(&self) -> bool {
        true
    }
    fn execute_vm(
        &self,
        i: &Instruction,
        vm: &mut Vm,
        state: &mut serde_json::Value,
        sounds: &mut Vec<(String, String)>,
    ) -> Result<Option<Boundary>, VmError> {
        let Opcode::Host(h) = i.opcode else {
            return Err(VmError::Invalid("expected host command".into()));
        };
        let a = &i.operands;
        let v = &mut vm.vars;
        let missing = |k: usize| matches!(a[k].value, Value::Omitted);
        macro_rules! num {
            ($k:expr,$default:expr) => {
                if missing($k) {
                    $default
                } else {
                    v.number(&a[$k])?
                }
            };
        }
        match h.byte {
            0x43 => {
                let dest = v.key(&a[0])?;
                v.set(dest, vm.bgm.unwrap_or(-1));
            }
            0x54 | 0x55 | 0x58 | 0x59 => {
                let set = h.byte < 0x58;
                let pos = if set { num!(1, 4) } else { num!(0, -1) } % 10;
                let mut transform = [10, 0, 0, 100, 0, 0, 100, 5];
                for (k, value) in transform.iter_mut().enumerate() {
                    let arg = k + if set { 3 } else { 1 };
                    if missing(arg) {
                        break;
                    }
                    *value = v.number(&a[arg])?;
                }
                for k in 4..7 {
                    if missing(k + if set { 3 } else { 1 }) {
                        transform[k] = transform[k - 3];
                    }
                }
                let ticks = motion_ticks(&transform);
                let moving = h.byte & 1 != 0 && ticks > 0 && pos >= 0;
                if set && pos >= 0 {
                    let default = [1, 3, 5, 7, 8, 6, 4, 2, 0]
                        .get(pos as usize)
                        .copied()
                        .ok_or_else(|| VmError::Invalid("portrait slot".into()))?;
                    let z = match num!(2, 9) {
                        ..0 => 8 - default,
                        9.. => default,
                        n => n,
                    };
                    let file = self.stage_entry(v.string(&a[0]));
                    state["transforms"][pos.to_string()] = json!(transform);
                    vm.pending_stage()
                        .portraits
                        .insert(pos, Portrait { file, pos, z });
                } else {
                    vm.pending_stage().portraits.clear_position(pos);
                    if moving {
                        state["transforms"][pos.to_string()] = json!(transform);
                    } else if pos < 0 {
                        state["transforms"] = json!({});
                    } else {
                        state["transforms"][pos.to_string()] = json!(null);
                    }
                }
                if h.byte & 1 != 0 {
                    if set || !moving {
                        vm.present();
                    }
                    if moving {
                        state["motion_slot"] = json!(pos);
                        state["motion_ticks"] = json!(ticks);
                        return Ok(Some(Boundary::Wait(ticks)));
                    }
                }
            }
            0x76 | 0x77 => {
                let started = num!(1, 1) != 0;
                let global = num!(2, 0) != 0;
                let entry = num!(3, -1);
                let name = v.string(&a[4]).to_lowercase();
                let key = if entry == -1 {
                    self.events.get(&name).map(|(f, n)| format!("{f}/{n}"))
                } else if (0..64).contains(&entry) {
                    let suffix = if name.contains('.') { "" } else { ".box" };
                    Some(format!("{name}{suffix}/{entry}"))
                } else {
                    None
                };
                let bank = if global { "global_events" } else { "events" };
                let flag = if started { "started" } else { "complete" };
                if h.byte == 0x76 {
                    let dest = v.key(&a[0])?;
                    v.set(
                        dest,
                        i32::from(key.is_some_and(|id| state[bank][id][flag] == true)),
                    );
                } else if let Some(key) = key {
                    state[bank][&key][flag] = json!(v.number(&a[0])? != 0);
                }
            }
            0x80 => {
                let transition = num!(0, 0);
                let mut name = v.string(&a[2]);
                if name == "*" {
                    let Some([_, Cell::Text(default)]) =
                        self.tables.get("evntbg.obj").and_then(|t| t.rows().next())
                    else {
                        return Err(VmError::Invalid("missing default background".into()));
                    };
                    name.clone_from(default);
                }
                let stage = vm.pending_stage();
                stage.previous = std::mem::replace(&mut stage.bg, image(&name));
                stage.pos = (0, 0);
                state["transition"] = json!(transition);
            }
            0x81 => state["frame_out"] = json!(true),
            0x82 => {
                let column = v.number(&a[0])?;
                if missing(1) {
                    return Ok(None);
                }
                let key = v.string(&a[1]);
                let by_name = matches!(a[1].value, Value::Text(_));
                let id = if by_name {
                    None
                } else {
                    Some(v.number(&a[1])?)
                };
                let channel = num!(2, 0);
                let interrupt = num!(3, 1) != 0;
                let cell = self
                    .tables
                    .get("voice.obj")
                    .and_then(|t| {
                        t.rows().find(|r| {
                            if let Some(id) = id {
                                r.first() == Some(&Cell::Int(id))
                            } else {
                                matches!(r.get(1),Some(Cell::Text(name)) if name==&key)
                            }
                        })
                    })
                    .and_then(|r| r.get(usize::try_from(column).ok()?.checked_add(2)?));
                if let Some(Cell::Text(cues)) = cell
                    && !cues.starts_with('*')
                {
                    let mut options = cues.split('|');
                    let count = options.clone().count();
                    let index = if count > 1 {
                        vm.rng.aoi_random(0, count as u32 - 1)
                    } else {
                        0
                    };
                    if let Some(cue) = options.nth(index as usize) {
                        if interrupt {
                            sounds.push(("stop-voice".into(), String::new()));
                        }
                        state["voice_channel"] = json!(channel);
                        sounds.push(("voice".into(), cue.into()));
                    }
                }
            }
            0x87 => state["office_bg"] = json!(image(&v.string(&a[0]))),
            0x9f => {
                let key = v.string(&a[0]);
                let amount = v.number(&a[1])?;
                let Some([Cell::Int(id), _, _, _, _, _, Cell::Int(limit), ..]) =
                    self.tables.get("material.obj").and_then(|table| {
                        table
                            .rows()
                            .find(|r| matches!(r.get(1),Some(Cell::Text(s)) if s==&key))
                    })
                else {
                    return Err(VmError::Invalid("unknown material".into()));
                };
                let record = &mut state["materials"][id.to_string()];
                record["count"] = json!(
                    record["count"]
                        .as_i64()
                        .unwrap_or(0)
                        .saturating_add(i64::from(amount))
                        .clamp(0, i64::from(*limit).max(0))
                );
                if amount > 0 {
                    record["received"] = json!(
                        record["received"]
                            .as_i64()
                            .unwrap_or(0)
                            .saturating_add(i64::from(amount))
                            .min(i64::from(i32::MAX))
                    );
                }
            }
            0xc6 => state["quest_dirty"] = json!(true),
            0x8b => {
                let key = v.string(&a[0]);
                state["weapon_levels"][key] = json!(v.number(&a[1])?);
            }
            0x88 if state["carryover"].is_null() => {}
            _ => return Err(VmError::Invalid(format!("unsupported command {}", h.name))),
        }
        Ok(None)
    }
}

#[test]
fn decode_host_commands() {
    use aoi_assets::aoimy01::{Opcode, decode_with};
    let commands = [
        (0x43, 1),
        (0x54, 11),
        (0x55, 11),
        (0x58, 9),
        (0x59, 9),
        (0x76, 5),
        (0x77, 5),
        (0x80, 3),
        (0x81, 0),
        (0x82, 4),
        (0x83, 1),
        (0x84, 0),
        (0x85, 7),
        (0x86, 3),
        (0x87, 1),
        (0x88, 0),
        (0x8a, 3),
        (0x8b, 2),
        (0x8c, 1),
        (0x8d, 2),
        (0x94, 4),
        (0x95, 2),
        (0x96, 2),
        (0x9e, 2),
        (0x9f, 2),
        (0xa8, 3),
        (0xa9, 2),
        (0xaa, 2),
        (0xb2, 5),
        (0xb3, 3),
        (0xb4, 1),
        (0xc6, 0),
        (0xd0, 6),
        (0xe4, 3),
        (0xe5, 3),
    ];
    assert_eq!((0..=255).filter_map(opcode).count(), commands.len());
    for (byte, arity) in commands {
        let mut body = vec![byte];
        body.resize(1 + arity, 0);
        let code = decode_with(&body, opcode).unwrap();
        assert_eq!(code.len(), 1);
        assert_eq!(code[0].opcode, Opcode::Host(opcode(byte).unwrap()));
        assert_eq!(code[0].operands.len(), arity);
        if arity > 0 {
            assert!(decode_with(&body[..arity], opcode).is_err());
        }
    }
}
