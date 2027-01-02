use super::*;

pub(super) fn consume_charge(p: &mut Progress, key: &str, now: i32) {
    let battle = &mut p.title_state["battle"];
    battle["last"][key] = json!(now);
    if let Some(map) = battle["charge"].as_object_mut() {
        map.remove(key);
    }
}

impl Data {
    pub(super) fn charged(&self, p: &Progress, key: &str, now: i32) -> Result<i32> {
        let b = &p.title_state["battle"];
        let last = b["last"][key].as_i64().unwrap_or_default() as i32;
        let extra = b["charge"][key].as_i64().unwrap_or_default() as i32;
        Ok(now
            .saturating_sub(last)
            .saturating_mul(self.charge_rate(p)?)
            .saturating_add(extra))
    }

    pub(super) fn trigger_charge(
        &self,
        p: &mut Progress,
        trigger: tables::ChargeTrigger,
        now: i32,
    ) -> Result<()> {
        let c = CampaignState::read(&p.title_state)?;
        let Some(w) = c.equipped.and_then(|id| self.by_id("weapon.obj", id)) else {
            return Ok(());
        };
        let mut bonuses = [0i32; 3];
        for slot in &c.abilities {
            let Slot::Skill(id) = slot else { continue };
            let Some(g) = c.skills.get(id).filter(|g| g.owned) else {
                continue;
            };
            let Some(s) = self
                .by_id("skill.obj", *id)
                .filter(|s| tables::charges(s, trigger) && tables::weapon_rate(s, w).is_some())
            else {
                continue;
            };
            let key = format!("skill_{id}");
            if self.charged(p, &key, now)? < self.curve(s, 76, 82, g.level, 1, int(s, 12))?
                || !p
                    .vm
                    .rng
                    .aoi_random_percent(self.skill_value(s, g.level, 38)?, 100)
            {
                continue;
            }
            consume_charge(p, &key, now);
            for (i, bonus) in bonuses.iter_mut().enumerate() {
                *bonus = bonus.saturating_add(self.skill_value(s, g.level, 39 + i)?);
            }
        }
        self.grant_charge(p, &c, w, bonuses)
    }

    pub(crate) fn travel_charge(&self, p: &mut Progress) -> Result<()> {
        let bonuses = self.leader_stats(p)?.travel;
        if bonuses == [0; 3] {
            return Ok(());
        }
        let c = CampaignState::read(&p.title_state)?;
        if let Some(w) = c.equipped.and_then(|id| self.by_id("weapon.obj", id)) {
            self.grant_charge(p, &c, w, bonuses)?;
        }
        Ok(())
    }

    fn grant_charge(
        &self,
        p: &mut Progress,
        c: &CampaignState,
        w: &[Cell],
        bonuses: [i32; 3],
    ) -> Result<()> {
        let grant = |p: &mut Progress, key: &str, amount: i32, cap: i32| {
            if amount > 0 && cap > 0 {
                let v = &mut p.title_state["battle"]["charge"][key];
                *v = json!(
                    (v.as_i64().unwrap_or_default() as i32)
                        .saturating_add(amount)
                        .min(cap)
                );
            }
        };
        if bonuses[0] > 0 {
            let delay = self
                .stat(p, 260, 115)?
                .saturating_add(int(&self.leader_stats(p)?.unit, 27));
            grant(p, "move", bonuses[0], delay);
        }
        if bonuses[1] > 0 {
            for slot in &c.abilities {
                if let Slot::Skill(id) = slot
                    && let Some(g) = c.skills.get(id)
                    && let Some(s) = self.by_id("skill.obj", *id)
                {
                    grant(
                        p,
                        &format!("skill_{id}"),
                        bonuses[1],
                        self.curve(s, 76, 82, g.level, 1, int(s, 12))?,
                    );
                }
            }
        }
        if bonuses[2] > 0
            && let Some(s) = self.named_skill(name(w, 44))
            && let Some(g) = c.weapons.get(&int(w, 0))
        {
            let level = self.curve(w, 45, 47, g.level, 1, int(w, 19))?;
            grant(
                p,
                &format!("attack_{}", int(s, 0)),
                bonuses[2],
                self.curve(s, 76, 82, level, 1, int(s, 12))?,
            );
        }
        Ok(())
    }

    pub(super) fn auto_cure(&self, p: &mut Progress, now: i32) -> Result<()> {
        if number(p, 100) != 0 || !enabled(p, 41) {
            return Ok(());
        }
        let c = CampaignState::read(&p.title_state)?;
        for slot in &c.pack {
            let Slot::Item(id) = slot else { continue };
            let Some(g) = c.items.get(id).filter(|g| g.owned) else {
                continue;
            };
            let Some(r) = self.by_id("item.obj", *id).filter(|r| int(r, 25) == 1) else {
                continue;
            };
            let Some(s) = self
                .named_skill(name(r, 29))
                .filter(|s| tables::auto_cure(s))
            else {
                continue;
            };
            let key = format!("item_{id}");
            let used = p.title_state["battle"]["used"][id.to_string()]
                .as_i64()
                .unwrap_or_default();
            let curve = |col| {
                self.curve(
                    r,
                    col,
                    if col == 43 { 49 } else { col + 2 },
                    g.level,
                    1,
                    int(r, 18),
                )
            };
            if used >= i64::from(curve(26)?) || self.charged(p, &key, now)? < curve(43)? {
                continue;
            }
            let level = curve(30)?;
            let hp = damage_roll(
                p,
                self.skill_value(s, level, 38)?,
                self.skill_value(s, level, 39)?,
            );
            set_hp(p, hp);
            let mut effects = Effects::leader(p)?;
            effects.cure();
            p.title_state["battle"]["effects"] = json!(effects);
            p.title_state["battle"]["used"][id.to_string()] = json!(used + 1);
            consume_charge(p, &key, now);
            animate(p, Phase::Skill, skill_pose(s));
            combat_log(p, "Automatic recovery".into());
            break;
        }
        Ok(())
    }

    pub(super) fn fixed_push(&self, p: &Progress, actor: &Actor, u: &[Cell]) -> Option<i32> {
        [63, 66, 69, 72]
            .into_iter()
            .filter_map(|col| {
                let s = self
                    .named_skill(name(u, col))
                    .filter(|s| tables::fixed_push(s))?;
                let level = actor.skill_level(p, u, col, s);
                Some(self.curve_between(
                    [int(s, 85), int(s, 89)],
                    name(s, 93),
                    level,
                    1,
                    int(s, 12),
                ))
            })
            .max()
            .filter(|&n| n > 0)
    }

    pub(super) fn impact_hit(
        &self,
        p: &mut Progress,
        actors: &mut BTreeMap<u16, Actor>,
        u: &[Cell],
        source: u16,
        blocked: usize,
    ) -> Result<Option<Hit>> {
        let actor = actors.get(&source).ok_or("missing impact source")?;
        for col in [63, 66, 69, 72] {
            let Some(s) = self.named_skill(name(u, col)).filter(|s| tables::impact(s)) else {
                continue;
            };
            let level = actor.skill_level(p, u, col, s);
            if self.area(p, s, level, actor.tile, blocked).is_none() {
                continue;
            }
            let Some((&slot, target)) = actors
                .iter_mut()
                .find(|(_, a)| a.hp > 0 && a.tile == blocked)
            else {
                return Ok(None);
            };
            let row = self
                .by_id("unit.obj", target.unit)
                .ok_or("missing collision target")?;
            if int(row, 6) != 1 {
                return Ok(None);
            }
            let strike = self.strike(p, u, None, s, level)?;
            let amount = self.damage(p, strike, row, Some(target), s)?;
            return Ok(Some(Hit {
                slot,
                unit: target.unit,
                amount,
                skill: int(s, 0),
                effect: Effects::default(),
            }));
        }
        Ok(None)
    }

    pub(super) fn contact(
        &self,
        p: &mut Progress,
        actor: &mut Actor,
        u: &[Cell],
        foes: &mut BTreeMap<u16, Actor>,
    ) -> Result<()> {
        let Some(s) = self.named_skill(name(u, 63)).filter(|s| tables::contact(s)) else {
            return Ok(());
        };
        let level = actor.skill_level(p, u, 63, s);
        for foe in foes
            .values_mut()
            .filter(|a| a.hp > 0 && a.tile == actor.tile)
        {
            let row = self
                .by_id("unit.obj", foe.unit)
                .ok_or("missing contact target")?;
            if int(row, 6) != 1 {
                continue;
            }
            let strike = self.strike(p, u, None, s, level)?;
            let amount = self.damage(p, strike, row, Some(foe), s)?;
            foe.effects
                .receive(self.inflict(p, s, level, row, Some(foe), amount)?);
            foe.hp = foe.hp.saturating_sub(amount).max(0);
            actor.hp = 0;
            actor.animate(Phase::Defeat, 'd');
            break;
        }
        Ok(())
    }

    pub(super) fn summon_tiles(
        &self,
        p: &Progress,
        s: &[Cell],
        level: i32,
        tile: Option<usize>,
    ) -> Vec<usize> {
        let Some(source) = position(p) else {
            return vec![];
        };
        let Some(target) = tile else { return vec![] };
        let Some(area) = self.area(p, s, level, source, target) else {
            return vec![];
        };
        let Some((_, board)) = self.board(p) else {
            return vec![];
        };
        let free = |i: usize| {
            let point = &board.map.points[i];
            passable(p, point)
                && point.goal == 0
                && i != source
                && !p.title_state["actors"]
                    .as_object()
                    .is_some_and(|actors| actors.values().any(|a| a["hp"] != 0 && a["tile"] == i))
        };
        if !free(target) {
            return vec![];
        }
        (0..COUNT)
            .filter(|&i| area.contains(i) && free(i))
            .collect()
    }

    pub(super) fn summon(
        &self,
        p: &mut Progress,
        s: &[Cell],
        level: i32,
        tile: Option<usize>,
    ) -> Result<()> {
        let unit = self.skill_value(s, level, 38)?;
        let row = self.by_id("unit.obj", unit).ok_or("invalid summon unit")?;
        let bonus = self.skill_value(s, level, 39)?;
        let duration = self.skill_value(s, level, 40)?;
        let stats = self.summon_stats(row, bonus);
        let tiles = self.summon_tiles(p, s, level, tile);
        let campaign = CampaignState::read(&p.title_state)?;
        let mut actors: BTreeMap<u16, Actor> =
            serde_json::from_value(p.title_state["actors"].clone())?;
        let source = position(p).ok_or("missing summoner")?;
        let dir = facing(source, tile.ok_or("missing summon target")?);
        for tile in tiles {
            let Some(slot) =
                (1..500).find(|k| !actors.contains_key(k) && !campaign.units.contains_key(k))
            else {
                return Err("no free summon slot".into());
            };
            let mut actor = Actor {
                unit,
                tile,
                facing: dir,
                hp: int(&stats, 24).max(1),
                spawn_kills: number(p, 273),
                summon_level: Some(bonus),
                summon_serial: p.title_state["battle"]["serial"].as_u64(),
                ..Default::default()
            };
            if duration > 0 {
                actor.effects.apply(Some((20, duration)));
            }
            actors.insert(slot, actor);
        }
        p.vm.vars.set((2, 213), dir);
        p.title_state["actors"] = json!(actors);
        combat_log(p, "Summon".into());
        Ok(())
    }
}

impl Actor {
    pub(super) fn tick_effects(&mut self) {
        let timed = self.effects.active(20);
        self.effects.tick();
        if timed && !self.effects.active(20) {
            self.hp = 0;
            self.animate(Phase::Defeat, 'd');
        }
    }
}
