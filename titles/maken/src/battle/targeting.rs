use super::*;
use tables::Shape;

pub(super) struct Area<'a> {
    board: &'a Board,
    heights: Option<std::ops::RangeInclusive<i32>>,
    center: usize,
    pub facing: i32,
    shape: Shape,
    min: i32,
    max: i32,
}

impl Area<'_> {
    pub fn contains(&self, tile: usize) -> bool {
        if let Some(range) = &self.heights
            && !range.contains(&height_delta(self.board, self.center, tile))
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
        let range = self.min..=self.max;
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
}

#[derive(Default)]
pub(super) struct RangeScores([[i32; 30]; 3]);

impl RangeScores {
    fn add(&mut self, shape: Shape, min: i32, max: i32, radius: i32, weight: i32) {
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

    fn normalize(&mut self) {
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

    pub fn at(&self, source: usize, target: usize) -> i32 {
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

impl Data {
    fn ranges(&self, s: &[Cell], level: i32) -> [i32; 4] {
        let pair = |col| {
            self.curve_between(
                [int(s, col), int(s, col + 2)],
                name(s, if col <= 59 { 62 } else { 75 }),
                level,
                1,
                int(s, 12),
            )
        };
        [pair(58), pair(59), pair(71), pair(72)]
    }

    pub(super) fn movement_scores(
        &self,
        p: &Progress,
        u: &[Cell],
        actor: &Actor,
    ) -> Result<RangeScores> {
        let mut scores = RangeScores::default();
        let threshold = int(self.ai_rules()?, 7);
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)) else {
                continue;
            };
            let Some(shape) = tables::shape(s) else {
                continue;
            };
            if tables::attack_hits(s).is_none() {
                continue;
            }
            let level = actor.skill_level(p, u, col, s);
            let [min, max, _, radius] = self.ranges(s, level);
            let ready = actor.energy >= self.curve(s, 76, 82, level, 1, int(s, 12))?
                && actor.cooldowns.get(&int(s, 0)).is_none_or(|&cd| cd <= 0);
            let weight = if ready || int(u, 14) < threshold {
                16
            } else {
                1
            };
            scores.add(shape, min, max, radius, weight);
        }
        scores.normalize();
        Ok(scores)
    }

    pub(super) fn area<'a>(
        &'a self,
        p: &Progress,
        s: &[Cell],
        level: i32,
        source: usize,
        target: usize,
    ) -> Option<Area<'a>> {
        if source >= COUNT || target >= COUNT {
            return None;
        }
        let (_, board) = self.board(p)?;
        let limit = |i| {
            self.curve_between(
                [int(s, i), int(s, i + 2)],
                name(s, 67),
                level,
                1,
                int(s, 12),
            )
        };
        let heights = limit(63)..=limit(64);
        let shape = tables::shape(s)?;

        let [min, max, inner, outer] = self.ranges(s, level);
        let center = if min == 0 && max == 0 {
            source
        } else if (min..=max).contains(&(distance(source, target) as i32)) {
            target
        } else {
            return None;
        };
        if !heights.contains(&height_delta(board, source, center)) {
            return None;
        }
        let area = Area {
            board,
            heights: tables::area_height(s).then_some(heights),
            shape,
            center,
            facing: facing(source, target),
            min: inner,
            max: outer,
        };
        area.contains(target).then_some(area)
    }
}

impl Area<'_> {
    pub(super) fn landing(&self, p: &Progress, source: usize) -> usize {
        let end = if matches!(self.shape, Shape::Line(_)) {
            // Extend only the facing coordinate. Wide lines land on the
            // center axis even when the cast itself was aimed diagonally.
            (0..COUNT)
                .filter(|&t| self.contains(t))
                .fold(self.center, |end, tile| match self.facing {
                    0 => end.min(tile / SIDE * SIDE + self.center % SIDE),
                    1 => end.max(self.center / SIDE * SIDE + tile % SIDE),
                    2 => end.max(tile / SIDE * SIDE + self.center % SIDE),
                    _ => end.min(self.center / SIDE * SIDE + tile % SIDE),
                })
        } else {
            self.center
        };
        trace_landing(source, end, |tile| {
            let point = &self.board.map.points[tile];
            passable(p, point)
                && point.goal == 0
                && position(p) != Some(tile)
                && !p.title_state["actors"]
                    .as_object()
                    .is_some_and(|a| a.values().any(|v| v["hp"] != 0 && v["tile"] == tile))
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
pub(super) fn height_delta(board: &Board, from: usize, to: usize) -> i32 {
    i32::from(board.map.points[to].height) - i32::from(board.map.points[from].height)
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(scores.at(112, 116), 100);
        assert_eq!(scores.at(112, 113), 97);
        assert_eq!(scores.at(112, 128), 198);
        assert_eq!(scores.at(112, 129), 99);
    }
}
