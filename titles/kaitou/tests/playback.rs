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
            if target == "raid:execute" {
                assert!(r.view.projection.available_actions.contains(target));
            }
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

    fn resume_event(mut self, slot: i32, next: &str) -> Self {
        use aoi_title_kaitou::state::ScriptOwner;
        let state = self.live.state();
        assert_eq!(state.script_owner, ScriptOwner::WeeklyEvent(slot));
        assert!(state.nav_stack.is_empty());
        assert!(
            self.live
                .view
                .projection
                .available_actions
                .contains("advance")
        );
        assert_eq!(self.live.canonical()["next_auto"], 1);
        assert!(
            self.live.canonical()["progress"]["boundary"]
                .get("Line")
                .is_some()
        );
        self.cold.save();
        // Reopen the profile with a fresh session and adapter.
        self.cold = self.cold.reload(MESSAGE);
        self.check("event reload");
        self.cold.reject("raid:execute", false);
        self.cold.reject("raid:retreat", false);
        self.step("advance", next);
        self
    }
}

#[test]
fn no_default_route_rejects_execute_at_the_published_revision() {
    let mut r = office(Scenario::Stranded);
    r.click("office:raid", "OfficeMapView");
    r.click("map:confirm", RAID);
    let id = r.view.projection.lists["hand_0"][0].instance_id.clone();
    r.item("raid:select_card", &id, RAID);
    r.click("raid:execute", RAID);
    assert!(r.campaign().raid.unwrap().pending_retreat_or_move);
    assert!(!r.view.projection.available_actions.contains("raid:execute"));
    r.reject("raid:execute", false);
    r.click("raid:retreat", RESULT);
}

#[test]
fn cold_raid_backtracks_then_settles_once() {
    for retreat in [false, true] {
        let mut p = Playback::new(Scenario::Backtrack, 0, 0, 0);
        p.step("route:new_game", MESSAGE);
        p = p.tutorial(false);
        p.step("office:raid", "OfficeMapView");
        p.step("map:confirm", MESSAGE);
        p = p.resume_event(9, MESSAGE);
        p = p.resume_event(30, RAID);
        assert_eq!(p.live.campaign().buildings[0].visited, 1);
        for room in [1, 2, 3, 4] {
            assert_eq!(p.live.campaign().raid.unwrap().current_room_id, room);
            p.step("raid:select_card", RAID);
            p.step("raid:execute", MESSAGE);
            if room == 1 {
                p = p.resume_event(35, MESSAGE);
            }
            p = p.resume_event(36, MESSAGE);
            p = p.resume_event(31, MESSAGE);
            p = p.resume_event(32, if room == 4 { MESSAGE } else { RAID });
            if room == 3 && retreat {
                p.step("raid:retreat", MESSAGE);
                break;
            }
            let steps: &[i32] = match room {
                1 => &[2],
                2 => &[1, 3],
                _ => &[],
            };
            for &destination in steps {
                let before = p.live.canonical()["progress"]["vm"].clone();
                p.step("raid:execute", RAID);
                let raid = p.live.campaign().raid.unwrap();
                assert_eq!(raid.current_room_id, destination);
                assert_eq!(raid.cleared_rooms.len(), room as usize);
                assert_eq!(p.live.canonical()["progress"]["vm"], before);
            }
        }
        p = p.resume_event(33, RESULT);
        let settled = p.live.campaign();
        assert!(settled.raid.is_none());
        assert_eq!(settled.loot_counts.get(&7), Some(&1));
        p.step("raid:finish", MESSAGE);
        p = p.resume_event(12, MESSAGE);
        p = p.resume_event(15, MESSAGE);
        p = p.tutorial(false);
        assert_eq!(p.live.canonical()["next_auto"], 2);
        assert_eq!(p.live.campaign().total_points, settled.total_points);
        assert_eq!(p.live.campaign().loot_counts, settled.loot_counts);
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
        for r in [&mut p.live, &mut p.cold] {
            assert!(!r.view.projection.available_actions.contains("raid:execute"));
            r.reject("raid:execute", false);
        }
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
    let carrying = p.live.campaign();
    assert_eq!(carrying.raid.unwrap().collected_treasures, [7]);
    assert!(carrying.trea_slots[0].is_held());
    assert!(carrying.loot_counts.is_empty());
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
    assert_eq!(c.trea_slots[0].build_id, 0);
    assert_eq!(c.loot_counts.get(&7).copied(), (!arrested).then_some(1));
    // The first raid faces a rival. Power 10 against target 3 earns 8 per clear.
    assert_eq!(p.live.view.projection.values["result_target_0"], " 3");
    assert_eq!(p.live.view.projection.values["result_score_0"], "  8");
    assert_eq!(
        c.total_points,
        if arrested {
            24
        } else if alarm {
            36
        } else {
            44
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
    // Each fixture week ends a season, including the raid week.
    assert_eq!(next.buildings[0].vigilance, 0);
    assert_eq!(next.buildings[0].info, 0);
    p.step("office:gather", "OfficeGatherMap");
    if finale {
        assert!(!next.sorted_ranking.is_empty());
        for r in [&mut p.live, &mut p.cold] {
            r.item("gather:pick", "bld_1", "Title");
        }
        p.check("campaign finish");
        assert_eq!(p.live.canonical()["global"]["ng_plus_carryover"], 7);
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
            (7, 7, 7)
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
            assert_eq!(p.live.view.projection.values["result_target_0"], " 1");
            assert_eq!(p.live.view.projection.values["result_score_0"], " 10");
            assert_eq!(p.live.campaign().total_points, 54);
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
    let mut r = office(Scenario::Infiltration);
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

#[test]
fn clean_profile_earns_replay_and_starts_next_cycle() {
    let mut r = Run::new(Scenario::PlayerPath);
    assert!(!r.view.projection.available_actions.contains("open:extra"));
    assert!(r.canonical()["vars"].as_object().unwrap().is_empty());
    r.click("route:new_game", OFFICE);
    r.click("office:gather", "OfficeGatherMap");
    r.item("gather:pick", "bld_1", OFFICE);
    r.click("office:prepara", "PreparaWnd");
    r.click("prepara:pick:0", "PreparaWnd");
    r.click("modal:confirm", MESSAGE);
    assert_eq!(r.campaign().week, 2);
    assert_eq!(r.campaign().prepara_stock[0], 1);
    assert_eq!(r.view.projection.values["dialogue"], "Complete 2");
    r.click("open:backlog", "BackLogWnd");
    assert_eq!(
        r.view.projection.lists["backlog"].last().unwrap().label,
        "Complete 2"
    );
    r.toggle(true);
    assert_eq!(
        r.view.projection.lists["backlog"].last().unwrap().label,
        "[Hidden]"
    );
    r.click("back", MESSAGE);
    assert_eq!(r.view.projection.values["dialogue"], "[Hidden]");
    r.toggle(false);
    r.click("advance", "Title");
    let earned = r.canonical();
    assert_eq!(earned["global"]["ng_plus_carryover"], 2);
    assert_eq!(earned["unlocked"], json!(["extra"]));
    r = r.restart();
    r.click("open:extra", "ExtraMain");
    r.click("extra:evnt", "ExtraEvnt");
    let rows = &r.view.projection.lists["event_page"];
    assert!(rows.iter().any(|x| x.instance_id == "evnt_0" && x.enabled));
    assert!(rows.iter().any(|x| x.instance_id == "evnt_1" && !x.enabled));
    let before = r.canonical();
    for key in ["read", "unlocked", "vars", "global"] {
        assert_eq!(before[key], earned[key]);
    }
    let saves = r.files();
    r.send(
        "extra:evnt_play",
        Some("evnt_1"),
        Value::Null,
        "ExtraEvnt",
        false,
    );
    assert_eq!(r.canonical(), before);
    assert_eq!(r.files(), saves);
    r.item("extra:evnt_play", "evnt_0", MESSAGE);
    assert_eq!(r.view.projection.values["dialogue"], "Memory 99");
    assert!(!r.view.projection.available_actions.contains("open:save"));
    r.click("advance", "ExtraEvnt");
    compare(&r.canonical(), &before, "replay return");
    assert_eq!(r.files(), saves);
    r.click("extra:back", "ExtraMain");
    r.click("extra:back", "Title");
    r.click("route:new_game", MESSAGE);
    r.item("choose", "choice_1", OFFICE);
    assert_eq!(r.campaign().carryover_points, 2);
    r.click("office:prepara", "PreparaWnd");
    r.click("prepara:pick:0", "PreparaWnd");
    r.click("modal:confirm", OFFICE);
    assert_eq!(r.campaign().week, 1);
    assert_eq!(r.campaign().prepara_stock[0], 1);
    let checkpoint = r.canonical();
    r.save();
    r = r.reload(OFFICE);
    compare(&r.canonical(), &checkpoint, "next cycle");
}

fn legacy_source(points: i32, stock: i32) -> tempfile::TempDir {
    fn put(b: &mut [u8], at: usize, value: i32) {
        b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn packed(body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 21];
        let n = body.len() as i32;
        for (at, v) in [(0, n), (4, n + 21), (8, n), (16, n)] {
            put(&mut bytes, at, v);
        }
        bytes.extend_from_slice(body);
        bytes
    }
    let dir = tempfile::tempdir().unwrap();
    let mut options = vec![0; 4008];
    options[488 + 45] = 1;
    options[488 + 11] = 1;
    std::fs::write(dir.path().join("Kaitou.opt"), packed(&options)).unwrap();
    let mut slot = vec![0; 134656];
    for offset in [0, 22404 + 48] {
        for (i, u) in "bo0100.box".encode_utf16().enumerate() {
            slot[offset + 2 * i..offset + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
        }
    }
    const COUNTERS: usize = 106420;
    for (i, v) in [
        (0, i32::MAX),
        (2, 1),
        (5, 1),
        (20, 4),
        (30, 1),
        (31, 1),
        (32, 1),
        (33, 1),
        (34, 2),
        (35, 1),
        (40, points),
        (45, 30),
        (60, stock),
        (198, 1),
        (199, 1),
        (200, -1),
        (201, 1),
        (250, 30),
        (251, 12),
    ] {
        put(&mut slot, COUNTERS + 4 * i, v);
    }
    put(&mut slot, 123896, 1);
    put(&mut slot, 123896 + 4, 12 << 6);
    put(&mut slot, 125936, 1);
    put(&mut slot, 125936 + 8, 3);
    std::fs::write(dir.path().join("Kaitou01.dat"), packed(&slot)).unwrap();
    put(&mut slot, COUNTERS + 4 * 35, 8);
    std::fs::write(dir.path().join("Kaitou02.dat"), packed(&slot)).unwrap();
    dir
}

#[test]
fn imported_office_continues_across_season_and_cold_reloads() {
    run_imported(80, 1, 7);
}

#[test]
fn imported_checkpoint_parity() {
    campaign((30i32..10000, 0i32..3, 1u8..8), |(points, stock, mask)| {
        run_imported(points, stock, mask)
    });
}

fn run_imported(points: i32, stock: i32, mask: u8) {
    let source = legacy_source(points, stock);
    let original = support::files(source.path());
    let mut pair = Playback::new(Scenario::Imported, mask, 0, 0);
    for r in [&mut pair.live, &mut pair.cold] {
        let report = r.import(source.path());
        assert_eq!(report.slots_imported, [1]);
        assert_eq!(report.slots_skipped.len(), 1);
        assert_eq!(report.slots_skipped[0].slot, 2);
        assert_eq!(report.slots_skipped[0].reason, "calendar_mismatch");
        assert_eq!(r.canonical()["unlocked"], json!(["extra", "scene:0"]));
        r.click("open:load", "SaveLoadWnd");
        r.click("slot:select:1", "SaveLoadWnd");
        r.click("slot:commit", OFFICE);
        let c = r.campaign();
        assert_eq!(
            (
                c.week,
                c.season,
                c.player_rank,
                c.total_points,
                c.season_points,
                c.prepara_stock[0]
            ),
            (1, 1, 1, points, 30, stock)
        );
        assert!(c.ranking_published);
    }
    pair.check("import");
    for (week, season, published) in [(2, 1, true), (3, 2, false), (4, 2, true)] {
        if week == 2 {
            pair.step("office:prepara", "PreparaWnd");
            pair.step("prepara:pick:0", "PreparaWnd");
            pair.step("modal:confirm", OFFICE);
        } else {
            pair.step("office:gather", "OfficeGatherMap");
            for r in [&mut pair.live, &mut pair.cold] {
                r.item("gather:pick", "bld_1", OFFICE);
            }
            pair.check("gather");
        }
        let c = pair.live.campaign();
        assert_eq!(
            (c.week, c.season, c.ranking_published),
            (week, season, published)
        );
        assert_eq!((c.total_points, c.prepara_stock[0]), (points, stock + 1));
        assert_eq!(c.season_points, if season == 1 { 30 } else { 0 });
        assert_eq!(c.player_rank == 50, !published);
        assert_eq!(
            pair.live.canonical()["unlocked"],
            json!(["extra", "scene:0"])
        );
        pair = pair.checkpoint(OFFICE);
    }
    assert_eq!(pair.restarts, mask.count_ones());
    assert_eq!(support::files(source.path()), original);
}
