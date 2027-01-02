use super::*;
use tables::Passive;

pub(super) struct Stats {
    pub unit: Vec<Cell>,
    pub recovery: [i32; 3],
    pub travel: [i32; 3],
    pub drops: [i32; 4],
    pub fatigue: [i32; 2],
    pub curse: [i32; 2],
    pub curse_limit: i32,
}

impl Stats {
    fn new(unit: &[Cell]) -> Self {
        Self {
            unit: unit
                .iter()
                .map(|cell| match cell {
                    Cell::Int(n) => Cell::Int(*n),
                    Cell::Text(s) => Cell::Text(s.clone()),
                })
                .collect(),
            recovery: [0; 3],
            travel: [0; 3],
            drops: [0; 4],
            fatigue: [0; 2],
            curse: [0; 2],
            curse_limit: 0,
        }
    }

    fn apply(&mut self, data: &Data, s: &[Cell], level: i32, rate: i32) {
        let Some(kind) = tables::passive(s) else {
            return;
        };
        let [a, b, c, d] = std::array::from_fn(|i| {
            percent(
                data.curve_between(
                    [int(s, 85 + i), int(s, 89 + i)],
                    name(s, 93),
                    level,
                    1,
                    int(s, 12),
                ),
                rate,
            )
        });
        let mut add = |col: usize, n: i32| {
            if let Some(Cell::Int(value)) = self.unit.get_mut(col) {
                *value = value.saturating_add(n);
            }
        };
        match kind {
            Passive::Health => add(24, a),
            Passive::Attack | Passive::AttackDefense => {
                add(25, a);
                add(26, b);
                if matches!(kind, Passive::AttackDefense) {
                    for i in 0..8 {
                        add(34 + i, c);
                        add(42 + i, d);
                    }
                }
            }
            Passive::Defense(i) => {
                add(34 + i, a);
                add(42 + i, b);
            }
            Passive::Accuracy => {
                add(30, a);
                add(32, b);
            }
            Passive::Dodge => add(31, a),
            Passive::Speed => {
                add(28, a);
                add(27, b);
            }
            Passive::Resistance => {
                for i in 0..10 {
                    add(50 + i, if i == 7 { b } else { a });
                }
            }
            Passive::Fatigue | Passive::Curse => {
                let values = if matches!(kind, Passive::Fatigue) {
                    &mut self.fatigue
                } else {
                    &mut self.curse
                };
                values[0] = values[0].saturating_add(a);
                values[1] = values[1].saturating_add(b);
            }
            Passive::CurseLimit => self.curse_limit = self.curse_limit.saturating_add(a),
            Passive::Mastery => {
                self.drops[0] = self.drops[0].saturating_add(c);
                self.drops[1] = self.drops[1].saturating_add(d);
            }
            Passive::Drops => {
                for (n, extra) in self.drops.iter_mut().zip([a, b, c, d]) {
                    *n = n.saturating_add(extra);
                }
            }
            Passive::Recovery | Passive::Travel => {
                let values = if matches!(kind, Passive::Travel) {
                    &mut self.travel
                } else {
                    &mut self.recovery
                };
                for (n, extra) in values.iter_mut().zip([a, b, c]) {
                    *n = n.saturating_add(extra);
                }
            }
        }
    }
}

pub(super) fn refresh_ratio(p: &mut Progress, key: u16) {
    let limit = number(p, key + 1);
    let ratio = if limit > 0 {
        (i64::from(number(p, key)) * 100 / i64::from(limit)) as i32
    } else {
        0
    };
    p.vm.vars.set((2, key + 2), ratio);
}

impl Data {
    pub(super) fn resource_limits(&self, p: &mut Progress, stats: &Stats) {
        let sample = |curve, key| {
            self.by_id("numdata.obj", curve)
                .map_or(0, |r| campaign::sample(r, number(p, key)))
        };
        let fatigue = self
            .parameter(210, 9)
            .saturating_add(sample(235, 112))
            .saturating_add(sample(275, 116));
        let curse = self
            .parameter(210, 10)
            .saturating_add(sample(236, 112))
            .saturating_add(sample(276, 116))
            .saturating_add(stats.curse_limit);
        // Recovery and ratios use normal capacity. Only the accumulated
        // amounts use player_limit, so overflow can exceed 100%.
        p.vm.vars
            .set((2, 107), fatigue.min(self.parameter(100, 5)).max(0));
        p.vm.vars
            .set((2, 104), curse.min(self.parameter(100, 6)).max(0));
        refresh_ratio(p, 103);
        refresh_ratio(p, 106);
    }

    pub(super) fn spend_resources(&self, p: &mut Progress, s: &[Cell], level: i32) -> Result<()> {
        let stats = self.leader_stats(p)?;
        for (col, counter, limit, resist, spread) in [
            (34, 106, 5, stats.fatigue, 115),
            (32, 103, 6, stats.curse, 116),
        ] {
            let mut cost = self.curve(s, col, 36, level, 1, int(s, 12))?;
            if cost == 0 {
                continue;
            }
            if counter == 106 {
                cost = cost.saturating_add(self.stat(p, 113, 105)?);
            }
            cost = percent(cost, 100 - resist[0]);
            let variation = self.parameter(spread, 10).saturating_sub(resist[1]);
            if variation > 0 {
                cost = percent(cost, 100 + p.vm.rng.aoi_random_signed(0, variation));
            }
            if counter == 106 {
                cost = cost.max(1);
            }
            let value = number(p, counter)
                .saturating_add(cost)
                .clamp(0, self.player_limit(limit));
            p.vm.vars.set((2, counter), value);
            refresh_ratio(p, counter);
        }
        Ok(())
    }

    pub(super) fn leader_stats(&self, p: &Progress) -> Result<Stats> {
        let mut stats = Stats::new(self.by_id("unit.obj", 1).ok_or("missing leader")?);
        let campaign = CampaignState::read(&p.title_state)?;
        if let Some(w) = campaign
            .equipped
            .and_then(|id| self.by_id("weapon.obj", id))
        {
            for (&id, g) in &campaign.skills {
                if g.owned
                    && let Some(s) = self.by_id("skill.obj", id)
                    && (int(s, 83) == 0
                        || campaign
                            .abilities
                            .iter()
                            .any(|a| matches!(a,Slot::Skill(k) if *k==id)))
                    && let Some(rate) = tables::weapon_rate(s, w)
                {
                    stats.apply(self, s, g.level, rate);
                }
            }
        }
        Ok(stats)
    }

    pub(super) fn summon_stats(&self, unit: &[Cell], bonus: i32) -> Vec<Cell> {
        let mut stats = Stats::new(unit);
        for col in [63, 66, 69, 72] {
            if let Some(s) = self.named_skill(name(unit, col)) {
                let level = int(unit, col + 1)
                    .saturating_add(bonus)
                    .clamp(1, int(s, 12).max(1));
                stats.apply(self, s, level, 100);
            }
        }
        stats.unit
    }
}
