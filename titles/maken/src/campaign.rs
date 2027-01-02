use super::*;
use aoi_assets::obj::Cell;
use aoi_core::{
    adapter::serde::{Deserialize, Serialize},
    vm::{Instruction, runtime::VmError},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
pub(super) struct CampaignState {
    pub weapons: BTreeMap<i32, Gear>,
    pub items: BTreeMap<i32, Gear>,
    pub skills: BTreeMap<i32, Gear>,
    pub materials: BTreeMap<i32, Stock>,
    pub equipped: Option<i32>,
    pub special: Option<i32>,
    pub pack: Vec<Slot>,
    pub accessories: Vec<Slot>,
    pub abilities: Vec<Slot>,
    pub quests: BTreeMap<usize, i32>,
    pub units: BTreeMap<u16, i32>,
    pub visits: BTreeMap<i32, i32>,
    pub training: BTreeMap<i32, i32>,
    pub warp: Option<[i32; 6]>,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
pub(super) struct Stock {
    pub count: i32,
    pub(super) received: i32,
}
#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
pub(super) struct Gear {
    pub owned: bool,
    pub level: i32,
}
#[derive(PartialEq, Eq, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
pub(super) enum Slot {
    Weapon(i32),
    Item(i32),
    Skill(i32),
}
pub(super) fn int(row: &[Cell], i: usize) -> i32 {
    let Cell::Int(n) = row[i] else {
        unreachable!("validated numeric column")
    };
    n
}
pub(super) fn name(row: &[Cell], i: usize) -> &str {
    let Cell::Text(s) = &row[i] else {
        unreachable!("validated text column")
    };
    s
}
fn overlaps(left: &str, right: &str) -> bool {
    let negate = left.starts_with('!') ^ right.starts_with('!');
    let left = left.strip_prefix('!').unwrap_or(left);
    let right = right.strip_prefix('!').unwrap_or(right);
    left.split('|').any(|s| right.split('|').any(|t| s == t)) ^ negate
}
impl CampaignState {
    pub fn read(state: &serde_json::Value) -> std::result::Result<Self, VmError> {
        match state.get("campaign") {
            Some(value) => {
                serde_json::from_value(value.clone()).map_err(|e| VmError::Invalid(e.to_string()))
            }
            None => Ok(Self::default()),
        }
    }
    pub fn store(&self, state: &mut serde_json::Value) {
        state["campaign"] = json!(self);
    }
    pub fn carry(&mut self, data: &Data, slot: Slot, force: bool) -> bool {
        let Some((slots, limit)) = self.storage(data, &slot) else {
            return false;
        };
        if slots.contains(&slot) || limit == 0 {
            return false;
        }
        if slots.len() < limit {
            slots.push(slot);
            true
        } else if force {
            *slots.last_mut().unwrap() = slot;
            true
        } else {
            false
        }
    }
    fn storage(&mut self, data: &Data, slot: &Slot) -> Option<(&mut Vec<Slot>, usize)> {
        let (slots, cap) = match *slot {
            Slot::Weapon(id)
                if self.weapons.get(&id)?.owned && int(data.by_id("weapon.obj", id)?, 2) != 0 =>
            {
                (&mut self.pack, data.parameter(150, 0).clamp(1, 6) - 1)
            }
            Slot::Item(id) if self.items.get(&id)?.owned => {
                match int(data.by_id("item.obj", id)?, 25) {
                    1 => (&mut self.pack, data.parameter(150, 0).clamp(1, 6) - 1),
                    2 => (&mut self.accessories, data.parameter(150, 1).clamp(0, 4)),
                    _ => return None,
                }
            }
            Slot::Skill(id)
                if self.skills.get(&id)?.owned && int(data.by_id("skill.obj", id)?, 83) == 1 =>
            {
                (&mut self.abilities, data.parameter(150, 2).clamp(1, 12) - 1)
            }
            _ => return None,
        };
        Some((slots, cap as usize))
    }
    pub fn remove(&mut self, data: &Data, slot: &Slot) -> bool {
        let Some((slots, _)) = self.storage(data, slot) else {
            return false;
        };
        let Some(i) = slots.iter().position(|s| s == slot) else {
            return false;
        };
        slots.remove(i);
        true
    }
    pub fn quest_check(&mut self, data: &Data, vm: &mut Vm, state: &serde_json::Value) {
        let Some(table) = data.tables.get("quest.obj") else {
            return;
        };
        let mut active = BTreeMap::new();
        for (index, r) in table.rows().enumerate() {
            if self.quests.get(&index) != Some(&1) {
                continue;
            }
            let flag = int(r, 21);
            let event = [15, 17].iter().any(|&col| {
                let file = name(r, col).to_lowercase();
                let entry = int(r, col + 1);
                let key = if entry == -1 {
                    data.events
                        .get(&file)
                        .map(|(file, n)| format!("{file}/{n}"))
                } else if file != "*" && (0..64).contains(&entry) {
                    Some(format!("{}.box/{entry}", file.trim_end_matches(".box")))
                } else {
                    None
                };
                key.is_some_and(|k| state["events"][k]["started"] == true)
            });
            if event || (0..5000).contains(&flag) && vm.vars.get((4, flag as u16)) != 0 {
                self.quests.insert(index, 2);
                for (key, n) in [(int(r, 2), int(r, 4)), (int(r, 6), 1)] {
                    if (0..1000).contains(&key) {
                        let k = (2, key as u16);
                        let next = vm.vars.get(k).wrapping_add(n);
                        vm.vars.set(k, next);
                    }
                }
                if (0..5000).contains(&int(r, 5)) {
                    vm.vars.set((4, int(r, 5) as u16), 1);
                }
                let cap = data.parameter(100, 0);
                let reward = vm
                    .vars
                    .get((2, 50))
                    .wrapping_add(int(r, 7))
                    .clamp(0, cap.max(0));
                vm.vars.set((2, 50), reward);
            }
        }
        for (index, r) in table.rows().enumerate() {
            let var = int(r, 2);
            if (0..1000).contains(&var)
                && vm.vars.get((2, var as u16)) >= int(r, 3)
                && self.quests.get(&index).copied().unwrap_or(0) < 2
            {
                active.insert(int(r, 1), index);
            }
        }
        self.quests.retain(|_, v| *v != 1);
        self.quests.extend(active.into_values().map(|i| (i, 1)));
        let location = vm.vars.get((2, 200));
        let target = data.by_id("dungeon.obj", location).and_then(|d| {
            table.rows().enumerate().find(|(j, r)| {
                self.quests.get(j) == Some(&1)
                    && name(r, 10) != "*"
                    && overlaps(name(r, 10), name(d, 1))
                    && (0..16).contains(&int(r, 13))
                    && (0..16).contains(&int(r, 14))
            })
        });
        vm.vars
            .set((2, 206), target.map_or(-1, |(_, r)| int(r, 13)));
        vm.vars
            .set((2, 207), target.map_or(-1, |(_, r)| int(r, 14)));
    }
}
impl Data {
    pub(super) fn by_id(&self, table: &str, id: i32) -> Option<&[Cell]> {
        self.tables.get(table)?.rows().find(|r| int(r, 0) == id)
    }
    pub(super) fn player_limit(&self, column: usize) -> i32 {
        let n = self.parameter(100, column);
        n.saturating_add((n - n / 10).saturating_mul(10)).max(0)
    }
    pub(super) fn parameter(&self, id: i32, column: usize) -> i32 {
        self.by_id("numdata.obj", id)
            .map_or(0, |r| int(r, column + 2))
    }
    pub(super) fn campaign_command(
        &self,
        byte: u8,
        i: &Instruction,
        vm: &mut Vm,
        state: &mut serde_json::Value,
    ) -> std::result::Result<(), VmError> {
        let mut c = CampaignState::read(state)?;
        let v = &mut vm.vars;
        let a = &i.operands;
        macro_rules! num {
            ($idx:expr,$default:expr) => {
                if matches!(a[$idx].value, Value::Omitted) {
                    $default
                } else {
                    v.number(&a[$idx])?
                }
            };
        }
        macro_rules! output {
            ($idx:expr,$n:expr) => {
                if !matches!(a[$idx].value, Value::Omitted) {
                    let dest = v.key(&a[$idx])?;
                    v.set(dest, $n);
                }
            };
        }
        match byte {
            0x83 => {
                let n = v.number(&a[0])?;
                if n > 0 {
                    self.add_turn(vm, n);
                }
            }
            0x86 => {
                let seconds = v
                    .number(&a[0])?
                    .wrapping_mul(60)
                    .wrapping_add(v.number(&a[1])?)
                    .wrapping_mul(60)
                    .wrapping_add(v.number(&a[2])?);
                self.advance_time(vm, seconds);
            }
            0xc6 => c.quest_check(self, vm, state),
            0xd0 => {
                let x = v.get((2, 203));
                let y = v.get((2, 204));
                let pos = v.get((2, 211));
                let warp = [
                    num!(0, x),
                    num!(1, y),
                    num!(2, pos),
                    num!(3, pos),
                    num!(4, -1),
                    num!(5, 7),
                ];
                for (j, n) in warp.into_iter().enumerate() {
                    v.set((2, 280 + j as u16), n);
                }
                c.warp = Some(warp);
                v.set((4, 50), 1);
            }
            0xe4 => {
                for (j, k) in [100, 103, 106].into_iter().enumerate() {
                    if !matches!(a[j].value, Value::Omitted) {
                        let n = v.number(&a[j])?;
                        let value = if j == 0 {
                            n
                        } else {
                            n.clamp(0, self.player_limit(7 - j))
                        };
                        v.set((2, k), value);
                    }
                }
            }
            0xe5 => {
                if v.get((2, 5)) == 2 {
                    state["player_picture"] = json!([
                        num!(0, 0),
                        i32::from(num!(1, 0) != 0),
                        i32::from(num!(2, 1) != 0)
                    ]);
                }
            }
            0xb4 => {
                if let Ok(slot) = u16::try_from(v.number(&a[0])?) {
                    c.units.remove(&slot);
                    state["units_changed"] = json!(true);
                    for key in ["unit_positions", "actors", "deferred_units", "phase_masks"] {
                        if let Some(map) = state[key].as_object_mut() {
                            map.remove(&slot.to_string());
                        }
                    }
                }
            }
            _ => {
                let table = match byte {
                    0x8a..=0x8d => "weapon.obj",
                    0x94..=0x96 => "item.obj",
                    0x9e | 0x9f => "material.obj",
                    0xa8..=0xaa => "skill.obj",
                    0xb2 | 0xb3 => "unit.obj",
                    _ => unreachable!(),
                };
                let row = if a[0].tag & 8 != 0 {
                    let key = v.string(&a[0]);
                    self.tables
                        .get(table)
                        .and_then(|t| t.rows().find(|r| name(r, 1) == key))
                } else if matches!(a[0].value, Value::Omitted) {
                    None
                } else {
                    self.by_id(table, v.number(&a[0])?)
                };
                let Some(r) = row else {
                    match byte {
                        0x8a | 0x94 | 0xa8 | 0x9e => {
                            for arg in &a[1..] {
                                if !matches!(arg.value, Value::Omitted) {
                                    let key = v.key(arg)?;
                                    v.set(key, 0);
                                }
                            }
                        }
                        0xb2 => output!(4, -1),
                        0xb3 => output!(1, -1),
                        _ => {}
                    }
                    return Ok(());
                };
                let id = int(r, 0);
                match byte {
                    0xb2 => {
                        let (x, y) = (v.number(&a[1])?, v.number(&a[2])?);
                        let slot =
                            if v.get((2, 5)) == 2 && (0..16).contains(&x) && (0..16).contains(&y) {
                                (1..500).find(|s| {
                                    !c.units.contains_key(s)
                                        && state["actors"][s.to_string()].is_null()
                                })
                            } else {
                                None
                            };
                        if let Some(s) = slot {
                            c.units.insert(s, id);
                            state["units_changed"] = json!(true);
                            state["unit_positions"][s.to_string()] =
                                json!([x, y, v.number(&a[3])?]);
                        }
                        output!(4, slot.map_or(-1, i32::from));
                    }
                    0xb3 => {
                        let start = num!(2, 0) as u32;
                        let found = c
                            .units
                            .iter()
                            .find(|&(k, n)| u32::from(*k) >= start && *n == id)
                            .map_or(-1, |(k, _)| i32::from(*k));
                        output!(1, found);
                    }
                    0x9e => output!(1, c.materials.get(&id).map_or(0, |s| s.count)),
                    0x9f => {
                        let n = v.number(&a[1])?;
                        let stock = c.materials.entry(id).or_default();
                        stock.count = stock.count.wrapping_add(n).clamp(0, int(r, 6).max(0));
                        stock.received = stock.received.saturating_add(n.max(0));
                    }
                    _ => {
                        let special = table == "weapon.obj" && int(r, 2) == 0;
                        let slot = match table {
                            "weapon.obj" => Slot::Weapon(id),
                            "item.obj" => Slot::Item(id),
                            _ => Slot::Skill(id),
                        };
                        let (bank, max, slots) = match slot {
                            Slot::Weapon(_) => (&mut c.weapons, 19, &mut c.pack),
                            Slot::Item(_) if int(r, 25) == 2 => {
                                (&mut c.items, 18, &mut c.accessories)
                            }
                            Slot::Item(_) => (&mut c.items, 18, &mut c.pack),
                            Slot::Skill(_) => (&mut c.skills, 12, &mut c.abilities),
                        };
                        let carried = slots.contains(&slot) || special && c.special == Some(id);
                        match byte {
                            0x8a | 0x94 | 0xa8 => {
                                let gear = bank.get(&id);
                                let owned = gear.is_some_and(|g| g.owned);
                                let status = if byte == 0x8a && c.equipped == Some(id)
                                    || byte == 0x94 && carried && int(r, 25) == 2
                                {
                                    3
                                } else if carried {
                                    2
                                } else {
                                    i32::from(owned)
                                };
                                let level = gear.map_or(1, |g| g.level);
                                output!(1, status);
                                if byte == 0x94 {
                                    let uses = if owned {
                                        self.curve(r, 26, 28, level, 1, int(r, 18))?
                                    } else {
                                        0
                                    };
                                    output!(2, level);
                                    output!(3, uses);
                                } else {
                                    output!(2, level);
                                }
                            }
                            0x8b | 0x95 | 0xa9 => {
                                let level = v.number(&a[1])?;
                                if special
                                    && level != 0
                                    && let Some(old) = c.special.replace(id)
                                    && old != id
                                {
                                    if let Some(g) = bank.get_mut(&old) {
                                        g.owned = false;
                                    }
                                    if c.equipped == Some(old) {
                                        c.equipped = Some(id);
                                    }
                                }
                                if level == 0 {
                                    if special && c.special == Some(id) {
                                        c.special = None;
                                    }
                                    slots.retain(|s| s != &slot);
                                    if byte == 0x8b && c.equipped == Some(id) {
                                        c.equipped = c.special;
                                    }
                                }
                                let g = bank.entry(id).or_default();
                                g.owned = level != 0;
                                g.level = if matches!(level, -1 | 0) {
                                    g.level.max(1)
                                } else {
                                    level.clamp(1, int(r, max).max(1))
                                };
                            }
                            0x8c => {
                                if carried {
                                    c.equipped = Some(id)
                                }
                            }
                            _ => {
                                c.carry(self, slot, num!(1, 0) != 0);
                            }
                        }
                    }
                }
            }
        }
        if byte == 0x8b {
            vm.vars.set((2, 57), c.special.unwrap_or(0));
        }
        c.store(state);
        Ok(())
    }
    pub(super) fn advance_time(&self, vm: &mut Vm, seconds: i32) {
        let v = &mut vm.vars;
        let previous = v.get((2, 226));
        for key in [221, 226, 231] {
            let t = v.get((2, key)).wrapping_add(seconds);
            v.set((2, key), t);
        }
        self.set_time(vm, previous);
    }
    pub(super) fn set_time(&self, vm: &mut Vm, previous: i32) {
        let v = &mut vm.vars;
        let time = v.get((2, 226));
        for (key, n) in [
            (222, time / 86400),
            (223, time / 3600 % 24),
            (224, time / 60 % 60),
            (225, time % 60),
        ] {
            v.set((2, key), n);
        }
        let mut phase = 1;
        if let Some(schedule) = self.by_id("numdata.obj", 11) {
            phase = 3;
            for j in 0..4 {
                let at = int(schedule, 2 + 4 * j)
                    .wrapping_mul(3600)
                    .wrapping_add(int(schedule, 3 + 4 * j).wrapping_mul(60))
                    .wrapping_add(int(schedule, 4 + 4 * j));
                if time % 86400 < at {
                    break;
                }
                phase = j as i32;
            }
        }
        v.set((2, 227), phase);
        let delta = time / 86400 - previous / 86400;
        if delta != 0 {
            self.add_turn(vm, delta);
        }
    }
    pub(super) fn add_turn(&self, vm: &mut Vm, n: i32) {
        let v = &mut vm.vars;
        let turn = v.get((2, 30)).wrapping_add(n);
        v.set((2, 30), turn);
        v.set((2, 31), turn.max(1));
        if let Some(r) = self.by_id("calendar.obj", turn.max(1)) {
            for j in 1..=3 {
                v.set((2, 31 + j as u16), int(r, j));
            }
            v.set((2, 35), ((turn.max(1) - 1) % 7 + self.parameter(1, 3)) % 7);
        }
        v.set(
            (2, 15),
            if turn & 2 != 0 {
                turn.wrapping_neg()
            } else {
                turn
            },
        );
    }
    pub(super) fn curve(
        &self,
        r: &[Cell],
        col: usize,
        key_col: usize,
        level: i32,
        first: i32,
        last: i32,
    ) -> std::result::Result<i32, VmError> {
        Ok(self.curve_between(
            [int(r, col), int(r, col + 1)],
            name(r, key_col),
            level,
            first,
            last,
        ))
    }

    pub(super) fn curve_between(
        &self,
        [low, high]: [i32; 2],
        key: &str,
        level: i32,
        first: i32,
        last: i32,
    ) -> i32 {
        if key != "*"
            && let Some(curve) = self
                .tables
                .get("numdata.obj")
                .and_then(|t| t.rows().find(|s| name(s, 1) == key))
        {
            let scale = int(curve, 2);
            let percent = sample(curve, level);
            return interpolate(percent, 0, 100, low, high, scale);
        }
        interpolate(level, first, last, low, high, 0)
    }
}
pub(super) fn sample(curve: &[Cell], level: i32) -> i32 {
    if level <= int(curve, 3) {
        return int(curve, 10);
    }
    if level >= int(curve, 9) {
        return int(curve, 16);
    }
    let j = (3..8).find(|&j| level < int(curve, j + 1)).unwrap_or(8);
    interpolate(
        level,
        int(curve, j),
        int(curve, j + 1),
        int(curve, j + 7),
        int(curve, j + 8),
        int(curve, 2),
    )
}
pub(super) fn interpolate(x: i32, a: i32, b: i32, low: i32, high: i32, mode: i32) -> i32 {
    if a == b {
        return low;
    }
    let n = (i128::from(x) - i128::from(a)) * (i128::from(high) - i128::from(low));
    let d = i128::from(b) - i128::from(a);
    let round = match mode {
        1 => n % d != 0,
        0 => false,
        _ => 2 * (n % d) >= d,
    };
    low.wrapping_add((n / d) as i32)
        .wrapping_add(i32::from(round))
}

#[derive(Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
pub(super) struct Carryover {
    pub campaign: CampaignState,
    pub counters: BTreeMap<u16, i32>,
    pub variables: Vec<((u8, u16), i32)>,
}
fn carry_key(text: &str) -> Option<(u8, u16)> {
    let text = text.to_ascii_uppercase();
    let (kind, rest) = text.split_at_checked(1)?;
    let global = rest.starts_with(['G', 'S']);
    let index = rest[usize::from(global)..].parse::<u16>().ok()?;
    let (tag, limit) = match (kind, global) {
        ("C", false) => (2, 1000),
        ("C", true) => (0x42, 100),
        ("F", false) => (4, 5000),
        ("F", true) => (0x44, 1200),
        _ => return None,
    };
    (index < limit).then_some((tag, index))
}
impl Data {
    pub(super) fn save_carryover(
        &self,
        vm: &mut Vm,
        state: &mut serde_json::Value,
    ) -> std::result::Result<(), VmError> {
        vm.vars.set((0x44, 14), 1);
        let variables = self
            .tables
            .get("succeed.obj")
            .into_iter()
            .flat_map(|t| t.rows())
            .take(50)
            .filter_map(|r| carry_key(name(r, 0)))
            .map(|k| (k, vm.vars.get(k)))
            .collect();
        let counters = (50..=55)
            .chain(110..=111)
            .chain(122..=136)
            .chain([139])
            .map(|k| (k, vm.vars.get((2, k))))
            .collect();
        let mut campaign = CampaignState::read(state)?;
        campaign.quests.clear();
        campaign.training.clear();
        campaign.visits.clear();
        campaign.units.clear();
        campaign.warp = None;
        state["saved_carryover"] = json!(Carryover {
            campaign,
            counters,
            variables
        });
        Ok(())
    }
    pub(super) fn restore_carryover(
        &self,
        vm: &mut Vm,
        state: &mut serde_json::Value,
        percent: i32,
        options: [i32; 7],
    ) -> std::result::Result<(), VmError> {
        let v = &mut vm.vars;
        v.set((4, 5), 1);
        let inherit_minimap = options[6] != 0;
        v.set((4, 6), i32::from(inherit_minimap));
        v.set((2, 19), percent);
        if state["carryover"].is_null() {
            return Ok(());
        }
        let saved: Carryover = serde_json::from_value(state["carryover"].clone())
            .map_err(|e| VmError::Invalid(e.to_string()))?;
        let mut c = CampaignState::read(state)?;
        let scale = |n: i32| (i64::from(n) * i64::from(percent) / 100) as i32;
        let value = |k| saved.counters.get(&k).copied().unwrap_or_default();
        if options[4] > 0 {
            let funds = v.get((2, 50)).max(scale(value(50)));
            v.set((2, 50), funds.clamp(0, self.parameter(100, 0).max(0)));
        }
        for (j, k) in [(0, 110), (2, 52), (3, 54)] {
            if options[j] > 0 {
                v.set((2, k), scale(value(k)));
                if percent == 100 {
                    v.set((2, k + 1), value(k + 1));
                }
            }
        }
        if options[0] > 0 {
            let mut total = scale(value(139));
            for k in 122..128 {
                if options[0] == 1 {
                    v.set((2, k), scale(value(k)));
                } else {
                    total = total.wrapping_add(scale(value(k)));
                }
            }
            v.set((2, 139), total);
        }
        for k in 128..130 {
            v.set((2, k), value(k));
        }
        if options[1] > 0 {
            for k in 130..137 {
                v.set((2, k), scale(value(k)));
            }
        }
        let old = saved.campaign;
        for (j, table, source, dest, max, gate) in [
            (2, "weapon.obj", old.weapons, &mut c.weapons, 19, Some(7)),
            (3, "item.obj", old.items, &mut c.items, 18, Some(3)),
            (1, "skill.obj", old.skills, &mut c.skills, 12, None),
        ] {
            if options[j] <= 0 {
                continue;
            }
            for (id, mut gear) in source {
                let Some(r) = self.by_id(table, id) else {
                    continue;
                };
                if gate.is_some_and(|col| int(r, col) == 0) {
                    continue;
                }
                gear.level = scale(gear.level).clamp(1, int(r, max).max(1));
                if j == 1 && options[1] > 1 {
                    let group = int(r, 13);
                    if (0..7).contains(&group) && gear.owned {
                        let key = (2, 130 + group as u16);
                        let mut points = v.get(key).wrapping_add(int(r, 14));
                        for level in 2..=gear.level {
                            points =
                                points.wrapping_add(self.curve(r, 15, 17, level, 2, int(r, 12))?);
                        }
                        v.set(key, points);
                    }
                } else {
                    dest.insert(id, gear);
                }
            }
        }
        if options[5] > 0 {
            for (id, s) in old.materials {
                if let Some(r) = self.by_id("material.obj", id)
                    && int(r, 7) != 0
                {
                    let stock = c.materials.entry(id).or_default();
                    let n = scale(s.count);
                    stock.count = stock.count.wrapping_add(n).clamp(0, int(r, 6).max(0));
                    stock.received = stock.received.saturating_add(n.max(0));
                }
            }
        }
        for (slots, old, cap) in [
            (
                &mut c.pack,
                old.pack,
                self.parameter(150, 0).clamp(1, 6) - 1,
            ),
            (
                &mut c.accessories,
                old.accessories,
                self.parameter(150, 1).clamp(0, 4),
            ),
            (
                &mut c.abilities,
                old.abilities,
                self.parameter(150, 2).clamp(1, 12) - 1,
            ),
        ] {
            for slot in old.into_iter().take(cap as usize) {
                let owned = match slot {
                    Slot::Weapon(id) => c.weapons.get(&id),
                    Slot::Item(id) => c.items.get(&id),
                    Slot::Skill(id) => c.skills.get(&id),
                };
                if owned.is_some_and(|g| g.owned)
                    && !slots.contains(&slot)
                    && slots.len() < cap as usize
                {
                    slots.push(slot);
                }
            }
        }
        for (k, n) in saved.variables {
            v.set(k, n);
        }
        c.store(state);
        Ok(())
    }
}
