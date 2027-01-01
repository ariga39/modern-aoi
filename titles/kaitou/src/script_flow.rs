use super::{
    Data,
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
    let points = c.carryover_points.saturating_add(c.total_points / 10);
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
    script_rt::run_once(
        &data.scripts,
        &crate::host::TypedHost::new(data, st),
        p,
        profile,
        scope,
    )
}

fn run_setup_script(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<()> {
    p.vm.start("init.box");
    step_owned(data, st, p, profile)?;
    if !matches!(p.boundary, Boundary::End) {
        return Err("unexpected presentation in init.box".into());
    }
    st.campaign
        .begin_week(&data.tables, &mut p.vm.vars, &mut p.vm.rng);
    Ok(())
}

fn start_week(p: &mut Progress) {
    p.vm.vars.set((2, 950), 0);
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
    start_week(p);
    start_script(ScriptOwner::CampaignWeek, data, st, p, profile)
}

fn next_week(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<bool> {
    if st.campaign.week + 1 >= data.tables.weeks.len() {
        finish_campaign(st, p, profile)?;
        p.boundary = Boundary::End;
        return Ok(false);
    }
    st.campaign
        .advance_week(&data.tables, &mut p.vm.vars, &mut p.vm.rng);
    start_week(p);
    Ok(true)
}

pub fn advance_campaign_week(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    if !next_week(data, st, p, profile)? {
        return Ok(Vec::new());
    }
    start_script(ScriptOwner::CampaignWeek, data, st, p, profile)
}

fn finish_event(
    owner: ScriptOwner,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<()> {
    match owner {
        ScriptOwner::PreOffice => enter_office_with_autosave(st, p, profile),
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
    allow_unregistered: bool,
    owner: ScriptOwner,
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
) -> Result<Vec<AudioCmd>> {
    if script_rt::prepare_event_slot(
        &data.scripts,
        p,
        slot,
        SlotInvokeMode::Standalone,
        allow_unregistered,
        &format!("{owner:?}"),
    )? == SlotStart::OptionalUnregistered
    {
        finish_event(owner, st, p, profile)?;
        return Ok(Vec::new());
    }
    start_script(owner, data, st, p, profile)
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
    let mut audio = Vec::new();
    loop {
        audio.extend(step_owned(data, st, p, profile)?);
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
                ScriptOwner::CampaignWeek => {
                    if matches!(p.boundary, Boundary::Title) {
                        finish_campaign(st, p, profile)?;
                    } else if data
                        .tables
                        .weeks
                        .get(st.campaign.week)
                        .is_some_and(|w| w.actionable)
                    {
                        audio.extend(run_event_slot(
                            19,
                            true,
                            ScriptOwner::PreOffice,
                            data,
                            st,
                            p,
                            profile,
                        )?);
                    } else if next_week(data, st, p, profile)? {
                        continue;
                    }
                }
                ScriptOwner::PreOffice | ScriptOwner::OfficeEvent { .. } => {
                    if matches!(p.boundary, Boundary::Title) {
                        finish_campaign(st, p, profile)?;
                    } else {
                        finish_event(std::mem::take(&mut st.script_owner), st, p, profile)?;
                    }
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
