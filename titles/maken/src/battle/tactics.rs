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
        amount: i32,
    ) -> Result<Effects> {
        let mut result = Effects::default();
        if amount > 0 {
            for &index in tables::statuses(s) {
                let resist = self.status_resistance(p, target, index);
                let col = tables::status_column(s, index);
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
        p: &Progress,
        u: &[Cell],
        actor: &Actor,
        player: usize,
        allies: &BTreeMap<u16, Actor>,
    ) -> Result<Option<(i32, i32, u16)>> {
        let ai = self.ai_rules()?;
        let thinks = |col| int(u, 14) >= int(ai, col);
        let leader = self.by_id("unit.obj", 1).ok_or("missing leader")?;
        let effects = Effects::leader(p)?;
        let mut targets = vec![(0, player, leader, &effects)];
        for (&slot, ally) in allies {
            if ally.hp > 0 {
                targets.push((
                    slot,
                    ally.tile,
                    self.by_id("unit.obj", ally.unit).ok_or("missing ally")?,
                    &ally.effects,
                ));
            }
        }
        let mut best = None;
        let mut highest = 0;
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)) else {
                continue;
            };
            let level = enemy_level(p, u, col, s);
            let buff = tables::buff(s);
            if buff.is_some_and(|i| actor.effects.0.contains_key(&i))
                || (buff.is_none() && tables::attack_hits(s).is_none())
                || actor.cooldowns.get(&int(s, 0)).is_some_and(|&cd| cd > 0)
                || actor.energy < self.curve(s, 76, 82, level, 1, int(s, 12))?
            {
                continue;
            }
            let mut consider = |score: i32, slot| -> Result<()> {
                let score = if !thinks(0) && score > 0 { 10 } else { score };
                if score > highest {
                    highest = score;
                    best = Some((
                        col as i32,
                        self.curve(s, 78, 82, level, 1, int(s, 12))?,
                        slot,
                    ));
                }
                Ok(())
            };
            if buff.is_some() {
                consider(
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
                consider(score, slot)?;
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
        let leader = self.by_id("unit.obj", 1).ok_or("missing leader")?;
        let damage = effects.poison(self, leader, number(p, 101));
        p.title_state["battle"]["effects"] = json!(effects);
        if damage > 0 {
            set_hp(p, number(p, 100) - damage);
            combat_log(p, format!("Poison   HP -{damage}"));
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
                let level = enemy_level(p, target, col, s);
                let id = int(s, 0);
                let charge = self.curve(s, 76, 82, level, 1, int(s, 12))?;
                if actor.energy >= charge
                    && actor.cooldowns.get(&id).is_none_or(|&v| v <= 0)
                    && let Some(rate) = chance(s, level, Some(100))?
                    && p.vm.rng.aoi_random_percent(rate, 100)
                {
                    actor.cooldowns.insert(id, charge);
                    actor.animate(Phase::Parry, skill_pose(s));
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
                let last = p.title_state["battle"]["last"][&key]
                    .as_i64()
                    .unwrap_or_default() as i32;
                let now = number(p, 220) + 1;
                let charge = self.curve(s, 76, 82, g.level, 1, int(s, 12))?;
                if (now - last).saturating_mul(self.charge_rate(p)?) >= charge
                    && let Some(rate) = chance(s, g.level, tables::weapon_rate(s, w))?
                    && p.vm.rng.aoi_random_percent(rate, 100)
                {
                    p.title_state["battle"]["last"][key] = json!(now);
                    animate(p, Phase::Parry, skill_pose(s));
                    blocked = true;
                }
            }
        }
        Ok(blocked)
    }

    pub(super) fn enemy_counter(
        &self,
        p: &mut Progress,
        actor: &mut Actor,
        u: &[Cell],
        incoming: &[Cell],
    ) -> Result<()> {
        let player = position(p).ok_or("missing leader")?;
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)) else {
                continue;
            };
            if !tables::is_counter(s) {
                continue;
            }
            let level = enemy_level(p, u, col, s);
            if tables::counter_rate(s, incoming, None, self.skill_value(s, level, 42)?).is_none()
                || self.area(p, s, level, actor.tile, player).is_none()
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
            let leader = self.by_id("unit.obj", 1).ok_or("missing leader")?;
            let strike = self.strike(p, u, None, s, level)?;
            let amount = self.damage(p, actor.effects.attack(self, strike), leader, None, s)?;
            set_hp(p, number(p, 100) - amount);
            actor.cooldowns.insert(int(s, 0), charge);
            actor.animate(Phase::Skill, skill_pose(s));
            combat_log(p, format!("Enemy counter   HP -{amount}"));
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
            let last = p.title_state["battle"]["last"][&key]
                .as_i64()
                .unwrap_or_default() as i32;
            let charge = self.curve(s, 76, 82, g.level, 1, int(s, 12))?;
            if (number(p, 220) + 1 - last).saturating_mul(self.charge_rate(p)?) < charge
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
            let leader = self.by_id("unit.obj", 1).ok_or("missing leader")?;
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
            p.title_state["battle"]["last"][key] = json!(number(p, 220) + 1);
            animate(p, Phase::Skill, skill_pose(s));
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

#[cfg(test)]
mod tests {
    use super::*;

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
