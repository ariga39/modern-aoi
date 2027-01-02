use super::{
    battle_map::{Board, map_id, project},
    campaign::int,
    *,
};
use aoi_assets::battle_map::{COUNT, Point, SIDE};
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
            if !valid || next == start || steps[next].is_some() {
                continue;
            }
            let pt = &board.map.points[next];
            if pt.goal != 0
                || pt.triggers.is_some_and(|t| t.movement_event != 0)
                || !passable(p, pt)
                || pt.height.abs_diff(board.map.points[i].height) > 2
            {
                continue;
            }
            steps[next] = Some(Step {
                cost: cost + 1,
                facing: direction,
            });
            queue.push_back((next, cost + 1));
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

    pub(super) fn select_tile(&self, p: &mut Progress, pos: [i32; 2]) -> Result<()> {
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
        } else {
            p.transient["tile"] = json!(hit);
        }
        Ok(())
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
        let unit_offset = if self
            .by_id("unit.obj", 1)
            .is_some_and(|u| matches!(int(u, 6), 4 | 5))
        {
            7
        } else {
            1006
        };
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
                    sprites.push((depth + unit_offset, json!({"pos":project(i,pt.height),"layers":unit,"animated":true})));
                }
                Some(json!({
                    "index":i, "pos":project(i,pt.height), "cost":movement[i].map(|step|step.cost),
                }))
            })
            .collect();
        sprites.sort_by_key(|item| item.0);
        let sprites: Vec<_> = sprites.into_iter().map(|(_, value)| value).collect();
        let mut rooms = Vec::new();
        let layout = format!("dn_{:04}.obj", flow::number(p, 201));
        for row in self.tables.get(&layout)?.rows() {
            let y = int(row, 0);
            if (0..16).contains(&y) {
                for x in 0..16 {
                    if int(row, 2 + x) >= 0 {
                        rooms.push([x as i32, y]);
                    }
                }
            }
        }
        Some(json!({
            "id":id,"raster":board.raster,"background":board.background,
            "player":player,"sprites":sprites,
            "highlight":self.media.sprite("btl_j00"),
            "tiles":tiles,"selected":selected,"target":self.media.sprite("b_target"),
            "rooms":rooms,"room":[flow::number(p,203),flow::number(p,204)],
            "floor":self.media.sprite("mmf0000"),"marker":self.media.sprite("mmi0000"),
        }))
    }
}
