use super::{
    rules::{
        BuildSlot, RivalRankingDef, RivalRankingSlot, TreaSlot, place_season_treasures,
        run_ranking_week, run_rival_action_week, run_rival_season_start,
    },
    tables::{STAT_CARDS, Tables},
};
use aoi_core::vm::{calc::Vars, prng::Random};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DeckCard {
    pub instance_id: String,
    pub card_id: i32,
    pub power: i32,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TurnResult {
    pub category: i32,
    pub target: i32,
    pub power: i32,
    pub combo: i32,
    pub score: i32,
    pub success: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayedTurn {
    #[serde(default)]
    pub result: Option<TurnResult>,
    pub cards: Vec<DeckCard>,
    pub combos: Vec<i32>,
    pub success: bool,
    #[serde(default)]
    pub category_id: i32,
    pub points: i32,
}

// Keep the judgment independent of the language used to display it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum RaidOutcome {
    #[serde(alias = "Raid started")]
    Started,
    Cleared {
        power: i32,
        target: i32,
    },
    Blocked {
        power: i32,
        target: i32,
        penalty: Option<String>,
    },
    #[serde(alias = "Deck exhausted - arrested!")]
    Exhausted,
    #[serde(alias = "Retreated safely")]
    Retreated,
    #[default]
    Unknown,
}

impl RaidOutcome {
    pub(super) fn load<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Saved {
            Current(RaidOutcome),
            Legacy(String),
        }
        Ok(match Saved::deserialize(d)? {
            Saved::Current(value) => value,
            Saved::Legacy(raw) => Self::legacy(&raw).unwrap_or_default(),
        })
    }

    // Decode the two old save-field layouts once, before UI projection.
    fn legacy(raw: &str) -> Option<Self> {
        if let Some(clear) = raw.strip_prefix("Cleared (") {
            let (power, target) = clear.strip_suffix(')')?.split_once(" >= ")?;
            return Some(Self::Cleared {
                power: power.parse().ok()?,
                target: target.parse().ok()?,
            });
        }
        let (check, penalty) = raw.strip_prefix("Blocked (")?.split_once("): ")?;
        let (power, target) = check.split_once(" < ")?;
        Some(Self::Blocked {
            power: power.parse().ok()?,
            target: target.parse().ok()?,
            penalty: (penalty != "Alarm").then(|| penalty.to_owned()),
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RaidState {
    pub motion: Option<(i32, u8)>,
    pub injected_cards: u64,
    pub current_room_id: i32,
    pub visited_rooms: BTreeSet<i32>,
    pub played_history: Vec<PlayedTurn>,
    pub bonus_draw_next: usize,
    /// Temporary power already included in each hand card's displayed power.
    pub hand_boosts: BTreeMap<String, i32>,
    pub extra_mod_disabled: bool,
    pub use_counts: BTreeMap<i32, i32>,
    pub pending_retreat_or_move: bool,
    pub build_id: i32,
    pub floor: i32,
    pub room_index: usize,
    pub cleared_rooms: Vec<i32>,
    pub deck: Vec<DeckCard>,
    pub hand: Vec<DeckCard>,
    pub discard: Vec<DeckCard>,
    pub selected_cards: Vec<String>,
    pub collected_treasures: Vec<i32>,
    pub room_points: i32,
    pub combo_count: i32,
    pub room_clears: i32,
    pub alarms_triggered: i32,
    pub prepara_used: i32,
    #[serde(deserialize_with = "RaidOutcome::load")]
    pub last_outcome: RaidOutcome,
    pub finished: bool,
    pub arrested: bool,
    pub difficulty_override: Option<i32>,
    pub power_bonus: i32,
}

pub(crate) const CG020: u32 = (0x42 << 16) | 20;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CampaignState {
    pub week: usize,
    pub season: i32,
    pub total_points: i32,
    pub season_points: i32,
    pub carryover_points: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scripted_award: Option<i32>,
    pub player_rank: i32,
    pub ranking_published: bool,
    pub levels: Vec<usize>,
    pub buildings: Vec<BuildSlot>,
    pub rivals: Vec<RivalRankingSlot>,
    pub rival_bonus: Vec<i32>,
    pub sorted_ranking: Vec<(i32, i32)>,
    pub prepara_stock: Vec<i32>,
    pub deck: Vec<DeckCard>,
    #[serde(default)]
    pub loot_counts: BTreeMap<i32, i32>,
    #[serde(default)]
    pub global_loot_counts: BTreeMap<i32, i32>,
    #[serde(default)]
    pub building_bg: String,
    pub loot_held: BTreeSet<i32>,
    pub loot_ever: BTreeSet<i32>,
    pub card_combo_counts: BTreeMap<i32, i32>,
    pub res_combo_counts: BTreeMap<i32, i32>,
    pub trea_combo_counts: BTreeMap<i32, i32>,
    pub target_building: Option<i32>,
    pub raid_diff_mod: i32,
    pub raid_rival_active: bool,
    #[serde(default)]
    pub raid_rival_id: i32,
    #[serde(default)]
    pub route_view_visible: bool,
    #[serde(default)]
    pub ng_plus_carryover: i32,
    #[serde(default)]
    pub trea_slots: Vec<TreaSlot>,
    #[serde(default)]
    pub global_card_combo_counts: BTreeMap<i32, i32>,
    #[serde(default)]
    pub global_res_combo_counts: BTreeMap<i32, i32>,
    #[serde(default)]
    pub global_trea_combo_counts: BTreeMap<i32, i32>,
    pub raid: Option<RaidState>,
}

impl Default for CampaignState {
    fn default() -> Self {
        Self {
            week: 0,
            season: 0,
            total_points: 0,
            season_points: 0,
            carryover_points: 0,
            scripted_award: None,
            player_rank: 0,
            ranking_published: false,
            levels: vec![0; 20],
            buildings: vec![],
            rivals: vec![],
            rival_bonus: vec![],
            sorted_ranking: vec![],
            prepara_stock: vec![0; 10],
            deck: vec![],
            loot_counts: BTreeMap::new(),
            global_loot_counts: BTreeMap::new(),
            building_bg: String::new(),
            loot_held: BTreeSet::new(),
            loot_ever: BTreeSet::new(),
            card_combo_counts: BTreeMap::new(),
            res_combo_counts: BTreeMap::new(),
            trea_combo_counts: BTreeMap::new(),
            target_building: None,
            raid_diff_mod: 0,
            raid_rival_active: false,
            raid_rival_id: 0,
            route_view_visible: false,
            ng_plus_carryover: 0,
            trea_slots: vec![],
            global_card_combo_counts: BTreeMap::new(),
            global_res_combo_counts: BTreeMap::new(),
            global_trea_combo_counts: BTreeMap::new(),
            raid: None,
        }
    }
}

impl CampaignState {
    pub fn new(t: &Tables) -> Self {
        let mut levels = vec![0usize; t.stats.len().max(20)];
        // Initial levels matching status.obj zero-cost Lv1 entries (actor_1 [0,1,0,1,0], actor_2 [1,0,0,0,1])
        for (idx, st) in t.stats.iter().enumerate() {
            if st.cost.get(1) == Some(&0) && !st.powers[1].is_empty() {
                levels[idx] = 1;
            }
        }
        let preseason = t.weeks.first().is_some_and(|w| w.season == 0);
        let buildings = t
            .buildings
            .iter()
            .map(|b| BuildSlot {
                id: b.id,
                info: 0,
                info_max: b.info_max,
                placed_count: None,
                visited: 0,
                open_week: if !preseason && b.start == 0 && b.flag == 0 {
                    0
                } else {
                    -1
                },
                force_open: 0,
                vigilance: 0,
                rival_id: 0,
                rival_start_week: 0,
                sabotage: 0,
            })
            .collect();
        let rivals = t
            .rivals
            .iter()
            .map(|r| RivalRankingSlot {
                id: r.id,
                points: 0,
                scheduled_weeks: Vec::new(),
                override_flag: 0,
            })
            .collect();
        let rival_bonus = vec![0; t.rivals.len()];
        let mut st = Self {
            levels,
            buildings,
            rivals,
            rival_bonus,
            prepara_stock: vec![0; t.preparations.len().max(10)],
            ..Default::default()
        };
        st.rebuild_deck(t);
        st
    }

    pub fn sync_counters(&self, t: &Tables, vars: &mut Vars) {
        let Some(w) = t.weeks.get(self.week) else {
            return;
        };
        for (k, v) in (30..=35).zip(w.counters(self.week)) {
            vars.set((2, k), v);
        }
    }

    // Older profiles numbered skills consecutively. Only repair generated copies,
    // since the same numeric ID can also identify a different, valid skill.
    pub(super) fn migrate_skill_cards(&mut self, t: &Tables) -> aoi_core::adapter::Result<bool> {
        let mut changed = false;
        // Played turns retain instance IDs. Bare use_counts keys do not distinguish
        // generated copies from injected cards with the same ID.
        let raid_cards = self.raid.iter_mut().flat_map(|raid| {
            raid.deck
                .iter_mut()
                .chain(&mut raid.hand)
                .chain(&mut raid.discard)
                .chain(
                    raid.played_history
                        .iter_mut()
                        .flat_map(|turn| &mut turn.cards),
                )
        });
        for card in self.deck.iter_mut().chain(raid_cards) {
            let Some((stat, copy)) = card
                .instance_id
                .strip_prefix("c_")
                .and_then(|s| s.split_once('_'))
            else {
                continue;
            };
            let (Ok(i), Ok(j)) = (stat.parse::<usize>(), copy.parse::<usize>()) else {
                continue;
            };
            let Some(&id) = STAT_CARDS.get(i) else {
                continue;
            };
            if i < 10 || card.card_id == id || card.card_id != i as i32 + 11 {
                continue;
            }
            let level = self.levels.get(i).ok_or("missing skill level")?;
            let power = t
                .stats
                .get(i)
                .and_then(|s| s.powers.get(*level))
                .and_then(|p| p.get(j))
                .ok_or("invalid saved skill copy")?;
            let old_base = t.fixed_power(card.card_id).unwrap_or(*power);
            let new_base = t.fixed_power(id).unwrap_or(*power);
            card.power = new_base.saturating_add(card.power.saturating_sub(old_base));
            card.card_id = id;
            changed = true;
        }
        Ok(changed)
    }

    // Older slots included boosts in power without recording per-card amounts.
    // Recover only differences with a known base, after skill ID migration.
    pub(super) fn migrate_hand_boosts(&mut self, t: &Tables) -> bool {
        let Some(raid) = &mut self.raid else {
            return false;
        };
        for card in &raid.hand {
            let base = self
                .deck
                .iter()
                .find(|c| c.instance_id == card.instance_id && c.card_id == card.card_id)
                .map(|c| c.power)
                .or_else(|| t.fixed_power(card.card_id))
                .or_else(|| {
                    // Only the old preparation key carried a generated base.
                    let (_, power) = card.instance_id.strip_prefix("prep:")?.split_once(':')?;
                    power.parse().ok()
                });
            if let Some(base) = base
                && card.power > base
            {
                raid.hand_boosts
                    .insert(card.instance_id.clone(), card.power.saturating_sub(base));
            }
        }
        !raid.hand_boosts.is_empty()
    }

    pub fn rebuild_deck(&mut self, t: &Tables) {
        let prev_disabled: BTreeSet<String> = self
            .deck
            .iter()
            .filter(|c| !c.enabled)
            .map(|c| c.instance_id.clone())
            .collect();
        let mut cards = Vec::new();
        for (stat_idx, (st, card_id)) in t.stats.iter().zip(STAT_CARDS).enumerate() {
            let lv = self.levels.get(stat_idx).copied().unwrap_or(0).min(5);
            let fixed = t.fixed_power(card_id);
            for (copy_idx, &power) in st.powers[lv].iter().enumerate() {
                let instance_id = format!("c_{stat_idx}_{copy_idx}");
                cards.push(DeckCard {
                    enabled: !prev_disabled.contains(&instance_id),
                    instance_id,
                    card_id,
                    power: fixed.unwrap_or(power),
                });
            }
        }
        self.deck = cards;
    }

    pub fn build_week_init(&mut self, t: &Tables, vars: &mut Vars) {
        let week = self.week as i32;
        for (slot, def) in self.buildings.iter_mut().zip(t.buildings.iter()) {
            let flag_ok = def.flag == 0 || vars.get((4, def.flag)) != 0;
            let in_window = week >= def.start && (def.end < 0 || week < def.end);
            if flag_ok && in_window {
                if slot.open_week < 0 {
                    slot.open_week = week;
                }
            } else if slot.open_week > 0 {
                slot.open_week = -1;
            }
        }
    }

    pub fn advance_week(&mut self, t: &Tables, vars: &mut Vars, rng: &mut Random) {
        self.rank_week(t, vars, rng);
        self.enter_next_week(t, vars, rng);
    }
    pub(crate) fn rank_week(&mut self, t: &Tables, vars: &mut Vars, rng: &mut Random) {
        if t.weeks.get(self.week).is_some_and(|w| w.actionable) {
            self.update_ranking(t, rng);
            self.publish_ranking(vars);
            run_rival_action_week(self, t, vars, rng);
        }
        if vars.get((2, 30)) == vars.get((2, 37)) {
            for b in self.buildings.iter_mut().filter(|b| b.id != 0) {
                if b.is_open() {
                    b.clear_rival();
                    b.add_vigilance(-100);
                }
                b.info = 0;
            }
        }
    }
    fn publish_ranking(&self, vars: &mut Vars) {
        vars.set((2, 198), self.player_rank);
        vars.set((2, 199), self.week as i32);
        for i in 0..50 {
            let (id, points) = self
                .sorted_ranking
                .get(usize::from(i))
                .copied()
                .unwrap_or_default();
            vars.set((2, 200 + i), id);
            vars.set((2, 250 + i), points);
        }
    }

    pub(crate) fn enter_next_week(&mut self, t: &Tables, vars: &mut Vars, rng: &mut Random) {
        self.raid_diff_mod = 0;
        self.raid_rival_active = false;
        self.raid_rival_id = 0;
        self.target_building = None;
        self.week = (self.week + 1).min(t.weeks.len().saturating_sub(1));
        self.begin_week(t, vars, rng);
    }

    pub(crate) fn begin_week(&mut self, t: &Tables, vars: &mut Vars, rng: &mut Random) {
        self.sync_counters(t, vars);
        for index in 160..180 {
            vars.set((2, index), 0);
        }
        let Some(w) = t.weeks.get(self.week) else {
            return;
        };
        vars.set((4, 35), i32::from(w.actionable));
        if let Some(commands) = t.calendar_commands.get(self.week) {
            for (bank, writes) in commands.banks.iter().enumerate() {
                if vars.get((4, 30 + bank as u16)) != 0 {
                    for &(key, value) in writes {
                        vars.set(key, value);
                    }
                }
            }
        }
        let first = t.weeks[..self.week]
            .iter()
            .rposition(|prev| prev.season != w.season)
            .map_or(0, |i| i + 1);
        let last = t.weeks[first..]
            .iter()
            .take_while(|next| next.season == w.season)
            .enumerate()
            .filter(|(_, next)| next.actionable)
            .map(|(i, _)| first + i)
            .last()
            .unwrap_or(first);
        vars.set((2, 36), first as i32);
        vars.set((2, 37), last as i32);
        if self.week > 0 || t.weeks.first().is_some_and(|w| w.season > 0) {
            self.build_week_init(t, vars);
        }
        if self.week == first && w.season > 0 {
            self.season_points = 0;
            self.player_rank = 50;
            // The initial rows seed the VM table before standings are public.
            self.ranking_published = false;
            vars.set((2, 45), 0);
            vars.set((2, 46), 0);
            self.season = w.season;
            place_season_treasures(t, &mut self.trea_slots, self.season, rng);
            self.schedule_rivals(t, rng);
            let initial = super::rules::standings(&self.rivals, self.season_points);
            self.sorted_ranking = initial
                .sorted_ids
                .into_iter()
                .zip(initial.sorted_pts)
                .collect();
            self.publish_ranking(vars);
            let has_tr: Vec<bool> = self
                .buildings
                .iter_mut()
                .map(|b| {
                    b.recount(&self.trea_slots);
                    self.trea_slots.iter().any(|s| s.rival_target(t, b.id))
                })
                .collect();
            let _ = run_rival_season_start(
                &mut self.buildings,
                &has_tr,
                self.week as i32,
                vars.get((2, 93)),
                super::rules::rival_difficulty(vars),
                vars.get((4, 90)) != 0,
                rng,
            );
        }
        for b in &mut self.buildings {
            b.add_vigilance(-1);
        }
    }

    fn schedule_rivals(&mut self, t: &Tables, rng: &mut Random) {
        let mut weeks: Vec<_> = t
            .weeks
            .iter()
            .enumerate()
            .skip(self.week)
            .take_while(|(_, w)| w.season == self.season)
            .filter(|(_, w)| w.actionable)
            .map(|(i, _)| i as u32)
            .collect();
        for (rival, def) in self.rivals.iter_mut().zip(&t.rivals) {
            // The initial points roll consumes a draw even at zero difficulty.
            rival.points = rng.aoi_random(0, 0) as i32;
            rng.aoi_card_shuffle(&mut weeks, -1);
            rival.scheduled_weeks = weeks
                .iter()
                .cycle()
                .take(def.schedule_count.clamp(1, 10) as usize)
                .map(|&w| w as u16)
                .collect();
        }
    }

    fn update_ranking(&mut self, t: &Tables, rng: &mut Random) {
        let defs: Vec<RivalRankingDef> = t
            .rivals
            .iter()
            .map(|r| {
                let s_idx = (self.season.saturating_sub(1) as usize).min(4);
                RivalRankingDef {
                    id: r.id,
                    target_points: r.targets[s_idx],
                    var_min: r.var_min,
                    var_max: r.var_max,
                    cap: r.cap,
                }
            })
            .collect();
        let rank_res = run_ranking_week(
            &defs,
            &mut self.rivals,
            self.week as i32,
            self.season_points,
            rng,
        );
        self.player_rank = rank_res.player_rank;
        self.sorted_ranking = rank_res
            .sorted_ids
            .into_iter()
            .zip(rank_res.sorted_pts)
            .collect();
        self.ranking_published = true;
    }

    pub fn recompute_trea_combos(&mut self, t: &Tables) -> i32 {
        let held_names: BTreeSet<&str> = self
            .loot_held
            .iter()
            .filter_map(|id| t.treasures.iter().find(|tr| tr.id == *id))
            .map(|tr| tr.name.as_str())
            .collect();
        let mut newly_awarded = 0;
        for c in &t.trea_combos {
            if !c.items.is_empty()
                && c.items
                    .iter()
                    .all(|name| held_names.contains(name.as_str()))
            {
                let entry = self.trea_combo_counts.entry(c.id).or_insert(0);
                if *entry == 0 {
                    *entry = 1;
                    newly_awarded += c.points;
                }
            }
        }
        newly_awarded
    }

    pub fn ranking_rank_of(&self, id: i32) -> i32 {
        if !self.ranking_published {
            return 50;
        }
        let key = if id == 0 { -1 } else { id };
        self.sorted_ranking
            .iter()
            .position(|(rid, _)| *rid == key)
            .map(|i| (i + 1) as i32)
            .unwrap_or(50)
    }
}
