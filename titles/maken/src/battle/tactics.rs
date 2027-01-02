use super::*;

#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "aoi_core::adapter::serde", transparent)]
pub(super) struct Effects(BTreeMap<usize, i32>);

impl Effects {
    pub fn leader(p: &Progress) -> Result<Self> {
        let value = &p.title_state["battle"]["effects"];
        if value.is_null() {
            return Ok(Self::default());
        }
        Ok(serde_json::from_value(value.clone())?)
    }

    pub fn apply(&mut self, effect: Option<(usize, i32)>) {
        if let Some((index, time)) = effect {
            let left = self.0.entry(index).or_default();
            *left = (*left).max(time);
        }
    }

    pub fn cure(&mut self) {
        self.0.retain(|&index, _| index >= 10);
    }

    pub fn receive(&mut self, effects: Self) -> i32 {
        let mut push = 0;
        for (index, time) in effects.0 {
            if index == 7 {
                push = time;
            } else {
                self.apply(Some((index, time)));
            }
        }
        push
    }

    pub fn attack(&mut self, data: &Data, strike: Strike) -> Strike {
        let result = self.modify(data, strike);
        self.0.remove(&14);
        result
    }

    pub fn active(&self, index: usize) -> bool {
        self.0.contains_key(&index)
    }

    pub fn tick(&mut self) {
        self.0.retain(|&index, left| {
            if !matches!(index, 0 | 14) && *left != i32::MAX {
                *left = left.saturating_sub(1);
            }
            *left > 0
        });
    }

    pub(super) fn protection(&self, data: &Data, col: usize) -> i32 {
        [2, 5, 12, 16]
            .into_iter()
            .filter(|i| self.0.contains_key(i))
            .map(|i| data.parameter(600 + i as i32, col))
            .sum()
    }

    pub fn speed(&self, data: &Data, base: i32) -> i32 {
        let mut speed = base;
        for index in [3, 6, 13, 19] {
            if self.0.contains_key(&index) {
                speed = (speed + data.parameter(600 + index as i32, 1)).max(1);
            }
        }
        speed
    }
}

impl Data {
    fn status_resistance(&self, p: &Progress, u: &[Cell], index: usize) -> i32 {
        let luck = if int(u, 0) == 1 {
            self.by_id("numdata.obj", 282)
                .map_or(0, |row| campaign::sample(row, number(p, 117)))
        } else {
            0
        };
        int(u, 50 + index) + luck
    }

    pub(super) fn elemental_damage(&self, p: &Progress, u: &[Cell], effect: &Effects) -> i32 {
        let Some(index) = (4..=6).find(|i| effect.0.contains_key(i)) else {
            return 0;
        };
        let hp = if int(u, 0) == 1 {
            number(p, 101)
        } else {
            int(u, 24)
        };
        percent(
            percent(hp, self.parameter(600 + index as i32, 0)),
            100 - self.status_resistance(p, u, index),
        )
        .max(0)
    }

    pub(super) fn inflict(
        &self,
        p: &mut Progress,
        s: &[Cell],
        level: i32,
        target: &[Cell],
        actor: Option<&Actor>,
        amount: i32,
    ) -> Result<Effects> {
        let mut result = Effects::default();
        if amount > 0 {
            for &index in tables::statuses(s) {
                let resist = self.status_resistance(p, target, index);
                let col = tables::status_column(s, index);
                if index == 7
                    && let Some(actor) = actor
                    && let Some(push) = self.fixed_push(p, actor, target)
                {
                    if p.vm.rng.aoi_random_percent(100, 100) {
                        result.apply(Some((7, push)));
                    }
                    continue;
                }
                let chance = self.skill_value(s, level, col)? - resist;
                if chance > 0 && p.vm.rng.aoi_random_percent(chance, 100) {
                    let base = self.skill_value(s, level, col + 1)?;
                    let duration = if index == 7 {
                        base
                    } else {
                        percent(base, 100 - resist)
                    };
                    if duration > 0 {
                        result.apply(Some((index, duration)));
                    }
                }
            }
        }
        Ok(result)
    }

    pub(super) fn ai_rules(&self) -> Result<&[Cell]> {
        Ok(self
            .tables
            .get("aidata.obj")
            .and_then(|a| a.rows().next())
            .ok_or("missing enemy AI")?)
    }

    fn target_score(
        &self,
        p: &Progress,
        u: &[Cell],
        actor: &Actor,
        s: &[Cell],
        level: i32,
        defender: (&[Cell], &Effects),
    ) -> Result<i32> {
        let (target, effects) = defender;
        let ai = self.ai_rules()?;
        let thinks = |col| int(u, 14) >= int(ai, col);
        if !thinks(1) {
            return Ok(10);
        }
        let strike = actor
            .effects
            .modify(self, self.strike(p, u, None, s, level)?);
        let mut rate = 100;
        let player = int(target, 0) == 1;
        if thinks(2) {
            rate += strike
                .critical
                .clamp(self.parameter(111, 0), self.parameter(111, 1));
        }
        if thinks(3) {
            let mut dodge = int(target, 31);
            if player {
                dodge += self.stat(p, 281, 117)?;
                let c = CampaignState::read(&p.title_state)?;
                if let Some(id) = c.equipped
                    && let Some(w) = self.by_id("weapon.obj", id)
                    && let Some(g) = c.weapons.get(&id)
                {
                    dodge += self.curve(w, 100, 104, g.level, 1, int(w, 19))?;
                }
            }
            rate = percent(rate, strike.hit - dodge);
        }
        if thinks(4) {
            rate = percent(rate, 100 - int(target, 60));
        }
        let attr = strike.attribute;
        let defense = if thinks(5) {
            int(target, 34 + attr)
                + effects.protection(self, 1)
                + if player {
                    self.stat(p, if attr < 4 { 270 } else { 271 }, 116)?
                } else {
                    0
                }
        } else {
            0
        };
        let resist = if thinks(6) {
            int(target, 42 + attr) + effects.protection(self, 2)
        } else {
            0
        };
        let avg = (percent(strike.low, 100 - resist) + percent(strike.high, 100 - resist)) / 2;
        let mut score = percent(
            (avg - defense).clamp(1, self.parameter(100, 4).max(1)),
            rate,
        )
        .max(2);
        for &i in tables::statuses(s) {
            let col = tables::status_column(s, i);
            if self.skill_value(s, level, col + 1)? <= 0 || effects.0.contains_key(&i) {
                continue;
            }
            let chance = self.skill_value(s, level, col)?
                - if thinks(9) {
                    self.status_resistance(p, target, i)
                } else {
                    0
                };
            score += percent(200, chance.clamp(0, 100));
        }

        Ok(score.saturating_mul(tables::attack_hits(s).unwrap_or(1) as i32))
    }

    pub(super) fn choose_attack(
        &self,
        p: &mut Progress,
        u: &[Cell],
        actor: &Actor,
        player: Option<usize>,
        allies: &BTreeMap<u16, Actor>,
        team: &BTreeMap<u16, Actor>,
    ) -> Result<Option<(i32, i32, u16)>> {
        let ai = self.ai_rules()?;
        let thinks = |col| int(u, 14) >= int(ai, col);
        let leader = self.leader_stats(p)?;
        let leader = leader.unit.as_slice();
        let effects = Effects::leader(p)?;
        let mut targets = Vec::new();
        if let Some(tile) = player {
            targets.push((0, tile, leader, &effects));
        }
        for (&slot, ally) in allies {
            if ally.hp > 0
                && (player.is_some()
                    || self
                        .by_id("unit.obj", ally.unit)
                        .is_some_and(|r| int(r, 6) == 1))
            {
                targets.push((
                    slot,
                    ally.tile,
                    self.by_id("unit.obj", ally.unit).ok_or("missing ally")?,
                    &ally.effects,
                ));
            }
        }
        // Native targeting scans rows first, regardless of deployment order.
        targets.sort_by_key(|&(_, tile, _, _)| tile);
        let mut best = None;
        let mut ranking = AttackRanking::default();
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)) else {
                continue;
            };
            let level = actor.skill_level(p, u, col, s);
            let buff = tables::buff(s);
            let support = tables::support(s);
            if buff.is_some_and(|i| actor.effects.0.contains_key(&i))
                || (buff.is_none() && support.is_none() && tables::attack_hits(s).is_none())
                || actor.cooldowns.get(&int(s, 0)).is_some_and(|&cd| cd > 0)
                || actor.energy < self.curve(s, 76, 82, level, 1, int(s, 12))?
            {
                continue;
            }
            let mut consider = |p: &mut Progress, score: i32, slot| -> Result<()> {
                let score = if !thinks(0) && score > 0 { 10 } else { score };
                if ranking.accept(p, score) {
                    best = Some((
                        col as i32,
                        self.curve(s, 78, 82, level, 1, int(s, 12))?,
                        slot,
                    ));
                }
                Ok(())
            };
            if let Some(kind) = support {
                let mut friends = team
                    .iter()
                    .map(|(&slot, a)| (slot, a))
                    .chain([(0, actor)])
                    .collect::<Vec<_>>();
                friends.sort_by_key(|(_, a)| a.tile);
                for (slot, a) in friends {
                    let row = self.by_id("unit.obj", a.unit).ok_or("missing teammate")?;
                    if a.hp <= 0
                        || int(row, 6) != int(u, 6)
                        || self.area(p, s, level, actor.tile, a.tile).is_none()
                    {
                        continue;
                    }
                    let score = match kind {
                        tables::Support::Heal => (unit_health(p, row) - a.hp).min(
                            (self.skill_value(s, level, 38)? + self.skill_value(s, level, 39)?) / 2,
                        ),
                        tables::Support::Buff(i) if a.effects.active(i) => 0,
                        tables::Support::Buff(_) => {
                            percent(10000, self.skill_value(s, level, 42)?.clamp(0, 100))
                        }
                    };
                    consider(p, score, slot)?;
                }
                continue;
            }
            if buff.is_some() {
                consider(
                    p,
                    if thinks(1) {
                        percent(10000, self.skill_value(s, level, 42)?.clamp(0, 100))
                    } else {
                        10
                    },
                    0,
                )?;
                continue;
            }
            let mut values = vec![None; targets.len()];
            for &(slot, tile, _, _) in &targets {
                let Some(area) = self.area(p, s, level, actor.tile, tile) else {
                    continue;
                };
                let mut score = 0i32;
                for (value, &(_, pos, target, status)) in values.iter_mut().zip(&targets) {
                    if area.contains(pos) {
                        if value.is_none() {
                            *value =
                                Some(self.target_score(p, u, actor, s, level, (target, status))?);
                        }
                        score = score.saturating_add(value.unwrap());
                    }
                }
                consider(p, score, slot)?;
            }
        }
        Ok(best)
    }
}

impl Effects {
    pub fn poison(&mut self, data: &Data, u: &[Cell], max: i32) -> i32 {
        let Some(left) = self.0.get_mut(&0) else {
            return 0;
        };
        if *left != i32::MAX {
            *left -= 1;
        }
        if *left <= 0 {
            self.0.remove(&0);
        }
        percent(percent(max, data.parameter(600, 0)), 100 - int(u, 50)).max(0)
    }

    pub fn modify(&self, data: &Data, mut strike: Strike) -> Strike {
        for index in [1, 4, 11, 14, 15, 18] {
            if self.0.contains_key(&index) {
                let rate = 100 + data.parameter(600 + index as i32, 1);
                strike.low = percent(strike.low, rate);
                strike.high = percent(strike.high, rate);
            }
        }
        strike
    }
}

impl Data {
    pub(crate) fn poison_leader(&self, p: &mut Progress) -> Result<bool> {
        let mut effects = Effects::leader(p)?;
        let leader = self.leader_stats(p)?;
        let leader = leader.unit.as_slice();
        let damage = effects.poison(self, leader, number(p, 101));
        p.title_state["battle"]["effects"] = json!(effects);
        if damage > 0 {
            set_hp(p, number(p, 100) - damage);
            combat_log(p, format!("Poison   HP -{damage}"));
            self.auto_cure(p, number(p, 220))?;
            if number(p, 100) == 0 {
                p.title_state["room_phase"] = json!("defeat");
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn parry_hit(
        &self,
        p: &mut Progress,
        target: &[Cell],
        actor: Option<&mut Actor>,
        incoming: &[Cell],
        damage: i32,
    ) -> Result<bool> {
        let chance = |s: &[Cell], level, rate| -> Result<Option<i32>> {
            let mask = self.skill_value(s, level, 38)?;
            let Some(rate) = tables::reaction_rate(incoming, mask, rate) else {
                return Ok(None);
            };
            if damage > self.skill_value(s, level, 40)? {
                return Ok(None);
            }
            Ok(Some(percent(self.skill_value(s, level, 39)?, rate)))
        };
        let mut blocked = false;
        if let Some(actor) = actor {
            for col in [63, 66, 69, 72] {
                let Some(s) = self
                    .named_skill(name(target, col))
                    .filter(|s| tables::parry(s))
                else {
                    continue;
                };
                let level = actor.skill_level(p, target, col, s);
                let id = int(s, 0);
                let charge = self.curve(s, 76, 82, level, 1, int(s, 12))?;
                if actor.energy >= charge
                    && actor.cooldowns.get(&id).is_none_or(|&v| v <= 0)
                    && let Some(rate) = chance(s, level, Some(100))?
                    && p.vm.rng.aoi_random_percent(rate, 100)
                {
                    actor.cooldowns.insert(id, charge);
                    actor.animate(Phase::Parry, 'f');
                    blocked = true;
                }
            }
        } else {
            let c = CampaignState::read(&p.title_state)?;
            let Some(w) = c.equipped.and_then(|id| self.by_id("weapon.obj", id)) else {
                return Ok(false);
            };
            for slot in &c.abilities {
                let Slot::Skill(id) = slot else { continue };
                let Some(s) = self.by_id("skill.obj", *id).filter(|s| tables::parry(s)) else {
                    continue;
                };
                let Some(g) = c.skills.get(id).filter(|g| g.owned) else {
                    continue;
                };
                let key = format!("skill_{id}");
                let now = number(p, 220) + 1;
                let charge = self.curve(s, 76, 82, g.level, 1, int(s, 12))?;
                if self.charged(p, &key, now)? >= charge
                    && let Some(rate) = chance(s, g.level, tables::weapon_rate(s, w))?
                    && p.vm.rng.aoi_random_percent(rate, 100)
                {
                    reactions::consume_charge(p, &key, now);
                    animate(p, Phase::Parry, 'f');
                    blocked = true;
                }
            }
        }
        Ok(blocked)
    }

    pub(super) fn actor_counter(
        &self,
        p: &mut Progress,
        actor: &mut Actor,
        u: &[Cell],
        incoming: &[Cell],
        opponent: Option<(&mut Actor, &[Cell])>,
    ) -> Result<()> {
        let target = opponent
            .as_ref()
            .map(|(a, _)| a.tile)
            .or_else(|| position(p))
            .ok_or("missing attacker")?;
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)) else {
                continue;
            };
            if !tables::is_counter(s) {
                continue;
            }
            let level = actor.skill_level(p, u, col, s);
            if tables::counter_rate(s, incoming, None, self.skill_value(s, level, 42)?).is_none()
                || self.area(p, s, level, actor.tile, target).is_none()
            {
                continue;
            }
            let charge = self.curve(s, 76, 82, level, 1, int(s, 12))?;
            if actor.energy < charge
                || actor.cooldowns.get(&int(s, 0)).is_some_and(|&cd| cd > 0)
                || !p
                    .vm
                    .rng
                    .aoi_random_percent(self.skill_value(s, level, 43)?, 100)
            {
                continue;
            }
            let strike = actor
                .effects
                .attack(self, self.strike(p, u, None, s, level)?);
            let amount = if let Some((other, row)) = opponent {
                let amount = self.damage(p, strike, row, Some(other), s)?;
                other.hp = other.hp.saturating_sub(amount).max(0);
                amount
            } else {
                let leader = self.leader_stats(p)?;
                let amount = self.damage(p, strike, &leader.unit, None, s)?;
                set_hp(p, number(p, 100) - amount);
                self.auto_cure(p, number(p, 220))?;
                amount
            };
            actor.cooldowns.insert(int(s, 0), charge);
            actor.animate(Phase::Counter, 'f');
            combat_log(p, format!("Counter   HP -{amount}"));
            break;
        }
        Ok(())
    }

    pub(super) fn counter(
        &self,
        p: &mut Progress,
        actor: &mut Actor,
        u: &[Cell],
        incoming: &[Cell],
        player: usize,
    ) -> Result<()> {
        if number(p, 100) == 0 {
            return Ok(());
        }
        let c = CampaignState::read(&p.title_state)?;
        let Some(id) = c.equipped else { return Ok(()) };
        let Some(weapon) = self.by_id("weapon.obj", id) else {
            return Ok(());
        };
        for slot in &c.abilities {
            let Slot::Skill(id) = slot else { continue };
            let Some(g) = c.skills.get(id).filter(|g| g.owned) else {
                continue;
            };
            let Some(s) = self.by_id("skill.obj", *id) else {
                continue;
            };
            let Some(rate) =
                tables::counter_rate(s, incoming, Some(weapon), self.skill_value(s, g.level, 42)?)
            else {
                continue;
            };
            let key = format!("skill_{id}");
            let charge = self.curve(s, 76, 82, g.level, 1, int(s, 12))?;
            if self.charged(p, &key, number(p, 220) + 1)? < charge
                || self.area(p, s, g.level, player, actor.tile).is_none()
            {
                continue;
            }
            if !p
                .vm
                .rng
                .aoi_random_percent(percent(self.skill_value(s, g.level, 43)?, rate), 100)
            {
                continue;
            }
            let leader = self.leader_stats(p)?;
            let leader = leader.unit.as_slice();
            let lv = c
                .weapons
                .get(&int(weapon, 0))
                .ok_or("missing equipped weapon")?
                .level;
            let strike = self.strike(p, leader, Some((weapon, lv)), s, g.level)?;
            let mut effects = Effects::leader(p)?;
            let amount = self.damage(p, effects.attack(self, strike), u, Some(actor), s)?;
            p.title_state["battle"]["effects"] = json!(effects);
            actor.hp = actor.hp.saturating_sub(amount);
            reactions::consume_charge(p, &key, number(p, 220) + 1);
            animate(p, Phase::Counter, 'f');
            combat_log(p, format!("Counter   Enemy HP -{amount}"));
            break;
        }
        Ok(())
    }
}

impl Data {
    pub(super) fn apply_buff(
        &self,
        p: &mut Progress,
        s: &[Cell],
        level: i32,
        index: usize,
        effects: &mut Effects,
    ) -> Result<()> {
        let chance = self.skill_value(s, level, 42)?;
        let duration = self.skill_value(s, level, 43)?;
        if duration > 0 && p.vm.rng.aoi_random_percent(chance, 100) {
            effects.apply(Some((index, duration)));
        }
        Ok(())
    }
}

#[derive(Default)]
struct AttackRanking {
    highest: i32,
    ties: i32,
}

impl AttackRanking {
    fn accept(&mut self, p: &mut Progress, score: i32) -> bool {
        if score > self.highest {
            self.highest = score;
            self.ties = 1;
            true
        } else if score == self.highest && score > 0 {
            self.ties += 1;
            p.vm.rng.aoi_random_percent(1, self.ties)
        } else {
            false
        }
    }
}

pub(super) fn choose_move(
    p: &mut Progress,
    steps: &[Option<Step>; COUNT],
    scores: &targeting::RangeScores,
    source: usize,
    target: usize,
) -> Option<(usize, Step)> {
    // The deck includes all reachable destinations before scoring.
    let mut tiles: Vec<_> = steps
        .iter()
        .enumerate()
        .filter_map(|(i, step)| step.map(|_| i as u32))
        .collect();
    p.vm.rng.aoi_card_shuffle(&mut tiles, 2);
    let current = scores.at(source, target);
    tiles
        .into_iter()
        .map(|i| i as usize)
        .filter(|&i| {
            scores.at(i, target) > current
                || (current == 0 && distance(i, target) < distance(source, target))
        })
        .min_by_key(|&i| {
            (
                std::cmp::Reverse(scores.at(i, target)),
                distance(i, target),
                steps[i].unwrap().cost,
            )
        })
        .map(|i| (i, steps[i].unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_moves_use_the_first_card_after_two_shuffles() {
        let mut steps = [None; COUNT];
        let mut p = Progress::default();
        for tile in [97, 111, 113, 127] {
            steps[tile] = Some(Step { cost: 1, facing: 0 });
        }
        let mut expected = p.vm.rng.clone();
        let scores = targeting::RangeScores::default();
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..16 {
            let mut deck = [97, 111, 113, 127];
            expected.aoi_card_shuffle(&mut deck, 2);
            let first = deck.into_iter().find(|i| matches!(i, 97 | 111)).unwrap();
            let (tile, _) = choose_move(&mut p, &steps, &scores, 112, 96).unwrap();
            assert_eq!(tile, first as usize);
            seen.insert(tile);
        }
        assert_eq!(seen.len(), 2);
        assert_eq!(expected.mt_next(), p.vm.rng.mt_next());
    }

    #[test]
    fn equal_attacks_sample_each_best_target_once() {
        let mut p = Progress::default();
        let mut expected = p.vm.rng.clone();
        let mut ranking = AttackRanking::default();
        for score in [10, 40] {
            assert!(ranking.accept(&mut p, score));
            for total in 2..=12 {
                assert!(!ranking.accept(&mut p, score - 1));
                assert_eq!(
                    ranking.accept(&mut p, score),
                    expected.aoi_random_percent(1, total)
                );
            }
        }
        assert_eq!(expected.mt_next(), p.vm.rng.mt_next());
    }

    #[test]
    fn cure_keeps_buffs_and_refresh_does_not_shorten_them() {
        let mut effects = Effects::default();
        effects.apply(Some((13, 3)));
        effects.apply(Some((13, 1)));
        effects.apply(Some((3, 1)));
        effects.apply(Some((0, 2)));
        effects.tick();
        assert_eq!(effects.0, BTreeMap::from([(0, 2), (13, 2)]));
        effects.cure();
        assert_eq!(effects.0, BTreeMap::from([(13, 2)]));
        effects.tick();
        effects.tick();
        assert!(effects.0.is_empty());
    }
}
