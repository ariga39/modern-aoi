use super::*;
use tables::Shape;

pub(super) struct Area {
    center: usize,
    pub facing: i32,
    shape: Shape,
    min: i32,
    max: i32,
}

impl Area {
    pub fn contains(&self, tile: usize) -> bool {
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
            let level = enemy_level(p, u, col, s);
            let [min, max, _, radius] = self.ranges(s, level);
            let ready = actor.energy >= self.curve(s, 76, 82, level, 1, int(s, 12))?
                && actor.cooldowns.get(&int(s, 0)).is_none_or(|&cd| cd <= 0);
            let weight = if ready && int(u, 14) >= threshold {
                16
            } else {
                1
            };
            scores.add(shape, min, max, radius, weight);
        }
        scores.normalize();
        Ok(scores)
    }

    pub(super) fn area(
        &self,
        s: &[Cell],
        level: i32,
        source: usize,
        target: usize,
    ) -> Option<Area> {
        let shape = tables::shape(s)?;

        let [min, max, inner, outer] = self.ranges(s, level);
        let center = if min == 0 && max == 0 {
            source
        } else if (min..=max).contains(&(distance(source, target) as i32)) {
            target
        } else {
            return None;
        };
        let area = Area {
            shape,
            center,
            facing: facing(source, target),
            min: inner,
            max: outer,
        };
        area.contains(target).then_some(area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
