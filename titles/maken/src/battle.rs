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
use std::collections::VecDeque;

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

fn reachable(board: &Board, p: &Progress, start: usize, speed: i32) -> [Option<Step>; COUNT] {
    let mut steps = [None; COUNT];
    let mut occupied = [false; COUNT];
    for actor in p.title_state["actors"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.values())
    {
        if let Some(tile) = actor["tile"].as_u64().filter(|&i| i < COUNT as u64) {
            occupied[tile as usize] = true;
        }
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
            if !passable(p, pt) || pt.height.abs_diff(board.map.points[i].height) > 2 {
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
        reachable(board, p, start, speed)
    }

    pub(super) fn select_tile(&self, p: &mut Progress, pos: [i32; 2]) -> Result<bool> {
        let (_, board) = self.board(p).ok_or("missing board")?;
        let hit = board.hit(pos);
        if let Some(i) = hit
            && p.transient["tile"].as_u64() == Some(i as u64)
            && let Some(step) = self.movement(board, p)[i]
        {
            p.vm.vars.set((2, 211), (i % SIDE) as i32);
            p.vm.vars.set((2, 212), (i / SIDE) as i32);
            p.vm.vars.set((2, 213), step.facing);
            p.transient = json!(null);
            let pt = board.map.points[i];
            return self.finish_move(p, pt.goal, pt.triggers.map_or(0, |t| t.movement_event));
        } else {
            p.transient["tile"] = json!(hit);
        }
        Ok(false)
    }

    fn player_layers(&self, p: &Progress) -> Vec<MediaId> {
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
                if let Some(sprite) = [facing, 0]
                    .into_iter()
                    .find_map(|d| self.media.sprite(&format!("{kind}{no:03}{letter}{d}a")))
                {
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
        let unit = self.player_layers(p);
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
        for data in p.title_state["actors"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
        {
            let actor: Actor = serde_json::from_value(data.clone()).ok()?;
            let i = actor.tile;
            let pt = board.map.points.get(i)?;
            let depth = ((i % SIDE + i / SIDE) * SIDE + i % SIDE) * 10;
            if let Some(image) = self.actor_sprite(&actor) {
                sprites.push((
                    depth + unit_offset(actor.unit),
                    json!({"pos":project(i,pt.height),"layers":[image],"animated":true}),
                ));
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
                    sprites.push((depth + unit_offset(1), json!({"pos":project(i,pt.height),"layers":unit,"animated":true})));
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
            "player":player,"sprites":sprites,
            "actors":p.title_state["actors"],
            "highlight":self.media.sprite("btl_j00"),
            "tiles":tiles,"selected":selected,"target":self.media.sprite("b_target"),
            "rooms":rooms,"room":[flow::number(p,203),flow::number(p,204)],
            "walls":(0..4).map(|i|self.media.sprite(&format!("mmw000{i}"))).collect::<Vec<_>>(),
            "floor":self.media.sprite("mmf0000"),"marker":self.media.sprite("mmi0000"),
        }))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde")]
struct Actor {
    pub unit: i32,
    pub tile: usize,
    pub facing: i32,
    pub hp: i32,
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
                        if count == 0 {
                            p.title_state["deferred_units"][slot.to_string()] = json!(true);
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
        for (slot, unit) in CampaignState::read(&p.title_state)?.units {
            let key = slot.to_string();
            let pos = &p.title_state["unit_positions"][&key];
            if slot == 0
                || actors.contains_key(&slot)
                || pos.is_null()
                || p.title_state["deferred_units"][&key] == true
            {
                continue;
            }
            let [x, y, marker]: [i32; 3] = serde_json::from_value(pos.clone())?;
            if (x, y) != room {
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
            let row = self.by_id("unit.obj", unit).ok_or("missing room unit")?;
            let mut hp = int(row, 24);
            if int(row, 6) == 1 {
                let scale = 100i64 + i64::from(number(p, 500));
                hp = (i64::from(hp) * scale / 100).clamp(1, 999999) as i32;
            }
            if let Some(tile) = tiles
                .into_iter()
                .map(|v| v as usize)
                .find(|&i| Some(i) != position(p) && !actors.values().any(|a: &Actor| a.tile == i))
            {
                actors.insert(
                    slot,
                    Actor {
                        unit,
                        tile,
                        facing: p.vm.rng.aoi_random_signed(0, 3),
                        hp: hp.max(1),
                    },
                );
            }
        }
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
                1 => counts[0] += 1,
                2 | 4 => counts[1] += 1,
                3 | 5 => counts[2] += 1,
                _ => (),
            }
        }
        for (k, n) in counts.into_iter().enumerate() {
            p.vm.vars.set((2, 270 + k as u16), n);
        }
        Ok(())
    }

    pub(super) fn initialize_leader(&self, p: &mut Progress) -> Result<()> {
        let leader = self.by_id("unit.obj", 1).ok_or("missing party leader")?;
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

    fn actor_sprite(&self, actor: &Actor) -> Option<MediaId> {
        let unit = self.by_id("unit.obj", actor.unit)?;
        let id = int(unit, 3);
        let variant = name(unit, 4);
        [actor.facing, 0]
            .into_iter()
            .find_map(|face| self.media.sprite(&format!("u{id:03}{variant}{face}a")))
    }
}
