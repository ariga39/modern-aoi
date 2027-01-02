#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
use alloc::{collections::VecDeque, vec::Vec};
use core::ops::RangeInclusive;

pub const SIDE: usize = 15;
pub const COUNT: usize = SIDE * SIDE;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Tile(usize);
impl Tile {
    pub fn new(i: usize) -> Option<Self> {
        (i < COUNT).then_some(Self(i))
    }
}

#[derive(Clone, Copy, Default)]
pub struct Terrain {
    pub used: bool,
    pub permitted: bool,
    pub height: i16,
    pub goal: i32,
    pub movement_event: bool,
    pub ally: i32,
    pub enemy: i32,
}

impl Terrain {
    fn passable(self) -> bool {
        self.used && self.permitted
    }
}

#[derive(Clone, Copy, Default)]
struct Occupancy {
    actor: bool,
    blocks_walk: bool,
}

pub struct Snapshot {
    terrain: [Terrain; COUNT],
    player: Option<Tile>,
    occupied: [Occupancy; COUNT],
}

pub struct Displacement {
    pub tile: usize,
    pub collision: Option<usize>,
}

impl Snapshot {
    pub fn new(terrain: [Terrain; COUNT], player: Option<Tile>) -> Self {
        Self {
            terrain,
            player,
            occupied: [Occupancy::default(); COUNT],
        }
    }

    pub fn add_actor(&mut self, Tile(i): Tile, kind: i32) {
        self.occupied[i].actor = true;
        self.occupied[i].blocks_walk |= !matches!(kind, 4 | 5);
    }

    fn occupied(&self, i: usize) -> bool {
        self.player == Some(Tile(i)) || self.occupied[i].actor
    }

    fn height_delta(&self, from: usize, to: usize) -> i32 {
        i32::from(self.terrain[to].height) - i32::from(self.terrain[from].height)
    }

    pub fn walls(&self) -> i32 {
        let mut walls = 15;
        for pt in &self.terrain {
            if pt.used && (1..=4).contains(&pt.goal) {
                walls &= !(1 << (pt.goal - 1));
            }
        }

        walls
    }
    // Shuffle all matching markers before checking occupancy or consuming a slot.
    pub fn spawn_available(&self, tile: Tile) -> bool {
        !self.occupied(tile.0)
    }
    pub fn spawns(&self, marker: i32) -> Vec<u32> {
        self.terrain
            .iter()
            .enumerate()
            .filter(|(_, pt)| pt.passable() && pt.enemy > 0 && (marker <= 0 || pt.enemy == marker))
            .map(|(i, _)| i as u32)
            .collect()
    }

    pub fn entrance(&self, direction: i32) -> Option<usize> {
        let marker = if direction >= 4 {
            1
        } else {
            direction.checked_add(1)?
        };
        self.terrain
            .iter()
            .position(|pt| pt.ally == marker && pt.passable())
    }

    pub fn reachable(&self, Tile(start): Tile, speed: i32, descent: i32) -> [Option<Step>; COUNT] {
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
                if !valid
                    || next == start
                    || self.player == Some(Tile(next))
                    || self.occupied[next].blocks_walk
                    || steps[next].is_some()
                {
                    continue;
                }
                let pt = &self.terrain[next];
                if !pt.passable() || !(-descent..=1).contains(&self.height_delta(i, next)) {
                    continue;
                }
                steps[next] = Some(Step {
                    cost: cost + 1,
                    facing: direction,
                });
                if pt.goal == 0 && !pt.movement_event {
                    queue.push_back((next, cost + 1));
                }
            }
        }
        steps
    }

    pub fn displace(
        &self,
        Tile(source): Tile,
        Tile(mut tile): Tile,
        steps: i32,
        descent: i32,
    ) -> Displacement {
        if self.height_delta(source, tile) > 0 {
            return Displacement {
                tile,
                collision: None,
            };
        }
        let delta = [-(SIDE as i32), 1, SIDE as i32, -1][facing(Tile(source), Tile(tile)) as usize];
        for _ in 0..steps {
            let next = (tile as i32 + delta) as usize;
            if next >= COUNT || distance(Tile(tile), Tile(next)) != 1 {
                break;
            }
            let pt = self.terrain[next];
            if source == tile
                || !pt.passable()
                || !(-descent..=0).contains(&self.height_delta(tile, next))
                || self.occupied(next)
                || pt.goal != 0
            {
                return Displacement {
                    tile,
                    collision: Some(next),
                };
            }
            tile = next;
        }
        Displacement {
            tile,
            collision: None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Step {
    pub cost: i32,
    pub facing: i32,
}

pub fn step_down(width: i32, depth: i32) -> i32 {
    if width.max(depth) >= 2 { 1 } else { 2 }
}

pub fn alerts(source: Tile, target: Tile, direction: i32, sight: i32) -> bool {
    if distance(source, target) > sight.max(0) as usize {
        return false;
    }
    let (x, y) = (source.0 % SIDE, source.0 / SIDE);
    sight >= 10
        || match direction {
            0 => target.0 / SIDE <= y,
            1 => target.0 % SIDE >= x,
            2 => target.0 / SIDE >= y,
            3 => target.0 % SIDE <= x,
            _ => false,
        }
}

pub fn distance(Tile(a): Tile, Tile(b): Tile) -> usize {
    (a % SIDE).abs_diff(b % SIDE) + (a / SIDE).abs_diff(b / SIDE)
}

pub fn facing(Tile(from): Tile, Tile(to): Tile) -> i32 {
    if (from / SIDE).abs_diff(to / SIDE) >= (from % SIDE).abs_diff(to % SIDE) {
        if from < to { 2 } else { 0 }
    } else if from % SIDE < to % SIDE {
        1
    } else {
        3
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Shape {
    Single,
    Diamond,
    Square,
    Cross,
    Diagonal,
    Eight,
    Fan,
    Five,
    Line(i32),
}

pub struct Skill {
    pub shape: Shape,
    pub cast: RangeInclusive<i32>,
    pub radius: RangeInclusive<i32>,
    pub heights: RangeInclusive<i32>,
    pub area_height: bool,
}

impl Snapshot {
    pub fn area(self, Tile(source): Tile, Tile(target): Tile, skill: Skill) -> Option<Area> {
        let Skill {
            shape,
            cast,
            radius,
            heights,
            area_height,
        } = skill;
        let center = if cast == (0..=0) {
            source
        } else if cast.contains(&(distance(Tile(source), Tile(target)) as i32)) {
            target
        } else {
            return None;
        };
        if !heights.contains(&self.height_delta(source, center)) {
            return None;
        }
        let area = Area {
            board: self,
            source,
            target,
            heights: area_height.then_some(heights),
            shape,
            center,
            facing: facing(Tile(source), Tile(target)),
            radius,
        };
        area.contains(Tile(target)).then_some(area)
    }
}

pub struct Area {
    board: Snapshot,
    source: usize,
    target: usize,
    heights: Option<RangeInclusive<i32>>,
    center: usize,
    pub facing: i32,
    shape: Shape,
    radius: RangeInclusive<i32>,
}

impl Area {
    pub fn contains(&self, Tile(tile): Tile) -> bool {
        if let Some(range) = &self.heights
            && !range.contains(&self.board.height_delta(self.center, tile))
        {
            return false;
        }
        let dx = (tile % SIDE) as i32 - (self.center % SIDE) as i32;
        let dy = (tile / SIDE) as i32 - (self.center / SIDE) as i32;
        let (along, side) = match self.facing {
            0 => (-dy, dx),
            1 => (dx, dy),
            2 => (dy, dx),
            _ => (-dx, dy),
        };
        let side = side.abs();
        let radius = dx.abs().max(dy.abs());
        let range = &self.radius;
        match self.shape {
            Shape::Single => tile == self.center,
            Shape::Diamond => range.contains(&(dx.abs() + dy.abs())),
            Shape::Square => range.contains(&radius),
            Shape::Cross => (dx == 0 || dy == 0) && range.contains(&radius),
            Shape::Diagonal => dx.abs() == dy.abs() && range.contains(&radius),
            Shape::Eight => (dx == 0 || dy == 0 || dx.abs() == dy.abs()) && range.contains(&radius),
            Shape::Fan | Shape::Five => {
                ((along >= 0 && (side == 0 || side == along))
                    || (self.shape == Shape::Five && along == 0))
                    && range.contains(&radius)
            }
            Shape::Line(width) => side <= width && range.contains(&along),
        }
    }

    pub fn summon_tiles(&self) -> Vec<usize> {
        let free = |i: usize| {
            let pt = self.board.terrain[i];
            pt.passable() && pt.goal == 0 && i != self.source && !self.board.occupied[i].actor
        };
        if !free(self.target) {
            return Vec::new();
        }
        (0..COUNT)
            .filter(|&i| self.contains(Tile(i)) && free(i))
            .collect()
    }

    pub fn landing(&self) -> usize {
        let end = if matches!(self.shape, Shape::Line(_)) {
            // Extend only the facing coordinate. Wide lines land on the
            // center axis even when the cast itself was aimed diagonally.
            (0..COUNT)
                .filter(|&t| self.contains(Tile(t)))
                .fold(self.center, |end, tile| match self.facing {
                    0 => end.min(tile / SIDE * SIDE + self.center % SIDE),
                    1 => end.max(self.center / SIDE * SIDE + tile % SIDE),
                    2 => end.max(tile / SIDE * SIDE + self.center % SIDE),
                    _ => end.min(self.center / SIDE * SIDE + tile % SIDE),
                })
        } else {
            self.center
        };

        trace_landing(self.source, end, |tile| {
            let pt = self.board.terrain[tile];
            pt.passable() && pt.goal == 0 && !self.board.occupied(tile)
        })
    }
}

// Trace from the intended endpoint back toward the attacker, keeping ties
// on the major axis. Intermediate obstacles do not block a jump.
fn trace_landing(source: usize, end: usize, free: impl Fn(usize) -> bool) -> usize {
    let xy = |t: usize| [(t % SIDE) as i32, (t / SIDE) as i32];
    let mut pos = xy(end);
    let start = xy(source);
    let delta = [start[0] - pos[0], start[1] - pos[1]];
    let major = usize::from(delta[1].abs() > delta[0].abs());
    let minor = 1 - major;
    let mut error = 0;
    while pos != start {
        let tile = pos[1] as usize * SIDE + pos[0] as usize;
        if free(tile) {
            return tile;
        }
        pos[major] += delta[major].signum();
        error += 2 * delta[minor].abs();
        if error > delta[major].abs() {
            pos[minor] += delta[minor].signum();
            error -= 2 * delta[major].abs();
        }
    }
    source
}

#[derive(Default)]
pub struct RangeScores([[i32; 30]; 3]);

impl RangeScores {
    pub fn add(&mut self, shape: Shape, min: i32, max: i32, radius: i32, weight: i32) {
        let (channels, lo, hi) = match shape {
            Shape::Single => (1, min, max),
            Shape::Diamond => (1, min, max + radius),
            Shape::Cross | Shape::Line(0 | 1) => (2, min + radius, max + radius),
            Shape::Diagonal => (4, min + radius, max + radius),
            _ => (6, min + radius, max + radius),
        };
        if hi <= 0 {
            return;
        }
        let hi = hi.min(29) as usize;
        for (index, channel) in self.0.iter_mut().enumerate() {
            if channels & (1 << index) == 0 {
                continue;
            }
            for score in channel.iter_mut().take(hi + 1).skip(lo.max(0) as usize) {
                *score += weight;
            }
            channel[hi] += weight;
        }
    }

    pub fn normalize(&mut self) {
        for channel in &mut self.0 {
            let peak = *channel.iter().max().unwrap();
            if peak == 0 {
                continue;
            }
            let raw = *channel;
            for (i, value) in channel.iter_mut().enumerate() {
                *value = raw
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| **v == peak)
                    .map(|(j, _)| 100 - i.abs_diff(j) as i32)
                    .max()
                    .unwrap();
            }
        }
    }

    pub fn choose_move(
        &self,
        steps: &[Option<Step>; COUNT],
        deck: &[u32],
        source: Tile,
        target: Tile,
    ) -> Option<(usize, Step)> {
        let current = self.at(source, target);
        deck.iter()
            .filter_map(|&i| {
                let tile = Tile::new(i as usize)?;
                let step = steps[tile.0]?;
                let score = self.at(tile, target);
                let gap = distance(tile, target);
                (score > current || (current == 0 && gap < distance(source, target))).then_some((
                    (core::cmp::Reverse(score), gap, step.cost),
                    tile.0,
                    step,
                ))
            })
            .min_by_key(|v| v.0)
            .map(|(_, i, step)| (i, step))
    }

    fn at(&self, Tile(source): Tile, Tile(target): Tile) -> i32 {
        let x = (source % SIDE).abs_diff(target % SIDE);
        let y = (source / SIDE).abs_diff(target / SIDE);
        let d = x + y;
        self.0[0][d]
            + if x == 0 || y == 0 {
                self.0[1][d]
            } else if x == y {
                self.0[2][d]
            } else {
                0
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Snapshot {
        Snapshot::new(
            [Terrain {
                used: true,
                permitted: true,
                ..Default::default()
            }; COUNT],
            Some(Tile(112)),
        )
    }

    fn skill(shape: Shape) -> Skill {
        Skill {
            shape,
            cast: 1..=4,
            radius: 0..=1,
            heights: -1..=1,
            area_height: true,
        }
    }

    #[test]
    fn markers_require_both_usage_and_permission() {
        let mut b = flat();
        for pt in &mut b.terrain[1..=3] {
            pt.ally = 1;
            pt.enemy = 4;
        }
        b.terrain[1].used = false;
        b.terrain[2].permitted = false;
        b.add_actor(Tile(3), 1);
        assert_eq!(b.entrance(4), Some(3));
        assert_eq!(b.spawns(4), [3]);
        assert!(!b.spawn_available(Tile(3)));
        assert!(Tile::new(COUNT).is_none());
    }

    #[test]
    fn walking_stops_at_events_and_goals_but_ignores_traps() {
        let mut b = flat();
        b.terrain[113].movement_event = true;
        b.terrain[111].goal = 1;
        b.add_actor(Tile(127), 5);
        let steps = b.reachable(Tile(112), 2, 1);
        for i in [111, 113, 127, 142] {
            assert!(steps[i].is_some());
        }
        for i in [110, 114] {
            assert!(steps[i].is_none());
        }
        assert_eq!(b.displace(Tile(97), Tile(112), 2, 1).collision, Some(127));
    }

    #[test]
    fn displacement_checks_every_drop_and_stops_at_the_edge() {
        let mut b = flat();
        b.terrain[114].height = -1;
        b.terrain[115].height = -3;
        let hit = b.displace(Tile(112), Tile(113), 3, 1);
        assert_eq!((hit.tile, hit.collision), (114, Some(115)));
        assert_eq!(b.displace(Tile(112), Tile(113), 3, 2).tile, 115);
        let edge = b.displace(Tile(118), Tile(119), 2, 2);
        assert_eq!((edge.tile, edge.collision), (119, None));
    }

    #[test]
    fn summon_requires_requested_tile_and_excludes_caster_and_actors() {
        let cast = |b: Snapshot| {
            b.area(Tile(112), Tile(113), skill(Shape::Diamond))
                .unwrap()
                .summon_tiles()
        };
        let mut b = flat();
        b.add_actor(Tile(113), 4);
        assert!(cast(b).is_empty());
        let mut b = flat();
        b.add_actor(Tile(114), 4);
        b.terrain[98].goal = 1;
        assert_eq!(cast(b), [113, 128]);
    }

    #[test]
    fn wide_line_extends_on_axis_even_if_only_a_side_tile_is_in_height_range() {
        let cast = |width| {
            let mut b = flat();
            b.terrain[143].height = 2;
            b.add_actor(Tile(128), 1);
            b.area(Tile(112), Tile(128), skill(Shape::Line(width)))
                .unwrap()
        };
        assert!(!cast(0).contains(Tile(142)));
        assert_eq!(cast(0).landing(), 112);
        assert!(cast(1).contains(Tile(142)));
        assert_eq!(cast(1).landing(), 143);
    }

    #[test]
    fn jump_traces_both_axes_and_stays_if_blocked() {
        assert_eq!(trace_landing(112, 145, |i| i != 145), 129);
        assert_eq!(trace_landing(112, 159, |i| i != 159), 143);
        assert_eq!(trace_landing(112, 115, |_| false), 112);
        assert_eq!(trace_landing(112, 115, |i| i == 115), 115);
    }

    #[test]
    fn range_peaks_prefer_ready_attacks_and_distinguish_diagonals() {
        let mut scores = RangeScores::default();
        scores.add(Shape::Single, 1, 1, 0, 1);
        scores.add(Shape::Single, 2, 4, 0, 16);
        scores.add(Shape::Diagonal, 0, 0, 2, 16);
        scores.normalize();
        assert_eq!(scores.at(Tile(112), Tile(116)), 100);
        assert_eq!(scores.at(Tile(112), Tile(113)), 97);
        assert_eq!(scores.at(Tile(112), Tile(128)), 198);
        assert_eq!(scores.at(Tile(112), Tile(129)), 99);
    }
}
