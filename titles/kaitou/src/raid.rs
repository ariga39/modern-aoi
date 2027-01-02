use super::{
    campaign::{CampaignState, DeckCard, PlayedTurn, RaidOutcome, RaidState},
    rules::{
        ActPointInput, BuildSlot, CardCond, CardEffectId, ComboCardView, Difficulty, ResComboCond,
        TargetCard, TargetRoom, act_point_parts, choice_check, eval_card_combo_eff,
        eval_card_combo_type, eval_res_combo_eff, trea_data_create,
    },
    tables::{ResComboDef, RoomDef, RoomTypeDef, Tables},
};
use aoi_core::vm::prng::Random;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct ComboEval {
    pub triggered_ids: Vec<i32>,
    pub triggered_names: Vec<String>,
    pub power_bonus: i32,
    pub point_bonus: i32,
}

#[derive(Clone, Debug, Default)]
pub struct RaidSettlement {
    pub arrested: bool,
    pub rooms_cleared: i32,
    pub room_points: i32,
    pub treasure_points: i32,
    pub res_combo_points: i32,
    pub trea_combo_points: i32,
    pub total_points: i32,
    pub res_combo_names: Vec<String>,
    pub trea_combo_names: Vec<String>,
    pub treasure_names: Vec<String>,
}

pub fn building_rooms(t: &Tables, build_id: i32) -> Vec<&RoomDef> {
    t.rooms.iter().filter(|r| r.build_id == build_id).collect()
}

pub fn start_raid(
    c: &mut CampaignState,
    t: &Tables,
    build_id: i32,
    rng: &mut Random,
) -> Result<(), String> {
    let rooms = building_rooms(t, build_id);
    if rooms.is_empty() {
        return Err(format!("building {build_id} has no rooms"));
    }
    let mut deck: Vec<DeckCard> = c.deck.iter().filter(|d| d.enabled).cloned().collect();
    if deck.is_empty() {
        deck = c.deck.clone();
    }
    if deck.is_empty() {
        return Err("empty deck".into());
    }
    // Shuffle using Aoi5 Fisher-Yates (AoiCardShuffle)
    let mut order: Vec<u32> = (0..deck.len() as u32).collect();
    rng.aoi_card_shuffle(&mut order, -1);
    let mut shuffled: Vec<DeckCard> = order
        .into_iter()
        .map(|i| deck[i as usize].clone())
        .collect();
    let mut hand = Vec::new();
    for _ in 0..5 {
        if let Some(card) = shuffled.pop() {
            hand.push(card);
        }
    }
    let start_floor = rooms[0].floor;
    c.target_building = Some(build_id);
    c.raid = Some(RaidState {
        build_id,
        floor: start_floor,
        current_room_id: rooms[0].id,
        visited_rooms: BTreeSet::from([rooms[0].id]),
        deck: shuffled,
        hand,
        last_outcome: RaidOutcome::Started,
        ..Default::default()
    });
    if let Some(b) = c.buildings.iter_mut().find(|b| b.id == build_id) {
        b.visited += 1;
    }
    Ok(())
}

pub fn current_room<'a>(r: &RaidState, t: &'a Tables) -> Option<&'a RoomDef> {
    let rooms = building_rooms(t, r.build_id);
    rooms.get(r.room_index).copied()
}

pub fn room_display_name(room: &RoomDef, info_points: i32, info_max: i32) -> &str {
    if room.sprite_id == 507 || (info_max > 0 && info_points >= info_max) {
        &room.name_known
    } else if info_points > 0 {
        &room.name_mid
    } else {
        &room.name_unknown
    }
}

pub fn adjacent_rooms<'a>(r: &RaidState, t: &'a Tables) -> Vec<&'a RoomDef> {
    let rooms = building_rooms(t, r.build_id);
    if t.routes.is_empty() {
        return rooms.get(r.room_index + 1).copied().into_iter().collect();
    }
    let floor: Vec<_> = rooms.into_iter().filter(|rm| rm.floor == r.floor).collect();
    floor_links(&floor, t, r.current_room_id)
}

fn floor_links<'a>(floor: &[&'a RoomDef], t: &Tables, id: i32) -> Vec<&'a RoomDef> {
    let Some(idx) = floor.iter().position(|rm| rm.id == id) else {
        return vec![];
    };
    let r = floor[idx];
    t.routes
        .iter()
        .filter(|row| {
            row.build_id == r.build_id && row.floor == r.floor && row.room_idx == idx as i32
        })
        .flat_map(|row| &row.edges)
        .filter_map(|(i, _)| floor.get(*i).copied())
        .filter(|rm| rm.id != id)
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Execute {
    Move(i32),
    Encounter,
}

pub(super) fn execute_decision(r: &RaidState, t: &Tables) -> Option<Execute> {
    if r.finished {
        None
    } else if r.pending_retreat_or_move {
        default_move(r, t).map(Execute::Move)
    } else if !r.selected_cards.is_empty() && current_room(r, t).is_some() {
        Some(Execute::Encounter)
    } else {
        None
    }
}

/// Take the first step on a shortest route to an uncleared room.
pub fn default_move(r: &RaidState, t: &Tables) -> Option<i32> {
    let floor: Vec<_> = building_rooms(t, r.build_id)
        .into_iter()
        .filter(|rm| rm.floor == r.floor)
        .collect();
    let mut seen = BTreeSet::from([r.current_room_id]);
    let mut queue = std::collections::VecDeque::from([(r.current_room_id, None)]);
    while let Some((id, first)) = queue.pop_front() {
        for next in floor_links(&floor, t, id) {
            if !seen.insert(next.id) {
                continue;
            }
            let step = first.or(Some(next.id));
            if !r.cleared_rooms.contains(&next.id) {
                return step;
            }
            queue.push_back((next.id, step));
        }
    }
    None
}

fn enter(r: &mut RaidState, t: &Tables, room: &RoomDef) {
    r.room_index = building_rooms(t, r.build_id)
        .iter()
        .position(|x| x.id == room.id)
        .unwrap();
    r.current_room_id = room.id;
    r.floor = room.floor;
    r.visited_rooms.insert(room.id);
    r.pending_retreat_or_move = r.cleared_rooms.contains(&room.id);
}

pub fn move_room(r: &mut RaidState, t: &Tables, id: i32) -> Result<(), String> {
    if r.finished || !r.pending_retreat_or_move {
        return Err("clear the current room first".into());
    }
    let room = adjacent_rooms(r, t)
        .into_iter()
        .find(|rm| rm.id == id)
        .ok_or("not adjacent")?;
    enter(r, t, room);
    Ok(())
}

fn advance(r: &mut RaidState, t: &Tables, room: &RoomDef) {
    let rooms = building_rooms(t, r.build_id);
    let complete = rooms
        .iter()
        .filter(|rm| rm.floor == r.floor)
        .all(|rm| r.cleared_rooms.contains(&rm.id));
    if complete || matches!(room.special.as_str(), "stairs" | "exit") {
        if let Some(next) = rooms
            .into_iter()
            .filter(|rm| rm.floor > r.floor)
            .min_by_key(|rm| rm.floor)
        {
            enter(r, t, next);
        } else {
            r.finished = true;
        }
        return;
    }
    let options = adjacent_rooms(r, t);
    let mut fresh = options
        .iter()
        .filter(|rm| !r.cleared_rooms.contains(&rm.id));
    match (fresh.next(), fresh.next()) {
        (Some(next), None) => enter(r, t, next),
        _ => r.pending_retreat_or_move = true,
    }
}

pub(super) fn obstacle<'a>(room: &RoomDef, t: &'a Tables) -> Option<&'a RoomTypeDef> {
    t.room_types
        .iter()
        .find(|rt| rt.id == room.obstacle_id)
        .or_else(|| {
            t.room_types
                .iter()
                .find(|rt| !room.obstacle_name.is_empty() && rt.name == room.obstacle_name)
        })
}

#[derive(Default)]
struct Effects<'a> {
    disabled: bool,
    extra_power: i32,
    diff: i32,
    encounter: i32,
    active: Vec<(usize, &'a crate::tables::CardDef)>,
}

fn effects<'a>(r: &RaidState, t: &'a Tables, room: &RoomDef) -> Effects<'a> {
    let category = obstacle(room, t).map_or(0, |rt| rt.category_id);
    category_effects(r, t, room, category)
}

fn category_effects<'a>(
    r: &RaidState,
    t: &'a Tables,
    room: &RoomDef,
    category: i32,
) -> Effects<'a> {
    use CardEffectId::*;
    let mut result = Effects {
        encounter: room.enc_rate,
        ..Default::default()
    };
    let mut selected = 0;
    let mut held = BTreeSet::new();
    let mut difficulty_groups = BTreeMap::new();
    let mut used = BTreeSet::new();
    for card in &r.hand {
        let playing = r.selected_cards.contains(&card.instance_id);
        let index = selected;
        selected += usize::from(playing);
        let Some(def) = t.cards.iter().find(|d| d.id == card.card_id) else {
            continue;
        };
        if matches!(def.target_room, TargetRoom::Cat(id) if id != category) {
            continue;
        }
        let effect = def.effect;
        let param = def.effect_param;
        let copies = || r.hand.iter().filter(|x| x.card_id == card.card_id);
        let count_selected = |selected: bool| {
            copies()
                .filter(|x| r.selected_cards.contains(&x.instance_id) == selected)
                .count()
        };
        if effect == HoldAddNoExtra && !playing {
            result.extra_power += param;
        }
        if effect == Hold3AddDiff && !playing {
            let group = if def.skill_flag == -1 {
                (false, def.attr)
            } else {
                (true, def.id)
            };
            let count = difficulty_groups.entry(group).or_insert(0);
            *count += 1;
            if *count == 3 {
                result.diff += param;
            }
        }
        if held.insert(card.card_id) {
            match effect {
                Hold3AddEnc if copies().count() >= 3 => result.encounter += param,
                Hold3DivEnc if copies().count() >= 3 => result.encounter /= param.max(1),
                _ => {}
            }
        }
        if !playing {
            continue;
        }
        match effect {
            DisableExtraMod | HoldAddNoExtra => result.disabled = true,
            Use3Draw | Use3Return | Use3Salvage | Use3Power
                if count_selected(true) < 3 || !used.insert(card.card_id) =>
            {
                continue;
            }
            Use2SetVal if count_selected(true) < 2 => continue,
            _ => {}
        }
        result.active.push((index, def));
    }
    result.encounter = result.encounter.clamp(0, 100);
    result
}

pub fn target_difficulty(c: &CampaignState, r: &RaidState, t: &Tables) -> i32 {
    preview_difficulty(c, r, t).total()
}

pub(super) fn preview_difficulty(c: &CampaignState, r: &RaidState, t: &Tables) -> Difficulty {
    let Some(room) = current_room(r, t) else {
        return Difficulty {
            base: 1,
            ..Default::default()
        };
    };
    difficulty(c, r, t, obstacle(room, t), room, &effects(r, t, room))
}

fn difficulty(
    c: &CampaignState,
    r: &RaidState,
    t: &Tables,
    rt: Option<&RoomTypeDef>,
    room: &RoomDef,
    fx: &Effects,
) -> Difficulty {
    let base = room.base_diff;
    let rt_mod = rt.map_or(0, |rt| rt.diff_base);
    let b = c.buildings.iter().find(|b| b.id == r.build_id);
    let vigil = b.map(|s| s.vigilance).unwrap_or(0);
    let rival_diff = match b.filter(|b| b.is_open()).map_or(0, |b| b.rival_id) {
        0 => 0,
        id => {
            let base = if id < 0 {
                2
            } else {
                t.rivals
                    .iter()
                    .find(|row| i32::from(row.id) == id)
                    .map_or(0, |row| row.difficulty)
            };
            base.saturating_add(c.raid_diff_mod).clamp(0, 30)
        }
    };
    let mut parts = act_point_parts(&ActPointInput {
        room_base_diff: base,
        obstacle_diff: rt_mod,
        act_extra_diff: 0,
        pct_mod: 0,
        flat_mod: 0,
        vigilance: vigil,
        alarms: r.alarms_triggered,
        alarm_base: t.alarm_difficulty.0,
        alarm_step: t.alarm_difficulty.1,
        rival_diff,
        forced_override: r.difficulty_override,
    });
    if fx.disabled {
        parts = Difficulty {
            base: parts.base,
            ..Default::default()
        };
    }
    parts.held = fx.diff;
    for (_, def) in &fx.active {
        parts.base = match def.effect {
            CardEffectId::SetDiff => def.effect_param,
            CardEffectId::DoubleDiff => parts.base * 2,
            CardEffectId::DivDiff => parts.base / def.effect_param.max(1),
            _ => parts.base,
        };
    }
    parts.base = parts.base.max(0);
    parts
}

fn to_combo_view(dc: &DeckCard, t: &Tables) -> ComboCardView {
    if let Some(def) = t.cards.iter().find(|d| d.id == dc.card_id) {
        return ComboCardView {
            card_id: dc.card_id,
            owner: def.owner,
            attr: def.attr,
            skill_flag: def.skill_flag,
            power: dc.power,
        };
    }
    let (owner, attr, skill_flag) = if (1..=5).contains(&dc.card_id) {
        (1, dc.card_id, -1)
    } else if (6..=10).contains(&dc.card_id) {
        (2, dc.card_id - 5, -1)
    } else if let Some(skill) = crate::tables::skill_index(dc.card_id) {
        (0, dc.card_id, skill as i32)
    } else {
        (0, 0, -2)
    };
    ComboCardView {
        card_id: dc.card_id,
        owner,
        attr,
        power: dc.power,
        skill_flag,
    }
}

/// Evaluate the loaded card combo rules and their effect scaling modes.
pub fn eval_card_combos(selected: &[&DeckCard], hand_len: usize, t: &Tables) -> ComboEval {
    let views: Vec<_> = selected.iter().map(|card| to_combo_view(card, t)).collect();
    combo_views(&views, hand_len, t)
}
fn combo_views(views: &[ComboCardView], hand_len: usize, t: &Tables) -> ComboEval {
    let mut eval = ComboEval::default();
    for row in &t.card_combos {
        if eval_card_combo_type(row.kind, row.min_cards.max(0) as usize, views, hand_len) {
            eval.triggered_ids.push(row.id);
            eval.triggered_names.push(row.name.clone());
            eval.power_bonus += eval_card_combo_eff(row.val_mode, row.val_bonus, views);
            eval.point_bonus += eval_card_combo_eff(row.pt_mode, row.pt_bonus, views);
        }
    }
    eval
}

pub fn selected_power_and_combos(r: &RaidState, t: &Tables) -> (i32, ComboEval) {
    let Some(room) = current_room(r, t) else {
        return (0, ComboEval::default());
    };
    power(r, t, obstacle(room, t), &effects(r, t, room))
}

pub(super) fn hand_powers(r: &RaidState, t: &Tables, map: bool) -> Vec<i32> {
    let room = current_room(r, t);
    let rt = room.filter(|_| !map).and_then(|rm| obstacle(rm, t));
    let fx = room.map(|rm| effects(r, t, rm)).unwrap_or_default();
    let mut selected = effective_cards(r, t, rt, &fx).into_iter();
    r.hand
        .iter()
        .map(|card| {
            if r.selected_cards.contains(&card.instance_id) {
                return selected.next().unwrap().power;
            }
            let view = to_combo_view(card, t);
            view.power
                + i32::from(
                    (1..=5).contains(&view.attr)
                        && rt.is_some_and(|d| d.stat_affinity == view.attr),
                )
        })
        .collect()
}

fn effective_cards(
    r: &RaidState,
    t: &Tables,
    rt: Option<&RoomTypeDef>,
    fx: &Effects,
) -> Vec<ComboCardView> {
    use CardEffectId::*;
    let selected = r
        .hand
        .iter()
        .filter(|c| r.selected_cards.contains(&c.instance_id));
    // Value-setting effects replace the base, leaving hand boosts intact.
    let (mut cards, boosts): (Vec<_>, Vec<_>) = selected
        .map(|card| {
            let mut view = to_combo_view(card, t);
            let boost = r
                .hand_boosts
                .get(&card.instance_id)
                .copied()
                .unwrap_or_default();
            view.power -= boost;
            (view, boost)
        })
        .unzip();
    let n = cards.len() as i32;
    for (index, def) in &fx.active {
        let p = def.effect_param;
        let uses = r
            .use_counts
            .get(&cards[*index].card_id)
            .copied()
            .unwrap_or(0);
        let count = n - i32::from(def.cond == CardCond::HasOther);
        for (i, c) in cards.iter_mut().enumerate() {
            if !match def.target_card {
                TargetCard::Other => i != *index,
                TargetCard::All => true,
                TargetCard::This => i == *index,
                TargetCard::None => false,
            } {
                continue;
            }
            c.power = match def.effect {
                DoubleVal => c.power * 2,
                AddVal => c.power + p,
                SetVal | Use2SetVal | SetValDiscard => p,
                AddCountVal => c.power + count * p,
                SetCountVal => count * p,
                DivDiscardSetVal => r.discard.len() as i32 / p.max(1),
                DivDeckSetVal => r.deck.len() as i32 / p.max(1),
                ValUseCount => p + uses,
                _ => c.power,
            };
        }
    }
    for (card, boost) in cards.iter_mut().zip(boosts) {
        card.power += boost;
        if (1..=5).contains(&card.attr) && rt.is_some_and(|x| x.stat_affinity == card.attr) {
            card.power += 1;
        }
    }
    cards
}

fn power(r: &RaidState, t: &Tables, rt: Option<&RoomTypeDef>, fx: &Effects) -> (i32, ComboEval) {
    let cards = effective_cards(r, t, rt, fx);
    score_cards(r, t, fx, &cards)
}

fn score_cards(
    r: &RaidState,
    t: &Tables,
    fx: &Effects,
    cards: &[ComboCardView],
) -> (i32, ComboEval) {
    let combos = combo_views(cards, r.hand.len(), t);
    (
        cards.iter().map(|c| c.power).sum::<i32>()
            + combos.power_bonus
            + r.power_bonus
            + fx.extra_power,
        combos,
    )
}

impl RaidState {
    fn boost_hand(&mut self, mut roll: impl FnMut() -> i32) {
        for card in &mut self.hand {
            let amount = roll();
            card.power += amount;
            *self
                .hand_boosts
                .entry(card.instance_id.clone())
                .or_default() += amount;
        }
    }

    fn leave_hand(&mut self, mut card: DeckCard) -> DeckCard {
        if let Some(boost) = self.hand_boosts.remove(&card.instance_id) {
            card.power -= boost;
        }
        card
    }

    fn take_hand(&mut self) -> Vec<DeckCard> {
        std::mem::take(&mut self.hand)
            .into_iter()
            .map(|card| self.leave_hand(card))
            .collect()
    }
}

fn apply_piles(r: &mut RaidState, fx: &Effects, rng: &mut Random) {
    use CardEffectId::*;
    for (_, def) in &fx.active {
        let amount = def.effect_param.max(1);
        match def.effect {
            Use3Draw => r.bonus_draw_next += amount as usize,
            Use3Return | Use3Salvage => {
                for _ in 0..r.discard.len().min(amount as usize) {
                    if def.effect == Use3Return {
                        let i = rng.aoi_random(0, r.discard.len() as u32 - 1) as usize;
                        r.deck.push(r.discard.swap_remove(i));
                    } else {
                        r.hand.push(r.discard.pop().unwrap());
                    }
                }
            }
            Use3Power => r.boost_hand(|| amount),
            SetValDiscard => {
                if let Some(card) = r.hand.pop() {
                    let card = r.leave_hand(card);
                    r.discard.push(card);
                }
            }
            SwapHandDiscard => {
                let outgoing = r.take_hand();
                r.hand = std::mem::replace(&mut r.discard, outgoing);
            }
            SwapDeckDiscard => std::mem::swap(&mut r.deck, &mut r.discard),
            _ => {}
        }
    }
}

const HAND_LIMIT: usize = 12;

fn is_skill(card: &DeckCard) -> bool {
    crate::tables::skill_index(card.card_id).is_some()
}

// Each unlocked normal stat contributes one candidate per power through its
// level. Skill types contribute once, even when disabled in deck control.
fn preparation_pool<'a>(
    owned: &'a [DeckCard],
    levels: &'a [usize],
    skill: bool,
) -> impl Iterator<Item = (i32, i32)> + 'a {
    crate::tables::STAT_CARDS
        .into_iter()
        .enumerate()
        .filter_map(move |(i, id)| {
            if (i >= 10) != skill {
                return None;
            }
            let source = owned.iter().find(|c| c.card_id == id)?;
            let powers = if skill {
                source.power..=source.power
            } else {
                1..=levels[i] as i32
            };
            Some(powers.map(move |power| (id, power)))
        })
        .flatten()
}

pub(super) fn can_prepare(c: &CampaignState, idx: usize) -> bool {
    let Some(r) = &c.raid else { return false };
    if r.finished || c.prepara_stock.get(idx).copied().unwrap_or(0) <= 0 {
        return false;
    }
    match idx {
        0..=3 => preparation_pool(&c.deck, &c.levels, idx == 0)
            .next()
            .is_some(),
        4 => !r.hand.is_empty(),
        5 => !r.discard.is_empty(),
        6 => r.hand.len() < HAND_LIMIT && r.deck.iter().any(is_skill),
        7 => r.hand.len() < HAND_LIMIT && !r.deck.is_empty(),
        8 => !r.hand.is_empty() && !r.deck.is_empty(),
        _ => false,
    }
}

fn shuffle_pile(deck: &mut [DeckCard], rng: &mut Random) {
    for _ in 0..5 {
        for i in 0..deck.len().saturating_sub(1) {
            let j = rng.aoi_random(i as u32, deck.len() as u32 - 1) as usize;
            deck.swap(i, j);
        }
    }
}

pub fn apply_prepara_charge(
    c: &mut CampaignState,
    prep_idx: usize,
    rng: &mut Random,
) -> Result<String, String> {
    if !can_prepare(c, prep_idx) {
        return Err("preparation unavailable".into());
    }
    let r = c.raid.as_mut().unwrap();
    c.prepara_stock[prep_idx] -= 1;
    r.prepara_used += 1;
    match prep_idx {
        0..=3 => {
            let pool: Vec<_> = preparation_pool(&c.deck, &c.levels, prep_idx == 0).collect();
            let count = [1, 3, 5, 10][prep_idx];
            for i in 0..count {
                let (card_id, power) = pool[rng.aoi_random(0, pool.len() as u32 - 1) as usize];
                r.deck.push(DeckCard {
                    instance_id: format!("prep:{}_{i}", r.prepara_used),
                    enabled: true,
                    card_id,
                    power,
                });
            }
            shuffle_pile(&mut r.deck, rng);
            Ok(format!("Added {count} to deck"))
        }
        4 => {
            r.boost_hand(|| rng.aoi_random_signed(1, 2));
            Ok("Boosted hand".into())
        }
        5 => {
            let count = r.discard.len().min(3);
            for _ in 0..count {
                let i = rng.aoi_random(0, r.discard.len() as u32 - 1) as usize;
                r.deck.push(r.discard.remove(i));
            }
            shuffle_pile(&mut r.deck, rng);
            Ok(format!("Returned {count} to deck"))
        }
        6 => {
            shuffle_pile(&mut r.deck, rng);
            let i = r.deck.iter().position(is_skill).unwrap();
            r.hand.push(r.deck.remove(i));
            shuffle_pile(&mut r.deck, rng);
            Ok("Drew a skill".into())
        }
        7 => {
            let count = 2.min(HAND_LIMIT - r.hand.len()).min(r.deck.len());
            r.hand.extend(r.deck.drain(r.deck.len() - count..).rev());
            Ok(format!("Drew {count} cards"))
        }
        8 => {
            let count = r.hand.len();
            let outgoing = r.take_hand();
            r.deck.extend(outgoing);
            r.selected_cards.clear();
            shuffle_pile(&mut r.deck, rng);
            r.hand.extend(r.deck.drain(r.deck.len() - count..).rev());
            Ok("Exchanged hand".into())
        }
        _ => unreachable!(),
    }
}

pub fn execute_play(c: &mut CampaignState, t: &Tables, rng: &mut Random) -> Result<bool, String> {
    let r = c.raid.as_ref().ok_or("not in raid")?;
    if execute_decision(r, t) != Some(Execute::Encounter) {
        return Err("cannot play cards".into());
    }
    let guard = roll_guard(r, t, rng)?;
    resolve_play(c, t, rng, guard).map(|result| result.0)
}

// Roll once before the room script can suspend. The encounter ID travels with
// the VM, so a resumed action uses the same encounter even after a cold load.
pub(super) fn roll_guard(
    r: &RaidState,
    t: &Tables,
    rng: &mut Random,
) -> Result<Option<i32>, String> {
    let room = current_room(r, t).ok_or("invalid room")?;
    Ok(t.room_types
        .iter()
        .find(|x| !room.guard_name.is_empty() && x.name == room.guard_name)
        .filter(|_| choice_check(effects(r, t, room).encounter, rng))
        .map(|g| g.id))
}

// Room and active status rates apply to the signed margin. A tie counts as one.
fn turn_score(
    c: &CampaignState,
    r: &RaidState,
    t: &Tables,
    rt: Option<&RoomTypeDef>,
    margin: i32,
) -> i32 {
    let success = margin >= 0;
    let margin = margin + i32::from(success);
    let building = c
        .buildings
        .iter()
        .find(|b| b.id == r.build_id && b.is_open());
    // The raid tracks vigilance, alarms and a rival on site.
    let active = [
        building.is_some_and(|b| b.vigilance > 0),
        r.alarms_triggered > 0,
        building.is_some_and(|b| b.rival_id != 0),
    ];
    let mut multiplier = 1.0_f32;
    for (id, enabled) in active.into_iter().enumerate() {
        if enabled && let Some(rates) = t.status_rates.get(&(id as i32)) {
            multiplier =
                (f64::from(multiplier) * f64::from(rates[usize::from(!success)]) / 100.0) as f32;
        }
    }
    let percent = rt.map_or(100, |def| {
        if success {
            def.success_percent
        } else {
            def.failure_percent
        }
    });
    (f64::from(margin) * f64::from(percent as f32 / 100.0) * f64::from(multiplier)) as i32
}

pub(super) fn resolve_play(
    c: &mut CampaignState,
    t: &Tables,
    rng: &mut Random,
    guard_id: Option<i32>,
) -> Result<(bool, Vec<ComboCardView>, i32), String> {
    let r = c.raid.as_ref().ok_or("not in raid")?;
    let room = current_room(r, t).ok_or("invalid room")?;
    let guard = guard_id
        .map(|id| {
            t.room_types
                .iter()
                .find(|g| g.id == id)
                .ok_or("unknown encounter")
        })
        .transpose()?;
    let mut fx = effects(r, t, room);
    if let Some(guard) = guard {
        fx = category_effects(r, t, room, guard.category_id);
    }
    let rt = guard.or_else(|| obstacle(room, t));
    let target = difficulty(c, r, t, rt, room, &fx).total();
    let cards = effective_cards(r, t, rt, &fx);
    let (total_power, combos) = score_cards(r, t, &fx, &cards);
    let margin: i32 = total_power - target;
    let success = total_power >= target;
    let score = turn_score(c, r, t, rt, margin);
    let r = c.raid.as_mut().unwrap();
    let (played, kept): (Vec<_>, _) = std::mem::take(&mut r.hand)
        .into_iter()
        .partition(|card| r.selected_cards.contains(&card.instance_id));
    if played.is_empty() {
        r.hand = kept;
        return Err("invalid selection".into());
    }
    r.selected_cards.clear();
    r.hand = kept;
    r.extra_mod_disabled = fx.disabled;
    for card in &played {
        *r.use_counts.entry(card.card_id).or_default() += 1;
    }
    apply_piles(r, &fx, rng);
    for card in &played {
        let card = r.leave_hand(card.clone());
        r.discard.push(card);
    }
    r.power_bonus = 0;
    r.difficulty_override = None;
    for &id in &combos.triggered_ids {
        *c.card_combo_counts.entry(id).or_default() += 1;
        *c.global_card_combo_counts.entry(id).or_default() += 1;
    }
    r.motion = rt.map(|def| {
        (
            def.motion_id,
            room.motion_sizes[usize::from(guard.is_some())],
        )
    });
    r.room_points += score + combos.point_bonus;
    r.played_history.push(PlayedTurn {
        result: Some(super::campaign::TurnResult {
            category: rt.map_or(0, |def| def.category_id),
            target,
            power: total_power,
            combo: combos.point_bonus,
            score,
            success,
        }),
        cards: played,
        combos: combos.triggered_ids.clone(),
        success,
        category_id: rt.map_or(0, |x| x.category_id),
        points: score,
    });
    if success {
        r.room_clears += 1;
        r.combo_count += i32::from(!combos.triggered_ids.is_empty());
        r.cleared_rooms.push(room.id);
        // Pickup priority is keyed by building, so matching slots tie and the last wins.
        if room.treasure_capacity > 0
            && let Some(slot) = c
                .trea_slots
                .iter_mut()
                .rfind(|slot| slot.placed_in(room) && !r.collected_treasures.contains(&slot.tid))
        {
            slot.state = 2;
            slot.build_id = 0;
            r.collected_treasures.push(slot.tid);
            if let Some(b) = c.buildings.iter_mut().find(|b| b.id == r.build_id) {
                b.recount(&c.trea_slots);
            }
        }
        advance(r, t, room);
        r.last_outcome = RaidOutcome::Cleared {
            power: total_power,
            target,
        };
    } else {
        r.last_outcome = RaidOutcome::Blocked {
            power: total_power,
            target,
            penalty: rt.map(|rt| rt.penalty.clone()),
        };
        match rt.map_or(1, |rt| rt.category_id) {
            5 => r.arrested = true,
            2 => {
                r.alarms_triggered += 1;
                r.discard.extend(r.deck.pop());
            }
            3 => r.alarms_triggered += i32::from(guard.is_some()),
            1 => {
                r.alarms_triggered += 1;
                if let Some(b) = c.buildings.iter_mut().find(|b| b.id == r.build_id) {
                    b.vigilance = b.vigilance.saturating_add(1).clamp(0, 7);
                }
            }
            _ => {}
        }
    }
    if !r.arrested {
        let limit = (7 + std::mem::take(&mut r.bonus_draw_next)).min(HAND_LIMIT);
        while r.hand.len() < limit && !r.deck.is_empty() {
            r.hand.push(r.deck.pop().unwrap());
        }
        if !r.finished && r.hand.is_empty() {
            r.arrested = true;
            r.last_outcome = RaidOutcome::Exhausted;
        }
    }
    if r.arrested {
        r.finished = true;
        confiscate(r, &mut c.trea_slots);
    }
    Ok((r.finished, cards, margin))
}

pub fn retreat_raid(c: &mut CampaignState) -> Result<(), String> {
    let Some(r) = c.raid.as_mut() else {
        return Err("not in raid".into());
    };
    r.finished = true;
    r.last_outcome = RaidOutcome::Retreated;
    Ok(())
}

fn result_times(
    row: &ResComboDef,
    r: &RaidState,
    t: &Tables,
    b: Option<&BuildSlot>,
) -> Option<i32> {
    let turns = &r.played_history;
    if turns.is_empty() {
        return None;
    }
    use ResComboCond::*;
    let cards = || {
        turns
            .iter()
            .flat_map(|turn| &turn.cards)
            .map(|card| to_combo_view(card, t))
    };
    let total = cards().count() as i32;
    let matching =
        |group: crate::rules::CardGroup| cards().filter(|c| group.matches(c)).count() as i32;
    let n = turns.len() as i32;
    let count = match row.cond {
        EveryTurnClear if turns.iter().all(|x| x.success) => n,
        EveryTurnCombo if turns.iter().all(|x| !x.combos.is_empty()) => n,
        OnlyCards(groups) if cards().all(|c| groups.iter().any(|g| g.matches(&c))) => total,
        EqualCards(groups) => {
            let first = matching(*groups.first()?);
            if !groups[1..].iter().all(|&g| matching(g) == first) {
                return None;
            }
            first
        }
        CardCount(group) => matching(group),
        ConsecutiveCards(group) => {
            let mut run = 0;
            let mut best = 0;
            // This rule counts consecutive turns meeting a per-turn card minimum.
            for turn in turns {
                let hits = turn
                    .cards
                    .iter()
                    .filter(|card| group.matches(&to_combo_view(card, t)))
                    .count();
                run = if hits >= row.param2.max(1) as usize {
                    run + 1
                } else {
                    0
                };
                best = best.max(run);
            }
            return (best >= row.threshold.max(1)).then_some(best);
        }
        MajorityCard(group) if matching(group) * 2 > total => matching(group),
        ComboCount(id) => turns
            .iter()
            .flat_map(|x| &x.combos)
            .filter(|&&v| v == id)
            .count() as i32,
        RivalActive if b?.rival_id != 0 => 1,
        FullFloorClear
            if building_rooms(t, r.build_id)
                .iter()
                .all(|rm| r.visited_rooms.contains(&rm.id)) =>
        {
            r.visited_rooms.len() as i32
        }
        TotalTurnPoints => turns.iter().map(|x| x.points).sum(),
        InfoMaxed if b?.info_max > 0 && b?.info >= b?.info_max => 1,
        PreparaUsed => r.prepara_used,
        BuildingVigilance => b?.vigilance,
        TreasureCount => r.collected_treasures.len() as i32,
        ObstacleCategoryCount(id) => turns.iter().filter(|x| x.category_id == id).count() as i32,
        _ => return None,
    };
    (count >= row.threshold.max(1) && (row.param2 <= 0 || count <= row.param2)).then_some(count)
}

fn confiscate(r: &mut RaidState, slots: &mut [super::rules::TreaSlot]) {
    for slot in slots {
        if r.collected_treasures.contains(&slot.tid) {
            slot.state = 0;
            slot.build_id = 0;
        }
    }
    r.collected_treasures.clear();
}

pub(crate) fn rival_vs_player(
    c: &mut CampaignState,
    t: &Tables,
    vars: &mut aoi_core::vm::calc::Vars,
    rng: &mut Random,
) {
    let target = vars.get((2, 170));
    let Some(site) = c
        .buildings
        .iter()
        .position(|b| b.id == target && target > 0)
    else {
        return;
    };
    c.buildings[site].add_vigilance(4);
    if vars.get((2, 175)) == 0 {
        return;
    }
    if vars.get((2, 460)) <= 0 || vars.get((2, 454)) != 0 {
        let chance = (60 + super::rules::rival_difficulty(vars)).min(95);
        if rng.aoi_random_percent(chance, 100) {
            super::rules::rival_theft(c, t, site, 500, vars, rng);
        }
    }
    c.buildings[site].sabotage = 1;
}

pub fn settle_raid(c: &mut CampaignState, t: &Tables) -> RaidSettlement {
    let Some(mut r) = c.raid.take() else {
        return RaidSettlement::default();
    };
    if r.arrested {
        confiscate(&mut r, &mut c.trea_slots);
    }
    let mut growth_points = 0;
    let mut treasure_points = 0;
    let mut treasure_names = Vec::new();
    for tid in &r.collected_treasures {
        // Count every retained pickup independently of prior discovery, including in NG+.
        for counts in [&mut c.loot_counts, &mut c.global_loot_counts] {
            let count = counts.entry(*tid).or_default();
            *count = count.saturating_add(1).min(9_999_999);
        }
        c.loot_held.insert(*tid);
        c.loot_ever.insert(*tid);
        if let Some(idx) = trea_data_create(&mut c.trea_slots, *tid) {
            c.trea_slots[idx].state = 2;
            c.trea_slots[idx].build_id = 0;
        }
        if let Some(tr) = t.treasures.iter().find(|x| x.id == *tid) {
            growth_points += tr.growth_points;
            treasure_points += tr.points;
            treasure_names.push(tr.name.clone());
        }
    }
    let mut res_combo_points = 0;
    let mut res_combo_names = Vec::new();
    let building = c.buildings.iter().find(|x| x.id == r.build_id);
    let card_count = r.played_history.iter().map(|x| x.cards.len() as i32).sum();
    for row in &t.res_combos {
        if let Some(times) = result_times(row, &r, t, building) {
            *c.res_combo_counts.entry(row.id).or_default() += 1;
            *c.global_res_combo_counts.entry(row.id).or_default() += 1;
            res_combo_points += eval_res_combo_eff(row.eff_mode, row.points, card_count, times);
            res_combo_names.push(row.name.clone());
        }
    }
    let prev_trea: BTreeMap<i32, i32> = c.trea_combo_counts.clone();
    let trea_combo_points = if r.arrested {
        0
    } else {
        c.recompute_trea_combos(t)
    };
    let mut trea_combo_names = Vec::new();
    for tc in &t.trea_combos {
        if c.trea_combo_counts.get(&tc.id).copied().unwrap_or(0)
            > prev_trea.get(&tc.id).copied().unwrap_or(0)
        {
            *c.global_trea_combo_counts.entry(tc.id).or_insert(0) += 1;
            trea_combo_names.push(tc.name.clone());
        }
    }
    let total_points =
        (r.room_points + treasure_points + res_combo_points + trea_combo_points).max(0);
    c.carryover_points = c.carryover_points.saturating_add(growth_points).min(99);
    c.season_points += total_points;
    c.total_points += total_points;
    RaidSettlement {
        arrested: r.arrested,
        rooms_cleared: r.room_clears,
        room_points: r.room_points,
        treasure_points,
        res_combo_points,
        trea_combo_points,
        total_points,
        res_combo_names,
        trea_combo_names,
        treasure_names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::{CardComboKind, CardComboScale};
    use crate::{rules::BuildSlot, tables::BuildingDef};
    use aoi_core::vm::calc::Vars;

    #[test]
    fn build_week_init_initializes_slots_and_flags() {
        let t = Tables {
            buildings: vec![
                BuildingDef {
                    id: 1,
                    name: "A".into(),
                    short_name: "A".into(),
                    sprite_id: 1,
                    rank: 0,
                    flag: 10,
                    start: 0,
                    end: -1,
                    floors: 1,
                    info_max: 5,
                },
                BuildingDef {
                    id: 2,
                    name: "B".into(),
                    short_name: "B".into(),
                    sprite_id: 2,
                    rank: 0,
                    flag: 11,
                    start: 5,
                    end: 10,
                    floors: 1,
                    info_max: 5,
                },
                BuildingDef {
                    id: 3,
                    name: "C".into(),
                    short_name: "C".into(),
                    sprite_id: 3,
                    rank: 0,
                    flag: 12,
                    start: 0,
                    end: 8,
                    floors: 1,
                    info_max: 5,
                },
            ],
            ..Default::default()
        };
        let mut c = CampaignState {
            week: 9,
            buildings: vec![
                BuildSlot {
                    id: 1,
                    open_week: -1,
                    ..Default::default()
                },
                BuildSlot {
                    id: 2,
                    open_week: -1,
                    ..Default::default()
                },
                BuildSlot {
                    id: 3,
                    open_week: 5,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut vars = Vars::default();
        vars.set((4, 10), 1);
        vars.set((4, 11), 1);
        vars.set((4, 12), 1);
        c.build_week_init(&t, &mut vars);
        let got: Vec<i32> = c.buildings.iter().map(|b| b.open_week).collect();
        assert_eq!(got, vec![9, 9, -1]);
    }

    #[test]
    fn card_combos_use_only_loaded_rules() {
        let mut t = Tables::default();
        let cards = [
            DeckCard {
                instance_id: "a".into(),
                card_id: 1,
                power: 5,
                enabled: true,
            },
            DeckCard {
                instance_id: "b".into(),
                card_id: 1,
                power: 5,
                enabled: true,
            },
            DeckCard {
                instance_id: "c".into(),
                card_id: 1,
                power: 5,
                enabled: true,
            },
        ];
        let refs: Vec<&DeckCard> = cards.iter().collect();
        let empty = eval_card_combos(&refs, 3, &t);
        assert!(empty.triggered_ids.is_empty());
        assert!(empty.triggered_names.is_empty());
        assert_eq!((empty.power_bonus, empty.point_bonus), (0, 0));

        t.card_combos = [
            CardComboKind::AllSameKind,
            CardComboKind::AllSamePower,
            CardComboKind::AllHand,
            CardComboKind::AllActor1,
            CardComboKind::Powers1Or5,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, kind)| crate::tables::CardComboDef {
            id: 101 + i as i32,
            kind,
            min_cards: 3,
            val_mode: CardComboScale::Count,
            val_bonus: 1,
            pt_mode: CardComboScale::Fixed,
            pt_bonus: 2,
            ..Default::default()
        })
        .collect();
        let ev = eval_card_combos(&refs, 3, &t);
        assert_eq!(ev.triggered_ids, [101, 102, 103, 104]);
        assert_eq!((ev.power_bonus, ev.point_bonus), (12, 8));
    }

    proptest::proptest! {
            #![proptest_config(proptest::prelude::ProptestConfig::with_cases(256))]
            #[test]
            fn strategic_and_raid_invariants_256(
                seed in 1u32..100_000,
                actions in proptest::collection::vec(0u8..4, 1..20),
            ) {
                use crate::tables::{RivalDef, RoomDef, TreasureDef, WeekDef};
                let t = Tables {
                    weeks: (0..25)
                        .map(|i| WeekDef {
                            calendar_week: i,
                            banner_idx: None,
    year: 1,
                            month: 6 + (i / 4),
                            week_of_month: (i % 4) + 1,
                            season: (i / 10) + 1,
                            actionable: true,
                            label: String::new(),
                        })
                        .collect(),
                    buildings: (1..=6)
                        .map(|id| BuildingDef {
                            id,
                            name: format!("B{id}"),
                            short_name: format!("B{id}"),
                            sprite_id: id,
                            rank: 0, flag: 0,
                            start: 0,
                            end: -1,
                            floors: 1,
                            info_max: 5,
                        })
                        .collect(),
                    rooms: (1..=6)
                        .flat_map(|bid| {
                            (0..3).map(move |idx| RoomDef {
                                id: bid * 10 + idx,
                                build_id: bid,
                                floor: 1,
                                name_known: format!("R{idx}"),
                                name_mid: format!("R{idx}"),
                                name_unknown: "?".into(),
                                gx: idx,
                                gy: 0,
                                sprite_id: 0,
                                obstacle_id: 0,
                                treasure_capacity: 1,
                                treasure_rank: [1, 1],
                                base_diff: 2 + idx,..Default::default()
                            })
                        })
                        .collect(),
                    routes: (1..=6).map(|build_id|super::super::tables::RouteDef{
                        build_id,floor:1,room_idx:0,edges:vec![(1,"a".into()),(2,"b".into())]
                    }).collect(),
                    treasure_sites: (0..6).map(|i| crate::tables::TreasureSite {
                        room: i*3, gx: 0, gy: 0,
                    }).collect(),
                    treasures: (1..=6)
                        .map(|bid| TreasureDef {
                            desc: String::new(),
                            growth_points: 1,
                            id: bid,
                            name: format!("T{bid}"),
                            rank: 1,
                            category: "cat".into(),
                            points: 100,
                            seasons: [1; 6],
                            placement_tags: "*".into(),
                            placement_rank: 1,
                            redistribute: true,
                        })
                        .collect(),
                    rivals: (1..=5)
                        .map(|id| RivalDef {
                            schedule_count: 5,
                            difficulty: 2,
                            id: id as i16,
                            name: format!("Rival{id}"),
                            targets: [200, 300, 400, 500, 600],
                            var_min: -10,
                            var_max: 20,
                            cap: 2000,
                            base_gain: 20,
                        })
                        .collect(),
                    ..Default::default()
                };
                let mut c = CampaignState::new(&t);
                c.deck = (0..10)
                    .map(|i| DeckCard {
                        instance_id: format!("d_{i}"),
                        card_id: (i % 10) + 1,
                        power: (i % 5) + 1,
                        enabled: true,
                    })
                    .collect();
                let mut vars = Vars::default();
                let mut rng = Random::new(seed);
                for act in actions {
                    match act {
                        0 => {
                            let _ = c.buildings[0].add_info(1);
                            proptest::prop_assert!(c.buildings[0].info <= c.buildings[0].info_max);
                        }
                        1 => {
                            let prev_week = c.week;
                            c.advance_week(&t, &mut vars, &mut rng);
                            proptest::prop_assert!(c.week >= prev_week);
                            proptest::prop_assert!(c.sorted_ranking.len() == t.rivals.len() + 1);
                            for b in &c.buildings {
                                proptest::prop_assert!((0..=7).contains(&b.vigilance));
                            }
                        }
                        2 => {
                            if start_raid(&mut c, &t, 1, &mut rng).is_ok() {
                                let initial_total = {
                                    let r = c.raid.as_ref().unwrap();
                                    r.deck.len() + r.hand.len() + r.discard.len()
                                };
                                while let Some(r) = c.raid.as_mut() {
                                    if r.finished || r.hand.is_empty() {
                                        break;
                                    }
                                    if r.pending_retreat_or_move {
                                        let options=adjacent_rooms(r,&t);
                                        if options.is_empty(){
                                            retreat_raid(&mut c).unwrap();
                                            break;
                                        }
                                        let id=options[seed as usize%2].id;
                                        move_room(r,&t,id).unwrap();
                                    }
                                    r.selected_cards = r.hand.iter().take(1+seed as usize%3).map(|x|x.instance_id.clone()).collect();
                                    execute_play(&mut c, &t, &mut rng).unwrap();
                                    if let Some(r2) = c.raid.as_ref() {
                                        let room=current_room(r2,&t).unwrap();
                                        proptest::prop_assert_eq!((room.id,room.floor),(r2.current_room_id,r2.floor));
                                        proptest::prop_assert!(r2.visited_rooms.contains(&room.id));
                                        let ids:BTreeSet<_>=r2.deck.iter().chain(&r2.hand).chain(&r2.discard).map(|x|&x.instance_id).collect();
                                        proptest::prop_assert_eq!(ids.len(),initial_total);
                                        proptest::prop_assert_eq!(
                                            r2.deck.len() + r2.hand.len() + r2.discard.len(),
                                            initial_total
                                        );
                                    }
                                }
                                let before=c.total_points;
                                let res = settle_raid(&mut c, &t);
                                proptest::prop_assert_eq!(c.total_points,before+res.total_points);
                                proptest::prop_assert_eq!(res.total_points,(res.room_points+res.treasure_points+res.res_combo_points+res.trea_combo_points).max(0));
                                if res.arrested {
                                    proptest::prop_assert_eq!((res.treasure_points,res.trea_combo_points),(0,0));
                                    proptest::prop_assert_eq!(res.total_points,(res.room_points+res.res_combo_points).max(0));
                                    proptest::prop_assert!(res.treasure_names.is_empty());
                                }
                                proptest::prop_assert_eq!(settle_raid(&mut c,&t).total_points,0);
                                proptest::prop_assert!(res.total_points >= 0);
                                proptest::prop_assert!(c.raid.is_none());
                            }
                        }
                        _ => {
                            if start_raid(&mut c, &t, 2, &mut rng).is_ok() {
                                let _ = retreat_raid(&mut c);
                                let _ = settle_raid(&mut c, &t);
                                proptest::prop_assert!(c.raid.is_none());
                            }
                        }
                    }
                }
            }
        }
}

#[cfg(test)]
mod raid_tests {
    use super::super::{
        Data, flow_raid,
        state::KaitouState,
        tables::{CardComboDef, CardDef, RouteDef},
    };
    use super::*;
    use crate::rules::{CardComboKind, CardComboScale, CardGroup::*, ResComboScale};
    use aoi_core::profile::{Profile, Progress};

    fn fixture() -> (CampaignState, Tables, Random) {
        let t = Tables {
            rooms: vec![RoomDef {
                id: 40,
                build_id: 1,
                floor: 1,
                base_diff: 2,
                enc_rate: 40,
                ..Default::default()
            }],
            room_types: vec![RoomTypeDef {
                category_id: 3,
                success_percent: 30,
                ..Default::default()
            }],
            cards: vec![CardDef {
                id: 9,
                attr: 3,
                owner: 1,
                skill_flag: -1,
                fixed_power: -100,
                effect_param: 2,
                target_room: TargetRoom::Cat(3),
                target_card: TargetCard::This,
                ..Default::default()
            }],
            card_combos: vec![CardComboDef {
                id: 99,
                kind: CardComboKind::AnyCards,
                min_cards: 9,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut c = CampaignState {
            buildings: vec![BuildSlot {
                id: 1,
                ..Default::default()
            }],
            deck: (0..20)
                .map(|i| DeckCard {
                    instance_id: i.to_string(),
                    card_id: 9,
                    power: 3,
                    enabled: true,
                })
                .collect(),
            ..Default::default()
        };
        let mut rng = Random::new(19);
        start_raid(&mut c, &t, 1, &mut rng).unwrap();
        let r = c.raid.as_mut().unwrap();
        assert_eq!((r.hand.len(), r.deck.len()), (5, 15));
        for _ in 0..2 {
            r.hand.push(r.deck.pop().unwrap());
        }
        select(&mut c, 1);
        (c, t, rng)
    }
    fn select(c: &mut CampaignState, n: usize) {
        let r = c.raid.as_mut().unwrap();
        r.selected_cards = r
            .hand
            .iter()
            .take(n)
            .map(|card| card.instance_id.clone())
            .collect();
    }

    #[test]
    fn skill_values_count_prior_uses_and_other_instances() {
        for (id, prior, selected, expected) in [
            (24, 0, 1, 4),
            (24, 1, 1, 5),
            (29, 0, 1, 0),
            (29, 0, 2, 2),
            (29, 0, 3, 4),
        ] {
            let (mut c, mut t, mut rng) = fixture();
            select(&mut c, selected);
            let r = c.raid.as_mut().unwrap();
            r.hand[0].card_id = id;
            r.hand[0].power = if id == 24 { 4 } else { 0 };
            r.use_counts.insert(id, prior);
            let (effect, effect_param, cond) = if id == 24 {
                (CardEffectId::ValUseCount, 4, CardCond::None)
            } else {
                (CardEffectId::SetCountVal, 2, CardCond::HasOther)
            };
            t.cards.push(CardDef {
                id,
                effect,
                effect_param,
                cond,
                target_card: TargetCard::This,
                fixed_power: r.hand[0].power,
                ..Default::default()
            });
            assert_eq!(hand_powers(r, &t, false)[0], expected);
            execute_play(&mut c, &t, &mut rng).unwrap();
            assert_eq!(c.raid.unwrap().use_counts[&id], prior + 1);
        }
    }

    #[test]
    fn held_and_played_effects_match_hud_and_judgment() {
        for (id, played, alarms, delta, expected, power) in [
            (25, false, 1, 0, 10, 5),
            (25, true, 1, 0, 2, 4),
            (27, true, 1, -3, 5, 3),
            (27, true, 0, -9, 0, 3),
        ] {
            let (mut c, mut t, mut rng) = fixture();
            c.buildings[0].vigilance = 3;
            c.buildings[0].rival_id = -1;
            t.alarm_difficulty = (2, 1);
            t.cards[0].effect = CardEffectId::Hold3AddDiff;
            t.cards[0].effect_param = delta;
            t.cards.push(CardDef {
                id,
                effect: if id == 25 {
                    CardEffectId::HoldAddNoExtra
                } else {
                    CardEffectId::SetDiff
                },
                effect_param: i32::from(id == 25),
                target_room: if id == 27 {
                    TargetRoom::Cat(3)
                } else {
                    TargetRoom::All
                },
                ..Default::default()
            });
            let r = c.raid.as_mut().unwrap();
            r.alarms_triggered = alarms;
            r.hand[usize::from(!played)].card_id = id;
            if id == 25 {
                r.hand[2].card_id = id;
            }
            let data = Data {
                tables: t,
                ..Default::default()
            };
            let mut st = KaitouState {
                campaign: c,
                screen: crate::state::Screen::InfiltrationWnd,
                ..Default::default()
            };
            let mut hud = aoi_core::session::TitleProjection::default();
            flow_raid::populate_projection(&data, &st, false, &Default::default(), &mut hud);
            assert_eq!(hud.values["difficulty"], expected);
            assert_eq!(hud.values["power"], power);
            if delta != 0 {
                assert_eq!(hud.values["held_adjustment"], delta.to_string());
                assert_eq!(hud.variants["obstacle_row_0"], "");
            }
            if id == 25 && played {
                for i in 1..4 {
                    assert_eq!(hud.variants[&format!("obstacle_row_{i}")], "");
                }
            }
            if !played {
                for (i, value) in [2, 4, 2, 2].into_iter().enumerate() {
                    assert_eq!(hud.values[&format!("obstacle_{i}")], value);
                }
            }
            execute_play(&mut st.campaign, &data.tables, &mut rng).unwrap();
            match st.campaign.raid.unwrap().last_outcome {
                RaidOutcome::Cleared { target, power: p }
                | RaidOutcome::Blocked {
                    target, power: p, ..
                } => assert_eq!((target, p), (expected, power)),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn combo_minimum_counts_normal_cards_and_both_powers_are_required() {
        for (owners, powers, kind, min, expected) in [
            (
                [1, 1, 2, 2],
                [3; 4],
                CardComboKind::EqualActorPairs,
                4,
                true,
            ),
            (
                [1, 1, 2, 2],
                [1, 1, 1, 0],
                CardComboKind::Powers1Or5,
                3,
                false,
            ),
            (
                [1, 1, 2, 2],
                [1, 1, 5, 0],
                CardComboKind::Powers1Or5,
                3,
                true,
            ),
        ] {
            let cards: Vec<_> = owners
                .into_iter()
                .zip(powers)
                .take(min)
                .map(|(owner, power)| ComboCardView {
                    owner,
                    power,
                    skill_flag: -1,
                    card_id: 1,
                    attr: 1,
                })
                .collect();
            assert_eq!(eval_card_combo_type(kind, min, &cards, 7), expected);
        }
    }

    #[test]
    fn preparation_rejections_are_atomic() {
        for (case, idx) in [0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 6, 7].into_iter().enumerate() {
            let (mut c, _, mut rng) = fixture();
            c.prepara_stock[idx] = 1;
            let r = c.raid.as_mut().unwrap();
            match case {
                1..=3 => c.deck.clear(),
                4 | 9 => r.hand.clear(),
                7 | 8 => r.deck.clear(),
                10 | 11 => {
                    r.hand.extend(r.deck.drain(..5));
                    r.deck[0].card_id = 24;
                }
                _ => {}
            }
            assert!(!can_prepare(&c, idx));
            let before = serde_json::to_vec(&(&c, &rng)).unwrap();
            assert!(
                apply_prepara_charge(&mut c, idx, &mut rng).is_err(),
                "{case}"
            );
            assert_eq!(serde_json::to_vec(&(&c, &rng)).unwrap(), before);
        }
    }

    #[test]
    fn preparation_additions_sample_disabled_owned_cards_with_replacement() {
        for (idx, n) in [1, 3, 5, 10].into_iter().enumerate() {
            let (mut c, _, mut rng) = fixture();
            c.prepara_stock[idx] = 1;
            c.deck.truncate(1);
            c.deck[0].enabled = false;
            c.deck[0].card_id = if idx == 0 { 24 } else { 7 };
            c.deck[0].power = 4;
            c.levels[6] = 1;
            let power = if idx == 0 { 4 } else { 1 };
            apply_prepara_charge(&mut c, idx, &mut rng).unwrap();
            let r = c.raid.unwrap();
            assert_eq!((r.hand.len(), r.deck.len()), (7, 13 + n));
            assert_eq!(
                r.deck
                    .iter()
                    .filter(|x| x.card_id == c.deck[0].card_id && x.power == power && x.enabled)
                    .count(),
                n
            );
            assert_eq!(
                r.deck
                    .iter()
                    .map(|x| &x.instance_id)
                    .collect::<BTreeSet<_>>()
                    .len(),
                13 + n
            );
            assert_eq!((c.prepara_stock[idx], r.prepara_used), (0, 1));
        }
    }

    #[test]
    fn preparation_boost_lasts_until_each_card_leaves_hand() {
        let (mut c, t, mut rng) = fixture();
        c.prepara_stock[4] = 1;
        apply_prepara_charge(&mut c, 4, &mut rng).unwrap();
        let r = c.raid.as_ref().unwrap();
        assert_eq!(
            r.hand.iter().map(|x| x.power).collect::<Vec<_>>(),
            [4, 4, 4, 5, 4, 4, 4]
        );
        let power = r.hand[0].power;
        assert_eq!(selected_power_and_combos(r, &t).0, power);
        execute_play(&mut c, &t, &mut rng).unwrap();
        let r = c.raid.unwrap();
        assert_eq!(r.discard[0].power, 3);
        assert_eq!(r.hand.iter().filter(|x| x.power > 3).count(), 6);
    }

    #[test]
    fn preparation_boost_survives_value_setting_and_expires_on_exchange() {
        let (mut c, mut t, mut rng) = fixture();
        t.cards[0].effect = CardEffectId::ValUseCount;
        t.cards[0].effect_param = 4;
        c.prepara_stock[4] = 1;
        c.prepara_stock[8] = 1;
        apply_prepara_charge(&mut c, 4, &mut rng).unwrap();
        let r = c.raid.as_ref().unwrap();
        assert_eq!(hand_powers(r, &t, false)[0], 5);
        assert_eq!(selected_power_and_combos(r, &t).0, 5);
        apply_prepara_charge(&mut c, 8, &mut rng).unwrap();
        let r = c.raid.unwrap();
        assert!(r.hand.iter().chain(&r.deck).all(|c| c.power == 3));
    }

    fn check_boost_redraw(effect: CardEffectId) {
        let (mut c, mut t, mut rng) = fixture();
        t.rooms[0].base_diff = 90;
        t.cards[0].effect = CardEffectId::Use3Power;
        c.raid.as_mut().unwrap().hand.truncate(6);
        select(&mut c, 3);
        execute_play(&mut c, &t, &mut rng).unwrap();
        let r = c.raid.as_mut().unwrap();
        r.hand.truncate(3);
        r.deck.truncate(1);
        r.discard.clear();
        let kept = r.hand[1].instance_id.clone();
        let outgoing = r.hand[2].instance_id.clone();
        assert_eq!(r.hand[2].power, 5);
        c.prepara_stock[4..=7].fill(2);
        apply_prepara_charge(&mut c, 4, &mut rng).unwrap();
        select(&mut c, 1);
        t.cards[0].effect = effect;
        execute_play(&mut c, &t, &mut rng).unwrap();
        let r = c.raid.as_ref().unwrap();
        let retained = effect == CardEffectId::SetValDiscard;
        assert_eq!(
            r.hand
                .iter()
                .any(|card| card.instance_id == kept && card.power >= 6),
            retained
        );
        assert_eq!(r.hand_boosts.len(), usize::from(retained));
        assert!(r.discard.iter().all(|card| card.power == 3));
        assert!(r.discard.iter().any(|card| card.instance_id == outgoing));
        apply_prepara_charge(&mut c, 5, &mut rng).unwrap();
        apply_prepara_charge(&mut c, 7, &mut rng).unwrap();
        if !retained {
            apply_prepara_charge(&mut c, 7, &mut rng).unwrap();
        }
        let r = c.raid.as_mut().unwrap();
        let redrawn = r
            .hand
            .iter()
            .find(|card| card.instance_id == outgoing)
            .unwrap();
        assert_eq!(redrawn.power, 3);
        r.selected_cards = vec![outgoing];
        t.cards[0].effect = CardEffectId::SetVal;
        assert_eq!(selected_power_and_combos(r, &t).0, 2);
    }

    #[test]
    fn boost_expires_on_forced_discard() {
        check_boost_redraw(CardEffectId::SetValDiscard);
    }

    #[test]
    fn boost_expires_on_hand_discard_swap() {
        check_boost_redraw(CardEffectId::SwapHandDiscard);
    }

    fn cold_reload(data: &Data, c: CampaignState, legacy: bool) -> CampaignState {
        let dir = tempfile::tempdir().unwrap();
        let mut p = Progress {
            boundary: aoi_core::vm::runtime::Boundary::Line(Default::default()),
            title_state: KaitouState {
                campaign: c,
                ..Default::default()
            }
            .to_value()
            .unwrap(),
            ..Default::default()
        };
        if legacy {
            let raid = p.title_state["campaign"]["raid"].as_object_mut().unwrap();
            raid.remove("hand_boosts");
            raid.insert("hand_power_boost".into(), 2.into());
        }
        let profile = Profile::open(dir.path()).unwrap();
        profile.save(1, String::new(), &p).unwrap();
        drop(profile);
        let profile = Profile::open(dir.path()).unwrap();
        let save = data.load_slot(&profile, 1).unwrap().unwrap();
        KaitouState::from_progress(&save.progress).unwrap().campaign
    }

    #[test]
    fn legacy_hand_boost_is_recovered_once_from_owned_power() {
        let (mut c, mut t, mut rng) = fixture();
        t.cards[0].effect = CardEffectId::SetVal;
        let hand = &mut c.raid.as_mut().unwrap().hand;
        hand[0].power += 2;
        hand[1].instance_id = "prep:1_0:1".into();
        hand[1].power = 3;
        let data = Data {
            tables: t,
            ..Default::default()
        };
        let c = cold_reload(&data, c, true);
        let mut c = cold_reload(&data, c, false);
        assert_eq!(c.raid.as_ref().unwrap().hand_boosts["prep:1_0:1"], 2);
        assert_eq!(
            selected_power_and_combos(c.raid.as_ref().unwrap(), &data.tables).0,
            4
        );
        execute_play(&mut c, &data.tables, &mut rng).unwrap();
        assert_eq!(c.raid.unwrap().discard[0].power, 3);
    }

    #[test]
    fn injected_boost_survives_reload_and_expires_on_play() {
        use aoi_core::vm::runtime::VmHost;
        let (mut c, mut t, mut rng) = fixture();
        t.cards[0].effect = CardEffectId::SetVal;
        c.raid.as_mut().unwrap().deck.clear();
        let data = Data {
            tables: t,
            ..Default::default()
        };
        let mut json = KaitouState {
            campaign: c,
            ..Default::default()
        }
        .to_value()
        .unwrap();
        let code = [0xd0, 130, 0, 0, 0, 9, 130, 0, 0, 0, 1];
        let op = aoi_assets::aoimy01::decode_with(&code, crate::host::opcode).unwrap();
        data.execute(
            &op[0],
            &mut Default::default(),
            &mut Default::default(),
            &mut json,
            &mut rng,
        )
        .unwrap();
        let mut c = KaitouState::from_value(&json).unwrap().campaign;
        let r = c.raid.as_mut().unwrap();
        let original = r.deck[0].clone();
        c.prepara_stock[7] = 1;
        c.prepara_stock[4] = 1;
        apply_prepara_charge(&mut c, 7, &mut rng).unwrap();
        c.raid.as_mut().unwrap().selected_cards = vec![original.instance_id.clone()];
        apply_prepara_charge(&mut c, 4, &mut rng).unwrap();
        let mut c = cold_reload(&data, c, false);
        let r = c.raid.as_ref().unwrap();
        let added = r.hand.last().unwrap().power - original.power;
        assert!((1..=2).contains(&added));
        assert_eq!(selected_power_and_combos(r, &data.tables).0, 2 + added);
        execute_play(&mut c, &data.tables, &mut rng).unwrap();
        let r = c.raid.unwrap();
        assert_eq!(r.discard[0].power, original.power);
        assert!(matches!(r.last_outcome, RaidOutcome::Cleared { power, .. } if power == 2 + added));
    }

    #[test]
    fn preparation_piles_return_draw_and_exchange() {
        for (idx, extra, hand, deck, discard) in [
            (5, 5, 7, 11, 2),
            (5, 2, 7, 13, 0),
            (6, 0, 8, 12, 0),
            (7, 0, 9, 11, 0),
            (7, 4, 12, 8, 0),
            (8, 0, 7, 13, 0),
        ] {
            let (mut c, _, mut rng) = fixture();
            c.prepara_stock[idx] = 1;
            let r = c.raid.as_mut().unwrap();
            if idx == 5 {
                r.discard.extend(r.deck.drain(..extra));
            }
            if idx == 6 {
                r.deck[0].card_id = 24;
                r.deck[3].card_id = 29;
            }
            if idx == 7 {
                r.hand.extend(r.deck.drain(..extra));
            }
            let selected = r.selected_cards.clone();
            apply_prepara_charge(&mut c, idx, &mut rng).unwrap();
            let r = c.raid.unwrap();
            assert_eq!(
                (r.hand.len(), r.deck.len(), r.discard.len()),
                (hand, deck, discard),
                "{idx}"
            );
            let ids = |cards: &[DeckCard]| {
                cards
                    .iter()
                    .map(|c| c.instance_id.parse::<i32>().unwrap())
                    .collect::<Vec<_>>()
            };
            match (idx, extra) {
                (5, 5) => {
                    assert_eq!(ids(&r.discard), [17, 15]);
                    assert_eq!(ids(&r.deck), [1, 7, 10, 0, 3, 14, 9, 5, 18, 19, 16]);
                }
                (6, _) => {
                    assert_eq!(r.hand.last().unwrap().card_id, 29);
                    assert_eq!(ids(&r.deck), [17, 18, 16, 7, 10, 1, 15, 0, 5, 19, 14, 3]);
                }
                (7, 0) => assert_eq!(ids(&r.hand[7..]), [1, 18]),
                (8, _) => assert_eq!(ids(&r.hand), [8, 18, 11, 7, 1, 4, 9]),
                _ => {}
            }
            if idx == 8 {
                assert!(r.selected_cards.is_empty());
            } else {
                assert_eq!(r.selected_cards, selected);
            }
        }
    }

    fn placed(tid: i32, row: i32, column: i32) -> crate::rules::TreaSlot {
        crate::rules::TreaSlot {
            tid,
            state: 1,
            build_id: 1,
            floor: 1,
            gx: row,
            gy: column,
        }
    }

    #[test]
    fn pickup_requires_a_placed_slot_at_the_cleared_cell() {
        for (row, column) in [(4, 2), (5, 3)] {
            for ids in [[9, 2], [2, 9]] {
                let (mut c, mut t, mut rng) = fixture();
                let room = &mut t.rooms[0];
                room.gx = 2;
                room.gy = 4;
                room.other_positions.push((3, 5));
                room.treasure_capacity = 2;
                c.trea_slots = vec![
                    placed(ids[0], row, column),
                    placed(ids[1], row, column),
                    placed(3, column, row),
                    placed(4, row, column),
                    placed(5, row, column),
                    placed(6, row, column),
                ];
                c.trea_slots[3].floor = 2;
                c.trea_slots[4].state = 2;
                c.trea_slots[5].build_id = 2;
                let mut expected = c.trea_slots.clone();
                expected[1].state = 2;
                expected[1].build_id = 0;
                assert!(execute_play(&mut c, &t, &mut rng).unwrap());
                assert_eq!(c.raid.as_ref().unwrap().collected_treasures, [ids[1]]);
                assert_eq!(c.trea_slots, expected);
                assert!(c.loot_counts.is_empty());
            }
        }
    }

    #[test]
    fn resumed_raid_skips_an_already_collected_placement() {
        let (mut c, mut t, mut rng) = fixture();
        t.rooms[0].treasure_capacity = 1;
        // Older checkpoints deferred the slot change until settlement.
        c.trea_slots.push(placed(7, 0, 0));
        c.raid.as_mut().unwrap().collected_treasures.push(7);
        assert!(execute_play(&mut c, &t, &mut rng).unwrap());
        assert_eq!(c.raid.as_ref().unwrap().collected_treasures, [7]);
        settle_raid(&mut c, &t);
        assert!(c.trea_slots[0].is_held());
        assert_eq!(c.loot_counts[&7], 1);
    }

    #[test]
    fn empty_rooms_never_draw_from_other_sites_even_on_exit() {
        let (mut c, mut t, mut rng) = fixture();
        t.rooms = (101..=103)
            .map(|id| RoomDef {
                id,
                build_id: 1,
                floor: 1,
                gx: id - 100,
                gy: 4,
                ..Default::default()
            })
            .collect();
        c.trea_slots = vec![placed(7, 4, 7), placed(8, 4, 3)];
        let before = c.trea_slots.clone();
        for id in 101..=103 {
            select(&mut c, 1);
            assert_eq!(execute_play(&mut c, &t, &mut rng).unwrap(), id == 103);
            assert!(c.raid.as_ref().unwrap().collected_treasures.is_empty());
        }
        assert_eq!(c.trea_slots, before);
    }

    #[test]
    fn floor_one_retreat_and_top_floor_exit() {
        let (mut c, mut t, mut rng) = fixture();
        t.rooms = [
            (2301, 1),
            (2303, 1),
            (2306, 1),
            (2309, 1),
            (2312, 2),
            (2324, 3),
            (2341, 4),
        ]
        .into_iter()
        .map(|(id, floor)| RoomDef {
            id,
            build_id: 23,
            floor,
            gx: 2,
            gy: 4,
            treasure_capacity: i32::from(id == 2341),
            ..Default::default()
        })
        .collect();
        let mut slot = placed(100, 4, 2);
        slot.build_id = 23;
        slot.floor = 4;
        c.trea_slots.push(slot);
        for clears in [3, 7, 7] {
            start_raid(&mut c, &t, 23, &mut rng).unwrap();
            for i in 1..=clears {
                select(&mut c, 1);
                assert_eq!(execute_play(&mut c, &t, &mut rng).unwrap(), i == 7);
                if i < 7 || c.loot_held.contains(&100) {
                    assert!(c.raid.as_ref().unwrap().collected_treasures.is_empty());
                } else {
                    assert_eq!(c.raid.as_ref().unwrap().collected_treasures, [100]);
                }
            }
            if clears == 3 {
                assert_eq!(c.raid.as_ref().unwrap().floor, 1);
                retreat_raid(&mut c).unwrap();
            }
            settle_raid(&mut c, &t);
            assert_eq!(c.loot_counts.get(&100).copied(), (clears == 7).then_some(1));
        }
    }

    #[test]
    fn default_move_backtracks_without_replaying_cleared_rooms() {
        let (mut c, mut t, mut rng) = fixture();
        t.rooms[0].treasure_capacity = 2;
        t.rooms[0].gx = 3;
        c.trea_slots = vec![placed(7, 0, 3), placed(8, 0, 3)];
        for id in [41, 42] {
            t.rooms.push(RoomDef {
                id,
                build_id: 1,
                floor: 1,
                base_diff: 1,
                ..Default::default()
            });
        }
        for (room_idx, links) in [(0, vec![1, 2]), (1, vec![0])] {
            t.routes.push(RouteDef {
                build_id: 1,
                floor: 1,
                room_idx,
                edges: links.into_iter().map(|i| (i, "path".into())).collect(),
            });
        }
        for id in [41, 40, 42] {
            if id != 42 {
                select(&mut c, 1);
                assert!(!execute_play(&mut c, &t, &mut rng).unwrap());
            }
            let r = c.raid.as_mut().unwrap();
            assert_eq!(execute_decision(r, &t), Some(Execute::Move(id)));
            let before = (
                r.room_clears,
                r.collected_treasures.clone(),
                r.played_history.len(),
            );
            move_room(r, &t, id).unwrap();
            assert_eq!(
                before,
                (
                    r.room_clears,
                    r.collected_treasures.clone(),
                    r.played_history.len()
                )
            );
            assert_eq!(r.pending_retreat_or_move, id == 40);
        }
        select(&mut c, 1);
        assert!(execute_play(&mut c, &t, &mut rng).unwrap());
        let raid = c.raid.unwrap();
        assert_eq!(raid.cleared_rooms, [40, 41, 42]);
        assert_eq!(raid.collected_treasures, [8]);
        assert_eq!(c.trea_slots[0].state, 1);
    }

    #[test]
    fn branch_move_and_stairs() {
        let (mut c, mut t, mut rng) = fixture();
        for (id, floor) in [(42, 1), (43, 1), (50, 2)] {
            t.rooms.push(RoomDef {
                id,
                build_id: 1,
                floor,
                base_diff: 1,
                special: if id == 43 { "stairs" } else { "" }.into(),
                ..Default::default()
            });
        }
        t.routes.push(RouteDef {
            build_id: 1,
            floor: 1,
            room_idx: 0,
            edges: vec![(1, "a".into()), (2, "b".into()), (3, "bad".into())],
        });
        assert_eq!(adjacent_rooms(c.raid.as_ref().unwrap(), &t).len(), 2);
        assert!(!execute_play(&mut c, &t, &mut rng).unwrap());
        let data = Data {
            tables: t,
            ..Default::default()
        };
        let mut st = KaitouState {
            campaign: c,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        let mut action = |id| {
            flow_raid::apply_action(
                &data,
                &mut st,
                &mut Progress::default(),
                &mut profile,
                crate::flow_raid::RaidAction::parse("raid:move").unwrap(),
                Some(&format!("room_{id}")),
            )
        };
        assert!(action(50).is_err());
        action(43).unwrap();
        let c = &mut st.campaign;
        let r = c.raid.as_ref().unwrap();
        assert_eq!((r.room_index, r.current_room_id), (2, 43));
        select(c, 1);
        assert!(!execute_play(c, &data.tables, &mut rng).unwrap());
        let r = c.raid.as_ref().unwrap();
        assert_eq!((r.floor, r.current_room_id), (2, 50));
        assert_eq!(r.visited_rooms, BTreeSet::from([40, 43, 50]));
        select(c, 1);
        assert!(execute_play(c, &data.tables, &mut rng).unwrap());
    }

    #[test]
    fn play_room_selects_loss_motion_for_negative_margin() {
        let (mut campaign, tables, _) = fixture();
        campaign.raid.as_mut().unwrap().difficulty_override = Some(8);
        let mut data = Data {
            tables,
            ..Default::default()
        };
        for name in ["ra00a00a", "ra00a00z", "ra00a00y"] {
            let script = aoi_assets::spact::script(
                b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\nWAIT 1",
            )
            .unwrap();
            data.motions.insert(("unit".into(), name.into()), script);
        }
        let mut st = KaitouState {
            campaign,
            ..Default::default()
        };
        flow_raid::play_room(&data, &mut st, &mut Progress::default()).unwrap();
        let turn = st.campaign.raid.as_ref().unwrap().played_history[0]
            .result
            .as_ref()
            .unwrap();
        assert_eq!((turn.power, turn.target, turn.success), (3, 8, false));
        assert_eq!(st.ui.unit_motion.action.as_deref(), Some("ra00a00y"));
    }

    #[test]
    fn signed_turn_rates_are_applied_before_settlement() {
        let (mut c, mut t, mut rng) = fixture();
        t.room_types[0].failure_percent = 150;
        t.status_rates.insert(1, [100, 120]);
        let r = c.raid.as_mut().unwrap();
        r.alarms_triggered = 1;
        r.difficulty_override = Some(8);
        resolve_play(&mut c, &t, &mut rng, None).unwrap();
        let turn = c.raid.as_ref().unwrap().played_history[0]
            .result
            .as_ref()
            .unwrap();
        assert_eq!(
            (turn.target, turn.power, turn.score, turn.success),
            (8, 3, -9, false)
        );
        let settlement = settle_raid(&mut c, &t);
        assert_eq!((settlement.room_points, settlement.total_points), (-9, 0));
    }

    #[test]
    fn effective_power_drives_table_combos() {
        let (mut c, mut t, mut rng) = fixture();
        select(&mut c, 2);
        t.room_types[0].stat_affinity = 3;
        t.card_combos[0] = CardComboDef {
            id: 77,
            kind: CardComboKind::AllActor1,
            min_cards: 2,
            val_mode: CardComboScale::Count,
            val_bonus: 2,
            pt_mode: CardComboScale::Power,
            pt_bonus: 3,
            ..Default::default()
        };
        let r = c.raid.as_ref().unwrap();
        let (power, combo) = selected_power_and_combos(r, &t);
        assert_eq!(power, 12);
        assert_eq!(combo.triggered_ids, [77]);
        assert_eq!(combo.point_bonus, 12);
        execute_play(&mut c, &t, &mut rng).unwrap();
        assert_eq!(c.raid.unwrap().room_points, 15);
        assert_eq!(c.card_combo_counts[&77], 1);
        assert_eq!(c.global_card_combo_counts[&77], 1);
    }

    #[test]
    fn held_difficulty_groups_normal_cards_by_attribute_across_owners() {
        let (mut c, mut t, _) = fixture();
        t.cards[0].effect = CardEffectId::Hold3AddDiff;
        t.cards[0].effect_param = -3;
        t.cards.push(CardDef {
            id: 4,
            owner: 2,
            attr: 3,
            skill_flag: -1,
            effect: CardEffectId::Hold3AddDiff,
            effect_param: -3,
            ..Default::default()
        });
        let r = c.raid.as_mut().unwrap();
        r.hand[1].card_id = 4;
        r.hand.truncate(4);
        assert_eq!(effects(r, &t, &t.rooms[0]).diff, -3);
        r.hand.pop();
        assert_eq!(effects(r, &t, &t.rooms[0]).diff, 0);
    }

    #[test]
    fn held_difficulty_excludes_selected_cards_but_encounter_counts_the_hand() {
        let (mut c, mut t, _) = fixture();
        c.raid.as_mut().unwrap().hand.truncate(4);
        for (selected, delta) in [(1, 2), (2, 0)] {
            select(&mut c, selected);
            let r = c.raid.as_ref().unwrap();
            t.cards[0].effect = CardEffectId::Hold3AddDiff;
            assert_eq!(effects(r, &t, &t.rooms[0]).diff, delta);
            t.cards[0].effect = CardEffectId::Hold3AddEnc;
            assert_eq!(effects(r, &t, &t.rooms[0]).encounter, 42);
        }
    }

    #[test]
    fn hand_and_selected_effects() {
        let (mut c, mut t, mut rng) = fixture();
        c.buildings[0].rival_id = -1;
        c.raid_diff_mod = 2;
        let r = c.raid.as_mut().unwrap();
        r.use_counts.insert(9, 2);
        r.discard.extend(r.deck.drain(0..4));
        let r = c.raid.as_ref().unwrap();
        for (name, expected) in [
            (CardEffectId::DoubleVal, 6),
            (CardEffectId::AddVal, 5),
            (CardEffectId::SetVal, 2),
            (CardEffectId::AddCountVal, 5),
            (CardEffectId::SetCountVal, 2),
            (CardEffectId::DivDeckSetVal, 4),
            (CardEffectId::DivDiscardSetVal, 2),
            (CardEffectId::ValUseCount, 4),
            (CardEffectId::Use2SetVal, 3),
            (CardEffectId::HoldAddNoExtra, 15),
        ] {
            t.cards[0].effect = name;
            assert_eq!(selected_power_and_combos(r, &t).0, expected, "{name:?}");
        }
        for (name, expected) in [
            (CardEffectId::Hold3AddDiff, 8),
            (CardEffectId::DisableExtraMod, 2),
            (CardEffectId::SetDiff, 6),
            (CardEffectId::DoubleDiff, 8),
            (CardEffectId::DivDiff, 5),
            (CardEffectId::HoldAddNoExtra, 2),
        ] {
            t.cards[0].effect = name;
            assert_eq!(target_difficulty(&c, r, &t), expected, "{name:?}");
        }
        for (name, expected) in [
            (CardEffectId::Hold3AddEnc, 42),
            (CardEffectId::Hold3DivEnc, 20),
        ] {
            t.cards[0].effect = name;
            assert_eq!(effects(r, &t, &t.rooms[0]).encounter, expected);
        }
        select(&mut c, 2);
        t.cards[0].effect = CardEffectId::Use2SetVal;
        assert_eq!(selected_power_and_combos(c.raid.as_ref().unwrap(), &t).0, 4);
        c.raid.as_mut().unwrap().hand[1].card_id = 1;
        t.cards[0].effect = CardEffectId::DoubleVal;
        for (target, expected) in [
            (TargetCard::This, 9),
            (TargetCard::Other, 9),
            (TargetCard::All, 12),
        ] {
            t.cards[0].target_card = target;
            assert_eq!(
                selected_power_and_combos(c.raid.as_ref().unwrap(), &t).0,
                expected
            );
        }
        t.cards[0].target_room = TargetRoom::Cat(2);
        assert_eq!(selected_power_and_combos(c.raid.as_ref().unwrap(), &t).0, 6);
        t.cards[0].target_room = TargetRoom::Cat(3);
        t.cards[0].effect = CardEffectId::HoldAddNoExtra;
        execute_play(&mut c, &t, &mut rng).unwrap();
        assert!(c.raid.unwrap().extra_mod_disabled);
    }

    #[test]
    fn piles_and_persistent_power() {
        for (name, hand, discard) in [
            (CardEffectId::Use3Draw, 9, 7),
            (CardEffectId::Use3Return, 7, 5),
            (CardEffectId::Use3Salvage, 7, 5),
            (CardEffectId::Use3Power, 7, 7),
            (CardEffectId::SetValDiscard, 7, 10),
            (CardEffectId::SwapHandDiscard, 7, 7),
            (CardEffectId::SwapDeckDiscard, 7, 12),
        ] {
            let (mut c, mut t, mut rng) = fixture();
            select(&mut c, 3);
            let r = c.raid.as_mut().unwrap();
            r.discard.extend(r.deck.drain(0..4));
            let recovered = r.discard.last().unwrap().instance_id.clone();
            t.cards[0].effect = name;
            execute_play(&mut c, &t, &mut rng).unwrap();
            let r = c.raid.unwrap();
            assert_eq!((r.hand.len(), r.discard.len()), (hand, discard), "{name:?}");
            assert_eq!(r.hand.len() + r.deck.len() + r.discard.len(), 20);
            assert_eq!(r.use_counts[&9], 3);
            if name == CardEffectId::Use3Power {
                assert_eq!(r.hand.iter().filter(|c| c.power == 5).count(), 4);
            }
            if name == CardEffectId::Use3Salvage || name == CardEffectId::SwapHandDiscard {
                assert!(r.hand.iter().any(|c| c.instance_id == recovered));
            }
        }
    }

    #[test]
    fn failure_penalties() {
        for (penalty, alarms, discard, vigilance) in [
            (5, 0, 1, 0),
            (1, 1, 1, 1),
            (4, 0, 1, 0),
            (3, 0, 1, 0),
            (2, 1, 2, 0),
        ] {
            let (mut c, mut t, mut rng) = fixture();
            t.rooms[0].base_diff = 90;
            t.room_types[0].category_id = penalty;
            c.raid.as_mut().unwrap().collected_treasures.push(1);
            assert_eq!(execute_play(&mut c, &t, &mut rng).unwrap(), penalty == 5);
            let r = c.raid.unwrap();
            assert_eq!(r.collected_treasures.is_empty(), penalty == 5);
            assert_eq!(
                (
                    r.alarms_triggered,
                    r.discard.len(),
                    c.buildings[0].vigilance
                ),
                (alarms, discard, vigilance)
            );
            assert_eq!((r.room_index, r.current_room_id), (0, 40));
        }
        let (mut c, mut t, mut rng) = fixture();
        t.rooms[0].guard_name = "watch".into();
        t.rooms[0].enc_rate = 98;
        t.cards[0].effect = CardEffectId::Hold3AddEnc;
        t.room_types.push(RoomTypeDef {
            id: 2,
            name: "watch".into(),
            category_id: 3,
            diff_base: 50,
            ..Default::default()
        });
        execute_play(&mut c, &t, &mut rng).unwrap();
        assert_eq!(c.raid.unwrap().alarms_triggered, 1);
    }

    #[test]
    fn consecutive_skills_require_distinct_turns() {
        let (mut c, mut t, _) = fixture();
        t.cards[0].skill_flag = 0;
        let r = c.raid.as_mut().unwrap();
        let row = ResComboDef {
            cond: ResComboCond::ConsecutiveCards(Skill),
            threshold: 5,
            param2: 1,
            ..Default::default()
        };
        let turn = PlayedTurn {
            cards: r.hand.clone(),
            ..Default::default()
        };
        r.played_history = vec![turn.clone(); 4];
        assert_eq!(result_times(&row, r, &t, None), None);
        r.played_history.push(turn);
        assert_eq!(result_times(&row, r, &t, None), Some(5));
        r.played_history[2].cards.clear();
        assert_eq!(result_times(&row, r, &t, None), None);
    }

    #[test]
    fn all_result_conditions_scale_and_record_once() {
        let (mut c, mut t, _) = fixture();
        let b = &mut c.buildings[0];
        b.info = 3;
        b.info_max = 3;
        b.rival_id = 4;
        b.vigilance = 2;
        let r = c.raid.as_mut().unwrap();
        r.collected_treasures.push(1);
        r.prepara_used = 1;
        r.room_points = 60;
        for _ in 0..2 {
            let mut cards = r.hand.drain(..2).collect::<Vec<_>>();
            cards[1].card_id = 6;
            r.played_history.push(PlayedTurn {
                cards,
                combos: vec![77],
                success: true,
                category_id: 3,
                points: 30,
                ..Default::default()
            });
        }
        use ResComboCond::*;
        t.cards[0].attr = 1;
        let cases = [
            (EveryTurnClear, 2),
            (EveryTurnCombo, 2),
            (OnlyCards(&[Actor1, Actor2]), 4),
            (EqualCards(&[Actor1, Actor2]), 2),
            (CardCount(Actor1), 2),
            (ConsecutiveCards(Actor1), 2),
            (MajorityCard(Attr(1)), 4),
            (ComboCount(77), 2),
            (RivalActive, 1),
            (FullFloorClear, 1),
            (TotalTurnPoints, 60),
            (InfoMaxed, 1),
            (PreparaUsed, 1),
            (BuildingVigilance, 2),
            (TreasureCount, 1),
            (ObstacleCategoryCount(3), 2),
        ];
        for (i, (kind, times)) in cases.iter().enumerate() {
            let mut row = ResComboDef {
                id: i as i32 + 11,
                cond: *kind,
                threshold: *times + 1,
                eff_mode: ResComboScale::Times,
                points: 2,
                ..Default::default()
            };
            assert_eq!(result_times(&row, r, &t, Some(b)), None, "{kind:?}");
            row.threshold = *times;
            assert_eq!(result_times(&row, r, &t, Some(b)), Some(*times), "{kind:?}");
            t.res_combos.push(row);
        }
        let res = settle_raid(&mut c, &t);
        assert_eq!(res.res_combo_names.len(), 16);
        assert_eq!(
            res.res_combo_points,
            cases.iter().map(|x| 2 * x.1).sum::<i32>()
        );
        assert_eq!(c.res_combo_counts, c.global_res_combo_counts);
        assert_eq!(c.res_combo_counts.len(), 16);
        assert!(c.res_combo_counts.values().all(|&n| n == 1));
    }
}

#[test]
fn escape_retreat_and_capture_settle_once() {
    for (arrested, retreat) in [(false, false), (false, true), (true, false)] {
        let mut c = CampaignState {
            raid: Some(RaidState {
                arrested,
                room_points: 40,
                collected_treasures: vec![7],
                ..Default::default()
            }),
            ..Default::default()
        };
        let t = Tables {
            treasures: vec![crate::tables::TreasureDef {
                desc: String::new(),
                growth_points: 1,
                id: 7,
                points: 12,
                category: "sample".into(),
                seasons: [1; 6],
                placement_tags: "*".into(),
                placement_rank: 1,
                redistribute: true,
                rank: 1,
                name: "item".into(),
            }],
            ..Default::default()
        };
        if retreat {
            retreat_raid(&mut c).unwrap();
        }
        let res = settle_raid(&mut c, &t);
        assert_eq!(res.arrested, arrested);
        assert_eq!(res.total_points, if arrested { 40 } else { 52 });
        assert_eq!(c.loot_held.contains(&7), !arrested);
        assert_eq!(c.loot_counts.get(&7).copied(), (!arrested).then_some(1));
        assert_eq!(c.global_loot_counts, c.loot_counts);
        assert_eq!(settle_raid(&mut c, &t).total_points, 0);
        assert_eq!(c.total_points, res.total_points);
        assert_eq!(c.carryover_points, i32::from(!arrested));
    }
}

#[cfg(test)]
mod settlement {
    use super::*;
    use crate::{
        Data, flow_raid,
        rules::CardComboKind,
        state::{KaitouState, Screen},
        tables::*,
    };
    use aoi_core::{
        profile::{Profile, Progress},
        session::TitleProjection,
    };
    use serde_json::json;

    fn fixture() -> Data {
        let mut data = Data::default();
        data.scripts.insert(
            "bo0100.box".into(),
            vec![aoi_core::vm::runtime::Script {
                path: "week".into(),
                code: vec![aoi_core::vm::Instruction {
                    pc: 0,
                    end_pc: 1,
                    opcode: aoi_core::vm::Opcode::Non,
                    operands: vec![],
                    target: None,
                }],
            }],
        );
        let t = &mut data.tables;
        for i in 1..=2 {
            t.weeks.push(WeekDef {
                calendar_week: i,
                banner_idx: None,
                year: 1,
                month: 1,
                week_of_month: i,
                season: 1,
                actionable: true,
                label: "Week".into(),
            });
        }
        t.rooms.push(RoomDef {
            id: 1,
            build_id: 1,
            floor: 1,
            base_diff: 1,
            treasure_capacity: 1,
            ..Default::default()
        });
        t.room_types.push(RoomTypeDef {
            success_percent: 20,
            category_id: 1,
            ..Default::default()
        });
        t.cards.push(CardDef {
            id: 1,
            attr: 1,
            skill_flag: -1,
            ..Default::default()
        });
        t.card_combos.push(CardComboDef {
            id: 2,
            kind: CardComboKind::AnyCards,
            min_cards: 2,
            pt_bonus: 4,
            ..Default::default()
        });
        t.res_combos.push(ResComboDef {
            id: 3,
            name: "Clean".into(),
            cond: ResComboCond::EveryTurnClear,
            points: 6,
            ..Default::default()
        });
        t.treasures.push(TreasureDef {
            desc: String::new(),
            id: 7,
            name: "Gem".into(),
            category: "Stone".into(),
            rank: 1,
            seasons: [1; 6],
            placement_tags: "*".into(),
            placement_rank: 1,
            redistribute: true,
            points: 12,
            growth_points: 3,
        });
        t.trea_combos.push(TreaComboDef {
            id: 4,
            name: "Set".into(),
            items: vec!["Gem".into()],
            points: 8,
            desc: String::new(),
        });
        data
    }

    #[test]
    fn combined_rewards_and_repeat_pickup() {
        transaction(0, 0, 0, 0);
        transaction(1, 1, 0, 3);
    }

    #[test]
    fn inherited_discovery_and_independent_counts() {
        transaction(0, 7, 14, 14);
        transaction(2, 9, 5, 96);
    }

    #[test]
    fn growth_at_and_across_cap() {
        transaction(3, 12, 11, 98);
        transaction(4, 14, 12, 99);
    }

    fn transaction(current: i32, lifetime: i32, inherited: i32, growth: i32) {
        let data = fixture();
        let t = &data.tables;
        let mut c = CampaignState::new(t);
        c.trea_slots.push(crate::rules::TreaSlot {
            tid: 7,
            state: 1,
            build_id: 1,
            floor: 1,
            ..Default::default()
        });
        c.ng_plus_carryover = inherited;
        c.total_points = 100 + inherited;
        c.season_points = 11;
        c.carryover_points = growth;
        c.levels[10] = 5;
        c.deck = (0..6)
            .map(|i| DeckCard {
                instance_id: i.to_string(),
                card_id: 1,
                power: 3,
                enabled: true,
            })
            .collect();
        if lifetime > 0 {
            c.loot_ever.insert(7);
            c.global_loot_counts.insert(7, lifetime);
            c.global_trea_combo_counts.insert(4, 2);
        }
        if current > 0 {
            c.loot_counts.insert(7, current);
            // Prior pickup counts survive a return to the building.
            c.trea_combo_counts.insert(4, 1);
        }
        c.card_combo_counts.insert(2, 2);
        c.global_card_combo_counts.insert(2, 9);
        c.res_combo_counts.insert(3, 1);
        c.global_res_combo_counts.insert(3, 8);
        let mut rng = Random::new(17);
        start_raid(&mut c, t, 1, &mut rng).unwrap();
        let r = c.raid.as_mut().unwrap();
        r.selected_cards = r.hand[..2].iter().map(|d| d.instance_id.clone()).collect();
        let mut st = KaitouState {
            screen: Screen::InfiltrationWnd,
            campaign: c.clone(),
            ..Default::default()
        };
        let mut p = Progress::default();
        p.vm.rng = rng.clone();
        assert!(execute_play(&mut c, t, &mut rng).unwrap());
        assert_eq!(c.raid.as_ref().unwrap().collected_treasures, [7]);
        assert_eq!(c.loot_counts.get(&7).copied().unwrap_or(0), current);
        assert_eq!(c.global_loot_counts.get(&7).copied().unwrap_or(0), lifetime);
        assert_eq!(
            (c.total_points, c.season_points, c.carryover_points),
            (100 + inherited, 11, growth)
        );
        let result = settle_raid(&mut c, t);
        let set = if current == 0 { 8 } else { 0 };
        let points = 23 + set;
        assert!(!result.arrested);
        assert_eq!(result.rooms_cleared, 1);
        assert_eq!(result.treasure_names, ["Gem"]);
        assert_eq!(result.res_combo_names, ["Clean"]);
        assert_eq!(result.trea_combo_names.len(), usize::from(current == 0));
        assert_eq!(
            [
                result.room_points,
                result.res_combo_points,
                result.treasure_points,
                result.trea_combo_points,
                result.total_points
            ],
            [5, 6, 12, set, points]
        );
        assert_eq!(
            (c.total_points, c.season_points),
            (100 + inherited + points, 11 + points)
        );
        assert_eq!(
            (c.carryover_points, c.ng_plus_carryover, c.levels[10]),
            ((growth + 3).min(99), inherited, 5)
        );
        assert!(c.loot_held.contains(&7) && c.loot_ever.contains(&7) && c.trea_slots[0].is_held());
        assert_eq!(
            (c.loot_counts[&7], c.global_loot_counts[&7]),
            (current + 1, lifetime + 1)
        );
        assert_eq!(
            (c.card_combo_counts[&2], c.global_card_combo_counts[&2]),
            (3, 10)
        );
        assert_eq!(
            (c.res_combo_counts[&3], c.global_res_combo_counts[&3]),
            (2, 9)
        );
        assert_eq!(
            (c.trea_combo_counts[&4], c.global_trea_combo_counts[&4]),
            (1, 2 * i32::from(lifetime > 0) + i32::from(current == 0))
        );
        let after = json!(c);
        assert_eq!(settle_raid(&mut c, t).total_points, 0);
        assert_eq!(json!(c), after);

        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        let send = |st: &mut KaitouState, p: &mut Progress, profile: &mut Profile, target: &str| {
            flow_raid::apply_action(
                &data,
                st,
                p,
                profile,
                crate::flow_raid::RaidAction::parse(target).unwrap(),
                None,
            )
            .unwrap();
        };
        send(&mut st, &mut p, &mut profile, "raid:execute");
        assert_eq!(st.screen, Screen::BuildResult);
        assert_eq!(json!(st.campaign), after);
        assert!(st.campaign.raid.is_none());
        let mut view = TitleProjection::default();
        flow_raid::populate_projection(&data, &st, false, &Default::default(), &mut view);
        assert_eq!(view.values["treasure_0"], "Gem");
        assert_eq!(view.values["result_0"], 12);
        assert_eq!(view.variants["result_1"], "off");
        for (attribute, skill) in [(0, 5), (0, 2), (3, 2)] {
            let mut st = st.clone();
            st.campaign.levels[0] = attribute;
            st.campaign.levels[10] = skill;
            let mut row = TitleProjection::default();
            flow_raid::populate_projection(&data, &st, false, &Default::default(), &mut row);
            assert_eq!(row.tracks["result_category_0"].entry, "act_g01.agf");
            assert_eq!(row.values["result_target_0"], " 1");
            assert_eq!(row.values["result_power_0"], " 6");
            assert_eq!(row.values["result_combo_0"], "  4");
            assert_eq!(row.values["result_score_0"], "  1");
            assert_eq!(row.variants["result_turn_1"], "off");
        }
        for (i, n) in [1, 4, 6, 12, set, points].into_iter().enumerate() {
            assert_eq!(view.values[&format!("points_{i}")], n);
        }
        let ui = json!(st.ui);
        settle_raid(&mut st.campaign, &data.tables);
        assert_eq!(json!(st.ui), ui);
        assert_eq!(json!(st.campaign), after);
        send(&mut st, &mut p, &mut profile, "raid:finish");
        assert_eq!(st.screen, Screen::OfficeWnd);
        assert_eq!(st.campaign.week, 1);
        assert_eq!(st.campaign.total_points, c.total_points);
        assert_eq!(st.campaign.loot_counts, c.loot_counts);
        assert_eq!(st.campaign.carryover_points, c.carryover_points);
    }
}
