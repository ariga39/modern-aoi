use super::{campaign::CampaignState, tables::Tables};
use aoi_core::vm::{calc::Vars, prng::Random};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildSlot {
    pub id: i32,
    pub info: i32,
    pub info_max: i32,
    // Older JSON lacks the count. Rebuild it from placements when available.
    #[serde(default)]
    pub placed_count: Option<i32>,
    pub visited: i32,
    pub open_week: i32,
    pub force_open: i32,
    pub vigilance: i32,
    pub rival_id: i32,
    pub rival_start_week: i32,
    pub sabotage: i32,
}

impl BuildSlot {
    pub(crate) fn recount(&mut self, slots: &[TreaSlot]) {
        let count = slots
            .iter()
            .filter(|s| s.state == 1 && s.build_id == self.id)
            .count() as i32;
        self.placed_count = Some(count);
    }

    pub(crate) fn clear_rival(&mut self) {
        self.rival_id = 0;
        self.rival_start_week = 0;
        self.sabotage = 0;
    }

    pub fn is_open(&self) -> bool {
        if self.id == 0 {
            return false;
        }
        if self.force_open > 0 {
            true
        } else if self.force_open < 0 {
            false
        } else {
            self.open_week >= 0
        }
    }

    /// Clamps info points to [0, info_max] and returns the applied delta (new - old).
    pub fn add_info(&mut self, delta: i32) -> i32 {
        let old = self.info;
        let next = old.saturating_add(delta).clamp(0, self.info_max);
        self.info = next;
        next - old
    }

    /// Adds vigilance clamped to [0, 7] only when the building is open and delta != 0.
    /// Returns the new vigilance value when updated, or 0 when no-op/closed.
    pub fn add_vigilance(&mut self, delta: i32) -> i32 {
        if delta == 0 || !self.is_open() {
            return 0;
        }
        let next = self.vigilance.saturating_add(delta).clamp(0, 7);
        self.vigilance = next;
        next
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RivalRankingDef {
    pub id: i16,
    pub target_points: i32,
    pub var_min: i32,
    pub var_max: i32,
    pub cap: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RivalRankingSlot {
    pub id: i16,
    pub points: i32,
    pub scheduled_weeks: Vec<u16>,
    /// 0 = none, 1 = push to top (+10..=20 above current max), 2 = zero points.
    pub override_flag: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankingResult {
    pub sorted_ids: Vec<i32>,
    pub sorted_pts: Vec<i32>,
    pub player_rank: i32,
}

/// Weekly ranking update + override application + descending sort (ascending ID tie-break).
pub fn run_ranking_week(
    defs: &[RivalRankingDef],
    slots: &mut [RivalRankingSlot],
    week: i32,
    player_points: i32,
    rng: &mut Random,
) -> RankingResult {
    // 1. Weekly scheduled rival point gains
    for (slot, def) in slots.iter_mut().zip(defs.iter()) {
        if slot.id > 0
            && !slot.scheduled_weeks.is_empty()
            && slot.scheduled_weeks.iter().any(|&w| i32::from(w) == week)
        {
            let base = def.target_points / (slot.scheduled_weeks.len() as i32);
            let gain = rng.aoi_random_signed(def.var_min + base, def.var_max + base);
            if gain > 0 {
                slot.points = (slot.points + gain).clamp(0, def.cap);
            }
        }
    }

    // 2. Scan max points across all entries (including player) BEFORE applying overrides
    let any_override = slots.iter().any(|s| s.override_flag > 0);
    if any_override {
        let max_pts = slots
            .iter()
            .map(|s| s.points)
            .chain(std::iter::once(player_points))
            .max()
            .unwrap_or(0);
        for slot in slots.iter_mut() {
            match slot.override_flag {
                1 => {
                    let bonus = rng.aoi_random(10, 20) as i32;
                    slot.points = max_pts + bonus;
                }
                2 => {
                    slot.points = 0;
                }
                _ => {}
            }
            slot.override_flag = 0;
        }
    }

    standings(slots, player_points)
}

pub(crate) fn standings(slots: &[RivalRankingSlot], player_points: i32) -> RankingResult {
    // Player ID -1 wins ties in signed ID order.
    let mut rows: Vec<(i16, i32)> = slots.iter().map(|s| (s.id, s.points)).collect();
    rows.push((-1, player_points));
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let sorted_ids: Vec<i32> = rows.iter().map(|r| i32::from(r.0)).collect();
    let sorted_pts: Vec<i32> = rows.iter().map(|r| r.1).collect();
    let player_rank = sorted_ids
        .iter()
        .position(|&id| id == -1)
        .map(|i| (i + 1) as i32)
        .unwrap_or(50);

    RankingResult {
        sorted_ids,
        sorted_pts,
        player_rank,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RivalWeekOutcome {
    pub active_count: i32,
    pub withdrawn_count: i32,
}

pub(crate) fn rival_difficulty(vars: &mut Vars) -> i32 {
    if vars.get((68, 5)) != 0 {
        return 100;
    }
    let score = vars.get((66, 10));
    let mut value = 0;
    if score > 0 {
        value += (score / 500).clamp(1, 20);
    }
    if vars.get((66, 40)) >= 10 {
        value += (score / 10).clamp(1, 30);
    }
    let count = vars.get((66, 41));
    if count >= 5 {
        value += (count / 5).min(20);
    }
    for (key, cap) in [(11, 50), (12, 30)] {
        let n = vars.get((66, key));
        if n > 0 {
            value += (n / 5).clamp(1, cap);
        }
    }
    value.min(100)
}

fn completes_combo(c: &CampaignState, t: &Tables, tid: i32) -> bool {
    let Some(tr) = t.treasures.iter().find(|tr| tr.id == tid) else {
        return false;
    };
    let held = |name: &String| {
        t.treasures
            .iter()
            .any(|item| item.name == *name && c.loot_held.contains(&item.id))
    };
    t.trea_combos.iter().any(|combo| {
        combo.items.contains(&tr.name) && combo.items.iter().filter(|name| !held(name)).count() == 1
    })
}

pub(crate) fn rival_theft(
    c: &mut CampaignState,
    t: &Tables,
    site: usize,
    award: i32,
    vars: &mut Vars,
    rng: &mut Random,
) {
    let building = &c.buildings[site];
    let mut candidates: Vec<_> = c
        .trea_slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.rival_target(t, building.id))
        .map(|(i, _)| i)
        .collect();
    let difficulty = rival_difficulty(vars);
    if difficulty > 0 && rng.aoi_random_percent((50 + difficulty).min(95), 100) {
        let unseen = |i: usize| {
            c.global_loot_counts
                .get(&c.trea_slots[i].tid)
                .copied()
                .unwrap_or(0)
                == 0
        };
        if candidates.iter().copied().any(unseen) {
            candidates.retain(|&i| unseen(i));
        } else {
            let completes = |i: usize| completes_combo(c, t, c.trea_slots[i].tid);
            if candidates.iter().copied().any(completes) {
                candidates.retain(|&i| completes(i));
            }
        }
    }
    if candidates.is_empty() {
        return;
    }
    let chosen = candidates[rng.aoi_random(0, candidates.len() as u32 - 1) as usize];
    c.trea_slots[chosen].state = 0;
    let b = &mut c.buildings[site];
    b.recount(&c.trea_slots);
    let id = if b.rival_id > 0 {
        b.rival_id
    } else if !t.anonymous_rivals.is_empty() {
        let index = rng.aoi_random(0, t.anonymous_rivals.len() as u32 - 1);
        i32::from(t.anonymous_rivals[index as usize])
    } else {
        return;
    };
    if let Some(rival) = c.rivals.iter_mut().find(|r| i32::from(r.id) == id)
        && let Some(def) = t.rivals.iter().find(|r| r.id == rival.id)
    {
        let points = award.wrapping_mul(vars.get((2, 90))) / 100;
        rival.points = rival.points.saturating_add(points).clamp(0, def.cap);
    }
}

/// Freeze the three pools before withdrawals so rivals cannot return to the same site.
pub fn run_rival_action_week(
    c: &mut CampaignState,
    t: &Tables,
    vars: &mut Vars,
    rng: &mut Random,
) -> RivalWeekOutcome {
    let week = c.week as i32;
    let unlock_23 = vars.get((4, 90)) != 0;
    let difficulty = rival_difficulty(vars);
    let mut occupied: Vec<usize> = Vec::new();
    let mut pool_calm: Vec<u32> = Vec::new();
    let mut pool_alert: Vec<u32> = Vec::new();
    let mut pool_empty: Vec<u32> = Vec::new();

    for (idx, b) in c.buildings.iter_mut().enumerate() {
        if !b.is_open() {
            continue;
        }
        if b.rival_id != 0 {
            occupied.push(idx);
            if b.rival_id > 0 {
                b.rival_id = -1;
            }
        } else {
            if b.id == 23 && !unlock_23 {
                continue;
            }
            if b.placed_count.is_none() && !c.trea_slots.is_empty() {
                b.recount(&c.trea_slots);
            }
            if b.placed_count.unwrap_or(b.info_max) > 0 {
                if b.vigilance == 0 {
                    pool_calm.push(idx as u32);
                } else {
                    pool_alert.push(idx as u32);
                }
            } else {
                pool_empty.push(idx as u32);
            }
        }
    }

    let active_count = occupied.len() as i32;
    let mut withdrawn = 0;
    for idx in occupied {
        let b = &mut c.buildings[idx];
        let sabotaged = std::mem::take(&mut b.sabotage) != 0;
        let long_stay = b.rival_start_week <= week - 4;
        if !sabotaged && long_stay && rng.aoi_random_percent((25 + difficulty / 2).min(90), 100) {
            rival_theft(c, t, idx, 200, vars, rng);
        } else if !sabotaged {
            if long_stay && rng.aoi_random_percent((20 + difficulty).min(90), 100) {
                b.add_vigilance(4);
            }
            if !rng.aoi_random_percent(20, 100) {
                continue;
            }
        }
        c.buildings[idx].clear_rival();
        withdrawn += 1;
    }

    let mut remaining = withdrawn;
    for pool in [&mut pool_calm, &mut pool_alert, &mut pool_empty] {
        if remaining <= 0 || pool.is_empty() {
            continue;
        }
        rng.aoi_card_shuffle(pool, -1);
        for &slot_idx in pool.iter() {
            if remaining <= 0 {
                break;
            }
            let b = &mut c.buildings[slot_idx as usize];
            b.rival_start_week = week;
            b.sabotage = 0;
            b.rival_id = -1;
            remaining -= 1;
        }
    }

    RivalWeekOutcome {
        active_count,
        withdrawn_count: withdrawn,
    }
}

/// Season-start rival placement over eligible open buildings with treasures.
/// Computes rival count `ceil(open_count / 4) + bonus + clamp(diff/20, 1, open - base)` (when diff > 0),
/// then shuffles eligible open buildings (with treasures & not locked #23) via `AoiCardShuffle` and places rivals.
pub fn run_rival_season_start(
    buildings: &mut [BuildSlot],
    has_treasure: &[bool],
    week: i32,
    extra_bonus: i32,
    difficulty_pct: i32,
    unlock_23: bool,
    rng: &mut Random,
) -> usize {
    let open_count = buildings.iter().filter(|b| b.is_open()).count() as i32;
    let mut target = (open_count + 3) / 4 + extra_bonus;
    let clamped_diff = difficulty_pct.clamp(0, 100);
    if clamped_diff > 0 {
        let extra = (clamped_diff / 20).clamp(1, (open_count - target).max(1));
        target += extra;
    }
    let mut pool: Vec<u32> = Vec::new();
    for (idx, b) in buildings.iter().enumerate() {
        if !b.is_open() || b.rival_id != 0 {
            continue;
        }
        if !has_treasure.get(idx).copied().unwrap_or(false) {
            continue;
        }
        if b.id == 23 && !unlock_23 {
            continue;
        }
        pool.push(idx as u32);
    }
    rng.aoi_card_shuffle(&mut pool, -1);
    let place = (target.max(0) as usize).min(pool.len());
    for &idx in pool.iter().take(place) {
        let b = &mut buildings[idx as usize];
        b.rival_id = -1;
        b.rival_start_week = week;
        b.sabotage = 0;
    }
    place
}

/// Vigilance-to-difficulty lookup table.
pub const VIGIL_DIFF_TABLE: [i32; 7] = [0, 1, 2, 4, 6, 8, 15];

/// Room infiltration difficulty computation.
pub struct ActPointInput {
    pub room_base_diff: i32,
    pub obstacle_diff: i32,
    pub act_extra_diff: i32,
    pub pct_mod: i32,
    pub flat_mod: i32,
    pub vigilance: i32,
    pub alarms: i32,
    pub alarm_base: i32,
    pub alarm_step: i32,
    pub rival_diff: i32,
    pub forced_override: Option<i32>,
}

pub fn compute_act_point(inp: &ActPointInput) -> i32 {
    act_point_parts(inp).total()
}

#[derive(Default)]
pub(super) struct Difficulty {
    pub base: i32,
    pub vigilance: i32,
    pub alarm: i32,
    pub rival: i32,
    pub held: i32,
}

impl Difficulty {
    pub fn total(&self) -> i32 {
        (self.base + self.vigilance + self.alarm + self.rival + self.held).max(0)
    }
}

pub(super) fn act_point_parts(inp: &ActPointInput) -> Difficulty {
    if let Some(ovr) = inp.forced_override {
        return Difficulty {
            base: ovr.max(0),
            ..Default::default()
        };
    }
    let raw_sum = inp.room_base_diff + inp.obstacle_diff + inp.act_extra_diff;
    let pct_add = ((inp.pct_mod * raw_sum) / 100 + inp.flat_mod).max(0);
    let vigil_add = if inp.vigilance > 0 {
        VIGIL_DIFF_TABLE[inp.vigilance.clamp(1, 6) as usize]
    } else {
        0
    };
    let alarm_add = if inp.alarms > 0 {
        inp.alarm_base + (inp.alarms - 1) * inp.alarm_step
    } else {
        0
    };
    Difficulty {
        base: raw_sum + pct_add,
        vigilance: vigil_add,
        alarm: alarm_add,
        rival: inp.rival_diff,
        held: 0,
    }
}

/// Percentage choice roll using `aoi_random_percent(percent, 100)`.
pub fn choice_check(percent: i32, rng: &mut Random) -> bool {
    if percent <= 0 {
        return false;
    }
    rng.aoi_random_percent(percent, 100)
}

/// All 26 card effect identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CardEffectId {
    #[default]
    None = 0,
    DoubleVal = 1,
    AddVal = 2,
    SetVal = 3,
    AddCountVal = 4,
    SetCountVal = 5,
    DisableExtraMod = 6,
    SetDiff = 7,
    DoubleDiff = 8,
    DivDiff = 9,
    Transform = 10,
    Use3Draw = 11,
    Hold3AddDiff = 12,
    Use3Return = 13,
    Use3Salvage = 14,
    Hold3AddEnc = 15,
    Use3Power = 16,
    Hold3DivEnc = 17,
    Use2SetVal = 18,
    SetValDiscard = 19,
    SwapHandDiscard = 20,
    HoldAddNoExtra = 21,
    DivDeckSetVal = 22,
    DivDiscardSetVal = 23,
    SwapDeckDiscard = 24,
    ValUseCount = 25,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TargetCard {
    #[default]
    None,
    This,
    Other,
    All,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TargetRoom {
    #[default]
    All,
    Cat(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CardCond {
    #[default]
    None,
    HasOther,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CardComboKind {
    #[default]
    Disabled,
    AllSameKind,
    AllSamePower,
    AllHand,
    AllActor1,
    AllActor2,
    EqualActorPairs,
    Powers1Or5,
    Sum10,
    AnyCards,
    AllDistinct,
    Step1To5,
    SumMod7,
    SkillCount,
    AllJammer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CardComboScale {
    #[default]
    Fixed,
    Count,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ResComboScale {
    #[default]
    Fixed,
    Count,
    Times,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ResComboCond {
    #[default]
    Disabled,
    EveryTurnClear,
    EveryTurnCombo,
    OnlyCards(&'static [CardGroup]),
    EqualCards(&'static [CardGroup]),
    MajorityCard(CardGroup),
    ComboCount(i32),
    TreasureCount,
    ObstacleCategoryCount(i32),
    TotalTurnPoints,
    FullFloorClear,
    BuildingVigilance,
    RivalActive,
    InfoMaxed,
    PreparaUsed,
    CardCount(CardGroup),
    ConsecutiveCards(CardGroup),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardGroup {
    Actor1,
    Actor2,
    Skill,
    Attr(i32),
}

impl CardGroup {
    pub fn matches(self, c: &ComboCardView) -> bool {
        match self {
            Self::Actor1 => c.owner == 1,
            Self::Actor2 => c.owner == 2,
            Self::Skill => c.skill_flag >= 0,
            Self::Attr(attr) => c.attr == attr,
        }
    }
}

/// Card view used during card combo evaluation.
#[derive(Clone, Copy, Debug)]
pub struct ComboCardView {
    pub card_id: i32,
    pub owner: i32,      // 1 = actor_1, 2 = actor_2
    pub attr: i32,       // 1..=5
    pub power: i32,      // effective value
    pub skill_flag: i32, // -1 = normal, >=0 = skill, -2 = jammer
}

/// Evaluate all 14 card combo condition types.
pub fn eval_card_combo_type(
    kind: CardComboKind,
    min_cards: usize,
    selected: &[ComboCardView],
    hand_len: usize,
) -> bool {
    let n = selected.len();
    if n == 0 {
        return false;
    }
    let mut exact_count = false;
    let mut count = n;
    let cond = match kind {
        CardComboKind::AllSameKind => {
            let mut key: Option<(bool, i32)> = None;
            selected.iter().all(|c| {
                let k = if c.skill_flag == -1 {
                    (false, c.attr)
                } else if c.skill_flag >= 0 {
                    (true, c.card_id)
                } else {
                    return false;
                };
                match key {
                    None => {
                        key = Some(k);
                        true
                    }
                    Some(prev) => prev == k,
                }
            })
        }
        CardComboKind::AllSamePower => selected.iter().all(|c| c.power == selected[0].power),
        CardComboKind::AllHand => hand_len > 0 && n == hand_len,
        CardComboKind::AllActor1 => selected.iter().all(|c| c.owner == 1),
        CardComboKind::AllActor2 => selected.iter().all(|c| c.owner == 2),
        CardComboKind::EqualActorPairs => {
            let normal = selected.iter().filter(|c| c.skill_flag == -1);
            count = normal.clone().count();
            let first = normal.clone().filter(|c| c.owner == 1).count();
            let second = normal.filter(|c| c.owner == 2).count();
            first == second
        }
        CardComboKind::Powers1Or5 => {
            selected.iter().all(|c| matches!(c.power, 1 | 5))
                && selected.iter().any(|c| c.power == 1)
                && selected.iter().any(|c| c.power == 5)
        }
        CardComboKind::Sum10 => selected.iter().map(|c| c.power).sum::<i32>() == 10,
        CardComboKind::AnyCards => true,
        CardComboKind::AllDistinct => {
            let mut seen = std::collections::BTreeSet::new();
            selected
                .iter()
                .all(|c| seen.insert((c.card_id, c.owner, c.attr)))
        }
        CardComboKind::Step1To5 => {
            let mut counts = [0usize; 5];
            for c in selected {
                if (1..=5).contains(&c.power) {
                    counts[(c.power - 1) as usize] += 1;
                }
            }
            counts.iter().all(|&x| x == 1)
        }
        CardComboKind::SumMod7 => {
            exact_count = true;
            selected.iter().map(|c| c.power).sum::<i32>() % 10 == 7
        }
        CardComboKind::SkillCount => {
            selected.iter().filter(|c| c.skill_flag >= 0).count() >= min_cards
        }
        CardComboKind::AllJammer => selected.iter().all(|c| c.skill_flag == -2),
        CardComboKind::Disabled => false,
    };
    if !cond {
        return false;
    }

    if exact_count {
        count == min_cards
    } else {
        count >= min_cards
    }
}

/// Evaluate card combo effect scaling modes (fixed, count, power).
pub fn eval_card_combo_eff(mode: CardComboScale, base: i32, selected: &[ComboCardView]) -> i32 {
    match mode {
        CardComboScale::Count => (selected.len() as i32) * base,
        CardComboScale::Power => selected.last().map(|c| c.power).unwrap_or(0) * base,
        _ => base,
    }
}

/// Evaluate result combo effect scaling modes (fixed, card count, trigger count).
pub fn eval_res_combo_eff(mode: ResComboScale, base: i32, card_count: i32, times: i32) -> i32 {
    match mode {
        ResComboScale::Count => base * card_count,
        ResComboScale::Times => base * times,
        _ => base,
    }
}

/// Fixed 200-slot treasure table entry allocation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreaSlot {
    pub tid: i32,
    pub state: i32, // 0=none, 1=placed in building, 2=acquired
    pub build_id: i32,
    pub floor: i32,
    pub gx: i32,
    pub gy: i32,
}

impl TreaSlot {
    pub(crate) fn rival_target(&self, t: &Tables, building: i32) -> bool {
        self.state == 1
            && self.build_id == building
            && !t.protected_treasures.contains(&self.tid)
            && t.treasures.iter().any(|tr| tr.id == self.tid)
    }

    pub(crate) fn placed_in(&self, room: &super::tables::RoomDef) -> bool {
        // Slots store (row, column), while route positions use (column, row).
        let cell = (self.gy, self.gx);
        self.state == 1
            && self.build_id == room.build_id
            && self.floor == room.floor
            && (cell == (room.gx, room.gy) || room.other_positions.contains(&cell))
    }

    /// Held in current campaign iff `state == 2 && build_id == 0`.
    pub fn is_held(&self) -> bool {
        self.state == 2 && self.build_id == 0
    }
}

fn tags_match(a: &str, b: &str) -> bool {
    if a.starts_with('*') || b.starts_with('*') {
        return true;
    }
    let overlap = a.trim_start_matches('!').split('|').any(|tag| {
        b.trim_start_matches('!')
            .split('|')
            .any(|other| other == tag)
    });
    overlap ^ a.starts_with('!') ^ b.starts_with('!')
}

pub fn place_season_treasures(
    t: &super::tables::Tables,
    slots: &mut Vec<TreaSlot>,
    season: i32,
    rng: &mut Random,
) {
    let index = season.clamp(1, 6) as usize - 1;
    slots.retain(|s| match s.state {
        0 => false,
        1 => t
            .treasures
            .iter()
            .any(|tr| tr.id == s.tid && tr.seasons[index] != 0 && !tr.redistribute),
        _ => true,
    });
    let mut order: Vec<_> = (0..t.treasures.len() as u32).collect();
    rng.aoi_card_shuffle(&mut order, 5);
    let mut pool: Vec<_> = order
        .into_iter()
        .map(|i| &t.treasures[i as usize])
        .filter(|tr| tr.seasons[index] != 0 && !slots.iter().any(|s| s.tid == tr.id))
        .take(200)
        .collect();
    let sites = &t.treasure_sites;
    let mut counts: Vec<_> = sites
        .iter()
        .map(|site| {
            let room = &t.rooms[site.room];
            slots
                .iter()
                .filter(|s| {
                    s.state == 1
                        && (s.build_id, s.floor, s.gx, s.gy)
                            == (room.build_id, room.floor, site.gx, site.gy)
                })
                .count() as i32
        })
        .collect();
    let mut visit: Vec<_> = (0..sites.len() as u32).collect();
    rng.aoi_card_shuffle(&mut visit, 5);
    for level in 0.. {
        let mut pending = false;
        for (turn, &i) in visit.iter().enumerate() {
            let i = i as usize;
            let count = &mut counts[i];
            // Capacity follows the pass ordinal, while eligibility follows the shuffled site.
            if *count >= t.rooms[sites[turn].room].treasure_capacity {
                continue;
            }
            if *count > level {
                pending = true;
                continue;
            }
            let site = &sites[i];
            let room = &t.rooms[site.room];
            let [min, max] = room.treasure_rank;
            let Some(pos) = pool.iter().position(|tr| {
                (min..=max).contains(&tr.placement_rank)
                    && tags_match(&tr.placement_tags, &room.special)
            }) else {
                *count = i32::MAX;
                continue;
            };
            if slots.len() == 200 {
                return;
            }
            let tr = pool.remove(pos);
            slots.push(TreaSlot {
                tid: tr.id,
                state: 1,
                build_id: room.build_id,
                floor: room.floor,
                gx: site.gx,
                gy: site.gy,
            });
            *count += 1;
            pending = true;
        }
        if !pending {
            break;
        }
    }
}

pub fn trea_data_create(table: &mut Vec<TreaSlot>, tid: i32) -> Option<usize> {
    if let Some(pos) = table.iter().position(|s| s.tid == tid) {
        return Some(pos);
    }
    if let Some(pos) = table.iter().position(|s| s.tid == 0) {
        table[pos].tid = tid;
        return Some(pos);
    }
    if table.len() < 200 {
        table.push(TreaSlot {
            tid,
            ..Default::default()
        });
        return Some(table.len() - 1);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_leaf_rules_match_oracle() {
        for (bid, open_w, force_o, expected) in [
            (3, 0, 0, true),
            (3, -1, 0, false),
            (3, -1, 1, true),
            (3, 5, -1, false),
            (3, 0, -1, false),
            (0, 0, 1, false),
        ] {
            let b = BuildSlot {
                id: bid,
                open_week: open_w,
                force_open: force_o,
                ..Default::default()
            };
            assert_eq!(b.is_open(), expected);
        }

        for (init_info, delta, exp_ret, exp_new) in [
            (0, 2, 2, 2),
            (7, 5, 2, 9),
            (2, -5, -2, 0),
            (9, 1, 0, 9),
            (4, 0, 0, 4),
        ] {
            let mut b = BuildSlot {
                id: 3,
                info: init_info,
                info_max: 9,
                ..Default::default()
            };
            assert_eq!(b.add_info(delta), exp_ret);
            assert_eq!(b.info, exp_new);
        }

        for (open_w, force_o, init_v, delta, exp_ret, exp_new) in [
            (0, 0, 0, 4, 4, 4),
            (0, 0, 5, 4, 7, 7),
            (0, 0, 2, -5, 0, 0),
            (-1, 0, 2, 4, 0, 2),
            (-1, 1, 2, 4, 6, 6),
            (0, -1, 2, 4, 0, 2),
            (0, 0, 3, 0, 0, 3),
        ] {
            let mut b = BuildSlot {
                id: 3,
                open_week: open_w,
                force_open: force_o,
                vigilance: init_v,
                ..Default::default()
            };
            assert_eq!(b.add_vigilance(delta), exp_ret);
            assert_eq!(b.vigilance, exp_new);
        }
    }

    // Each fixture starts with a fresh seed and consumes less than one MT block.
    fn assert_draws(rng: &Random, seed: u32, expected: usize) {
        let state = serde_json::to_value(rng).unwrap();
        assert_eq!(state["index"], expected, "draw count for seed={seed}");
    }

    #[test]
    fn ranking_transaction_matches_oracle_seeds() {
        let defs = vec![
            RivalRankingDef {
                id: 1,
                target_points: 400,
                var_min: -10,
                var_max: 30,
                cap: 2000,
            },
            RivalRankingDef {
                id: 2,
                target_points: 500,
                var_min: 0,
                var_max: 0,
                cap: 2000,
            },
            RivalRankingDef {
                id: 3,
                target_points: 500,
                var_min: 0,
                var_max: 0,
                cap: 2000,
            },
            RivalRankingDef {
                id: 4,
                target_points: 500,
                var_min: 0,
                var_max: 0,
                cap: 2000,
            },
            RivalRankingDef {
                id: 5,
                target_points: 500,
                var_min: 0,
                var_max: 0,
                cap: 2000,
            },
            RivalRankingDef {
                id: 6,
                target_points: 500,
                var_min: 0,
                var_max: 0,
                cap: 2000,
            },
        ];
        type RankCase = (u32, [i32; 7], [i32; 7], i32, u32);
        let cases: [RankCase; 3] = [
            (
                1,
                [6, -1, 2, 1, 3, 4, 5],
                [910, 500, 500, 492, 450, 450, 0],
                2,
                0x0d3639c7,
            ),
            (
                42,
                [6, 1, -1, 2, 3, 4, 5],
                [918, 527, 500, 500, 450, 450, 0],
                3,
                0x78454b4c,
            ),
            (
                2026,
                [6, 1, -1, 2, 3, 4, 5],
                [918, 502, 500, 500, 450, 450, 0],
                3,
                0x505003f4,
            ),
        ];
        for (seed, exp_ids, exp_pts, exp_rank, exp_next_mt) in cases {
            let mut slots = vec![
                RivalRankingSlot {
                    id: 1,
                    points: 300,
                    scheduled_weeks: vec![10, 15],
                    override_flag: 0,
                },
                RivalRankingSlot {
                    id: 2,
                    points: 500,
                    scheduled_weeks: vec![12],
                    override_flag: 0,
                },
                RivalRankingSlot {
                    id: 3,
                    points: 450,
                    scheduled_weeks: vec![12],
                    override_flag: 0,
                },
                RivalRankingSlot {
                    id: 4,
                    points: 450,
                    scheduled_weeks: vec![12],
                    override_flag: 0,
                },
                RivalRankingSlot {
                    id: 5,
                    points: 900,
                    scheduled_weeks: vec![12],
                    override_flag: 2,
                },
                RivalRankingSlot {
                    id: 6,
                    points: 100,
                    scheduled_weeks: vec![12],
                    override_flag: 1,
                },
            ];
            let mut rng = Random::new(seed);
            let res = run_ranking_week(&defs, &mut slots, 10, 500, &mut rng);
            assert_eq!(res.sorted_ids, exp_ids);
            assert_eq!(res.sorted_pts, exp_pts);
            assert_eq!(res.player_rank, exp_rank);
            assert!(slots.iter().all(|s| s.override_flag == 0));
            assert_draws(&rng, seed, 2);
            assert_eq!(rng.aoi_random(0, 0x7fff_ffff), exp_next_mt);
        }
    }

    #[test]
    fn rival_action_week_matches_oracle_seeds() {
        let make_buildings = || {
            vec![
                BuildSlot {
                    id: 3,
                    info_max: 1,
                    open_week: 0,
                    vigilance: 1,
                    rival_id: -1,
                    rival_start_week: 10,
                    ..Default::default()
                },
                BuildSlot {
                    id: 13,
                    info_max: 1,
                    open_week: 0,
                    vigilance: 0,
                    rival_id: 0,
                    rival_start_week: 0,
                    ..Default::default()
                },
                BuildSlot {
                    id: 15,
                    info_max: 1,
                    open_week: 0,
                    vigilance: 2,
                    rival_id: 0,
                    rival_start_week: 0,
                    ..Default::default()
                },
                BuildSlot {
                    id: 25,
                    visited: 0,
                    open_week: 0,
                    vigilance: 0,
                    rival_id: 0,
                    rival_start_week: 0,
                    ..Default::default()
                },
                BuildSlot {
                    id: 10,
                    info_max: 1,
                    open_week: 0,
                    vigilance: 0,
                    rival_id: -1,
                    rival_start_week: 9,
                    ..Default::default()
                },
                BuildSlot {
                    id: 11,
                    info_max: 1,
                    open_week: 0,
                    vigilance: 0,
                    rival_id: -1,
                    rival_start_week: 8,
                    ..Default::default()
                },
            ]
        };
        type RivalCase = (u32, i32, u32, [(i32, i32); 6]);
        let cases: [RivalCase; 5] = [
            (
                1,
                0,
                0x22f28abf,
                [(-1, 10), (0, 0), (0, 0), (0, 0), (-1, 9), (-1, 8)],
            ),
            (
                7,
                1,
                0x5ec6db51,
                [(-1, 10), (-1, 10), (0, 0), (0, 0), (0, 0), (-1, 8)],
            ),
            (
                42,
                0,
                0x39f21df8,
                [(-1, 10), (0, 0), (0, 0), (0, 0), (-1, 9), (-1, 8)],
            ),
            (
                99,
                1,
                0x647cb3bb,
                [(-1, 10), (-1, 10), (0, 0), (0, 0), (-1, 9), (0, 0)],
            ),
            (
                2026,
                1,
                0x3a4341cf,
                [(0, 0), (-1, 10), (0, 0), (0, 0), (-1, 9), (-1, 8)],
            ),
        ];
        for (seed, exp_w, exp_next_mt, exp_slots) in cases {
            let mut c = CampaignState {
                buildings: make_buildings(),
                week: 10,
                ..Default::default()
            };
            let mut rng = Random::new(seed);
            let out =
                run_rival_action_week(&mut c, &Tables::default(), &mut Vars::default(), &mut rng);
            let b = c.buildings;
            assert_eq!(out.withdrawn_count, exp_w, "seed={seed}");
            assert_eq!(out.active_count, 3, "seed={seed}");
            let got: Vec<(i32, i32)> = b.iter().map(|s| (s.rival_id, s.rival_start_week)).collect();
            assert_eq!(got, exp_slots, "seed={seed}");
            assert_draws(&rng, seed, 3);
            assert_eq!(rng.aoi_random(0, 0x7fff_ffff), exp_next_mt, "seed={seed}");
        }
    }

    #[test]
    fn season_treasures_respect_existing_slots_filters_and_capacity() {
        use crate::tables::{RoomDef, Tables, TreasureDef, TreasureSite};
        let mut t = Tables::default();
        t.rooms.push(RoomDef {
            build_id: 4,
            floor: 2,
            special: "blue|green".into(),
            treasure_rank: [2, 3],
            treasure_capacity: 2,
            ..Default::default()
        });
        t.treasure_sites.push(TreasureSite {
            room: 0,
            gx: 3,
            gy: 5,
        });
        for id in 1..=8 {
            t.treasures.push(TreasureDef {
                desc: String::new(),
                id,
                name: format!("Item {id}"),
                rank: 0,
                category: String::new(),
                points: 0,
                growth_points: 0,
                placement_tags: if id == 5 { "red" } else { "blue" }.into(),
                placement_rank: if id == 6 { 4 } else { 2 },
                seasons: if id == 7 { [1, 0, 0, 0, 0, 0] } else { [1; 6] },
                redistribute: id != 2,
            });
        }
        let placed = |tid| TreaSlot {
            tid,
            state: 1,
            build_id: 4,
            floor: 2,
            gx: 3,
            gy: 5,
        };
        let held = TreaSlot {
            tid: 1,
            state: 2,
            ..Default::default()
        };
        let mut slots = vec![
            held.clone(),
            placed(2),
            placed(7),
            TreaSlot {
                tid: 3,
                ..Default::default()
            },
            placed(4),
        ];
        let mut rng = Random::new(42);
        place_season_treasures(&t, &mut slots, 2, &mut rng);
        assert_eq!(slots.len(), 3);
        assert_eq!(slots[..2], [held.clone(), placed(2)]);
        assert!([3, 4, 8].contains(&slots[2].tid));
        assert_eq!(slots[2], placed(slots[2].tid));
        t.treasures[3].seasons = [0; 6];
        t.treasures[7].seasons = [0; 6];
        place_season_treasures(&t, &mut slots, 3, &mut rng);
        assert_eq!(slots, [held, placed(2), placed(3)]);
    }

    #[test]
    fn rival_season_start_matches_oracle_seeds() {
        let cases: [(u32, [i32; 8], u32); 3] = [
            (1, [0, 0, -1, 0, 0, -1, 0, 0], 1624984009),
            (42, [-1, 0, 0, 0, 0, 0, 0, -1], 606076108),
            (2026, [0, 0, 0, 0, 0, -1, -1, 0], 1777942897),
        ];
        for (seed, exp_rivals, exp_next_mt) in cases {
            let mut b: Vec<BuildSlot> = (1..=8)
                .map(|id| BuildSlot {
                    id,
                    open_week: 0,
                    ..Default::default()
                })
                .collect();
            let has_tr = vec![true; 8];
            let mut rng = Random::new(seed);
            let placed = run_rival_season_start(&mut b, &has_tr, 1, 0, 0, false, &mut rng);
            assert_eq!(placed, 2);
            let got: Vec<i32> = b.iter().map(|s| s.rival_id).collect();
            assert_eq!(got, exp_rivals, "seed={seed}");
            assert_draws(&rng, seed, 7);
            assert_eq!(rng.aoi_random(0, 0x7fff_ffff), exp_next_mt, "seed={seed}");
        }
    }

    #[test]
    fn act_point_and_choice_check_match_oracle() {
        for (vigil, pct, flat, base_d, obs_d, extra_d, exp) in [
            (0, 0, 0, 5, 2, 1, 8),
            (1, 0, 0, 5, 0, 0, 6),
            (3, 0, 0, 5, 0, 0, 9),
            (6, 0, 0, 5, 0, 0, 20),
            (9, 0, 0, 5, 0, 0, 20),
            (2, 50, 1, 10, 0, 0, 18),
        ] {
            let got = compute_act_point(&ActPointInput {
                room_base_diff: base_d,
                obstacle_diff: obs_d,
                act_extra_diff: extra_d,
                pct_mod: pct,
                flat_mod: flat,
                vigilance: vigil,
                alarms: 0,
                alarm_base: 0,
                alarm_step: 0,
                rival_diff: 0,
                forced_override: None,
            });
            assert_eq!(got, exp);
        }

        let choice_cases: [(u32, [bool; 5], u32); 3] = [
            (1, [false, true, false, true, true], 586320575),
            (42, [false, true, true, true, true], 972168696),
            (2026, [false, true, false, true, true], 977486287),
        ];
        for (seed, exp, exp_mt) in choice_cases {
            let mut rng = Random::new(seed);
            let got: Vec<bool> = [0, 25, 50, 75, 100]
                .into_iter()
                .map(|pct| choice_check(pct, &mut rng))
                .collect();
            assert_eq!(got, exp, "seed={seed}");
            assert_eq!(rng.aoi_random(0, 0x7fff_ffff), exp_mt, "seed={seed}");
        }
    }

    #[test]
    fn card_combos_effects_and_treasures_match_oracle() {
        let mk = |id, owner, attr, power, sk| ComboCardView {
            card_id: id,
            owner,
            attr,
            power,
            skill_flag: sk,
        };

        let only15 = [mk(1, 1, 1, 1, -1), mk(2, 1, 2, 5, -1), mk(6, 2, 3, 1, -1)];
        let sum15 = [mk(1, 1, 1, 5, -1), mk(2, 1, 2, 5, -1), mk(6, 2, 3, 5, -1)];
        assert!(eval_card_combo_type(
            CardComboKind::Powers1Or5,
            3,
            &only15,
            5
        ));
        assert!(!eval_card_combo_type(
            CardComboKind::Powers1Or5,
            3,
            &sum15,
            5
        ));
        let sum15_bad = [mk(1, 1, 1, 6, -1), mk(2, 1, 2, 4, -1), mk(6, 2, 3, 5, -1)];
        assert!(!eval_card_combo_type(
            CardComboKind::Powers1Or5,
            3,
            &sum15_bad,
            5
        ));

        // SumMod7 requires sum % 10 == 7 AND exact count == min_cards
        let mod7_2 = [mk(1, 1, 1, 4, -1), mk(2, 1, 2, 3, -1)];
        let mod7_3 = [mk(1, 1, 1, 4, -1), mk(2, 1, 2, 3, -1), mk(3, 1, 3, 10, -1)];
        assert!(eval_card_combo_type(CardComboKind::SumMod7, 2, &mod7_2, 5));
        assert!(!eval_card_combo_type(CardComboKind::SumMod7, 2, &mod7_3, 5));
        assert!(eval_card_combo_type(CardComboKind::SumMod7, 3, &mod7_3, 5));

        // Skills and jammers
        let sk_mix = [mk(21, 1, 1, 0, 0), mk(24, 1, 2, 0, 1), mk(1, 1, 3, 3, -1)];
        assert!(eval_card_combo_type(
            CardComboKind::SkillCount,
            2,
            &sk_mix,
            5
        ));
        assert!(!eval_card_combo_type(
            CardComboKind::SkillCount,
            3,
            &sk_mix,
            5
        ));
        let jammers = [mk(51, 0, 0, 0, -2), mk(51, 0, 0, 0, -2)];
        assert!(eval_card_combo_type(
            CardComboKind::AllJammer,
            2,
            &jammers,
            5
        ));

        // CardComboEff modes: (10, 15, 10)
        assert_eq!(eval_card_combo_eff(CardComboScale::Fixed, 10, &sum15), 10);
        assert_eq!(eval_card_combo_eff(CardComboScale::Count, 5, &sum15), 15);
        assert_eq!(eval_card_combo_eff(CardComboScale::Power, 2, &sum15), 10);

        // ResComboEff + TreaDataCreate + TreaHave
        assert_eq!(eval_res_combo_eff(ResComboScale::Fixed, 200, 3, 4), 200);
        assert_eq!(eval_res_combo_eff(ResComboScale::Count, 20, 3, 4), 60);
        assert_eq!(eval_res_combo_eff(ResComboScale::Times, 50, 3, 4), 200);
        let mut ttbl = Vec::new();
        let i0 = trea_data_create(&mut ttbl, 42).unwrap();
        assert_eq!(i0, 0);
        assert_eq!(trea_data_create(&mut ttbl, 42), Some(0));
        ttbl[0].state = 1;
        ttbl[0].build_id = 3;
        assert!(!ttbl[0].is_held());
        ttbl[0].state = 2;
        ttbl[0].build_id = 0;
        assert!(ttbl[0].is_held());
    }
}
