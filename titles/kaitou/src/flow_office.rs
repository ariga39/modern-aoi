use super::{
    Data,
    bp_office::{CARDS, FILTERS},
    bp_records::{COMBOS, RANKS, TABS, TREASURES},
    script_flow::{advance_campaign_week, bind_target, run_event_slot, weekly_event},
    state::{Detail, KaitouState, ModalState, Screen, ScriptOwner, TitleSettings, extension},
    tables::{STAT_CARDS, skill_index},
};
use aoi_core::{
    adapter::Result,
    blueprint::MediaId,
    profile::{Profile, Progress},
    session::{AudioCmd, ListItem, SemanticAction, TitleProjection},
    text::Translations,
};

macro_rules! action_targets {
    ($action:ident { $($variant:ident => $target:literal,)* } { $($arg:ident($ty:ty) => $prefix:literal,)* }) => {
        #[derive(Debug, PartialEq, Eq)]
        pub(super) enum $action {
            $($variant,)*
            $($arg($ty),)*
        }

        impl $action {
            pub(super) fn parse(target: &str) -> Option<Self> {
                match target {
                    $($target => Some(Self::$variant),)*
                    _ => {
                        let (prefix, value) = target.rsplit_once(':')?;
                        match prefix {
                            $($prefix => Some(Self::$arg(value.parse().ok()?)),)*
                            _ => None,
                        }
                    }
                }
            }

            pub(super) fn to_target(&self) -> String {
                match self {
                    $(Self::$variant => $target.into(),)*
                    $(Self::$arg(value) => format!("{}:{value}", $prefix),)*
                }
            }
        }
    };
}
pub(super) use action_targets;

action_targets!(OfficeAction {
    Confirm => "office:confirm",
    Left => "nav:left",
    Right => "nav:right",
    PrevFloor => "nav:l",
    NextFloor => "nav:r",
    GrowthUp => "growth:up",
    PreparaExec => "prepara:exec",
    NextWeek => "office:next_week",
    Gather => "office:gather",
    TabGather => "office:tab_gather",
    TabRaid => "office:tab_raid",
    Prepara => "office:prepara",
    Sidebar => "office:sidebar",
    Sort => "office:sort",
    Up => "office:up",
    Down => "office:down",
    Raid => "office:raid",
    View => "office:view",
    MapUp => "map:up",
    MapDown => "map:down",
    MapModeGather => "map:mode_gather",
    MapModeRaid => "map:mode_raid",
    MapToggle => "map:toggle",
    MapNext => "map:next",
    MapPrev => "map:prev",
    MapConfirm => "map:confirm",
    Status => "office:status",
    Growth => "office:growth",
    GrowthReset => "growth:reset",
    Ranking => "office:ranking",
    Treasures => "office:treasures",
    Combos => "office:combos",
    ListNext => "list:next",
    ListPrev => "list:prev",
    TreasuresInspect => "treasures:inspect",
    DetailClose => "detail:close",
    CardCtrl => "office:cardctrl",
    Cards => "office:cards",
    CardsInspect => "cards:inspect",
    CardsCancel => "cards:cancel",
    PreparaClose => "prepara:close",
    GrowthClose => "growth:close",
    TreasuresClose => "treasures:close",
    CombosClose => "combos:close",
    DeckSelectAll => "deck:select_all",
    DeckReset => "deck:reset",
    DeckConfirm => "deck:confirm",
    CardsApply => "cards:apply",
    DeckToggle => "deck:toggle",
    Load => "office:load",
    Save => "office:save",
    Title => "office:title",
    Option => "office:option",
    GatherPick => "gather:pick",
} {
    Hover(i32) => "office:hover",
    Select(i32) => "office:select",
    Side(usize) => "office:side",
    DeckCopy(usize) => "deck:copy",
    DeckPage(usize) => "deck:page",
    TreasuresPage(usize) => "treasures:page",
    TreasuresTab(usize) => "treasures:tab",
    ComboInspect(usize) => "combo:inspect",
    PreparaPick(usize) => "prepara:pick",
    PreparaSelect(usize) => "prepara:select",
    GrowthStat(usize) => "growth:up",
    DeckFilter(String) => "deck:filter",
    ComboTab(String) => "combo:tab",
});

pub fn landmark_media(sprite_id: i32) -> MediaId {
    MediaId {
        archive: "chipb".into(),
        entry: format!("landm{sprite_id:02}.agf"),
    }
}

pub(super) fn panel_values(
    c: &super::campaign::CampaignState,
    values: &mut std::collections::BTreeMap<String, serde_json::Value>,
) {
    for i in 0..5 {
        values.insert(
            format!("actor_1_lv_{i}"),
            c.levels.get(i).copied().unwrap_or(0).to_string().into(),
        );
        values.insert(
            format!("actor_2_lv_{i}"),
            c.levels.get(5 + i).copied().unwrap_or(0).to_string().into(),
        );
    }
    values.insert(
        "carryover_p_str".into(),
        format!("{:2}", c.carryover_points).into(),
    );
    values.insert("total_p_str".into(), format!("{:8}", c.total_points).into());
    values.insert(
        "total_loot_str".into(),
        format!("{:3}", c.loot_ever.len()).into(),
    );
    values.insert(
        "season_num_str".into(),
        format!("{:2}", c.season.max(1)).into(),
    );
    let rank_str = if c.ranking_published {
        format!("{:2}", c.player_rank)
    } else {
        "--".into()
    };
    values.insert("rank_str".into(), rank_str.into());
    values.insert(
        "season_p_str".into(),
        format!("{:8}", c.season_points).into(),
    );
    values.insert(
        "season_loot_str".into(),
        format!("{:3}", c.loot_held.len()).into(),
    );
    for i in 0..10 {
        values.insert(format!("skill_label_{i}"), i.into());
        values.insert(
            format!("skill_lv_{i}"),
            c.levels.get(i + 10).copied().unwrap_or(0).into(),
        );
    }
}

// Table line breaks are presentation controls. Resolve the complete cell first.
pub(super) fn description(tr: &Translations, table: &str, source: &str) -> String {
    aoi_core::text::spans(tr.label(table, source))
        .into_iter()
        .map(|s| s.text)
        .collect()
}

fn preparation_gain(data: &Data, c: &super::campaign::CampaignState, i: usize) -> i32 {
    let level = c.levels.get(19).copied().unwrap_or_default().min(5);
    let stock = c.prepara_stock.get(i).copied().unwrap_or_default();
    data.tables
        .preparations
        .get(i)
        .map_or(0, |pr| pr.gains[level].min(pr.capacity - stock).max(0))
}

pub fn populate_projection(
    data: &Data,
    st: &KaitouState,
    vars: &aoi_core::vm::calc::Vars,
    modal_open: bool,
    translations: &Translations,
    proj: &mut TitleProjection,
) {
    let zh = !translations.is_empty();
    let avail = &mut proj.available_actions;
    let values = &mut proj.values;
    let lists = &mut proj.lists;
    let t = &data.tables;
    let c = &st.campaign;

    if !modal_open {
        match st.screen {
            Screen::OfficeWnd | Screen::OfficeGatherMap => {
                if st.screen == Screen::OfficeGatherMap {
                    avail.extend(["back".into(), OfficeAction::GatherPick.to_target()]);
                } else if t.weeks.get(c.week).is_some_and(|w| !w.actionable) {
                    avail.insert(OfficeAction::NextWeek.to_target());
                }
                avail.extend(
                    ["open:backlog", "open:load", "open:save", "open:option"].map(String::from),
                );
                avail.extend([
                    OfficeAction::Gather.to_target(),
                    OfficeAction::TabGather.to_target(),
                    OfficeAction::TabRaid.to_target(),
                    OfficeAction::Growth.to_target(),
                    OfficeAction::Cards.to_target(),
                    OfficeAction::Save.to_target(),
                    OfficeAction::Load.to_target(),
                    OfficeAction::Option.to_target(),
                    OfficeAction::Title.to_target(),
                    OfficeAction::Sidebar.to_target(),
                    OfficeAction::Sort.to_target(),
                    OfficeAction::Prepara.to_target(),
                    OfficeAction::Raid.to_target(),
                    OfficeAction::Status.to_target(),
                    OfficeAction::Ranking.to_target(),
                    OfficeAction::Treasures.to_target(),
                    OfficeAction::Combos.to_target(),
                    OfficeAction::CardCtrl.to_target(),
                ]);
            }

            Screen::OfficeMapView => {
                avail.insert("back".into());
                avail.extend([
                    "raid:launch".into(),
                    OfficeAction::MapToggle.to_target(),
                    OfficeAction::MapModeGather.to_target(),
                    OfficeAction::MapModeRaid.to_target(),
                ]);
            }
            Screen::PreparaWnd => {
                avail.insert("back".into());
                if vars.clone().get((4, 38)) == 0 && t.preparations.get(9).is_some() {
                    avail.insert(OfficeAction::CardCtrl.to_target());
                }
                avail.insert(OfficeAction::PreparaClose.to_target());
                let prep_lv = c.levels.get(19).copied().unwrap_or(0).min(5);
                for i in 0..9 {
                    if t.preparations
                        .get(i)
                        .is_some_and(|pr| pr.gains[prep_lv] > 0)
                    {
                        avail.insert(OfficeAction::PreparaSelect(i).to_target());
                    }
                    if preparation_gain(data, c, i) > 0 {
                        avail.insert(OfficeAction::PreparaPick(i).to_target());
                        if i == st.prepara_selected {
                            avail.insert(OfficeAction::PreparaExec.to_target());
                        }
                    }
                }
            }
            Screen::CardCtrl => {
                avail.insert("back".into());
                avail.extend((0..3).map(|i| OfficeAction::DeckPage(i).to_target()));
                avail.extend(
                    FILTERS.map(|filter| OfficeAction::DeckFilter(filter.into()).to_target()),
                );
                avail.extend(
                    [
                        OfficeAction::DeckSelectAll,
                        OfficeAction::DeckReset,
                        OfficeAction::DeckConfirm,
                        OfficeAction::DeckToggle,
                        OfficeAction::CardsApply,
                        OfficeAction::CardsCancel,
                    ]
                    .map(|a| a.to_target()),
                );
            }
            Screen::StatusGrowth => {
                avail.insert("back".into());
                avail.insert(OfficeAction::GrowthUp.to_target());
                avail.extend([
                    OfficeAction::GrowthReset.to_target(),
                    OfficeAction::GrowthClose.to_target(),
                ]);
                for i in 0..22 {
                    let lv = c.levels.get(i).copied().unwrap_or(5);
                    if lv < 5 {
                        let cost = t.stats.get(i).map(|s| s.cost[lv + 1]).unwrap_or(i32::MAX);
                        if c.carryover_points >= cost {
                            avail.insert(OfficeAction::GrowthStat(i).to_target());
                        }
                    }
                }
            }
            Screen::RankingWnd => avail.extend(["back".into(), "ranking:close".into()]),
            Screen::TreasureList => {
                avail.extend(["back".into(), OfficeAction::TreasuresClose.to_target()]);
                for i in 0..3 {
                    avail.insert(OfficeAction::TreasuresPage(i).to_target());
                    avail.insert(OfficeAction::TreasuresTab(i).to_target());
                }
            }
            Screen::CalendarTransition => {
                avail.extend(["back", "advance", "calendar:confirm"].map(String::from))
            }
            Screen::ComboList => {
                avail.extend(["back".into(), OfficeAction::CombosClose.to_target()]);
                avail.extend(TABS.map(|tab| OfficeAction::ComboTab(tab.into()).to_target()));
            }
            _ => {}
        }
    }

    match st.screen {
        Screen::OfficeWnd
        | Screen::OfficeGatherMap
        | Screen::OfficeMapView
        | Screen::PreparaWnd
        | Screen::RankingWnd => {
            panel_values(c, values);
            let rank_str = values["rank_str"].as_str().unwrap_or_default();
            let (season, rank, total, week) = if zh {
                ("赛季", "排名", "合计", "周")
            } else {
                ("シーズン", "順位", "合計", "週")
            };
            values.insert(
                "season_summary".into(),
                format!(
                    "{season} {} | {rank} {} | {total} {} P",
                    c.season.max(1),
                    rank_str,
                    c.total_points
                )
                .into(),
            );

            if let Some(cur_w) = t.weeks.get(c.week) {
                values.insert(
                    "calendar_date".into(),
                    format!(
                        "{}年 {}月 {}{week}",
                        cur_w.year, cur_w.month, cur_w.week_of_month
                    )
                    .into(),
                );
            } else {
                values.insert("calendar_date".into(), "".into());
            }

            let mut cal_lines = Vec::new();
            for w in t.weeks.iter().skip(c.week).take(7) {
                let tag = if w.label.is_empty() {
                    if w.actionable { "" } else { " (休)" }
                } else {
                    translations.label("calend.obj", &w.label)
                };
                cal_lines.push(format!("{}月{}{week} {}", w.month, w.week_of_month, tag));
            }
            values.insert("calendar_summary".into(), cal_lines.join("\n").into());

            if st.screen == Screen::OfficeWnd {
                let open_items: Vec<ListItem> = c
                    .buildings
                    .iter()
                    .zip(t.buildings.iter())
                    .filter(|(s, _)| s.is_open())
                    .map(|(s, d)| ListItem {
                        instance_id: format!("bld_{}", d.id),
                        template_id: "building".into(),
                        thumbnail: Some(landmark_media(d.sprite_id)),
                        label: format!(
                            "{} ({}/{})",
                            translations.label("build.obj", &d.name),
                            s.info,
                            s.info_max
                        ),
                        enabled: true,
                        selected: false,
                    })
                    .collect();
                lists.insert("open_buildings".into(), open_items);
            }
            if st.screen == Screen::OfficeGatherMap {
                let gather_items: Vec<ListItem> = c
                    .buildings
                    .iter()
                    .zip(t.buildings.iter())
                    .filter(|(s, _)| s.is_open() && s.info < s.info_max)
                    .map(|(s, d)| ListItem {
                        instance_id: format!("bld_{}", d.id),
                        template_id: "gather".into(),
                        thumbnail: Some(landmark_media(d.sprite_id)),
                        label: format!(
                            "{} ({}/{})",
                            translations.label("build.obj", &d.name),
                            s.info,
                            s.info_max
                        ),
                        enabled: true,
                        selected: false,
                    })
                    .collect();
                lists.insert("gather_targets".into(), gather_items);
            }
            if st.screen == Screen::OfficeMapView {
                let raid_items: Vec<ListItem> = c
                    .buildings
                    .iter()
                    .zip(t.buildings.iter())
                    .filter(|(s, _)| s.is_open())
                    .map(|(s, d)| ListItem {
                        instance_id: format!("bld_{}", d.id),
                        template_id: "raid".into(),
                        thumbnail: Some(landmark_media(d.sprite_id)),
                        label: format!(
                            "{} ({}/{})",
                            translations.label("build.obj", &d.name),
                            s.info,
                            s.info_max
                        ),
                        enabled: true,
                        selected: false,
                    })
                    .collect();
                lists.insert("raid_targets".into(), raid_items);
            }
            if st.screen == Screen::PreparaWnd {
                for i in 0..9 {
                    let cur = c.prepara_stock.get(i).copied().unwrap_or(0);
                    let capacity = t.preparations.get(i).map_or(0, |pr| pr.capacity);
                    values.insert(format!("pre_stock_{i}"), format!("{cur}/{capacity}").into());
                }
                let desc = t
                    .preparations
                    .get(st.prepara_selected)
                    .filter(|_| st.transient.preparation_preview)
                    .map(|p| description(translations, "prepara.obj", &p.desc))
                    .unwrap_or_default();
                values.insert("pre_desc".into(), desc.into());
            }
            if st.screen == Screen::RankingWnd {
                let mut rows = Vec::new();
                if c.ranking_published {
                    let mut last_pts = -1;
                    let mut shown_rank = 0;
                    for (idx, &(rid, pts)) in c.sorted_ranking.iter().enumerate() {
                        if pts != last_pts {
                            shown_rank = idx + 1;
                            last_pts = pts;
                        }
                        let name = if rid == -1 {
                            if zh { "玩家" } else { "プレイヤー" }.to_owned()
                        } else {
                            t.rivals
                                .iter()
                                .find(|r| i32::from(r.id) == rid)
                                .map(|r| translations.label("ranking.obj", &r.name).to_owned())
                                .unwrap_or_else(|| format!("#{rid}"))
                        };
                        rows.push(ListItem::new(
                            format!("rnk_{idx}"),
                            "rank",
                            format!("{shown_rank:02}位 {name} {pts}P"),
                        ));
                    }
                }
                lists.insert("ranking_rows".into(), rows);
            }
        }
        Screen::CardCtrl => {
            let cnt = |pred: fn(i32) -> bool| -> (usize, usize) {
                let tot = c.deck.iter().filter(|d| pred(d.card_id)).count();
                let on = c
                    .deck
                    .iter()
                    .filter(|d| pred(d.card_id) && d.enabled)
                    .count();
                (on, tot)
            };
            let (a_on, a_tot) = cnt(|_| true);
            let (t_on, t_tot) = cnt(|id| (1..=5).contains(&id));
            let (m_on, m_tot) = cnt(|id| (6..=10).contains(&id));
            let (s_on, s_tot) = cnt(|id| skill_index(id).is_some());
            values.insert("deck_all_on".into(), format!("{a_on:2}").into());
            values.insert("deck_all_tot".into(), format!("{a_tot:2}").into());
            values.insert("deck_actor_1_on".into(), format!("{t_on:2}").into());
            values.insert("deck_actor_1_tot".into(), format!("{t_tot:2}").into());
            values.insert("deck_actor_2_on".into(), format!("{m_on:2}").into());
            values.insert("deck_actor_2_tot".into(), format!("{m_tot:2}").into());
            values.insert("deck_skill_on".into(), format!("{s_on:2}").into());
            values.insert("deck_skill_tot".into(), format!("{s_tot:2}").into());

            let rows: Vec<ListItem> = visible_cards(st)
                .map(|dc| {
                    let cname = t
                        .cards
                        .iter()
                        .find(|x| x.id == dc.card_id)
                        .map(|x| x.name.as_str())
                        .unwrap_or("Card");
                    ListItem {
                        instance_id: dc.instance_id.clone(),
                        template_id: "deck_card".into(),
                        thumbnail: Some(MediaId {
                            archive: "chipa".into(),
                            entry: t.card_entry("ccb_c", dc.card_id),
                        }),
                        label: format!("{cname} P{}", dc.power),
                        enabled: dc.enabled,
                        selected: dc.enabled,
                    }
                })
                .collect();
            lists.insert("deck_cards".into(), rows);
        }
        Screen::StatusGrowth => {
            let carry = if zh { "继承点数" } else { "持ち越しP" };
            let mut summary = vec![format!("{carry}: {} P", c.carryover_points)];
            for (i, s) in t.stats.iter().take(10).enumerate() {
                let lv = c.levels.get(i).copied().unwrap_or(0);
                let next_cost = if lv < 5 {
                    format!("{} {}P", if zh { "下一级" } else { "次" }, s.cost[lv + 1])
                } else {
                    if zh { "已满" } else { "最大" }.into()
                };
                summary.push(format!(
                    "{} Lv.{} ({})",
                    translations.label("status.obj", &s.name),
                    lv,
                    next_cost
                ));
            }
            values.insert("growth_points".into(), summary.join("\n").into());
        }
        Screen::TreasureList => {
            let rows: Vec<ListItem> = t
                .treasures
                .iter()
                .map(|tr| {
                    let got = if c.loot_ever.contains(&tr.id) {
                        "★"
                    } else {
                        "・"
                    };
                    ListItem::new(
                        format!("tr_{}", tr.id),
                        "treasure",
                        format!(
                            "{got} {} ({} P)",
                            translations.label("treasure.obj", &tr.name),
                            tr.points
                        ),
                    )
                })
                .collect();
            lists.insert("treasure_rows".into(), rows);
        }
        _ => {}
    }
    populate_widgets(data, st, translations, proj);
    if modal_open {
        proj.available_actions.retain(|a| a.starts_with("modal:"));
    }
}

pub(super) fn execute_preparation(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    idx: usize,
) -> Result<Vec<AudioCmd>> {
    let gain = preparation_gain(data, &st.campaign, idx);
    if gain == 0 {
        return Err("preparation unavailable".into());
    }
    let stock = st
        .campaign
        .prepara_stock
        .get_mut(idx)
        .ok_or("missing preparation stock")?;
    *stock += gain;
    st.feedback = format!("prepara_ok:{idx}");
    p.vm.vars.set((2, 161), data.tables.preparations[idx].id);
    p.vm.vars.set((2, 162), gain);
    weekly_event(8, data, st, p, profile)
}

pub(super) fn apply_action(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    a: &SemanticAction,
    action: OfficeAction,
) -> Result<Option<Vec<AudioCmd>>> {
    use OfficeAction::*;
    let t = &data.tables;
    let mut audio = Vec::new();
    let map_id = if st.screen == Screen::OfficeMapView {
        current_target(st, &targets(st))
    } else {
        None
    };
    let o = &mut st.office;
    match action {
        Left | Right if st.screen == Screen::OfficeMapView => {
            let id = map_id.ok_or("missing building")?;
            let floor = *floors(data, id).get(o.floor).ok_or("missing floor")?;
            let count = t
                .rooms
                .iter()
                .filter(|r| r.build_id == id && r.floor == floor)
                .count();
            if count == 0 {
                return Err("empty floor".into());
            }
            o.room = Some(super::flow::cycle(o.room, count, action == Right));
        }
        Left | Right => {
            let ids: Vec<_> = st
                .campaign
                .buildings
                .iter()
                .filter(|s| s.is_open())
                .map(|s| s.id)
                .collect();
            if ids.is_empty() {
                return Err("no open target".into());
            }
            let current = ids.iter().position(|&id| Some(id) == o.selected);
            o.selected = Some(ids[super::flow::cycle(current, ids.len(), action == Right)]);
            st.transient.hovered = None;
        }
        PrevFloor | NextFloor => {
            let levels = floors(data, map_id.ok_or("missing building")?);
            if levels.is_empty() {
                return Err("missing floor".into());
            }
            o.floor = super::flow::cycle(Some(o.floor), levels.len(), action == NextFloor);
            o.room = None;
        }
        Confirm => open_map(st, st.screen == Screen::OfficeWnd),
        NextWeek if st.screen == Screen::OfficeWnd => {
            audio = advance_campaign_week(data, st, p, profile)?
        }
        NextWeek => return Err("invalid weekly confirmation".into()),
        Gather | TabGather | TabRaid | Prepara | Ranking
            if st.screen != Screen::InfiltrationWnd =>
        {
            let slot = if action == Ranking {
                o.page = 0;
                o.detail = None;
                st.push_screen(Screen::RankingWnd);
                20
            } else if action == Prepara {
                st.transient.preparation_preview = false;
                st.push_screen(Screen::PreparaWnd);
                5
            } else {
                o.raid = action == TabRaid;
                st.transient.hovered = None;
                o.selected = None;
                o.view_only = false;
                o.sidebar = 0;
                let slot = if o.raid { 6 } else { 4 };
                st.push_screen(Screen::OfficeGatherMap);
                slot
            };
            let owner = ScriptOwner::OfficeEvent {
                return_screen: st.screen.clone(),
                return_stack: st.nav_stack.clone(),
            };
            audio = run_event_slot(slot, owner, data, st, p, profile)?;
        }
        Sidebar => {
            o.rivals = !o.rivals;
            o.sidebar = 0;
        }
        Sort => {
            o.reverse = !o.reverse;
            o.sidebar = 0;
        }
        Up => o.sidebar = o.sidebar.saturating_sub(1),
        Down => o.sidebar += 1,
        Hover(id) => st.transient.hovered = Some(id),
        Select(_) | Side(_) => {
            let id = match action {
                Select(id) => id,
                Side(index) => {
                    let (_, id, _) = *schedule(data, st)
                        .get(st.office.sidebar + index)
                        .ok_or("invalid schedule row")?;
                    if st.office.rivals {
                        st.office.page = st
                            .campaign
                            .sorted_ranking
                            .iter()
                            .position(|r| r.0 == id)
                            .unwrap_or_default()
                            / RANKS;
                        st.push_screen(Screen::RankingWnd);
                        return Ok(Some(audio));
                    }
                    id
                }
                _ => unreachable!(),
            };
            let o = &mut st.office;
            st.transient.hovered = None;
            if o.selected == Some(id) && st.screen == Screen::OfficeGatherMap {
                open_map(st, false);
            } else {
                o.selected = Some(id);
            }
        }
        Raid | View => {
            if let Some(id) = st.transient.hovered.take() {
                o.selected = Some(id);
            }
            if action == Raid {
                o.raid = true;
            }
            open_map(st, st.screen == Screen::OfficeWnd && action == View);
        }
        MapUp | MapDown => {
            o.room = None;
            o.floor = if action == MapUp {
                o.floor + 1
            } else {
                o.floor.saturating_sub(1)
            };
        }
        MapModeGather | MapModeRaid => {
            o.raid = action == MapModeRaid;
            o.browse = false;
        }
        MapToggle => o.browse = !o.browse,
        MapNext | MapPrev | MapConfirm => {
            let ids = targets(st);
            if ids.is_empty() {
                return Err("no open target".into());
            }
            let i = ids
                .iter()
                .position(|id| Some(*id) == st.office.selected)
                .unwrap_or(0);
            if action == MapConfirm {
                let pick = SemanticAction {
                    target: if st.office.raid {
                        "raid:launch".into()
                    } else {
                        GatherPick.to_target()
                    },
                    item_id: Some(format!("bld_{}", ids[i])),
                    ..Default::default()
                };
                if st.office.raid {
                    return super::flow_raid::apply_action(data, st, p, profile, &pick);
                }
                return apply_action(data, st, p, profile, &pick, GatherPick);
            }
            let delta = if action == MapNext { 1 } else { ids.len() - 1 };
            st.office.selected = Some(ids[(i + delta) % ids.len()]);
            st.office.room = None;
            st.office.floor = 0;
        }
        Status | Growth => {
            o.deck_before = Some(st.campaign.deck.clone());
            o.growth_before = Some((st.campaign.levels.clone(), st.campaign.carryover_points));
            st.push_screen(Screen::StatusGrowth);
        }
        GrowthReset => {
            let (levels, points) = o.growth_before.as_ref().ok_or("missing growth snapshot")?;
            st.campaign.levels.clone_from(levels);
            st.campaign.carryover_points = *points;
            st.campaign
                .deck
                .clone_from(o.deck_before.as_ref().ok_or("missing deck snapshot")?);
        }
        Treasures | Combos if st.screen != Screen::InfiltrationWnd => {
            o.page = 0;
            o.detail = None;
            st.push_screen(match action {
                Treasures => Screen::TreasureList,
                _ => Screen::ComboList,
            });
        }
        DeckPage(page) | TreasuresPage(page) => {
            o.page = page;
            o.detail = None;
            o.card = None;
        }
        ListNext => {
            o.detail = None;
            o.page += 1;
        }
        ListPrev => {
            o.detail = None;
            o.page = o.page.saturating_sub(1);
        }
        TreasuresInspect => {
            let id = a
                .item_id
                .as_deref()
                .and_then(|s| s.strip_prefix("icon_").or_else(|| s.strip_prefix("tr_")))
                .ok_or("missing treasure")?
                .parse()?;
            if !st.campaign.loot_ever.contains(&id) {
                return Err("treasure not owned".into());
            }
            o.detail = Some(Detail::Treasure(id));
        }
        TreasuresTab(index) => {
            o.page = 0;
            o.treasure_tab = index;
        }
        ComboInspect(index) => o.detail = Some(Detail::Combo(index)),
        DetailClose => o.detail = None,
        CardCtrl | Cards => {
            o.page = 0;
            o.card = None;
            o.deck_before = Some(st.campaign.deck.clone());
            st.push_screen(Screen::CardCtrl);
        }
        CardsInspect => {
            let id = selected_card(st).ok_or("empty card page")?.card_id;
            st.office.detail = Some(Detail::Card(id));
        }
        CardsCancel => {
            if let Some(deck) = o.deck_before.take() {
                st.campaign.deck = deck;
            }
            st.pop_screen();
        }
        PreparaClose | GrowthClose | TreasuresClose | CombosClose => st.pop_screen(),
        PreparaSelect(index) => {
            st.prepara_selected = index;
            st.transient.preparation_preview = true;
        }
        GatherPick => {
            if !matches!(st.screen, Screen::OfficeMapView | Screen::OfficeGatherMap) {
                return Err("invalid gathering screen".into());
            }
            let bid: i32 = a
                .item_id
                .as_deref()
                .and_then(|s| s.strip_prefix("bld_"))
                .and_then(|n| n.parse().ok())
                .ok_or("missing building id")?;
            let building = st
                .campaign
                .buildings
                .iter()
                .find(|b| b.id == bid)
                .ok_or("unknown building")?;
            if building.info >= building.info_max {
                return Err("building intel already max".into());
            }
            bind_target(data, st, p, bid)?;
            audio = weekly_event(7, data, st, p, profile)?;
        }
        PreparaPick(_) | PreparaExec => {
            let idx = if let PreparaPick(i) = action {
                i
            } else {
                st.prepara_selected
            };
            st.prepara_selected = idx;
            if preparation_gain(data, &st.campaign, idx) == 0 {
                return Err("max preparation charges reached".into());
            }
            let options: TitleSettings = extension(&profile.settings.title_settings)?;
            if options.confirm_level >= 1 {
                audio = execute_preparation(data, st, p, profile, idx)?;
            } else {
                let pname = t
                    .preparations
                    .get(idx)
                    .map(|pr| pr.name.clone())
                    .ok_or("unknown preparation")?;
                st.modal = ModalState::Confirm {
                    message: pname,
                    action: format!("confirm:prepara:{idx}"),
                };
            }
        }
        DeckSelectAll => {
            o.page = 0;
            for dc in &mut st.campaign.deck {
                dc.enabled = true;
            }
        }
        DeckReset => {
            o.page = 0;
            o.card = None;
            st.campaign
                .deck
                .clone_from(o.deck_before.as_ref().ok_or("missing deck snapshot")?);
        }
        DeckConfirm | CardsApply => {
            let enabled = st.campaign.deck.iter().filter(|d| d.enabled).count();
            if enabled < 5 && st.campaign.deck.len() >= 5 {
                return Err("at least 5 cards must stay active".into());
            }
            st.pop_screen();
        }
        DeckToggle | DeckCopy(_) => {
            let copy_id;
            let iid = if let DeckCopy(slot) = action {
                let kind = grouped_cards(st)
                    .nth(st.office.page * CARDS + slot / 6)
                    .ok_or("missing card type")?
                    .card_id;
                copy_id = st
                    .campaign
                    .deck
                    .iter()
                    .filter(|d| d.card_id == kind)
                    .nth(slot % 6)
                    .ok_or("missing copy")?
                    .instance_id
                    .clone();
                copy_id.as_str()
            } else {
                a.item_id.as_deref().ok_or("missing card instance")?
            };
            let o = &mut st.office;
            let iid = iid.strip_prefix("page_").unwrap_or(iid);
            o.card = Some(iid.into());
            let enabled_cnt = st.campaign.deck.iter().filter(|d| d.enabled).count();
            let deck_len = st.campaign.deck.len();
            let deck = &mut st.campaign.deck;
            let index = deck
                .iter()
                .position(|d| d.instance_id == iid)
                .ok_or("card not found")?;
            let kind = deck[index].card_id;
            let idx = if a
                .item_id
                .as_deref()
                .is_some_and(|id| id.starts_with("page_"))
            {
                deck.iter()
                    .position(|d| d.card_id == kind && !d.enabled)
                    .unwrap_or(index)
            } else {
                index
            };
            let card = &mut deck[idx];
            if card.enabled && enabled_cnt <= 5 && deck_len >= 5 {
                return Err("minimum 5 active cards".into());
            }
            card.enabled = !card.enabled;
            if matches!(st.deck_filter.as_str(), "enabled" | "disabled") {
                let len = grouped_cards(st).count();
                st.office.page = st.office.page.min(len.saturating_sub(1) / CARDS);
            }
        }
        DeckFilter(ref name) => {
            let filter = name.as_str();
            if !FILTERS.contains(&filter) {
                return Err("unknown deck filter".into());
            }
            o.page = 0;
            o.card = None;
            st.deck_filter =
                if matches!(filter, "actor_1" | "actor_2" | "skill") && st.deck_filter == filter {
                    "all"
                } else {
                    filter
                }
                .into();
        }
        GrowthUp | GrowthStat(_) => {
            let idx: usize = if let GrowthStat(index) = action {
                index
            } else {
                a.item_id
                    .as_deref()
                    .and_then(|s| s.strip_prefix("stat_"))
                    .and_then(|n| n.parse().ok())
                    .ok_or("missing stat index")?
            };
            let lv = st.campaign.levels.get(idx).copied().unwrap_or(5);
            if lv >= 5 {
                return Err("stat already max level".into());
            }
            let cost = t
                .stats
                .get(idx)
                .map(|s| s.cost[lv + 1])
                .ok_or("invalid stat")?;
            if st.campaign.carryover_points < cost {
                return Err("not enough points".into());
            }
            st.campaign.carryover_points -= cost;
            o.growth_stat = idx;
            st.campaign.levels[idx] = lv + 1;
            st.campaign.rebuild_deck(t);
            st.feedback = format!("upgraded:{idx}:lv{}", lv + 1);
        }
        ComboTab(tab) => {
            o.page = 0;
            o.detail = None;
            st.combo_tab = tab;
        }
        _ => return Ok(None),
    }
    Ok(Some(audio))
}

fn visible_cards(st: &KaitouState) -> impl Iterator<Item = &super::campaign::DeckCard> + Clone {
    st.campaign
        .deck
        .iter()
        .filter(|dc| match st.deck_filter.as_str() {
            "actor_1" => (1..=5).contains(&dc.card_id),
            "actor_2" => (6..=10).contains(&dc.card_id),
            "skill" => skill_index(dc.card_id).is_some(),
            "enabled" => dc.enabled,
            "disabled" => !dc.enabled,
            _ => true,
        })
}

fn grouped_cards(st: &KaitouState) -> impl Iterator<Item = &super::campaign::DeckCard> + Clone {
    let mut seen = std::collections::BTreeSet::new();
    visible_cards(st).filter(move |d| seen.insert(d.card_id))
}

fn selected_card(st: &KaitouState) -> Option<&super::campaign::DeckCard> {
    let mut page = grouped_cards(st).skip(st.office.page * CARDS).take(CARDS);
    let selected = st
        .office
        .card
        .as_ref()
        .and_then(|id| st.campaign.deck.iter().find(|d| &d.instance_id == id));
    selected
        .and_then(|card| page.clone().find(|d| d.card_id == card.card_id))
        .or_else(|| page.next())
}

fn open_map(st: &mut KaitouState, view_only: bool) {
    let o = &mut st.office;
    o.view_only = view_only
        || (!o.raid
            && st
                .campaign
                .buildings
                .iter()
                .any(|s| Some(s.id) == o.selected && s.info >= s.info_max));
    o.browse = false;
    o.room = None;
    o.floor = 0;
    st.push_screen(Screen::OfficeMapView);
}

fn current_target(st: &KaitouState, ids: &[i32]) -> Option<i32> {
    st.office
        .selected
        .filter(|id| ids.contains(id))
        .or_else(|| ids.first().copied())
}

fn targets(st: &KaitouState) -> Vec<i32> {
    st.campaign
        .buildings
        .iter()
        .filter(|s| s.is_open() && (st.office.raid || st.office.view_only || s.info < s.info_max))
        .map(|s| s.id)
        .collect()
}
fn floors(data: &Data, id: i32) -> Vec<i32> {
    let mut list: Vec<_> = data
        .tables
        .rooms
        .iter()
        .filter(|r| r.build_id == id)
        .map(|r| r.floor)
        .collect();
    list.sort_unstable();
    list.dedup();
    list
}

pub(super) fn visible_loot(
    c: &super::campaign::CampaignState,
    slot: &super::rules::BuildSlot,
) -> usize {
    if slot.info == 0 {
        return 0;
    }
    c.trea_slots
        .iter()
        .filter(|tr| tr.build_id == slot.id && tr.state == 1)
        .count()
}

fn date(data: &Data, st: &KaitouState, p: &mut TitleProjection) {
    if let Some(w) = data.tables.weeks.get(st.campaign.week) {
        let season = &data.tables.weeks[..=st.campaign.week];
        let start = season
            .iter()
            .rposition(|d| d.season != w.season)
            .map_or(0, |i| i + 1);
        let weeks = data.tables.weeks[start..]
            .iter()
            .take_while(|d| d.season == w.season);
        let end = weeks
            .clone()
            .find(|d| matches!(d.banner_idx, Some(2 | 19)))
            .or_else(|| weeks.last())
            .unwrap_or(w);
        for (key, value) in [
            ("year", w.year % 100),
            ("month", w.month),
            ("season", w.season),
            ("deadline_month", end.month),
        ] {
            p.values.insert(key.into(), format!("{value:2}").into());
        }
        p.values
            .insert("deadline_week".into(), end.week_of_month.into());
        p.values.insert("week".into(), w.week_of_month.into());
        p.values.insert(
            "month_tens".into(),
            if w.month >= 10 { "1" } else { "" }.into(),
        );
        p.values.insert("month_ones".into(), (w.month % 10).into());
        p.values.insert(
            "month_week".into(),
            format!("{}/{}", w.month, w.week_of_month).into(),
        );
        let matched = w.banner_idx;
        p.values
            .insert("cal_banner_1_vis".into(), matched.is_some().into());
        p.values
            .insert("cal_banner_1_idx".into(), matched.unwrap_or(0).into());
        p.values
            .insert("cal_banner_2_vis".into(), (!w.actionable).into());
        p.values.insert("cal_banner_2_idx".into(), 0.into());
    }
}

fn schedule(data: &Data, st: &KaitouState) -> Vec<(usize, i32, i32)> {
    let c = &st.campaign;
    let t = &data.tables;
    let o = &st.office;
    let mut side = Vec::new();
    if !o.rivals {
        side.extend((c.week.saturating_sub(1)..t.weeks.len()).map(|week| (week, 0, 0)));
    } else {
        for rival in &c.rivals {
            for &week in &rival.scheduled_weeks {
                if usize::from(week) >= c.week {
                    side.push((usize::from(week), i32::from(rival.id), rival.points));
                }
            }
        }
    }
    side.retain(|(week, _, _)| *week < t.weeks.len());
    side.sort_by_key(|row| row.0);
    if o.reverse {
        side.reverse();
    }
    side
}

fn office_widgets(
    data: &Data,
    st: &KaitouState,
    translations: &Translations,
    p: &mut TitleProjection,
) {
    let zh = !translations.is_empty();
    let (t, c, o) = (&data.tables, &st.campaign, &st.office);
    let (v, k, a) = (&mut p.values, &mut p.variants, &mut p.available_actions);
    let gather = st.screen == Screen::OfficeGatherMap && !o.raid;
    k.insert(
        "phase".into(),
        if t.weeks.get(c.week).is_some_and(|w| !w.actionable) {
            "b"
        } else {
            ""
        }
        .into(),
    );
    k.insert(
        "mode".into(),
        if st.screen != Screen::OfficeGatherMap {
            if k["phase"] == "b" { "break" } else { "active" }
        } else if gather {
            "gather"
        } else {
            "raid"
        }
        .into(),
    );
    k.insert(
        "season_panel".into(),
        if k["phase"] == "b" { "break" } else { "normal" }.into(),
    );
    v.insert("stock".into(), c.prepara_stock.iter().sum::<i32>().into());
    v.insert("office_dots_vis".into(), o.selected.is_some().into());
    v.insert("office_gather_dots".into(), 0.into());
    v.insert("office_raid_dots".into(), 0.into());

    k.insert("preview".into(), String::new());
    for (s, d) in c.buildings.iter().zip(&t.buildings) {
        let id = d.id;
        let selected = o.selected == Some(id);
        v.insert(
            format!("highlight:pin_{id}"),
            (selected || st.transient.hovered == Some(id)).into(),
        );
        v.insert(format!("pin_loot_{id}"), visible_loot(c, s).into());
        k.insert(
            format!("rival_{id}"),
            if s.rival_id != 0 { "on" } else { "" }.into(),
        );
        k.insert(
            format!("alert_{id}"),
            if s.vigilance > 0 { "on" } else { "" }.into(),
        );
        v.insert(format!("pin_name_{id}"), (id - 1).clamp(0, 24).into());
        v.insert(format!("pin_vigil_{id}"), (6 - d.rank.clamp(0, 6)).into());
        v.insert(
            format!("pin_info_{id}"),
            ((s.info_max - 1).clamp(0, 11) * 2).into(),
        );
        v.insert(
            format!("pin_progress_{id}"),
            ((s.info - 1).clamp(0, 11) * 2 + 1).into(),
        );
        v.insert(format!("has_info_{id}"), (s.info > 0).into());
        let pin = format!("pin_{id}");
        let items = p.lists.entry(pin.clone()).or_default();
        if !s.is_open() {
            continue;
        }

        let mut item = ListItem::new(pin, "landmark", translations.label("build.obj", &d.name));
        item.thumbnail = Some(landmark_media(d.sprite_id));
        item.selected = selected;
        items.push(item);
        a.insert(OfficeAction::Select(id).to_target());
        a.insert(OfficeAction::Hover(id).to_target());
        a.extend(["nav:left", "nav:right"].map(String::from));
        if selected {
            a.insert("office:confirm".into());
            v.insert(
                if gather {
                    "office_gather_dots"
                } else {
                    "office_raid_dots"
                }
                .into(),
                (if gather { s.info } else { s.vigilance })
                    .clamp(0, 4)
                    .into(),
            );
        }
        if matches!(st.screen, Screen::OfficeWnd | Screen::OfficeGatherMap)
            && st.transient.hovered.or(o.selected) == Some(id)
        {
            let count = visible_loot(c, s);
            k.insert("preview".into(), "on".into());
            a.insert(OfficeAction::View.to_target());
            let (treasure, intel) = if zh {
                ("财宝", "情报")
            } else {
                ("財宝", "情報")
            };
            v.insert(
                "preview_text".into(),
                format!(
                    "{}\n警戒 {}\n{treasure} {count}\n{intel}",
                    translations.label("build.obj", &d.name),
                    s.vigilance
                )
                .into(),
            );
            v.insert(
                "preview_info".into(),
                format!("{}/{}", s.info, s.info_max).into(),
            );
        }
    }
    let side = schedule(data, st);
    v.insert("office:growth".into(), (c.carryover_points > 0).into());
    for i in 0..10 {
        k.insert(
            format!("skill_{i}"),
            if c.levels.get(i + 10).is_some_and(|&lv| lv > 0) {
                "on"
            } else {
                ""
            }
            .into(),
        );
    }
    v.insert("office:up".into(), (o.sidebar > 0).into());
    v.insert("office:down".into(), (o.sidebar + 9 < side.len()).into());
    if o.sidebar > 0 {
        a.insert(OfficeAction::Up.to_target());
    }
    if o.sidebar + 9 < side.len() {
        a.insert(OfficeAction::Down.to_target());
    }
    k.insert(
        "sidebar_mode".into(),
        if o.rivals { "rivals" } else { "weeks" }.into(),
    );
    for i in 0..9 {
        v.insert(format!("side_{i}"), (o.sidebar + i < side.len()).into());
        k.insert(format!("side_{i}"), String::new());
        if let Some(&(week, _, _)) = side.get(o.sidebar + i) {
            if o.rivals {
                a.insert(OfficeAction::Side(i).to_target());
            }
            k.insert(format!("side_{i}"), "on".into());
            let date = &t.weeks[week];
            v.insert(
                format!("side_bg_{i}"),
                if week == c.week {
                    1
                } else if !date.actionable {
                    2
                } else {
                    0
                }
                .into(),
            );
            v.insert(
                format!("side_month_{i}"),
                format!("{:2}", date.month).into(),
            );
            v.insert(format!("side_week_{i}"), date.week_of_month.into());
            let label = date.banner_idx.unwrap_or(0) + 4;
            v.insert(
                format!("side_action_{i}"),
                if !date.actionable {
                    3
                } else if o.rivals {
                    2
                } else {
                    4
                }
                .into(),
            );
            v.insert(format!("side_label_{i}"), label.into());
        }
    }
}

fn populate_widgets(
    data: &Data,
    st: &KaitouState,
    translations: &Translations,
    p: &mut TitleProjection,
) {
    let zh = !translations.is_empty();
    let t = &data.tables;
    let c = &st.campaign;
    let o = &st.office;
    if matches!(
        st.screen,
        Screen::OfficeWnd | Screen::OfficeGatherMap | Screen::CalendarTransition
    ) {
        date(data, st, p);
    }
    if matches!(st.screen, Screen::OfficeWnd | Screen::OfficeGatherMap) {
        office_widgets(data, st, translations, p);
    }
    if super::bp_office::has_backdrop(st.screen_id()) {
        let actions = std::mem::take(&mut p.available_actions);
        panel_values(c, &mut p.values);
        date(data, st, p);
        office_widgets(data, st, translations, p);
        p.available_actions = actions;
    }
    if st.screen == Screen::OfficeMapView {
        let id = current_target(st, &targets(st)).unwrap_or_default();
        super::flow_raid::building_hud(data, c, id, translations, p);
    }
    let v = &mut p.values;
    let k = &mut p.variants;
    let a = &mut p.available_actions;
    let mut paging = None;
    match st.screen {
        Screen::OfficeMapView => {
            let ids = targets(st);
            let id = current_target(st, &ids).unwrap_or_default();
            let levels = floors(data, id);
            let floor = levels.get(o.floor).copied().unwrap_or_default();
            k.insert("floor".into(), format!("{id}_{floor}"));
            k.insert(
                "map_mode".into(),
                if o.view_only {
                    "view"
                } else if o.browse {
                    "browse"
                } else if o.raid {
                    "raid"
                } else {
                    "gather"
                }
                .into(),
            );
            if let Some(d) = t.buildings.iter().find(|d| d.id == id) {
                let mut name = format!("{}  {floor}F", translations.label("build.obj", &d.name));
                if levels.len() > 1 {
                    a.extend(["nav:l", "nav:r"].map(String::from));
                }
                let mut rooms = t
                    .rooms
                    .iter()
                    .filter(|r| r.build_id == id && r.floor == floor);
                if rooms.clone().next().is_some() {
                    a.extend(["nav:left", "nav:right"].map(String::from));
                }
                if let Some(room) = o.room.and_then(|i| rooms.nth(i)) {
                    name.push_str(&format!("  #{}", room.id));
                }
                v.insert("map_name".into(), name.into());
            }
            if o.floor > 0 {
                a.insert(OfficeAction::MapDown.to_target());
            }
            if o.floor + 1 < levels.len() {
                a.insert(OfficeAction::MapUp.to_target());
            }
            if !ids.is_empty() {
                a.extend([
                    OfficeAction::MapPrev.to_target(),
                    OfficeAction::MapNext.to_target(),
                ]);
                if !o.view_only && (!o.raid || !levels.is_empty()) {
                    a.insert(OfficeAction::MapConfirm.to_target());
                }
            }
        }
        Screen::PreparaWnd => {
            let lv = c.levels.get(19).copied().unwrap_or(0).min(5);
            k.insert(
                "pre_control".into(),
                if a.contains("office:cardctrl") {
                    "on"
                } else {
                    ""
                }
                .into(),
            );
            for i in 0..9 {
                let gain = preparation_gain(data, c, i);
                let unlocked = t.preparations.get(i).is_some_and(|pr| pr.gains[lv] > 0);
                let stock = c.prepara_stock.get(i).copied().unwrap_or(0);
                k.insert(format!("prep_{i}"), if unlocked { "on" } else { "" }.into());
                v.insert(format!("pre_cur_{i}"), format!("{stock:2}").into());
                k.insert(format!("gain_{i}"), if gain > 0 { "on" } else { "" }.into());
                v.insert(format!("pre_plus_{i}"), 38.into());
                v.insert(format!("pre_gain_{i}"), (28 + gain.clamp(0, 9)).into());
            }
        }
        Screen::StatusGrowth => {
            let idx = o.growth_stat;
            if let Some(&id) = STAT_CARDS.get(idx) {
                p.tracks.insert(
                    "growth_preview".into(),
                    super::flow_raid::card(data, "crd_a", id),
                );
            }
            v.insert("remaining".into(), c.carryover_points.into());
            for i in 0..super::bp_office::ROWS.len() {
                let level = c.levels.get(i).copied().unwrap_or(0);
                let cost = t
                    .stats
                    .get(i)
                    .and_then(|r| r.cost.get(level.saturating_add(1)));
                k.insert(
                    format!("cost_{i}"),
                    if cost.is_some() {
                        "next"
                    } else if level >= 5 {
                        "max"
                    } else {
                        ""
                    }
                    .into(),
                );
                v.insert(format!("price_{i}"), cost.copied().unwrap_or(0).into());
                v.insert(format!("level_{i}"), level.into());
                v.insert(
                    format!("stat_bar_{i}"),
                    level.saturating_sub(1).min(4).into(),
                );
            }
        }
        Screen::CardCtrl => {
            let rows: Vec<_> = grouped_cards(st).collect();
            paging = Some((rows.len(), CARDS));
            let mut page = Vec::new();

            for i in 0..CARDS {
                k.insert(format!("card_{i}"), String::new());
                if let Some(card) = rows.get(o.page * CARDS + i) {
                    let row = p.lists["deck_cards"]
                        .iter()
                        .find(|row| row.instance_id == card.instance_id)
                        .unwrap();
                    let mut item = row.clone();
                    item.enabled = true;
                    item.selected = true;
                    item.instance_id = format!("page_{}", row.instance_id);
                    page.push(item);
                    k.insert(format!("card_{i}"), "on".into());

                    v.insert(format!("power_{i}"), card.power.into());
                    let color = match card.card_id {
                        1..=5 => 4,
                        6..=10 => 0,
                        _ => 8,
                    };

                    let mut copies = c.deck.iter().filter(|dc| dc.card_id == card.card_id);
                    for copy in 0..6 {
                        let dc = copies.next();
                        k.insert(
                            format!("card_copy_{i}_slot_{copy}"),
                            if dc.is_some() { "on" } else { "" }.into(),
                        );
                        if let Some(dc) = dc {
                            a.insert(OfficeAction::DeckCopy(i * 6 + copy).to_target());
                            v.insert(
                                format!("card_copy_{i}_slot_{copy}"),
                                (color + 2 * i32::from(!dc.enabled)).into(),
                            );
                        }
                    }
                }
            }
            p.lists.insert("card_page".into(), page);

            let selected = selected_card(st);
            let id = match o.detail {
                Some(Detail::Card(id)) => Some(id),
                _ => selected.map(|d| d.card_id),
            };
            if let Some(d) = selected {
                v.insert(
                    "selected_item".into(),
                    format!("page_{}", d.instance_id).into(),
                );
            }
            if let Some(id) = id {
                a.insert(OfficeAction::CardsInspect.to_target());
                if let Some(d) = t.cards.iter().find(|d| d.id == id)
                    && (o.card.is_some() || o.detail.is_some())
                {
                    v.insert("card_text".into(), format!("{}\n{}", d.name, d.desc).into());
                }
            }
            k.insert(
                "card_popup".into(),
                if matches!(o.detail, Some(Detail::Card(_))) {
                    "on"
                } else {
                    ""
                }
                .into(),
            );
            for i in 0..3 {
                v.insert(OfficeAction::DeckPage(i).to_target(), (o.page == i).into());
            }
            for filter in FILTERS {
                v.insert(
                    OfficeAction::DeckFilter(filter.into()).to_target(),
                    (st.deck_filter == filter).into(),
                );
            }
            v.insert("deck_filter".into(), st.deck_filter.clone().into());
        }
        Screen::RankingWnd => {
            let rows = &c.sorted_ranking;
            paging = Some((if c.ranking_published { rows.len() } else { 0 }, RANKS));
            let published = c.ranking_published && !rows.is_empty();
            k.insert(
                "ranking_state".into(),
                if published { "list" } else { "notice" }.into(),
            );
            if !published {
                v.insert(
                    "unpublished".into(),
                    if zh {
                        "排行榜尚未公布。"
                    } else {
                        "ランキングはまだ発表されていません。"
                    }
                    .into(),
                );
            }
            for i in 0..RANKS {
                k.insert(format!("rank_{i}"), String::new());
                if c.ranking_published
                    && let Some(&(id, pts)) = rows.get(o.page * RANKS + i)
                {
                    k.insert(format!("rank_{i}"), "on".into());
                    let position = 1 + rows.iter().take_while(|r| r.1 != pts).count();
                    v.insert(format!("position_{i}"), format!("{position:2}").into());
                    v.insert(format!("score_{i}"), format!("{pts:8}").into());
                    v.insert(
                        format!("rank_name_idx_{i}"),
                        if id == -1 { 0 } else { id.clamp(0, 40) }.into(),
                    );
                }
            }
        }
        Screen::TreasureList => {
            let rows: Vec<_> = t
                .treasures
                .iter()
                .filter(|tr| match o.treasure_tab {
                    1 => c.loot_ever.contains(&tr.id),
                    2 => !c.loot_ever.contains(&tr.id),
                    _ => true,
                })
                .collect();
            paging = Some((rows.len(), TREASURES));
            v.insert("owned".into(), c.loot_ever.len().into());
            v.insert(
                "owned_str".into(),
                format!("{:3}", c.loot_ever.len()).into(),
            );
            v.insert(
                "total_treasures_str".into(),
                format!("{:3}", t.treasures.len()).into(),
            );
            for i in 0..3 {
                v.insert(
                    OfficeAction::TreasuresPage(i).to_target(),
                    (o.page == i).into(),
                );
                v.insert(
                    OfficeAction::TreasuresTab(i).to_target(),
                    (o.treasure_tab == i).into(),
                );
            }
            v.insert("treasure_tab".into(), o.treasure_tab.into());
            a.insert(OfficeAction::TreasuresInspect.to_target());
            p.lists.insert(
                "treasure_page".into(),
                rows.iter()
                    .skip(o.page * TREASURES)
                    .take(TREASURES)
                    .map(|tr| {
                        let mut item = ListItem::new(
                            format!("icon_{}", tr.id),
                            "treasure",
                            translations.label("treasure.obj", &tr.name),
                        );
                        item.enabled = c.loot_ever.contains(&tr.id);
                        if item.enabled {
                            item.thumbnail = Some(MediaId {
                                archive: "build".into(),
                                entry: format!("tre_a{:03}.agf", tr.id),
                            });
                        }
                        item
                    })
                    .collect(),
            );
            k.insert("treasure_popup".into(), String::new());
            if let Some(Detail::Treasure(id)) = o.detail
                && let Some(tr) = t.treasures.iter().find(|tr| tr.id == id)
            {
                k.insert("treasure_popup".into(), "on".into());
                k.insert("category".into(), tr.rank.clamp(0, 3).to_string());
                v.insert(
                    "treasure_text".into(),
                    format!(
                        "{}\n{}　{} {}\n{}",
                        translations.label("treasure.obj", &tr.name),
                        translations.label("treasure.obj", &tr.category),
                        if zh { "等级" } else { "ランク" },
                        tr.rank,
                        description(translations, "treasure.obj", &tr.desc)
                    )
                    .into(),
                );
                v.insert("treasure_points".into(), tr.points.into());
            }
        }
        Screen::ComboList => {
            let tab = st.combo_tab.as_str();
            let extra = st.nav_stack.contains(&Screen::ExtraMain);
            let rows: Vec<_> = match tab {
                "res" => t
                    .res_combos
                    .iter()
                    .map(|r| {
                        (
                            r.id,
                            &r.name,
                            &r.desc,
                            r.points,
                            if extra {
                                &c.global_res_combo_counts
                            } else {
                                &c.res_combo_counts
                            },
                        )
                    })
                    .collect(),
                "trea" => t
                    .trea_combos
                    .iter()
                    .map(|r| {
                        (
                            r.id,
                            &r.name,
                            &r.desc,
                            r.points,
                            if extra {
                                &c.global_trea_combo_counts
                            } else {
                                &c.trea_combo_counts
                            },
                        )
                    })
                    .collect(),
                _ => t
                    .card_combos
                    .iter()
                    .map(|r| {
                        (
                            r.id,
                            &r.name,
                            &r.desc,
                            r.pt_bonus,
                            if extra {
                                &c.global_card_combo_counts
                            } else {
                                &c.card_combo_counts
                            },
                        )
                    })
                    .collect(),
            };
            paging = Some((rows.len(), COMBOS));
            let mut list = Vec::new();
            k.insert("combo_popup".into(), tab.into());
            v.insert("bonus".into(), "".into());
            k.insert("combo_details".into(), String::new());
            for name in TABS {
                v.insert(
                    OfficeAction::ComboTab(name.into()).to_target(),
                    (tab == name).into(),
                );
            }
            v.insert("combo_tab".into(), tab.into());
            for i in 0..COMBOS {
                k.insert(format!("combo_{i}"), String::new());
            }
            let (prefix, table) = match tab {
                "res" => ("rc", "rescmbo.obj"),
                "trea" => ("tc", "treacmbo.obj"),
                _ => ("cc", "cardcmbo.obj"),
            };
            for (idx, (id, name, desc, points, counts)) in rows.into_iter().enumerate() {
                let hits = counts.get(&id).copied().unwrap_or(0);
                let name = description(translations, table, name);
                list.push(ListItem::new(
                    format!("{prefix}_{id}"),
                    "combo",
                    format!("{name} (+{points}P) x{hits}"),
                ));
                if idx / COMBOS != o.page {
                    continue;
                }
                let i = idx % COMBOS;
                let kind = if hits > 0 {
                    TABS.iter().position(|s| *s == tab).unwrap_or(0)
                } else {
                    3
                };
                k.insert(format!("combo_{i}"), kind.to_string());
                if hits == 0 {
                    v.insert(format!("name_{i}"), "？？？？".into());
                }
                if hits > 0 {
                    a.insert(OfficeAction::ComboInspect(i).to_target());
                    v.insert(format!("hits_{i}"), hits.into());
                    v.insert(format!("name_{i}"), name.clone().into());
                    if matches!(o.detail, Some(Detail::Combo(n)) if n == i) {
                        k.insert("combo_details".into(), "on".into());
                        v.insert("combo_hits".into(), hits.into());
                        let desc = description(translations, table, desc);
                        v.insert("combo_text".into(), format!("{name}\n{desc}").into());
                        v.insert("bonus".into(), points.into());
                    }
                }
            }
            p.lists.insert("combo_rows".into(), list);
        }
        _ => {}
    }
    if let Some((len, size)) = paging {
        k.insert("pages".into(), if len > size { "on" } else { "" }.into());
        if o.page > 0 {
            a.insert(OfficeAction::ListPrev.to_target());
        }
        if o.page < len.saturating_sub(1) / size {
            a.insert(OfficeAction::ListNext.to_target());
        }
    }
    if o.detail.is_some() {
        if !matches!(o.detail, Some(Detail::Combo(_))) {
            a.clear();
            a.insert("back".into());
        }
        a.insert(OfficeAction::DetailClose.to_target());
    }
}

#[test]
fn office_targets_round_trip() {
    for action in [
        OfficeAction::TabRaid,
        OfficeAction::Side(4),
        OfficeAction::Select(15),
        OfficeAction::DeckFilter("all".into()),
        OfficeAction::MapConfirm,
    ] {
        assert_eq!(OfficeAction::parse(&action.to_target()), Some(action));
    }
    for invalid in [
        "office:hover:",
        "office:side:-1",
        "office:select:1:2",
        "map:confirm:2",
    ] {
        assert_eq!(OfficeAction::parse(invalid), None);
    }
}
