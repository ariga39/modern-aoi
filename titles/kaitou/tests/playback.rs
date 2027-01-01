mod support;
use proptest::prelude::*;
use serde_json::{Value, json};
use support::{Run, Scenario};

const OFFICE: &str = "OfficeWnd";
const MESSAGE: &str = "MessageWnd";
const RAID: &str = "InfiltrationWnd";
const RESULT: &str = "BuildResult";

fn compare(a: &Value, b: &Value, path: &str) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys()) {
                assert_eq!(
                    x.contains_key(key),
                    y.contains_key(key),
                    "{path}.{key} presence"
                );
                compare(&x[key], &y[key], &format!("{path}.{key}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "{path}.length");
            for (i, (l, r)) in x.iter().zip(y).enumerate() {
                compare(l, r, &format!("{path}[{i}]"))
            }
        }
        _ => assert_eq!(a, b, "{path}"),
    }
}

#[derive(Clone, Copy, Debug)]
enum End {
    Escape,
    Retreat,
    Arrest,
    Finish,
}

struct Playback {
    live: Run,
    cold: Run,
    mask: u8,
    eligible: u32,
    restarts: u32,
    choice: usize,
    card: usize,
}
impl Playback {
    fn new(case: Scenario, mask: u8, choice: usize, card: usize) -> Self {
        Self {
            live: Run::new(case),
            cold: Run::new(case),
            mask,
            eligible: 0,
            restarts: 0,
            choice,
            card,
        }
    }
    fn check(&self, target: &str) {
        let path = format!(
            "action {} {target} mask={}",
            self.live.actions.len(),
            self.mask
        );
        compare(&self.live.canonical(), &self.cold.canonical(), &path);
        assert_eq!(
            self.live.view.projection.available_actions,
            self.cold.view.projection.available_actions,
            "{path}"
        );
    }
    fn step(&mut self, target: &str, screen: &str) {
        for r in [&mut self.live, &mut self.cold] {
            match target {
                "tick" => r.send(target, None, json!(3), screen, true),
                "choose" => r.item(target, &format!("choice_{}", self.choice), screen),
                "raid:select_card" => {
                    let id = r.view.projection.lists
                        [&format!("hand_{}", self.card % r.campaign().raid.unwrap().hand.len())][0]
                        .instance_id
                        .clone();
                    r.item(target, &id, screen)
                }
                _ => r.click(target, screen),
            }
        }
        self.check(target);
        assert_eq!(self.live.audio, self.cold.audio, "{target}");
    }
    fn checkpoint(mut self, screen: &str) -> Self {
        let save = self.mask & (1 << self.eligible) != 0;
        self.eligible += 1;
        if save {
            self.cold.save();
            self.cold = self.cold.reload(screen);
            self.restarts += 1;
            self.check("cold load");
            self.cold.reject("choose", false);
            self.cold.reject("raid:finish", false);
        }
        self
    }
    fn tutorial(mut self, ranking: bool) -> Self {
        self.step("choose", MESSAGE);
        assert_eq!(self.live.audio, json!([{"channel":"voice","cue":"cue"}]));
        assert_eq!(self.live.choice(), self.choice as i32);
        self.step("tick", MESSAGE);
        self = self.checkpoint(MESSAGE);
        assert_eq!(self.cold.choice(), self.choice as i32);
        if ranking {
            self.step("advance", "RankingWnd");
            self.step("ranking:close", OFFICE);
        } else {
            self.step("advance", OFFICE);
        }
        self
    }
}

fn route(end: End, mask: u8, choice: usize, card: usize) -> u32 {
    let finale = matches!(end, End::Finish);
    let alarm = matches!(end, End::Retreat | End::Arrest);
    let case = if finale {
        Scenario::Finale
    } else if alarm {
        Scenario::Alarm
    } else {
        Scenario::Weekly
    };
    let mut p = Playback::new(case, mask, choice, card);
    p.step("route:new_game", MESSAGE);
    p = p.tutorial(false).checkpoint(OFFICE);
    if !finale {
        if matches!(end, End::Escape) && choice == 1 {
            p.step("office:cardctrl", "CardCtrl");
            p.step("deck:copy:0", "CardCtrl");
            p.step("deck:confirm", OFFICE);
            assert!(!p.live.campaign().deck[0].enabled);
        }
        p.step("office:prepara", "PreparaWnd");
        p.step("prepara:pick:0", "PreparaWnd");
        p.step("modal:confirm", MESSAGE);
        p = p.tutorial(false).checkpoint(OFFICE);
        assert_eq!(p.live.campaign().prepara_stock[0], 1);
    }
    p.step("office:raid", "OfficeMapView");
    p.step("map:confirm", RAID);
    for i in 1..=3 {
        p.step("raid:select_card", RAID);
        p.step("raid:execute", RAID);
        if i < 3 {
            let id = format!("room_{}", i + 1);
            for r in [&mut p.live, &mut p.cold] {
                r.item("raid:move", &id, RAID);
            }
            p.check("raid:move");
        }
    }
    assert_eq!(p.live.campaign().raid.unwrap().collected_treasures, [7]);
    if alarm {
        p.step("raid:select_card", RAID);
        p.step("raid:execute", RAID);
        assert_eq!(p.live.campaign().raid.unwrap().alarms_triggered, 1);
    }
    let arrested = matches!(end, End::Arrest);
    if matches!(end, End::Retreat) {
        p.step("raid:retreat", RESULT);
    } else {
        let n = if arrested { 4 } else { 1 };
        for i in 1..=n {
            p.step("raid:select_card", RAID);
            p.step("raid:execute", if i == n { RESULT } else { RAID });
        }
    }
    let c = p.live.campaign();
    assert!(c.raid.is_none());
    assert_eq!(
        c.buildings[0].vigilance,
        if arrested { 5 } else { i32::from(alarm) }
    );
    assert_eq!(c.loot_held.contains(&7), !arrested);
    assert_eq!(c.loot_ever.contains(&7), !arrested);
    assert_eq!(c.global_loot_counts, c.loot_counts);
    assert_eq!(c.carryover_points, if arrested { 0 } else { 3 });
    assert_eq!(c.season_points, c.total_points);
    assert_eq!(c.trea_slots[0].state, if arrested { 0 } else { 2 });
    assert_eq!(c.loot_counts.get(&7).copied(), (!arrested).then_some(1));
    assert_eq!(
        c.total_points,
        if arrested {
            30
        } else if alarm {
            42
        } else {
            52
        }
    );
    assert_eq!(p.live.view.projection.values["points_5"], c.total_points);
    assert_eq!(
        p.live.view.projection.values.contains_key("treasure_0"),
        !arrested
    );
    p.step("raid:finish", MESSAGE);
    p = p.tutorial(finale).checkpoint(OFFICE);
    let next = p.live.campaign();
    assert_eq!(next.week, if finale { 1 } else { 2 });
    assert_eq!(next.season, if finale { 2 } else { 3 });
    assert_eq!(next.loot_counts, c.loot_counts);
    assert_eq!(next.total_points, c.total_points);
    assert_eq!(next.buildings[0].vigilance, c.buildings[0].vigilance);
    p.step("office:gather", "OfficeGatherMap");
    if finale {
        assert!(!next.sorted_ranking.is_empty());
        for r in [&mut p.live, &mut p.cold] {
            r.item("gather:pick", "bld_1", "Title");
        }
        p.check("campaign finish");
        assert_eq!(p.live.canonical()["global"]["ng_plus_carryover"], 8);
        p.cold = p.cold.restart();
        assert!(
            p.cold
                .view
                .projection
                .available_actions
                .contains("open:extra")
        );
        assert_eq!(p.cold.canonical()["global"], p.live.canonical()["global"]);
        p.step("route:new_game", MESSAGE);
        p = p.tutorial(false);
        let c = p.live.campaign();
        assert_eq!(
            (c.ng_plus_carryover, c.carryover_points, c.total_points),
            (8, 8, 8)
        );
        assert_eq!(c.global_loot_counts[&7], 1);
        assert!(c.loot_counts.is_empty() && c.loot_held.is_empty() && c.loot_ever.contains(&7));
        p.step("office:prepara", "PreparaWnd");
        p.step("prepara:pick:0", "PreparaWnd");
        p.step("modal:confirm", MESSAGE);
        assert_eq!(p.live.campaign().prepara_stock[0], 1);
    } else {
        for r in [&mut p.live, &mut p.cold] {
            r.item("gather:pick", "bld_1", MESSAGE);
        }
        p.check("gather:pick");
        assert_eq!(p.live.campaign().week, 3);
        if matches!(end, End::Escape) {
            p = p.tutorial(false);
            p.step("office:raid", "OfficeMapView");
            p.step("map:confirm", RAID);
            p.step("raid:select_card", RAID);
            p.step("raid:execute", RAID);
            p.step("raid:retreat", RESULT);
            assert_eq!(p.live.campaign().total_points, 62);
            assert_eq!(p.live.campaign().global_loot_counts[&7], 1);
        }
    }
    assert!(p.restarts > 0);
    assert_eq!(p.restarts, mask.count_ones());
    p.restarts
}

#[test]
fn weekly_cycle() {
    route(End::Escape, 63, 1, 0);
}
#[test]
fn retreat() {
    route(End::Retreat, 63, 0, 1);
}
#[test]
fn arrest() {
    route(End::Arrest, 63, 1, 2);
}
#[test]
fn inheritance() {
    route(End::Finish, 15, 1, 3);
}

fn office(case: Scenario) -> Run {
    let mut r = Run::new(case);
    r.click("route:new_game", MESSAGE);
    finish_week_intro(&mut r);
    r
}
fn finish_week_intro(r: &mut Run) {
    r.item("choose", "choice_1", MESSAGE);
    r.click("advance", OFFICE);
}

fn browse(r: &mut Run, events: &[u8]) {
    r.click("office:title", OFFICE);
    r.click("modal:confirm", "Title");
    let initial = json!(r.campaign());
    let global = r.canonical();
    r.click("open:extra", "ExtraMain");
    for &e in events {
        r.toggle(e & 4 != 0);
        match e % 4 {
            0 => {
                r.click("extra:cg", "ExtraCg");
                r.item("extra:cg_view", "cg_0", "ExtraCg");
                r.toggle(false);
                assert!(r.view.projection.lists["cg_full"][0].thumbnail.is_some());
                r.toggle(true);
                r.click("extra:back", "ExtraCg");
            }
            1 => {
                r.click("extra:sound", "ExtraSound");
                r.click("extra:bgm:2", "ExtraSound");
                assert_eq!(r.audio.as_array().unwrap().is_empty(), e & 4 != 0);
            }
            2 => r.click("extra:hint", "ExtraHint"),
            _ => {
                r.click("extra:evnt", "ExtraEvnt");
                r.item("extra:evnt_play", "evnt_0", MESSAGE);
                assert_eq!(r.audio.as_array().unwrap().is_empty(), e & 4 != 0);
                assert_eq!(json!(r.campaign()), initial);
                r.toggle(true);
                assert_eq!(r.view.projection.values["dialogue"], "[Hidden]");
                r.reject("open:save", false);
                r.click("advance", "ExtraEvnt");
            }
        }
        r.click("extra:back", "ExtraMain");
        assert_eq!(json!(r.campaign()), initial);
    }
    r.click("extra:back", "Title");
    assert_eq!(json!(r.campaign()), initial);
    let after = r.canonical();
    for k in ["global", "vars", "unlocked", "read"] {
        assert_eq!(global[k], after[k]);
    }
}

fn run_strategy(order: [u8; 5], extra: Vec<usize>) {
    let mut r = office(Scenario::Weekly);
    let mut visits = [0, 1, 2, 3, 4];
    visits.sort_by_key(|&i| order[i]);
    let mut week = 0;
    for i in visits.into_iter().chain(extra) {
        r.toggle(order[i] & 1 != 0);
        r.reject("office:gather", true);
        match i {
            0 => {
                r.click("office:gather", "OfficeGatherMap");
                if week < 3 && r.campaign().buildings[0].info < 3 {
                    r.item("gather:pick", "bld_1", MESSAGE);
                    week += 1;
                    finish_week_intro(&mut r);
                } else {
                    r.click("back", OFFICE);
                }
            }

            1 => {
                r.click("office:prepara", "PreparaWnd");
                r.click("prepara:pick:0", "PreparaWnd");
                assert!(r.view.projection.modal.is_some());
                r.click("modal:cancel", "PreparaWnd");
                if week < 3 {
                    r.click("prepara:pick:0", "PreparaWnd");
                    r.click("modal:confirm", MESSAGE);
                    week += 1;
                    finish_week_intro(&mut r);
                } else {
                    r.click("back", OFFICE);
                }
            }
            2 => {
                r.click("office:cardctrl", "CardCtrl");
                r.click(&format!("deck:copy:{}", order[i] % 6), "CardCtrl");
                if order[i] & 2 != 0 {
                    r.click("deck:reset", "CardCtrl");
                }
                r.click("deck:confirm", OFFICE);
            }
            3 => {
                r.click("office:growth", "StatusGrowth");
                if r.campaign().levels[0] < 5 {
                    r.click("growth:up:0", "StatusGrowth");
                }
                if order[i] & 2 != 0 {
                    r.click("growth:reset", "StatusGrowth");
                }
                r.click("growth:close", OFFICE);
            }
            _ => {
                r.click("office:ranking", "RankingWnd");
                r.click("ranking:close", OFFICE);
                let before = r.canonical();
                r.save();
                r.click("back", OFFICE);
                r.click("open:load", "SaveLoadWnd");
                r.click("slot:select:0", "SaveLoadWnd");
                r.click("slot:commit", OFFICE);
                compare(&before, &r.canonical(), "strategy load");
            }
        }
        assert_eq!(r.campaign().week, week);
    }
    for name in [
        OFFICE,
        "OfficeGatherMap",
        "PreparaWnd",
        "CardCtrl",
        "StatusGrowth",
        "RankingWnd",
        "SaveLoadWnd",
    ] {
        assert!(r.screens.contains(name));
    }
    for action in [
        "modal:confirm",
        "modal:cancel",
        "deck:confirm",
        "open:save",
        "open:load",
        "gather:pick",
        "ranking:close",
    ] {
        assert!(r.actions.iter().any(|a| a.target == action));
    }
}

fn run_infiltration(events: [u8; 4], branch: bool, retreat: usize) {
    let mut r = office(Scenario::Weekly);
    r.click("office:prepara", "PreparaWnd");
    r.click("prepara:pick:0", "PreparaWnd");
    r.click("modal:confirm", MESSAGE);
    finish_week_intro(&mut r);
    r.save();
    r.click("back", OFFICE);
    r.click("office:raid", "OfficeMapView");
    r.click("map:confirm", RAID);
    r.reject("open:save", false);
    r.click("raid:prep:0", RAID);
    for (i, e) in events.into_iter().enumerate() {
        r.toggle(e & 1 != 0);
        if i == retreat {
            r.click("raid:retreat", RESULT);
            break;
        }
        if i == 1 || i == 2 {
            let room = if branch { 4 - i } else { i + 1 };
            r.item("raid:move", &format!("room_{room}"), RAID);
        }

        if e & 2 != 0 {
            r.click("raid:sort", RAID);
        }
        let n = r.campaign().raid.unwrap().hand.len();
        let index = usize::from(e >> 2) % n;
        let id = r.view.projection.lists[&format!("hand_{index}")][0]
            .instance_id
            .clone();
        r.item("raid:select_card", &id, RAID);
        if e & 8 != 0 {
            r.click("raid:clear_sel", RAID);
            r.item("raid:select_card", &id, RAID);
        }
        r.click("raid:execute", if i == 3 { RESULT } else { RAID });
    }
    assert_eq!(r.view.projection.screen_id, RESULT);
    assert_eq!(r.state().ui.result_room_clears, retreat as i32);
    assert!(r.campaign().raid.is_none());
    r.reject("raid:execute", false);
    r.click("raid:finish", MESSAGE);
    finish_week_intro(&mut r);
    assert_eq!(r.campaign().week, 2);
}

fn run_extra(mut events: Vec<u8>, masked: bool) {
    events.extend([0, 1, if masked { 7 } else { 3 }]);
    let mut r = office(Scenario::Gallery);
    r.save();
    r.click("back", OFFICE);
    browse(&mut r, &events);
    let expected = r.canonical();
    let mut cold = r.reload(OFFICE);
    browse(&mut cold, &events);
    compare(&expected, &cold.canonical(), "cold Extra");
}

// Independent profiles let each seeded runner shrink a failure without sharing state.
fn campaign<S: Strategy + Sync>(input: S, check: impl Fn(S::Value) + Sync) {
    use proptest::test_runner::{RngSeed, TestRunner};
    const SHARDS: u32 = 8;
    let check = &check;
    let input = &input;
    std::thread::scope(|scope| {
        for shard in 0..SHARDS {
            scope.spawn(move || {
                let mut config = ProptestConfig::with_cases(256);
                config.cases /= SHARDS;
                config.rng_seed = RngSeed::Fixed(1301 + u64::from(shard));
                config.failure_persistence = None;
                TestRunner::new(config)
                    .run(input, |sample| {
                        check(sample);
                        Ok(())
                    })
                    .unwrap();
            });
        }
    });
}

#[test]
fn cold_routes() {
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    let counts = [const { AtomicU32::new(0) }; 4];
    let loads = AtomicU32::new(0);
    campaign(
        (0usize..4, 1u8..64, 0usize..2, 0usize..5),
        |(kind, mask, choice, card)| {
            let end = [End::Escape, End::Retreat, End::Arrest, End::Finish][kind];
            let mask = if kind == 3 { 1 + (mask - 1) % 15 } else { mask };
            let restarts = route(end, mask, choice, card);
            loads.fetch_add(restarts, Relaxed);
            counts[kind].fetch_add(1, Relaxed);
        },
    );
    let counts = counts.map(AtomicU32::into_inner);
    assert!(counts.iter().all(|&n| n > 0));
    assert_eq!(counts.iter().sum::<u32>(), 256);
    println!(
        "Escape, retreat, arrest, finish {counts:?}, cold loads {}",
        loads.into_inner()
    );
}

#[test]
fn strategy() {
    campaign(
        (any::<[u8; 5]>(), prop::collection::vec(0usize..5, 0..5)),
        |(order, extra)| run_strategy(order, extra),
    );
}

#[test]
fn infiltration() {
    campaign(
        (any::<[u8; 4]>(), any::<bool>(), 1usize..5),
        |(events, branch, retreat)| run_infiltration(events, branch, retreat),
    );
}

#[test]
fn extra() {
    campaign(
        (prop::collection::vec(0u8..8, 0..4), any::<bool>()),
        |(events, masked)| run_extra(events, masked),
    );
}
