use super::{
    Data,
    campaign::CG020,
    state::{KaitouState, Screen, ScriptOwner, TitleGlobal, extension},
};
use aoi_core::{
    adapter::Result,
    profile::{Profile, Progress},
    script_rt::{self, ExecutionScope, SlotInvokeMode, SlotStart},
    session::{AudioCmd, SemanticAction},
    vm::runtime::Boundary,
};

fn office_checkpoint(p: &mut Progress) {
    p.boundary = Boundary::Custom("OfficeWnd".into());
    p.checkpoint = Some("OfficeWnd".into());
}

pub(crate) fn enter_office_with_autosave(
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<()> {
    st.script_owner = ScriptOwner::None;
    st.reset_nav(Screen::OfficeWnd);
    office_checkpoint(p);
    p.title_state = st.to_value()?;
    if profile.settings.auto_save {
        profile.autosave(p)?;
    }
    Ok(())
}

pub(crate) fn finish_campaign(
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<()> {
    let c = &st.campaign;
    let points = c
        .scripted_award
        .unwrap_or_else(|| c.carryover_points.saturating_add(c.total_points / 10));
    let mut global: TitleGlobal = extension(&profile.global.title_global)?;
    for (src, dst) in [
        (&c.global_loot_counts, &mut global.loot_counts),
        (&c.global_card_combo_counts, &mut global.card_combo_counts),
        (&c.global_res_combo_counts, &mut global.res_combo_counts),
        (&c.global_trea_combo_counts, &mut global.trea_combo_counts),
    ] {
        for (&id, &count) in src {
            let total = dst.entry(id).or_default();
            *total = (*total).max(count);
        }
    }
    global.ng_plus_carryover = global.ng_plus_carryover.max(points);
    profile.global.title_global = serde_json::to_value(global)?;
    profile.global.unlocked.insert("extra".into());
    profile.flush()?;
    st.script_owner = ScriptOwner::None;
    st.reset_nav(Screen::Title);
    p.checkpoint = Some("Title".into());
    Ok(())
}

fn step_owned(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    let scope = if st.script_owner == ScriptOwner::ExtraReplay || st.replay_backup.is_some() {
        ExecutionScope::Replay
    } else {
        ExecutionScope::Main
    };
    // Slot 19 reads the previous award. After setup the weekly story only
    // writes CG020 (then displays it). Give it a campaign-local output slot
    // so even a write of the previous value is distinguishable from no write.
    let track = scope == ExecutionScope::Main
        && st.campaign.scripted_award.is_none()
        && matches!(
            st.script_owner,
            ScriptOwner::CampaignWeek | ScriptOwner::WeeklyEvent(_)
        )
        && st.script_owner != ScriptOwner::WeeklyEvent(19);
    let previous = if track {
        p.vm.vars.global.remove(&CG020);
        profile.global.vars.remove(&CG020)
    } else {
        None
    };
    let result = script_rt::run_once(
        &data.scripts,
        &crate::host::TypedHost::new(data, st),
        p,
        profile,
        scope,
    );
    if track {
        if let Some(&award) = profile.global.vars.get(&CG020) {
            st.campaign.scripted_award = Some(award);
        } else if let Some(value) = previous {
            profile.global.vars.insert(CG020, value);
            p.vm.vars.global.insert(CG020, value);
        }
    }
    result
}

fn run_setup_script(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<()> {
    p.vm.vars.set((2, 90), 100);
    for flag in [0, 1, 30] {
        p.vm.vars.set((4, flag), 1);
    }
    p.vm.start("init.box");
    step_owned(data, st, p, profile)?;
    if !matches!(p.boundary, Boundary::End) {
        return Err("unexpected presentation in init.box".into());
    }
    Ok(())
}

fn start_week(p: &mut Progress) {
    p.vm.vars.set((2, 5), 1);
    let entry =
        p.vm.boxes
            .get(&1)
            .map_or("bo0100.box", String::as_str)
            .to_owned();
    p.vm.start(&entry);
}

pub fn start_campaign(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    TitleGlobal::merge_into(&profile.global.title_global, &mut st.campaign)?;
    run_setup_script(data, st, p, profile)?;
    drive(data, st, p, profile, Some((19, ScriptOwner::PreOffice)))
}

pub fn advance_campaign_week(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    weekly_event(15, data, st, p, profile)
}

pub(super) fn weekly_event(
    slot: i32,
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    drive(
        data,
        st,
        p,
        profile,
        Some((slot, ScriptOwner::WeeklyEvent(slot))),
    )
}

pub(super) fn bind_target(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    bid: i32,
) -> Result<()> {
    let b = st
        .campaign
        .buildings
        .iter()
        .find(|b| b.id == bid)
        .ok_or("unknown building")?;
    if !b.is_open() {
        return Err("closed building".into());
    }
    let def = data
        .tables
        .buildings
        .iter()
        .find(|b| b.id == bid)
        .ok_or("missing definition")?;
    for (index, value) in (170..=175).zip([bid, b.info, def.info_max, 0, b.vigilance, b.rival_id]) {
        p.vm.vars.set((2, index), value);
    }
    st.campaign.target_building = Some(bid);
    Ok(())
}

fn finish_weekly_event(
    slot: i32,
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    audio: &mut Vec<AudioCmd>,
) -> Result<Option<i32>> {
    let c = &mut st.campaign;
    let t = &data.tables;
    let next = match slot {
        7 => {
            let bid = c.target_building.ok_or("missing gather target")?;
            let level = c.levels.get(18).copied().unwrap_or(0) as i32;
            let b = c
                .buildings
                .iter_mut()
                .find(|b| b.id == bid)
                .ok_or("unknown building")?;
            let added = b.add_info(1 + level);
            if added <= 0 {
                return Err("building intel already max".into());
            }
            st.feedback = format!("gathered:{bid}:+{added}");
            10
        }
        8 => 11,
        9 => {
            super::flow_raid::launch(data, st, p)?;
            30
        }
        30 => {
            let bid = c.raid.as_ref().ok_or("missing infiltration")?.build_id;
            st.reset_nav(Screen::InfiltrationWnd);
            st.ui.unit_motion = Default::default();
            audio.extend(super::flow_raid::tick(data, st, 0)?);
            st.feedback = format!("raid_started:{bid}");
            return Ok(None);
        }
        35 => 36,
        36 => 31,
        31 => {
            super::flow_raid::play_room(data, st, p)?;
            32
        }
        32 => {
            let raid = c.raid.as_ref().ok_or("missing room result")?;
            if !raid.finished {
                if st.screen != Screen::InfiltrationWnd {
                    st.reset_nav(Screen::InfiltrationWnd);
                }
                audio.extend(super::flow_raid::tick(data, st, 0)?);
                return Ok(None);
            }
            let outcome = if raid.arrested {
                1
            } else if raid.room_clears == 0 {
                3
            } else {
                4
            };
            super::flow_raid::finish_raid(data, st, p, outcome)?;
            33
        }
        33 => {
            st.reset_nav(Screen::BuildResult);
            return Ok(None);
        }
        10..=12 => {
            if slot == 12 {
                super::raid::rival_vs_player(c, t, &mut p.vm.vars, &mut p.vm.rng);
                for index in [454, 460] {
                    p.vm.vars.set((2, index), 0);
                }
            }
            15
        }
        15 => {
            c.rank_week(t, &mut p.vm.vars, &mut p.vm.rng);
            16
        }
        16 => 17,
        17 => 19,
        19 => {
            if c.week + 1 >= t.weeks.len() {
                finish_campaign(st, p, profile)?;
                return Ok(None);
            }
            c.enter_next_week(t, &mut p.vm.vars, &mut p.vm.rng);
            0
        }
        _ => return Err("invalid weekly event".into()),
    };
    Ok(Some(next))
}

fn finish_event(owner: ScriptOwner, st: &mut KaitouState, p: &mut Progress) -> Result<()> {
    match owner {
        ScriptOwner::OfficeEvent {
            return_screen,
            return_stack,
        } => {
            st.screen = return_screen;
            st.nav_stack = return_stack;
            st.script_owner = ScriptOwner::None;
            office_checkpoint(p);
            Ok(())
        }
        _ => Err("invalid office event owner".into()),
    }
}

pub fn run_event_slot(
    slot: i32,
    owner: ScriptOwner,
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    drive(data, st, p, profile, Some((slot, owner)))
}

pub fn start_script(
    owner: ScriptOwner,
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    st.script_owner = owner;
    resume_script(data, st, p, profile)
}

pub(super) fn resume_script(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    drive(data, st, p, profile, None)
}

// A pending slot starts once. Resuming a saved owner continues the live VM cursor.
fn drive(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    mut pending: Option<(i32, ScriptOwner)>,
) -> Result<Vec<AudioCmd>> {
    let mut audio = Vec::new();
    loop {
        let run = if let Some((slot, owner)) = pending.take() {
            st.script_owner = owner;
            script_rt::prepare_event_slot(
                &data.scripts,
                p,
                slot,
                SlotInvokeMode::Standalone,
                true,
                &format!("{:?}", st.script_owner),
            )? == SlotStart::Started
        } else {
            true
        };
        if run {
            audio.extend(step_owned(data, st, p, profile)?);
        } else {
            p.boundary = Boundary::End;
        }
        if matches!(p.boundary, Boundary::Line(_)) {
            st.hide_box = false;
        }
        match &p.boundary {
            Boundary::Line(_)
            | Boundary::Choices(_)
            | Boundary::PopSel { .. }
            | Boundary::Popup { .. }
            | Boundary::Wait(_)
            | Boundary::Movie(_) => {
                if matches!(st.script_owner, ScriptOwner::OfficeEvent { .. }) {
                    st.restore_nav(Screen::MessageWnd);
                } else {
                    st.reset_nav(Screen::MessageWnd);
                }
            }
            Boundary::Custom(name) => match name.as_str() {
                "WeekEffect" => st.reset_nav(Screen::CalendarTransition),
                "RankingWnd" => st.reset_nav(Screen::RankingWnd),
                "OfficeMapView" => {
                    st.reset_nav(Screen::OfficeMapView);
                    st.office.raid = true;
                }
                _ => return Err(format!("unknown script boundary: {name}").into()),
            },
            Boundary::End | Boundary::Title => match st.script_owner {
                ScriptOwner::ExtraReplay => {
                    let mut backup = st.replay_backup.take().ok_or("missing replay backup")?;
                    script_rt::preserve_media_watermark(&mut backup, p.media_request_id)?;
                    *p = *backup;
                    *st = KaitouState::from_value(&p.title_state)?;
                    st.screen = Screen::ExtraEvnt;
                }
                ScriptOwner::CampaignWeek
                | ScriptOwner::PreOffice
                | ScriptOwner::WeeklyEvent(_)
                | ScriptOwner::OfficeEvent { .. }
                    if matches!(p.boundary, Boundary::Title) =>
                {
                    finish_campaign(st, p, profile)?
                }
                ScriptOwner::PreOffice => {
                    st.campaign
                        .begin_week(&data.tables, &mut p.vm.vars, &mut p.vm.rng);
                    pending = Some((0, ScriptOwner::WeeklyEvent(0)));
                    continue;
                }
                ScriptOwner::WeeklyEvent(0) => {
                    start_week(p);
                    st.script_owner = ScriptOwner::CampaignWeek;
                    continue;
                }
                ScriptOwner::CampaignWeek => {
                    if data
                        .tables
                        .weeks
                        .get(st.campaign.week)
                        .is_some_and(|w| w.actionable)
                    {
                        enter_office_with_autosave(st, p, profile)?;
                    } else {
                        pending = Some((15, ScriptOwner::WeeklyEvent(15)));
                        continue;
                    }
                }
                ScriptOwner::WeeklyEvent(slot) => {
                    st.script_owner = ScriptOwner::None;
                    if let Some(next) = finish_weekly_event(slot, data, st, p, profile, &mut audio)?
                    {
                        pending = Some((next, ScriptOwner::WeeklyEvent(next)));
                        continue;
                    }
                }
                ScriptOwner::OfficeEvent { .. } => {
                    finish_event(std::mem::take(&mut st.script_owner), st, p)?
                }
                ScriptOwner::None | ScriptOwner::Prologue => {
                    st.script_owner = ScriptOwner::None;
                    st.reset_nav(Screen::Title);
                    p.checkpoint = Some("Title".into());
                }
            },
        }
        return Ok(audio);
    }
}

pub fn tick(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    n: u32,
) -> Result<Vec<AudioCmd>> {
    if script_rt::tick_boundary(p, profile, n, st.auto_mode, st.skip_mode) {
        resume_script(data, st, p, profile)
    } else {
        Ok(Vec::new())
    }
}

pub fn complete(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    a: &SemanticAction,
) -> Result<Option<Vec<AudioCmd>>> {
    match (&st.screen, &p.boundary, a.target.as_str()) {
        (Screen::CalendarTransition, boundary, "calendar:confirm" | "advance" | "back") => {
            if !matches!(boundary, Boundary::Custom(name) if name == "WeekEffect") {
                enter_office_with_autosave(st, p, profile)?;
                return Ok(Some(Vec::new()));
            }
        }
        (Screen::MessageWnd, Boundary::Movie(_), "advance" | "back") => {}
        (Screen::RankingWnd, Boundary::Custom(name), "ranking:close" | "back")
            if name == "RankingWnd" => {}
        (Screen::OfficeMapView, Boundary::Custom(name), "back") if name == "OfficeMapView" => {}
        (Screen::MessageWnd, Boundary::End, "advance") => {}
        (Screen::MessageWnd, _, _) => {
            if !script_rt::complete_generic(p, a)? {
                return Ok(None);
            }
        }
        _ => return Ok(None),
    }
    resume_script(data, st, p, profile).map(Some)
}
