use super::*;
pub(super) use aoi_maken_domain::RangeScores;
use aoi_maken_domain::{Area, Skill};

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

    pub(super) fn area(
        &self,
        p: &Progress,
        s: &[Cell],
        level: i32,
        source: usize,
        target: usize,
    ) -> Option<Area> {
        let source = Tile::new(source)?;
        let target = Tile::new(target)?;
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

        board.snapshot(self, p).area(
            source,
            target,
            Skill {
                shape,
                cast: min..=max,
                radius: inner..=outer,
                heights,
                area_height: tables::area_height(s),
            },
        )
    }
}
