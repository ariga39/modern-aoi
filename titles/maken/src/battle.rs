use super::{
    battle_map::{Board, map_id, project},
    campaign::{CampaignState, int, name},
    flow::{enabled, number},
    *,
};
use aoi_assets::battle_map::{COUNT, Point, SIDE};
use aoi_assets::obj::Cell;
use aoi_core::adapter::serde::{Deserialize, Serialize};
use aoi_core::blueprint::MediaId;
use campaign::Slot;
mod passives;
mod reactions;
mod tactics;
mod targeting;
use std::collections::VecDeque;
use tactics::Effects;

fn unit_health(p: &Progress, row: &[Cell]) -> i32 {
    let hp = int(row, 24);
    if int(row, 6) != 1 {
        return hp.max(1);
    }
    let scale = 100i64 + i64::from(number(p, 500));
    (i64::from(hp) * scale / 100).clamp(1, 999999) as i32
}

fn position(p: &Progress) -> Option<usize> {
    match (flow::number(p, 211), flow::number(p, 212)) {
        (x @ 0..=14, y @ 0..=14) => Some((y * 15 + x) as usize),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Step {
    cost: i32,
    facing: i32,
}

fn step_down(unit: &[Cell]) -> i32 {
    if int(unit, 8).max(int(unit, 9)) >= 2 {
        1
    } else {
        2
    }
}

fn reachable(
    data: &Data,
    board: &Board,
    p: &Progress,
    start: usize,
    speed: i32,
    descent: i32,
) -> [Option<Step>; COUNT] {
    let mut steps = [None; COUNT];
    let mut occupied = [false; COUNT];
    for actor in p.title_state["actors"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.values())
    {
        if actor["hp"] == 0
            || actor["unit"]
                .as_i64()
                .and_then(|id| data.by_id("unit.obj", id as i32))
                .is_some_and(|r| matches!(int(r, 6), 4 | 5))
        {
            continue;
        }
        if let Some(tile) = actor["tile"].as_u64().filter(|&i| i < COUNT as u64) {
            occupied[tile as usize] = true;
        }
    }
    if let Some(player) = position(p) {
        occupied[player] = true;
    }
    let mut queue = VecDeque::from([(start, 0)]);
    while let Some((i, cost)) = queue.pop_front() {
        if cost >= speed {
            continue;
        }
        let (x, y) = (i % SIDE, i / SIDE);
        for (direction, valid, next) in [
            (0, y > 0, i.wrapping_sub(SIDE)),
            (2, y + 1 < SIDE, i + SIDE),
            (1, x + 1 < SIDE, i + 1),
            (3, x > 0, i.wrapping_sub(1)),
        ] {
            if !valid || next == start || occupied[next] || steps[next].is_some() {
                continue;
            }
            let pt = &board.map.points[next];
            if !passable(p, pt)
                || !(-descent..=1).contains(&targeting::height_delta(board, i, next))
            {
                continue;
            }
            steps[next] = Some(Step {
                cost: cost + 1,
                facing: direction,
            });
            if pt.goal == 0 && pt.triggers.is_none_or(|t| t.movement_event == 0) {
                queue.push_back((next, cost + 1));
            }
        }
    }
    steps
}

fn displace(
    board: &Board,
    p: &Progress,
    source: usize,
    mut tile: usize,
    steps: i32,
    unit: &[Cell],
) -> usize {
    let dx = (tile % SIDE) as i32 - (source % SIDE) as i32;
    let dy = (tile / SIDE) as i32 - (source / SIDE) as i32;
    if board.map.points[source].height < board.map.points[tile].height {
        return tile;
    }
    let delta = if dx.abs() > dy.abs() {
        dx.signum()
    } else {
        dy.signum() * SIDE as i32
    };
    for _ in 0..steps {
        let next = (tile as i32 + delta) as usize;
        if next >= COUNT
            || distance(tile, next) != 1
            || !passable(p, &board.map.points[next])
            || !(-step_down(unit)..=0).contains(&targeting::height_delta(board, tile, next))
            || position(p) == Some(next)
            || p.title_state["actors"]
                .as_object()
                .is_some_and(|a| a.values().any(|v| v["hp"] != 0 && v["tile"] == next))
            || board.map.points[next].goal != 0
        {
            break;
        }
        tile = next;
    }
    tile
}

fn passable(p: &Progress, point: &Point) -> bool {
    point.used && flow::enabled(p, point.triggers.map_or(0, |t| t.movement_flag))
}

fn entrance(board: &Board, p: &Progress) -> Option<usize> {
    let direction = flow::number(p, 205);
    let marker = if direction >= 4 {
        1
    } else {
        direction.checked_add(1)?
    };
    board
        .map
        .points
        .iter()
        .position(|pt| pt.ally == marker && passable(p, pt))
}

impl Data {
    fn movement(&self, board: &Board, p: &Progress) -> [Option<Step>; COUNT] {
        let Some(start) = position(p) else {
            return [None; COUNT];
        };
        let Some(unit) = self.by_id("unit.obj", 1) else {
            return [None; COUNT];
        };
        let Some(speed) = self.by_id("numdata.obj", 262) else {
            return [None; COUNT];
        };
        let speed = int(unit, 29).saturating_add(campaign::sample(speed, flow::number(p, 115)));
        reachable(self, board, p, start, speed, step_down(unit))
    }

    pub(super) fn select_tile(&self, p: &mut Progress, pos: [i32; 2]) -> Result<bool> {
        let (_, board) = self.board(p).ok_or("missing board")?;
        let hit = board.hit(pos);
        if let Some(i) = hit
            && p.transient["tile"].as_u64() == Some(i as u64)
            && let Some(cmd) = self
                .commands(p)?
                .into_iter()
                .find(|cmd| cmd.target == "attack" && cmd.tile == Some(i))
        {
            return self.perform(p, cmd);
        }
        if let Some(i) = hit
            && p.transient["tile"].as_u64() == Some(i as u64)
            && self.movement(board, p)[i].is_some()
        {
            p.transient = json!(null);
            let pt = board.map.points[i];
            if self.by_id("numdata.obj", 260).is_some() {
                let delay = self
                    .stat(p, 260, 115)?
                    .saturating_add(int(&self.leader_stats(p)?.unit, 27));
                if self.wait_for_charge(p, "move", delay)? {
                    return self.resume_room(p);
                }
            }
            let Some(step) = self.movement(board, p)[i] else {
                combat_log(p, "Path blocked".into());
                return Ok(false);
            };
            let now = number(p, 220);
            reactions::consume_charge(p, "move", now);
            self.trigger_charge(p, tables::ChargeTrigger::Move, now)?;
            animate(p, Phase::Move, 'b');
            p.vm.vars.set((2, 211), (i % SIDE) as i32);
            p.vm.vars.set((2, 212), (i / SIDE) as i32);
            p.vm.vars.set((2, 213), step.facing);
            if self.poison_leader(p)? {
                return self.resume_room(p);
            }
            return self.finish_move(p, pt.goal, pt.triggers.map_or(0, |t| t.movement_event));
        } else {
            p.transient["tile"] = json!(hit);
            p.transient["skill_index"] = json!(0);
        }
        Ok(false)
    }

    fn player_layers(&self, p: &Progress, pose: char) -> Vec<MediaId> {
        let Some(id) = p.title_state["campaign"]["equipped"]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
        else {
            return vec![];
        };
        let Some(weapon) = self.by_id("weapon.obj", id) else {
            return vec![];
        };
        let weapon = int(weapon, 5);
        let special = (700..=710).contains(&weapon);
        let body = if special {
            0
        } else {
            weapon.saturating_sub(100) / 50
        };
        let facing = flow::number(p, 213);
        let mut layers = vec![];
        for (kind, no, variant) in [('u', 1, body), ('w', weapon, i32::from(special))] {
            for v in [variant, variant - 1] {
                if !(0..26).contains(&v) {
                    continue;
                }
                let letter = char::from(b'a' + v as u8);
                if let Some(sprite) = [facing, 0].into_iter().find_map(|d| {
                    self.media
                        .sprite(&format!("{kind}{no:03}{letter}{d}{pose}"))
                }) {
                    layers.push(sprite);
                    break;
                }
            }
        }
        layers
    }

    pub(super) fn board(&self, p: &Progress) -> Option<(i32, &Board)> {
        let id = map_id(flow::number(p, 201), flow::number(p, 210))?;
        Some((id, self.maps.get(&id)?))
    }

    pub(super) fn enter_board(&self, p: &mut Progress) -> Result<()> {
        let (_, board) = self.board(p).ok_or("missing dungeon battle map")?;
        let marker = entrance(board, p);
        let layout = number(p, 201).to_string();
        let cell = format!("{},{}", number(p, 203), number(p, 204));
        let mut walls = 15;
        for pt in &board.map.points {
            if pt.used && (1..=4).contains(&pt.goal) {
                walls &= !(1 << (pt.goal - 1));
            }
        }
        p.title_state["explored"][layout][&cell] = json!(walls);
        p.title_state["visited_rooms"][cell] = json!(true);
        for (key, default) in [
            (211, marker.map(|i| i % SIDE)),
            (212, marker.map(|i| i / SIDE)),
        ] {
            match flow::number(p, key) {
                -1 => {
                    p.vm.vars
                        .set((2, key), default.ok_or("missing board entrance")? as i32);
                }
                0..=14 => (),
                _ => return Err("invalid board entrance".into()),
            }
        }
        if flow::number(p, 213) == -1 {
            let direction = flow::number(p, 205);
            p.vm.vars.set(
                (2, 213),
                if (0..4).contains(&direction) {
                    direction
                } else {
                    0
                },
            );
        }
        Ok(())
    }

    fn prop_layers(&self, p: &Progress, point: &Point, suffix: &str) -> Vec<MediaId> {
        let mut layers = Vec::new();
        if point.prop <= 0 {
            return layers;
        }
        let active = point
            .triggers
            .is_some_and(|t| t.prop_flag > 0 && flow::enabled(p, t.prop_flag));
        let stem = format!("b_obj{:03}", point.prop);
        {
            let sprite = |variant: &str| self.media.sprite(&format!("{stem}{variant}{suffix}"));
            let (back, front) = if active { ("d", "c") } else { ("b", "a") };
            layers.extend(sprite(back));
            layers.extend(sprite(front).or_else(|| {
                if suffix.is_empty() {
                    self.media.sprite(&stem)
                } else {
                    None
                }
            }));
        }
        layers
    }

    pub(super) fn board_view(&self, p: &Progress) -> Option<serde_json::Value> {
        let (id, board) = self.board(p)?;
        let selected = p.transient["tile"].as_u64();
        let movement = self.movement(board, p);
        let player = position(p);
        let mut sprites = Vec::new();
        let unit = self.player_layers(p, 'a');
        let battle = &p.title_state["battle"];
        let phase: Phase = serde_json::from_value::<Option<Phase>>(battle["phase"].clone())
            .ok()?
            .unwrap_or_default();
        let sprite = |pos: [i32; 2],
                      layers: &[MediaId],
                      motion: Vec<MediaId>,
                      serial: u64,
                      slot: &str,
                      phase: Phase| {
            let project = |images: &[MediaId], reaction: bool| {
                images
                    .iter()
                    .map(|id| self.media.motion(id, reaction))
                    .collect::<Vec<_>>()
            };
            let reaction = matches!(phase, Phase::Parry | Phase::Counter);
            json!({"phase":phase,"pos":pos,"layers":project(layers,false),"motion":project(&motion,reaction),"serial":serial,"slot":slot,"animated":true})
        };
        let unit_offset = |unit_id| {
            if self
                .by_id("unit.obj", unit_id)
                .is_some_and(|u| matches!(int(u, 6), 4 | 5))
            {
                7
            } else {
                1006
            }
        };
        for (slot, data) in p.title_state["actors"].as_object().into_iter().flatten() {
            let actor: Actor = serde_json::from_value(data.clone()).ok()?;
            let i = actor.tile;
            let pt = board.map.points.get(i)?;
            let depth = ((i % SIDE + i / SIDE) * SIDE + i % SIDE) * 10;
            if let Some(image) = self.actor_sprite(&actor, 'a') {
                let mut unit_sprite = sprite(
                    project(i, pt.height),
                    &[image],
                    actor
                        .pose
                        .and_then(|pose| self.actor_sprite(&actor, pose))
                        .into_iter()
                        .collect(),
                    actor.serial,
                    slot,
                    actor.phase,
                );
                unit_sprite["instance"] = json!(format!("{slot}/{}", actor.spawn_kills));
                if actor.summon_level.is_some() {
                    unit_sprite["summoned"] = json!(true);
                    unit_sprite["instance"] = json!(format!(
                        "{slot}/s{}",
                        actor.summon_serial.unwrap_or_default()
                    ));
                }
                if let Some(defeat) = self.actor_sprite(&actor, 'd') {
                    unit_sprite["defeat"] = self.media.motion(&defeat, false);
                }
                sprites.push((depth + unit_offset(actor.unit), unit_sprite));
            }
        }
        let tiles: Vec<_> = board
            .order
            .iter()
            .filter_map(|&i| {
                let pt = &board.map.points[i];
                if !pt.used && pt.prop <= 0 {
                    return None;
                }
                let depth = ((i % SIDE + i / SIDE) * SIDE + i % SIDE) * 10;
                for (suffix, delta) in [("", 1001), ("a", 6)] {
                    let layers = self.prop_layers(p, pt, suffix);
                    if !layers.is_empty() {
                        sprites.push((depth + delta, json!({"pos":project(i,pt.prop_height),"layers":layers,"animated":false})));
                    }
                }
                if Some(i) == player {
                    let motion=battle["pose"].as_str().and_then(|s|s.chars().next())
                        .map(|pose|self.player_layers(p,pose)).unwrap_or_default();
                    let serial=battle["serial"].as_u64().unwrap_or_default();
                    let player_sprite=sprite(project(i,pt.height),&unit,motion,serial,"0",phase);
                    sprites.push((depth+unit_offset(1),player_sprite));
                }
                Some(json!({
                    "index":i, "pos":project(i,pt.height), "cost":movement[i].map(|step|step.cost),
                }))
            })
            .collect();
        sprites.sort_by_key(|item| item.0);
        let sprites: Vec<_> = sprites.into_iter().map(|(_, value)| value).collect();
        let mut rooms = Vec::new();
        let layout = format!("dn_{:04}.obj", number(p, 201));
        let explored = &p.title_state["explored"][number(p, 201).to_string()];
        for row in self.tables.get(&layout)?.rows() {
            let y = int(row, 0);
            if (0..16).contains(&y) {
                for x in 0..16 {
                    if int(row, 2 + x) >= 0 {
                        let cell = format!("{x},{y}");
                        let walls = explored[&cell].as_i64().unwrap_or(-1) as i32;
                        let alpha = if p.title_state["visited_rooms"][cell] == true {
                            224
                        } else {
                            128
                        };
                        rooms.push([x as i32, y, walls, alpha]);
                    }
                }
            }
        }
        Some(json!({
            "id":id,"raster":board.raster,"background":board.background,
            "player":player,"sprites":sprites,"kills":number(p,273),
            "actors":p.title_state["actors"],
            "highlight":self.media.sprite("btl_j00"),
            "tiles":tiles,"selected":selected,"target":self.media.sprite("b_target"),
            "rooms":rooms,"room":[flow::number(p,203),flow::number(p,204)],
            "walls":(0..4).map(|i|self.media.sprite(&format!("mmw000{i}"))).collect::<Vec<_>>(),
            "floor":self.media.sprite("mmf0000"),"marker":self.media.sprite("mmi0000"),
        }))
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
struct Actor {
    #[serde(default)]
    summon_level: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    summon_serial: Option<u64>,
    // A kill script can reuse the same slot before the next projection.
    #[serde(default)]
    spawn_kills: i32,
    pub unit: i32,
    pub tile: usize,
    pub facing: i32,
    pub hp: i32,
    #[serde(default)]
    redrops: i32,
    #[serde(default)]
    alert: bool,
    #[serde(default)]
    energy: i32,
    #[serde(default)]
    cooldowns: BTreeMap<i32, i32>,
    #[serde(default)]
    busy: i32,
    #[serde(default)]
    pending: Option<i32>,
    #[serde(default)]
    aim: u16,
    #[serde(default)]
    effects: Effects,
    #[serde(default)]
    pose: Option<char>,
    #[serde(default)]
    phase: Phase,
    #[serde(default)]
    serial: u64,
}

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde", rename_all = "snake_case")]
enum Phase {
    #[default]
    Idle,
    Move,
    Windup,
    Attack,
    Skill,
    Hit,
    Parry,
    Counter,
    Defeat,
}

impl Actor {
    fn charge(&mut self, rate: i32) {
        self.energy = self.energy.saturating_add(rate);
        for cd in self.cooldowns.values_mut() {
            *cd = cd.saturating_sub(rate).max(0)
        }
        self.busy = self.busy.saturating_sub(rate).max(0);
    }
    fn animate(&mut self, phase: Phase, pose: char) {
        self.phase = phase;
        self.pose = Some(pose);
        self.serial = self.serial.wrapping_add(1);
    }
}
fn animate(p: &mut Progress, phase: Phase, pose: char) {
    let battle = &mut p.title_state["battle"];
    battle["phase"] = json!(phase);
    battle["pose"] = json!(pose);
    battle["serial"] = json!(
        battle["serial"]
            .as_u64()
            .unwrap_or_default()
            .wrapping_add(1)
    );
}

impl Actor {
    fn skill_level(&self, p: &Progress, u: &[Cell], col: usize, s: &[Cell]) -> i32 {
        let bonus = match self.summon_level {
            Some(bonus) => bonus,
            None if int(u, 6) == 1 => number(p, 501),
            None => 0,
        };
        int(u, col + 1)
            .saturating_add(bonus)
            .clamp(1, int(s, 12).max(1))
    }
}

fn skill_pose(s: &[Cell]) -> char {
    match name(s, 27) {
        "g" => 'g',
        "z" => 'z',
        _ => 'f',
    }
}

fn eligible(row: &[Cell], p: &Progress, wave: i32) -> bool {
    if int(row, 0) != 2000 || int(row, 4) != wave || !enabled(p, int(row, 5)) {
        return false;
    }
    let key = int(row, 13);
    !(1..1000).contains(&key)
        || (int(row, 14)..=int(row, 15)).contains(&number(p, key as u16)) != (int(row, 16) == -1)
}

fn candidates(table: &Table, mode: i32, group: i32) -> Vec<u32> {
    let mut rooms = Vec::new();
    for y in 0..16 {
        let row = |id| table.rows().find(|r| int(r, 0) == id);
        let Some(maps) = row(y) else { continue };
        let groups = row(y + 100);
        for x in 0..16 {
            let room = int(maps, x + 2);
            if room < 0 {
                continue;
            }
            let matches = if mode == 3 {
                room == group
            } else {
                let category = groups.map_or(-1, |r| int(r, x + 2));
                group == -1 || category == -1 || category == group
            };
            if matches {
                rooms.push(y as u32 * 16 + x as u32);
            }
        }
    }
    rooms
}

impl Data {
    pub(super) fn seed_dungeon(&self, p: &mut Progress, c: &mut CampaignState) -> Result<()> {
        let table = self
            .tables
            .get(&format!("dn_{:04}.obj", number(p, 201)))
            .ok_or("missing dungeon layout")?;
        let mut slot = 1u16;
        let wave = number(p, 202);
        for wave in std::iter::once(-1).chain((wave >= 0).then_some(wave)) {
            for row in table.rows() {
                if !eligible(row, p, wave) {
                    continue;
                }
                let (mode, group) = (int(row, 2), int(row, 3));
                let mut rooms = candidates(table, mode, group);
                if rooms.is_empty() {
                    continue;
                }
                let Some(unit) = self
                    .tables
                    .get("unit.obj")
                    .and_then(|t| t.rows().find(|r| name(r, 1) == name(row, 1)))
                else {
                    continue;
                };
                if mode != 3 {
                    p.vm.rng.aoi_card_shuffle(&mut rooms, 2);
                }
                let count = int(row, 6);
                if !(0..=500).contains(&count) {
                    return Err("invalid encounter count".into());
                }
                let rolls = |p: &mut Progress| {
                    (0..count)
                        .filter(|_| p.vm.rng.aoi_random_percent(int(row, 7), 100))
                        .count()
                };
                let draws = match mode {
                    0 | 3 => rooms.len(),
                    1 => 1,
                    2 => rolls(p),
                    _ => return Err("unknown encounter distribution".into()),
                };
                for room in rooms.iter().cycle().take(draws) {
                    let copies = if mode == 2 || count == 0 { 1 } else { rolls(p) };
                    for _ in 0..copies {
                        while slot < 500 && c.units.contains_key(&slot) {
                            slot += 1;
                        }
                        if slot >= 500 {
                            return Ok(());
                        }
                        c.units.insert(slot, int(unit, 0));
                        p.title_state["unit_positions"][slot.to_string()] =
                            json!([room % 16, room / 16, int(row, 8)]);
                        if int(row, 11) != 0 {
                            p.title_state["phase_masks"][slot.to_string()] = json!(int(row, 11));
                        }
                        if count == 0 {
                            p.title_state["deferred_units"][slot.to_string()] = json!(int(row, 7));
                        }
                        slot += 1;
                    }
                }
            }
        }
        Ok(())
    }

    pub(super) fn place_units(&self, p: &mut Progress) -> Result<()> {
        let (_, board) = self.board(p).ok_or("missing board")?;
        let room = (number(p, 203), number(p, 204));
        if p.title_state["units_changed"].take() != true && p.title_state["actors"].is_object() {
            return Ok(());
        }
        let mut actors: BTreeMap<u16, Actor> = if p.title_state["actors"].is_null() {
            BTreeMap::new()
        } else {
            serde_json::from_value(p.title_state["actors"].clone())?
        };
        let mut campaign = CampaignState::read(&p.title_state)?;
        let mut slots: Vec<_> = campaign.units.iter().map(|(&k, &v)| (k, v)).collect();
        slots.sort_by_key(|(slot, _)| !p.title_state["deferred_units"][slot.to_string()].is_null());
        for (slot, unit) in slots {
            let key = slot.to_string();
            let pos = &p.title_state["unit_positions"][&key];
            if slot == 0 || actors.contains_key(&slot) || pos.is_null() {
                continue;
            }
            let [x, y, marker]: [i32; 3] = serde_json::from_value(pos.clone())?;
            if (x, y) != room {
                continue;
            }
            let row = self.by_id("unit.obj", unit).ok_or("missing room unit")?;
            let phase = number(p, 227);
            if !(0..4).contains(&phase) {
                return Err("invalid dungeon phase".into());
            }
            let mask = p.title_state["phase_masks"][&key]
                .as_i64()
                .unwrap_or_default();
            let inactive = if mask == 0 {
                int(row, 19 + phase as usize) == 0
            } else {
                mask & (1 << phase) == 0
            };
            if inactive {
                continue;
            }
            let mut tiles: Vec<_> = board
                .map
                .points
                .iter()
                .enumerate()
                .filter(|(_, pt)| {
                    passable(p, pt) && pt.enemy > 0 && (marker <= 0 || pt.enemy == marker)
                })
                .map(|(i, _)| i as u32)
                .collect();
            p.vm.rng.aoi_card_shuffle(&mut tiles, 2);
            let hp = unit_health(p, row);
            let deferred = &p.title_state["deferred_units"][&key];
            let expand = !deferred.is_null();
            let count = if expand {
                let chance = deferred.as_i64().unwrap_or(100) as i32;
                (0..tiles.len())
                    .filter(|_| p.vm.rng.aoi_random_percent(chance, 100))
                    .count()
            } else {
                1
            };
            let mut placed = 0;
            for tile in tiles.into_iter().map(|i| i as usize) {
                if placed >= count {
                    break;
                }
                if Some(tile) == position(p) || actors.values().any(|a| a.hp > 0 && a.tile == tile)
                {
                    continue;
                }
                let slot = if expand {
                    let Some(new) = (1..500)
                        .find(|s| !campaign.units.contains_key(s) && !actors.contains_key(s))
                    else {
                        break;
                    };
                    campaign.units.insert(new, unit);
                    p.title_state["unit_positions"][new.to_string()] = json!([x, y, marker]);
                    p.title_state["phase_masks"][new.to_string()] = json!(mask);
                    new
                } else {
                    slot
                };
                placed += 1;
                actors.insert(
                    slot,
                    Actor {
                        spawn_kills: number(p, 273),
                        unit,
                        tile,
                        facing: p.vm.rng.aoi_random_signed(0, 3),
                        hp: hp.max(1),
                        ..Default::default()
                    },
                );
            }
            if expand {
                campaign.units.remove(&slot);
                for field in ["unit_positions", "phase_masks", "deferred_units"] {
                    if let Some(map) = p.title_state[field].as_object_mut() {
                        map.remove(&key);
                    }
                }
            }
        }
        campaign.store(&mut p.title_state);
        p.title_state["actors"] = json!(actors);

        let mut counts = [0; 3];
        for actor in actors.values() {
            if actor.hp <= 0 {
                continue;
            }
            let row = self
                .by_id("unit.obj", actor.unit)
                .ok_or("missing room unit")?;
            match int(row, 6) {
                // Friendly summons cannot keep the room in combat.
                1 if actor.summon_level.is_none() => counts[0] += 1,
                2 | 4 => counts[1] += 1,
                3 | 5 => counts[2] += 1,
                _ => (),
            }
        }
        if counts[0] > 0 {
            p.vm.vars.set((2, 279), 0);
        }
        for (k, n) in counts.into_iter().enumerate() {
            p.vm.vars.set((2, 270 + k as u16), n);
        }
        Ok(())
    }

    pub(super) fn initialize_leader(&self, p: &mut Progress) -> Result<()> {
        if self.by_id("numdata.obj", 210).is_some() {
            for i in 0..6 {
                let value = self
                    .parameter(210, 2 + i)
                    .saturating_add(number(p, 122 + i as u16));
                p.vm.vars.set(
                    (2, 112 + i as u16),
                    value.clamp(0, self.parameter(100, 8).max(0)),
                );
            }
        }
        p.title_state["battle"] = json!({});
        let stats = self.leader_stats(p)?;
        self.resource_limits(p, &stats);
        let leader = &stats.unit;
        let curve = self
            .by_id("numdata.obj", 230)
            .ok_or("missing health curve")?;
        let hp = int(leader, 24)
            .saturating_add(campaign::sample(curve, number(p, 112)))
            .clamp(1, self.parameter(100, 4).max(1));
        for (key, n) in [(100, hp), (101, hp), (102, 100), (214, 0)] {
            p.vm.vars.set((2, key), n);
        }
        Ok(())
    }

    fn actor_sprite(&self, actor: &Actor, pose: char) -> Option<MediaId> {
        let unit = self.by_id("unit.obj", actor.unit)?;
        let id = int(unit, 3);
        let variant = name(unit, 4);
        [actor.facing, 0]
            .into_iter()
            .find_map(|face| self.media.sprite(&format!("u{id:03}{variant}{face}{pose}")))
    }
}

pub(super) fn percent(value: i32, rate: i32) -> i32 {
    (i64::from(value) * i64::from(rate) / 100).clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

fn increase(p: &mut Progress, key: u16, amount: i32) {
    p.vm.vars.set((2, key), number(p, key).wrapping_add(amount));
}

impl Data {
    fn stat(&self, p: &Progress, curve: i32, key: u16) -> Result<i32> {
        let row = self
            .by_id("numdata.obj", curve)
            .ok_or("missing combat curve")?;
        Ok(campaign::sample(row, number(p, key)))
    }

    pub(super) fn clear_recovery(&self, p: &mut Progress) -> Result<()> {
        if number(p, 240) != 0 || number(p, 279) != 0 || number(p, 270) != 0 || number(p, 273) <= 0
        {
            return Ok(());
        }
        let bonus = self.leader_stats(p)?.recovery;
        p.vm.vars.set((2, 279), 1);
        let recovery = |index: usize, max: i32| {
            percent(max, self.parameter(300, index).saturating_add(bonus[index]))
                .saturating_add(self.parameter(300, index + 3))
                .max(0)
        };
        let hp = number(p, 101);
        let heal = recovery(0, hp);
        let curse = recovery(1, number(p, 104));
        let fatigue = recovery(2, number(p, 107));
        if heal > 0 {
            set_hp(p, number(p, 100).saturating_add(heal));
        }
        for (key, amount) in [(103, curse), (106, fatigue)] {
            if amount > 0 {
                p.vm.vars
                    .set((2, key), number(p, key).saturating_sub(amount).max(0));
                passives::refresh_ratio(p, key);
            }
        }
        Ok(())
    }

    pub(super) fn clock_seconds(&self, id: i32) -> i32 {
        self.parameter(id, 0)
            .wrapping_mul(3600)
            .wrapping_add(self.parameter(id, 1).wrapping_mul(60))
            .wrapping_add(self.parameter(id, 2))
    }

    fn combat_tick(&self, p: &mut Progress) {
        let old = number(p, 220);
        let elapsed = |ticks: i32| {
            if enabled(p, 56) {
                return 0;
            }
            let period = self.parameter(23, 3).max(1);
            let seconds = self.clock_seconds(23);
            percent((ticks / period).wrapping_mul(seconds), number(p, 239))
        };
        let dt = elapsed(old.wrapping_add(1)).wrapping_sub(elapsed(old));
        increase(p, 220, 1);
        increase(p, 230, 1);
        self.advance_time(&mut p.vm, dt);
    }

    pub(super) fn gain_exp(&self, p: &mut Progress, exp: i32) {
        let mut total = number(p, 111).saturating_add(exp).clamp(0, 99_999_999);
        let level = number(p, 110);
        let next = level.saturating_add(1);
        if let Some(row) = self.by_id("numdata.obj", 220)
            && next >= int(row, 2)
        {
            let goal = next.min(int(row, 9));
            let mut threshold = int(row, 10);
            for i in 3..=9 {
                let width = goal.min(int(row, i)).saturating_sub(int(row, i - 1));
                threshold = threshold.saturating_add(width.saturating_mul(int(row, i + 8)));
                if goal <= int(row, i) {
                    break;
                }
            }
            // The engine updates the level only after spending EXP. Division and
            // remainder reproduce repeated deductions at the starting threshold.
            if threshold > 0 && total >= threshold {
                let gained = total / threshold;
                total %= threshold;
                // Only the stored level is capped. Each paid threshold counts
                // toward C359 and earns the bonus for its position in the award.
                let earned_level = level.saturating_add(gained);
                p.vm.vars
                    .set((2, 110), earned_level.min(self.parameter(100, 1)));
                p.vm.vars
                    .set((2, 359), number(p, 359).saturating_add(gained));
                if let Some(bonus) = self.by_id("numdata.obj", 225) {
                    let mut points = number(p, 139);
                    let mut start = next.max(int(bonus, 2));
                    for i in 2..=9 {
                        let end = if i == 9 {
                            earned_level
                        } else {
                            earned_level.min(int(bonus, i))
                        };
                        if end >= start {
                            points = points.saturating_add(
                                (end - start + 1).saturating_mul(int(bonus, i + 8)),
                            );
                            start = end.saturating_add(1);
                        }
                    }
                    p.vm.vars.set((2, 139), points.clamp(0, 99_999_999));
                }
            }
        }
        p.vm.vars.set((2, 111), total);
    }

    fn loot(
        &self,
        p: &mut Progress,
        c: &mut CampaignState,
        unit: &[Cell],
        actor: &mut Actor,
    ) -> Result<bool> {
        let [money, drop_rate, redrop, experience] = self.leader_stats(p)?.drops;
        let rate = 100i32
            .saturating_add(drop_rate)
            .saturating_add(number(p, 504))
            .saturating_add(self.stat(p, 284, 117)?);
        let repeat = (percent(
            int(unit, 83),
            self.stat(p, 285, 117)?.saturating_add(redrop),
        ) / actor.redrops.max(1))
        .clamp(0, 90);
        let mut count = 0;
        let mut material = None;
        for j in [81, 79, 77] {
            let names = name(unit, j);
            if names == "*" || names.is_empty() {
                continue;
            }
            let mut chance = rate;
            for _ in 0..10 {
                if p.vm.rng.aoi_random_percent(chance, 100)
                    && p.vm.rng.aoi_random_percent(int(unit, j + 1), 100)
                {
                    let index = p.vm.rng.aoi_random(0, names.split('|').count() as u32 - 1);
                    let chosen = names
                        .split('|')
                        .nth(index as usize)
                        .ok_or("invalid drop choice")?;
                    if chosen != "*" {
                        material = Some(
                            self.tables
                                .get("material.obj")
                                .and_then(|t| t.rows().find(|r| name(r, 1) == chosen))
                                .ok_or("missing dropped material")?,
                        );
                        count = 1;
                        break;
                    }
                }
                if chance <= 100 {
                    break;
                }
                chance -= 100;
            }
            if material.is_some() {
                break;
            }
        }
        if let Some(r) = material {
            let again = p.vm.rng.aoi_random_percent(repeat, 100);
            let stock = c.materials.entry(int(r, 0)).or_default();
            stock.count = stock.count.saturating_add(count).min(int(r, 6).max(0));
            stock.received = stock.received.saturating_add(count);
            if again {
                c.store(&mut p.title_state);
                actor.hp = 1;
                actor.redrops = actor.redrops.saturating_add(1);
                return Ok(false);
            }
        }
        let exp = percent(
            int(unit, 75),
            100i32
                .saturating_add(number(p, 502))
                .saturating_add(experience),
        )
        .max(0);
        let funds = percent(
            int(unit, 76),
            100i32.saturating_add(number(p, 503)).saturating_add(money),
        )
        .max(0);
        self.gain_exp(p, exp);
        p.vm.vars.set(
            (2, 50),
            number(p, 50)
                .saturating_add(funds)
                .min(self.parameter(100, 0)),
        );
        p.title_state["battle"]["reward"] =
            json!(format!("EXP +{exp}   Funds +{funds}   Materials +{count}"));
        Ok(true)
    }
}

fn distance(a: usize, b: usize) -> usize {
    (a % SIDE).abs_diff(b % SIDE) + (a / SIDE).abs_diff(b / SIDE)
}

fn facing(from: usize, to: usize) -> i32 {
    if (from / SIDE).abs_diff(to / SIDE) >= (from % SIDE).abs_diff(to % SIDE) {
        if from < to { 2 } else { 0 }
    } else if from % SIDE < to % SIDE {
        1
    } else {
        3
    }
}

fn weapon_curve(row: &[Cell], x: i32, axis: usize, values: usize) -> i32 {
    if x <= int(row, axis) {
        return int(row, values);
    }
    for i in 0..6 {
        if x <= int(row, axis + i + 1) {
            return campaign::interpolate(
                x,
                int(row, axis + i),
                int(row, axis + i + 1),
                int(row, values + i),
                int(row, values + i + 1),
                int(row, 48),
            );
        }
    }
    int(row, values + 6)
}

fn damage_roll(p: &mut Progress, lo: i32, hi: i32) -> i32 {
    let mut draw = || f64::from(p.vm.rng.aoi_random(1, 99_999_999)) / 100_000_000.0;
    let normal = (-2.0 * draw().ln()).sqrt() * (f64::from(std::f32::consts::TAU) * draw()).sin();
    let (lo, hi) = (f64::from(lo.min(hi)), f64::from(lo.max(hi)));
    ((lo + hi) * 0.5 + normal.clamp(-5.0, 5.0) * (hi - lo) / 10.0 + 0.5) as i32
}

#[derive(Clone, Copy)]
struct Strike {
    hits: usize,
    low: i32,
    high: i32,
    hit: i32,
    critical: i32,
    attribute: usize,
}

impl Data {
    fn named_skill(&self, key: &str) -> Option<&[Cell]> {
        if key.is_empty() || key == "*" {
            return None;
        }
        self.tables
            .get("skill.obj")?
            .rows()
            .find(|s| name(s, 1) == key)
    }

    fn skill_value(&self, s: &[Cell], level: i32, col: usize) -> Result<i32> {
        Ok(self.curve_between(
            [int(s, col), int(s, col + 8)],
            name(s, 54),
            level,
            1,
            int(s, 12),
        ))
    }

    fn strike(
        &self,
        p: &Progress,
        u: &[Cell],
        weapon: Option<(&[Cell], i32)>,
        s: &[Cell],
        level: i32,
    ) -> Result<Strike> {
        let mut low = int(u, 25);
        let mut high = int(u, 26);
        let mut hit = int(u, 30);
        let mut critical = int(u, 32);
        if let Some((w, lv)) = weapon {
            low += weapon_curve(w, lv, 49, 56) + weapon_curve(w, number(p, 114), 70, 77);
            high += weapon_curve(w, lv, 49, 63) + weapon_curve(w, number(p, 113), 84, 91);
            hit += self.stat(p, 250, 114)?
                + self.stat(p, 283, 117)?
                + self.curve(w, 98, 104, lv, 1, int(w, 19))?;
            critical += self.stat(p, 240, 113)?
                + self.stat(p, 280, 117)?
                + self.curve(w, 102, 104, lv, 1, int(w, 19))?;
        }
        if let Some((w, _)) = weapon {
            let mut rate = if int(w, 2) == 0 {
                self.stat(p, 112, 105)?
            } else {
                100
            };
            if !Effects::leader(p)?.active(17) {
                rate = percent(rate, self.stat(p, 120, 108)?);
            }
            low = percent(low, rate);
            high = percent(high, rate);
        }
        let power = |base: i32, rate: i32| {
            if tables::additive(s) {
                return base.saturating_add(rate);
            }
            ((i64::from(base) * i64::from(rate) + if rate > 100 { 99 } else { 0 }) / 100) as i32
        };
        let attribute = tables::attack_attribute(s, u)
            .or_else(|| {
                weapon.and_then(|(w, _)| {
                    tables::attribute(name(w, 30)).or_else(|| tables::attribute(name(w, 31)))
                })
            })
            .ok_or("unsupported attack attribute")?;
        let hits = tables::attack_hits(s).unwrap_or(1);
        Ok(Strike {
            hits,
            low: power(low, self.skill_value(s, level, 38)?),
            high: power(high, self.skill_value(s, level, 39)?),
            hit: hit + self.skill_value(s, level, 40)?,
            critical: critical + self.skill_value(s, level, 41)?,
            attribute,
        })
    }

    fn damage(
        &self,
        p: &mut Progress,
        attack: Strike,
        target: &[Cell],
        mut actor: Option<&mut Actor>,
        incoming: &[Cell],
    ) -> Result<i32> {
        let mut total = 0i32;
        let leader = if actor.is_none() {
            Effects::leader(p)?
        } else {
            Effects::default()
        };
        for _ in 0..attack.hits {
            let effects = actor.as_ref().map_or(&leader, |a| &a.effects);
            let amount = self.hit_damage(p, attack, target, effects)?;
            if amount > 0 && !self.parry_hit(p, target, actor.as_deref_mut(), incoming, amount)? {
                total = total.saturating_add(amount);
            }
        }
        Ok(total)
    }

    fn hit_damage(
        &self,
        p: &mut Progress,
        attack: Strike,
        target: &[Cell],
        effects: &Effects,
    ) -> Result<i32> {
        let player = int(target, 0) == 1;
        let mut dodge = int(target, 31);
        let mut defense = int(target, 34 + attack.attribute) + effects.protection(self, 1);
        if player {
            dodge += self.stat(p, 281, 117)?;
            defense += self.stat(p, if attack.attribute < 4 { 270 } else { 271 }, 116)?;
            let campaign = CampaignState::read(&p.title_state)?;
            if let Some(id) = campaign.equipped {
                let w = self
                    .by_id("weapon.obj", id)
                    .ok_or("missing equipped weapon")?;
                let level = campaign
                    .weapons
                    .get(&id)
                    .ok_or("missing weapon state")?
                    .level;
                dodge += self.curve(w, 100, 104, level, 1, int(w, 19))?;
            }
        }
        let bound = |value: i32, row, first: usize| -> Result<i32> {
            let (min, max) = (self.parameter(row, first), self.parameter(row, first + 1));
            if min > max {
                return Err("invalid combat limits".into());
            }
            Ok(value.clamp(min, max))
        };
        let chance = bound(attack.critical, 111, 0)?;
        let crit = p.vm.rng.aoi_random_percent(chance, 100);
        if !p.vm.rng.aoi_random_percent(attack.hit - dodge, 100) {
            return Ok(0);
        }
        let mut resist = bound(
            int(target, 42 + attack.attribute) + effects.protection(self, 2),
            110,
            0,
        )?;
        defense = bound(defense, 110, 5)?;
        if crit {
            if resist > 0 {
                resist = percent(resist, self.parameter(111, 2))
            }
            if defense > 0 {
                defense = percent(defense, self.parameter(111, 3))
            }
        }
        let rate = if player && !effects.active(17) {
            self.stat(p, 121, 108)?
        } else {
            100
        };
        let raw = damage_roll(
            p,
            percent(percent(attack.low, 100 - resist), rate),
            percent(percent(attack.high, 100 - resist), rate),
        );
        Ok(raw
            .saturating_sub(defense)
            .clamp(1, self.parameter(100, 4).max(1)))
    }
}

pub(super) struct Command {
    pub target: &'static str,
    pub label: String,
    tile: Option<usize>,
    skill: i32,
    level: i32,
    charge: i32,
    windup: i32,
    recovery: i32,
    item: Option<i32>,
}

#[derive(Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
struct Hit {
    slot: u16,
    unit: i32,
    amount: i32,
    effect: Effects,
    skill: i32,
}

fn combat_log(p: &mut Progress, line: String) {
    let battle = &mut p.title_state["battle"];
    battle["previous"] = battle["log"].take();
    battle["log"] = json!(line);
}

fn set_hp(p: &mut Progress, hp: i32) {
    let max = number(p, 101).max(1);
    let current = hp.clamp(0, max);
    if current == 0 && number(p, 100) > 0 {
        animate(p, Phase::Defeat, 'd');
    }
    p.vm.vars.set((2, 100), current);
    p.vm.vars
        .set((2, 102), (i64::from(current) * 100 / i64::from(max)) as i32);
}

impl Data {
    pub(super) fn commands(&self, p: &Progress) -> Result<Vec<Command>> {
        let mut actions = Vec::new();
        let Some(player) = position(p) else {
            return Ok(actions);
        };
        let c = CampaignState::read(&p.title_state)?;
        let tile = p.transient["tile"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&i| i < COUNT);
        let enemy = tile.filter(|&i| {
            p.title_state["actors"].as_object().is_some_and(|units| {
                units.values().any(|v| {
                    v["tile"] == i
                        && v["summon_level"].is_null()
                        && v["hp"].as_i64().unwrap_or(0) > 0
                        && v["unit"]
                            .as_i64()
                            .and_then(|id| self.by_id("unit.obj", id as i32))
                            .is_some_and(|u| matches!(int(u, 6), 1 | 3))
                })
            })
        });
        let mut add = |target: &'static str,
                       label: &str,
                       s: &[Cell],
                       level: i32,
                       item: Option<(&[Cell], i32)>|
         -> Result<()> {
            let (charge, windup, recovery, uses) = if let Some((r, lv)) = item {
                let cap = self.curve(r, 26, 28, lv, 1, int(r, 18))?;
                let used = p.title_state["battle"]["used"][int(r, 0).to_string()]
                    .as_i64()
                    .unwrap_or_default() as i32;
                (
                    self.curve(r, 43, 49, lv, 1, int(r, 18))?,
                    self.curve(r, 45, 49, lv, 1, int(r, 18))?,
                    self.curve(r, 47, 49, lv, 1, int(r, 18))?,
                    Some(cap - used),
                )
            } else {
                (
                    self.curve(s, 76, 82, level, 1, int(s, 12))?,
                    self.curve(s, 78, 82, level, 1, int(s, 12))?,
                    self.curve(s, 80, 82, level, 1, int(s, 12))?,
                    None,
                )
            };
            if uses.is_some_and(|n| n <= 0) {
                return Ok(());
            }
            let label = uses.map_or_else(|| label.to_string(), |n| format!("{label} ({n})"));
            actions.push(Command {
                target,
                label,
                tile: if tables::summon(s) { tile } else { enemy },
                skill: int(s, 0),
                level,
                charge,
                windup,
                recovery,
                item: item.map(|(r, _)| int(r, 0)),
            });
            Ok(())
        };
        if let Some(id) = c.equipped
            && let Some(g) = c.weapons.get(&id).filter(|g| g.owned)
            && let Some(w) = self.by_id("weapon.obj", id)
            && let Some(s) = self.named_skill(name(w, 44))
            && tables::attack_hits(s).is_some()
            && let Some(tile) = enemy
            && self
                .area(
                    p,
                    s,
                    self.curve(w, 45, 47, g.level, 1, int(w, 19))?,
                    player,
                    tile,
                )
                .is_some()
        {
            add(
                "attack",
                "Attack",
                s,
                self.curve(w, 45, 47, g.level, 1, int(w, 19))?,
                None,
            )?;
        }
        for slot in &c.abilities {
            if let Slot::Skill(id) = slot
                && let Some(g) = c.skills.get(id).filter(|g| g.owned)
                && let Some(s) = self.by_id("skill.obj", *id)
                && let Some(w) = c.equipped.and_then(|id| self.by_id("weapon.obj", id))
                && tables::weapon_rate(s, w).is_some()
                && (tables::buff(s).is_some()
                    || (tables::attack_hits(s).is_some()
                        && enemy
                            .is_some_and(|tile| self.area(p, s, g.level, player, tile).is_some())))
            {
                add("skill", name(s, 1), s, g.level, None)?;
            }
        }
        for slot in &c.pack {
            if let Slot::Item(id) = slot
                && let Some(g) = c.items.get(id).filter(|g| g.owned)
                && let Some(r) = self.by_id("item.obj", *id)
                && int(r, 25) == 1
                && let Some(s) = self.named_skill(name(r, 29))
            {
                if !tables::manual_self_heal(s)
                    && tables::item_buff(s).is_none()
                    && !tables::summon(s)
                    && !tables::additive(s)
                {
                    continue;
                }
                let level = self.curve(r, 30, 32, g.level, 1, int(r, 18))?;
                if tables::additive(s)
                    && !enemy.is_some_and(|tile| self.area(p, s, level, player, tile).is_some())
                {
                    continue;
                }
                if tables::summon(s) && self.summon_tiles(p, s, level, tile).is_empty() {
                    continue;
                }
                add("item", name(r, 1), s, level, Some((r, g.level)))?;
            }
        }
        let offset = p.transient["skill_index"].as_u64().unwrap_or_default() as usize;
        for group in actions.chunk_by_mut(|a, b| a.target == b.target) {
            group.rotate_left(offset % group.len());
        }
        Ok(actions)
    }

    pub(super) fn perform(&self, p: &mut Progress, cmd: Command) -> Result<bool> {
        let s = self.by_id("skill.obj", cmd.skill).ok_or("missing action")?;
        let key = format!("{}_{}", cmd.target, cmd.item.unwrap_or(cmd.skill));
        if self.wait_for_charge(p, &key, cmd.charge)? || self.elapse(p, cmd.windup)? {
            return self.resume_room(p);
        }
        animate(
            p,
            if cmd.target == "attack" {
                Phase::Attack
            } else {
                Phase::Skill
            },
            skill_pose(s),
        );
        reactions::consume_charge(p, &key, number(p, 220));
        let c = CampaignState::read(&p.title_state)?;
        p.transient = json!(null);
        if let Some(item) = cmd.item {
            if tables::summon(s) {
                self.summon(p, s, cmd.level, cmd.tile)?;
            } else if let Some(index) = tables::item_buff(s) {
                let mut effects = Effects::leader(p)?;
                self.apply_buff(p, s, cmd.level, index, &mut effects)?;
                p.title_state["battle"]["effects"] = json!(effects);
                combat_log(p, cmd.label);
            } else if tables::manual_self_heal(s) {
                let amount = damage_roll(
                    p,
                    self.skill_value(s, cmd.level, 38)?,
                    self.skill_value(s, cmd.level, 39)?,
                );
                let hp = number(p, 100);
                set_hp(p, hp.saturating_add(amount));
                if tables::cures(s) {
                    let mut effects = Effects::leader(p)?;
                    effects.cure();
                    p.title_state["battle"]["effects"] = json!(effects);
                }
                combat_log(p, format!("Item   HP +{}", number(p, 100) - hp));
            }
            let key = item.to_string();
            let used = p.title_state["battle"]["used"][&key]
                .as_i64()
                .unwrap_or_default();
            p.title_state["battle"]["used"][&key] = json!(used + 1);
        } else {
            self.spend_resources(p, s, cmd.level)?;
            if let Some(index) = tables::buff(s) {
                let mut effects = Effects::leader(p)?;
                self.apply_buff(p, s, cmd.level, index, &mut effects)?;
                p.title_state["battle"]["effects"] = json!(effects);
                combat_log(p, cmd.label);
                if self.poison_leader(p)? || self.elapse(p, cmd.recovery)? {
                    return self.resume_room(p);
                }
                return Ok(false);
            }
        }
        if tables::attack_hits(s).is_some() {
            let tile = cmd.tile.ok_or("select a target")?;
            let player = position(p).ok_or("missing leader position")?;
            let mut actors: BTreeMap<u16, Actor> =
                serde_json::from_value(p.title_state["actors"].clone())?;
            let Some(area) = self.area(p, s, cmd.level, player, tile) else {
                combat_log(p, "Target out of range".into());
                if self.poison_leader(p)? || self.elapse(p, cmd.recovery)? {
                    return self.resume_room(p);
                }
                return Ok(false);
            };
            let leader = self.leader_stats(p)?;
            let leader = leader.unit.as_slice();
            let id = c.equipped.ok_or("no weapon")?;
            let w = self.by_id("weapon.obj", id).ok_or("missing weapon")?;
            let level = c.weapons.get(&id).ok_or("missing gear")?.level;
            let strike = self.strike(p, leader, Some((w, level)), s, cmd.level)?;
            p.vm.vars.set((2, 213), area.facing);
            let mut effects = Effects::leader(p)?;
            let strike = effects.attack(self, strike);
            p.title_state["battle"]["effects"] = json!(effects);
            if tables::jump(s) {
                let dest = area.landing(p, player);
                p.vm.vars.set((2, 211), (dest % SIDE) as i32);
                p.vm.vars.set((2, 212), (dest / SIDE) as i32);
            }
            let mut hits = Vec::new();
            for (slot, actor) in &mut actors {
                let unit = self.by_id("unit.obj", actor.unit).ok_or("missing target")?;
                if actor.hp > 0
                    && actor.summon_level.is_none()
                    && matches!(int(unit, 6), 1 | 3)
                    && area.contains(actor.tile)
                {
                    let amount = self.damage(p, strike, unit, Some(actor), s)?;
                    let effect = self.inflict(p, s, cmd.level, unit, Some(actor), amount)?;
                    let amount = amount.saturating_add(self.elemental_damage(p, unit, &effect));
                    hits.push(Hit {
                        slot: *slot,
                        unit: actor.unit,
                        amount,
                        effect,
                        skill: cmd.skill,
                    });
                }
            }
            p.title_state["actors"] = json!(actors);
            if hits.is_empty() {
                combat_log(p, "Target moved".into());
            }
            p.title_state["battle"]["hits"] = json!(hits);
            p.title_state["battle"]["recovery"] = json!(cmd.recovery);
            if self.resolve_hits(p)? {
                return self.resume_room(p);
            }
            p.title_state["battle"]["recovery"].take();
        }
        if self.poison_leader(p)? || self.elapse(p, cmd.recovery)? {
            return self.resume_room(p);
        }
        Ok(false)
    }
}

impl Data {
    // A kill script can suspend or change the encounter. Resume the remaining
    // targets from the saved queue before applying recovery once.
    pub(super) fn resolve_hits(&self, p: &mut Progress) -> Result<bool> {
        let queued = p.title_state["battle"]["hits"].take();
        if queued.is_null() {
            return Ok(false);
        }
        let mut hits: VecDeque<Hit> = serde_json::from_value(queued)?;
        let mut actors: BTreeMap<u16, Actor> =
            serde_json::from_value(p.title_state["actors"].clone())?;
        let mut c = CampaignState::read(&p.title_state)?;
        while let Some(Hit {
            slot,
            unit: id,
            amount,
            effect,
            skill,
        }) = hits.pop_front()
        {
            let Some(actor) = actors.get_mut(&slot) else {
                continue;
            };
            if actor.unit != id {
                continue;
            }
            let unit = self.by_id("unit.obj", actor.unit).ok_or("missing target")?;
            let mut collision = None;
            let push = actor.effects.receive(effect);
            if push > 0 {
                let (_, board) = self.board(p).ok_or("missing board")?;
                let source = position(p).ok_or("missing leader")?;
                let start = actor.tile;
                actor.tile = displace(board, p, source, start, push, unit);
                if distance(start, actor.tile) < push as usize
                    && board.map.points[source].height >= board.map.points[start].height
                {
                    let delta =
                        [-(SIDE as i32), 1, SIDE as i32, -1][facing(source, start) as usize];
                    let next = (actor.tile as i32 + delta) as usize;
                    if next < COUNT && distance(actor.tile, next) == 1 {
                        collision = Some(next);
                    }
                }
                p.title_state["actors"][slot.to_string()]["tile"] = json!(actor.tile);
            }
            actor.alert = true;
            if amount > 0 {
                actor.animate(Phase::Hit, 'c');
            }
            actor.hp = actor.hp.saturating_sub(amount);
            combat_log(p, format!("Enemy HP -{amount}"));
            if actor.hp > 0 {
                let incoming = self
                    .by_id("skill.obj", skill)
                    .ok_or("missing attack skill")?;
                if !tables::impact(incoming) {
                    self.actor_counter(p, actor, unit, incoming, None)?;
                }
                if number(p, 100) <= 0 {
                    p.title_state["actors"] = json!(actors);
                    p.title_state["room_phase"] = json!("defeat");
                    return Ok(true);
                }
            }
            let defeated = actor.hp <= 0 && self.loot(p, &mut c, unit, actor)?;
            if let Some(next) = collision
                && let Some(hit) = self.impact_hit(p, &mut actors, unit, slot, next)?
            {
                hits.push_front(hit);
            }
            if defeated {
                actors.remove(&slot);
                self.remove_actor(p, &mut c, actors, slot)?;
                p.title_state["battle"]["hits"] = json!(hits);
                return Ok(true);
            }
        }
        p.title_state["actors"] = json!(actors);
        Ok(false)
    }

    fn remove_actor(
        &self,
        p: &mut Progress,
        c: &mut CampaignState,
        actors: BTreeMap<u16, Actor>,
        slot: u16,
    ) -> Result<()> {
        c.units.remove(&slot);
        c.store(&mut p.title_state);
        p.title_state["unit_positions"]
            .as_object_mut()
            .ok_or("missing placements")?
            .remove(&slot.to_string());
        if let Some(map) = p.title_state["phase_masks"].as_object_mut() {
            map.remove(&slot.to_string());
        }
        increase(p, 273, 1);
        increase(p, 276, 1);
        p.title_state["actors"] = json!(actors);
        p.title_state["units_changed"] = json!(true);
        self.place_units(p)?;
        p.title_state["room_phase"] = json!("kill");
        Ok(())
    }

    fn wait_for_charge(&self, p: &mut Progress, key: &str, cost: i32) -> Result<bool> {
        self.elapse(
            p,
            cost.saturating_sub(self.charged(p, key, number(p, 220))?),
        )
    }

    fn charge_rate(&self, p: &Progress) -> Result<i32> {
        let u = &self.leader_stats(p)?.unit;
        let rate =
            Effects::leader(p)?.speed(self, int(u, 28).saturating_add(self.stat(p, 261, 115)?));
        if rate <= 0 {
            return Err("leader cannot charge".into());
        }
        Ok(rate)
    }

    pub(super) fn wait_turn(&self, p: &mut Progress) -> Result<bool> {
        p.transient = json!(null);
        combat_log(p, "Wait".into());
        // An explicit wait spends an action before the next clock tick.
        if self.poison_leader(p)? || self.elapse(p, 1)? {
            return self.resume_room(p);
        }
        Ok(false)
    }

    pub(super) fn elapse(&self, p: &mut Progress, cost: i32) -> Result<bool> {
        if cost <= 0 {
            return Ok(false);
        }
        let rate = self.charge_rate(p)?;
        let ticks = 1 + (cost - 1) / rate;
        let mut actors: BTreeMap<u16, Actor> =
            serde_json::from_value(p.title_state["actors"].clone())?;
        let mut allies: BTreeMap<_, _> = actors
            .extract_if(.., |_, actor| {
                actor.summon_level.is_some()
                    || self
                        .by_id("unit.obj", actor.unit)
                        .is_some_and(|u| int(u, 6) == 0)
            })
            .collect();
        let slots = actors.keys().copied().collect::<Vec<_>>();
        for _ in 0..ticks {
            for (&slot, actor) in &mut allies {
                let Some(bonus) = actor.summon_level else {
                    continue;
                };
                if actor.hp <= 0 {
                    continue;
                }
                let unit = self.by_id("unit.obj", actor.unit).ok_or("missing summon")?;
                let stats = self.summon_stats(unit, bonus);
                match int(unit, 6) {
                    5 => self.contact(p, actor, &stats, &mut actors)?,
                    3 => actor.charge(actor.effects.speed(self, int(unit, 28))),
                    _ => {
                        self.actor_tick(p, None, &stats, actor, &mut actors, &mut BTreeMap::new())?
                    }
                }
                if actor.hp == 0 {
                    p.title_state["actors"][slot.to_string()]["hp"] = json!(0);
                }
                p.title_state["actors"][slot.to_string()]["tile"] = json!(actor.tile);
            }
            for &slot in &slots {
                let unit = self
                    .by_id("unit.obj", actors[&slot].unit)
                    .ok_or("missing unit")?;
                if int(unit, 6) != 1 {
                    continue;
                }
                let mut actor = actors.remove(&slot).ok_or("missing actor")?;
                let previous = actor.tile;
                let player = position(p).ok_or("missing leader position")?;
                if actor.hp > 0 {
                    self.actor_tick(p, Some(player), unit, &mut actor, &mut allies, &mut actors)?;
                }
                if actor.tile != previous {
                    p.title_state["actors"][slot.to_string()]["tile"] = json!(actor.tile);
                }
                if actor.hp <= 0 {
                    let mut c = CampaignState::read(&p.title_state)?;
                    if self.loot(p, &mut c, unit, &mut actor)? {
                        actors.append(&mut allies);
                        self.remove_actor(p, &mut c, actors, slot)?;
                        p.title_state["battle"]["recovery"] = json!(0);
                        self.combat_tick(p);
                        return Ok(true);
                    }
                }
                actors.insert(slot, actor);
                if number(p, 100) == 0 {
                    actors.append(&mut allies);
                    p.title_state["actors"] = json!(actors);
                    p.title_state["room_phase"] = json!("defeat");
                    return Ok(true);
                }
            }
            for actor in actors.values_mut().chain(allies.values_mut()) {
                actor.tick_effects();
            }
            allies.retain(|slot, a| {
                if a.summon_level.is_some() && a.hp <= 0 {
                    if let Some(map) = p.title_state["actors"].as_object_mut() {
                        map.remove(&slot.to_string());
                    }
                    return false;
                }
                true
            });
            let mut effects = Effects::leader(p)?;
            effects.tick();
            p.title_state["battle"]["effects"] = json!(effects);
            self.combat_tick(p);
        }
        actors.append(&mut allies);
        p.title_state["actors"] = json!(actors);
        Ok(false)
    }

    fn actor_tick(
        &self,
        p: &mut Progress,
        player: Option<usize>,
        u: &[Cell],
        actor: &mut Actor,
        allies: &mut BTreeMap<u16, Actor>,
        team: &mut BTreeMap<u16, Actor>,
    ) -> Result<()> {
        let (_, board) = self.board(p).ok_or("missing board")?;
        let side = if player.is_some() { "Enemy" } else { "Summon" };
        let rate = actor.effects.speed(self, int(u, 28));
        if rate <= 0 {
            return Ok(());
        }
        let Some(nearest) = player
            .into_iter()
            .chain(
                allies
                    .values()
                    .filter(|a| {
                        a.hp > 0
                            && (player.is_some()
                                || self
                                    .by_id("unit.obj", a.unit)
                                    .is_some_and(|u| int(u, 6) == 1))
                    })
                    .map(|a| a.tile),
            )
            .min_by_key(|&i| distance(actor.tile, i))
        else {
            return Ok(());
        };
        let gap = distance(actor.tile, nearest);
        if !actor.alert && gap <= int(u, 11).max(0) as usize {
            let (x, y) = (actor.tile % SIDE, actor.tile / SIDE);
            actor.alert = int(u, 11) >= 10
                || match actor.facing {
                    0 => nearest / SIDE <= y,
                    1 => nearest % SIDE >= x,
                    2 => nearest / SIDE >= y,
                    3 => nearest % SIDE <= x,
                    _ => false,
                };
        }
        actor.charge(rate);
        if actor.busy > 0 || !actor.alert {
            return Ok(());
        }
        if let Some(col) = actor.pending.take() {
            let aim = std::mem::take(&mut actor.aim);
            let target = if aim == 0 {
                player
            } else {
                allies
                    .get(&aim)
                    .filter(|a| {
                        a.hp > 0
                            && (player.is_some()
                                || self
                                    .by_id("unit.obj", a.unit)
                                    .is_some_and(|u| int(u, 6) == 1))
                    })
                    .map(|a| a.tile)
            };
            let col = col as usize;
            let s = self
                .named_skill(name(u, col))
                .ok_or("missing enemy skill")?;
            let level = actor.skill_level(p, u, col, s);
            actor.animate(
                if col == 63 {
                    Phase::Attack
                } else {
                    Phase::Skill
                },
                skill_pose(s),
            );
            actor.busy = self.curve(s, 80, 82, level, 1, int(s, 12))?;
            actor
                .cooldowns
                .insert(int(s, 0), self.curve(s, 76, 82, level, 1, int(s, 12))?);
            if let Some(support) = tables::support(s) {
                let source = actor.tile;
                let recipient = if aim == 0 {
                    Some(&mut *actor)
                } else {
                    team.get_mut(&aim)
                };
                if let Some(friend) = recipient
                    .filter(|a| a.hp > 0 && self.area(p, s, level, source, a.tile).is_some())
                {
                    match support {
                        tables::Support::Buff(index) => {
                            self.apply_buff(p, s, level, index, &mut friend.effects)?
                        }
                        tables::Support::Heal => {
                            let row = self
                                .by_id("unit.obj", friend.unit)
                                .ok_or("missing support target")?;
                            let heal = damage_roll(
                                p,
                                self.skill_value(s, level, 38)?,
                                self.skill_value(s, level, 39)?,
                            );
                            friend.hp = friend.hp.saturating_add(heal).min(unit_health(p, row));
                        }
                    }
                }
            } else if let Some(index) = tables::buff(s) {
                self.apply_buff(p, s, level, index, &mut actor.effects)?;
                combat_log(p, "Enemy buff".into());
            } else if let Some(area) =
                target.and_then(|tile| self.area(p, s, level, actor.tile, tile))
            {
                if tables::jump(s) {
                    actor.tile = area.landing(p, actor.tile);
                }
                let leader = self.leader_stats(p)?;
                let leader = leader.unit.as_slice();
                let attack = self.strike(p, u, None, s, level)?;
                let strike = actor.effects.attack(self, attack);
                for (&slot, ally) in allies
                    .iter_mut()
                    .filter(|(_, a)| a.hp > 0 && area.contains(a.tile))
                {
                    let unit = self.by_id("unit.obj", ally.unit).ok_or("missing ally")?;
                    if player.is_none() && int(unit, 6) != 1 {
                        continue;
                    }
                    ally.alert = true;
                    let stats = ally
                        .summon_level
                        .map(|bonus| self.summon_stats(unit, bonus));
                    let unit = stats.as_deref().unwrap_or(unit);
                    let amount = self.damage(p, strike, unit, Some(ally), s)?;
                    let effect = self.inflict(p, s, level, unit, Some(ally), amount)?;
                    let amount = amount.saturating_add(self.elemental_damage(p, unit, &effect));
                    let push = ally.effects.receive(effect);
                    if push > 0 {
                        ally.tile = displace(board, p, actor.tile, ally.tile, push, unit);
                        p.title_state["actors"][slot.to_string()]["tile"] = json!(ally.tile);
                    }
                    ally.hp = ally.hp.saturating_sub(amount).max(0);
                    if ally.hp == 0 {
                        ally.animate(Phase::Defeat, 'd');
                        p.title_state["actors"][slot.to_string()]["hp"] = json!(0);
                    } else if amount > 0 {
                        ally.animate(Phase::Hit, 'c');
                        if actor.hp > 0 {
                            self.actor_counter(p, ally, unit, s, Some((actor, u)))?;
                        }
                    }
                }
                if let Some(player) = player.filter(|&tile| area.contains(tile)) {
                    let amount = self.damage(p, strike, leader, None, s)?;
                    if amount > 0 {
                        animate(p, Phase::Hit, 'c');
                    }
                    let effect = self.inflict(p, s, level, leader, None, amount)?;
                    let amount = amount.saturating_add(self.elemental_damage(p, leader, &effect));
                    set_hp(p, number(p, 100) - amount);
                    let mut effects = Effects::leader(p)?;
                    let push = effects.receive(effect);
                    if push > 0 {
                        let dest = displace(board, p, actor.tile, player, push, leader);
                        p.vm.vars.set((2, 211), (dest % SIDE) as i32);
                        p.vm.vars.set((2, 212), (dest / SIDE) as i32);
                    }
                    p.title_state["battle"]["effects"] = json!(effects);
                    combat_log(p, format!("Enemy attack   HP -{amount}"));
                    self.auto_cure(p, number(p, 220) + 1)?;
                    if number(p, 100) > 0 {
                        self.trigger_charge(p, tables::ChargeTrigger::Guard, number(p, 220) + 1)?;
                        self.counter(p, actor, u, s, player)?;
                    }
                }
            }
            if actor.hp > 0 {
                actor.hp -= actor.effects.poison(self, u, int(u, 24));
            }
            return Ok(());
        }
        if let Some((col, windup, aim)) = self.choose_attack(p, u, actor, player, allies, team)? {
            actor.aim = aim;
            actor.animate(Phase::Windup, 'a');
            actor.pending = Some(col);
            actor.busy = windup;
            actor.facing = facing(
                actor.tile,
                allies
                    .get(&aim)
                    .or_else(|| team.get(&aim))
                    .map_or(player.unwrap_or(actor.tile), |a| a.tile),
            );
            combat_log(p, format!("{side} preparing attack"));
        } else if actor.energy >= int(u, 27) && actor.cooldowns.get(&0).is_none_or(|&cd| cd == 0) {
            let steps = reachable(self, board, p, actor.tile, int(u, 29), step_down(u));
            let scores = self.movement_scores(p, u, actor)?;
            if let Some((i, step)) = tactics::choose_move(p, &steps, &scores, actor.tile, nearest) {
                actor.facing = step.facing;
                actor.animate(Phase::Move, 'b');
                actor.hp -= actor.effects.poison(self, u, int(u, 24));
                actor.tile = i;
                actor.cooldowns.insert(0, int(u, 27));
                combat_log(p, format!("{side} moved to {i}"));
            }
        }
        Ok(())
    }
}
