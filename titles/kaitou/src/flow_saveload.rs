use super::{
    Data,
    flow::{can_save, cycle, restore_bindings, sound},
    flow_office,
    state::{KaitouState, ModalState, Screen, TitleSettings, extension},
};
use aoi_core::{
    adapter::Result,
    profile::{Profile, Progress, SlotStatus, SlotSummary},
    script_rt,
    session::{AudioCmd, ListItem, TitleProjection},
    streamer::StreamerPolicy,
    vm::runtime::Boundary,
};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Digit(u8);
impl std::str::FromStr for Digit {
    type Err = ();
    fn from_str(input: &str) -> std::result::Result<Self, ()> {
        match input.as_bytes() {
            [digit @ b'0'..=b'9'] => Ok(Self(digit - b'0')),
            _ => Err(()),
        }
    }
}
impl std::fmt::Display for Digit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

flow_office::action_targets!(SaveLoadAction {
    OpenSave => "open:save",
    OpenLoad => "open:load",
    Back => "back",
    Up => "nav:up",
    Down => "nav:down",
    Left => "nav:left",
    Right => "nav:right",
    Prev => "nav:l",
    Next => "nav:r",
    ToggleAuto => "saveload:toggle_auto",
    Commit => "slot:commit",
    Delete => "slot:delete",
    Confirm => "modal:confirm",
    Cancel => "modal:cancel",
} {
    Page(Digit) => "page",
    Select(Digit) => "slot:select",
});

impl SaveLoadAction {
    pub(super) fn for_screen(st: &KaitouState, target: &str) -> Result<Option<Self>> {
        if !matches!(target, "open:save" | "open:load")
            && st.screen != Screen::SaveLoadWnd
            && !matches!(st.modal, ModalState::SaveNoteInput { .. })
        {
            return Ok(None);
        }
        if matches!(target, "tick" | "ui:fullscreen") {
            return Ok(None);
        }
        Ok(Some(Self::parse(target).ok_or("invalid save action")?))
    }
}

pub(super) fn select_target(row: u8) -> String {
    SaveLoadAction::Select(Digit(row)).to_target()
}

fn base(st: &KaitouState) -> u8 {
    if st.saveload_auto_mode {
        100
    } else {
        st.saveload_page * 10
    }
}

pub(super) fn apply(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    policy: &StreamerPolicy,
    action: SaveLoadAction,
    value: &Value,
) -> Result<Vec<AudioCmd>> {
    use SaveLoadAction::*;
    let mut audio = Vec::new();
    match action {
        OpenSave | OpenLoad => {
            let save = action == OpenSave;
            if save && !can_save(p, st) {
                return Err("saving disabled here".into());
            }
            st.saveload_save_mode = save;
            st.saveload_auto_mode = false;
            st.selected_slot = None;
            st.push_screen(Screen::SaveLoadWnd);
        }
        Back => st.pop_screen(),
        Up | Down => {
            let row = cycle(
                st.selected_slot.map(|i| usize::from(i % 10)),
                10,
                action == Down,
            );
            st.selected_slot = Some(base(st) + row as u8);
        }
        Left | Right | Prev | Next | Page(_) => {
            st.saveload_page = if let Page(Digit(page)) = action {
                page
            } else {
                cycle(
                    Some(st.saveload_page.into()),
                    10,
                    matches!(action, Right | Next),
                ) as u8
            };
            st.saveload_auto_mode = false;
            st.selected_slot = None;
        }
        ToggleAuto => {
            st.saveload_auto_mode = !st.saveload_auto_mode;
            st.selected_slot = None;
        }
        Select(Digit(idx)) => st.selected_slot = Some(base(st) + idx),
        Commit => {
            let slot = st.selected_slot.ok_or("no slot selected")?;
            if st.saveload_save_mode {
                if slot >= 100 {
                    return Err("cannot modify autosave slot".into());
                }
                if !can_save(p, st) || st.saveload_auto_mode {
                    return Err("cannot save to this slot".into());
                }
                let has_existing = data.load_slot(profile, slot)?.is_some();
                st.modal = ModalState::SaveNoteInput { slot, has_existing };
            } else {
                let mut save = data.load_slot(profile, slot)?.ok_or("empty slot")?;
                script_rt::preserve_media_watermark(&mut save.progress, p.media_request_id)?;
                *p = save.progress;
                *st = KaitouState::from_value(&p.title_state)?;
                super::state::TitleGlobal::merge_into(
                    &profile.global.title_global,
                    &mut st.campaign,
                )?;
                restore_bindings(st, profile)?;
                st.restore_nav(match &p.boundary {
                    Boundary::Custom(name) if name == "OfficeWnd" => Screen::OfficeWnd,
                    _ => Screen::MessageWnd,
                });
                audio.push(
                    p.vm.bgm
                        .map_or_else(|| sound("stop-bgm", ""), |id| sound("bgm", id)),
                );
                st.feedback = format!("loaded:{slot}");
            }
        }
        Delete => {
            let slot = st.selected_slot.ok_or("no slot selected")?;
            if slot >= 100 || st.saveload_auto_mode {
                return Err("cannot modify autosave slot".into());
            }
            profile.delete(slot)?;
            st.feedback = format!("deleted:{slot}");
        }

        Cancel => st.modal = ModalState::None,
        Confirm => {
            let ModalState::SaveNoteInput { slot, .. } = st.modal else {
                return Err("no save note input".into());
            };
            if !can_save(p, st) || slot >= 100 {
                return Err("cannot save to this slot".into());
            }
            let existing = data.load_slot(profile, slot)?;
            let note = match value.as_str() {
                Some(text) if !text.is_empty() || !policy.notes_hidden() => text.to_owned(),
                _ => existing.map(|s| s.note).unwrap_or_default(),
            };
            st.modal = ModalState::None;
            st.feedback = format!("saved:{slot}");
            let mut saved_st = st.clone();
            saved_st.restore_nav(match &p.boundary {
                Boundary::Custom(name) if name == "OfficeWnd" => Screen::OfficeWnd,
                _ => Screen::MessageWnd,
            });
            let mut saved_progress = p.clone();
            saved_progress.set_runtime(saved_st);
            profile.save(slot, note, &saved_progress)?;
            let mut settings: TitleSettings = extension(&profile.settings.title_settings)?;
            settings.last_manual_slot = Some(slot);
            profile.settings.title_settings = serde_json::to_value(settings)?;
            profile.settings_changed()?;
            profile.flush()?;
        }
    }
    Ok(audio)
}

struct SlotPreview {
    sequence: i32,
    season: i32,
    points: i32,
    week: usize,
    panel: BTreeMap<String, Value>,
}

fn slot_panel(data: &Data, c: &super::campaign::CampaignState) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    flow_office::panel_values(c, &mut values);
    values.insert("season_num_str".into(), format!("{:2}", c.season).into());
    if !c.ranking_published {
        values.insert("rank_str".into(), " 0".into());
    }
    let date = data.tables.weeks.get(c.week);
    for (key, n) in [
        ("year", date.map_or(0, |d| d.year % 100)),
        ("month", date.map_or(0, |d| d.month)),
        ("week", date.map_or(0, |d| d.week_of_month)),
    ] {
        values.insert(key.into(), format!("{n:2}").into());
    }
    values
}

fn slot_summary(data: &Data, profile: &Profile, slot: u8) -> SlotStatus<Arc<SlotPreview>> {
    profile.slot_summary_with(slot, |p| {
        let state = data.validate_slot(p).ok()?;
        let c = &state.campaign;
        Some(Arc::new(SlotPreview {
            sequence: p
                .vm
                .vars
                .scenario
                .get(&((2 << 16) | 3))
                .copied()
                .unwrap_or_default(),
            season: c.season,
            points: c.season_points,
            week: c.week,
            panel: slot_panel(data, c),
        }))
    })
}

// Older manual saves used the internal route as the default note.
fn manual_note(save: &SlotSummary<Arc<SlotPreview>>) -> &str {
    if save.note == save.route {
        ""
    } else {
        &save.note
    }
}

pub(super) struct ViewOptions {
    pub zh: bool,
    pub last_manual: Option<u8>,
    pub hide_notes: bool,
    pub can_save: bool,
}

pub(super) fn populate_projection(
    data: &Data,
    st: &KaitouState,
    profile: &Profile,
    options: ViewOptions,
    proj: &mut TitleProjection,
) -> u8 {
    use SaveLoadAction::*;
    let ViewOptions {
        zh,
        last_manual,
        hide_notes,
        can_save,
    } = options;
    let TitleProjection {
        values,
        variants,
        lists,
        available_actions: avail,
        modal,
        ..
    } = proj;
    if let ModalState::SaveNoteInput { slot, has_existing } = &st.modal {
        variants.insert("modal_kind".into(), "text_input".into());
        let (prompt, note) = if hide_notes {
            (
                if zh {
                    "请输入存档备注（留空保持原备注）"
                } else {
                    "コメント入力（空欄で維持）"
                },
                String::new(),
            )
        } else {
            let default = if *has_existing {
                match slot_summary(data, profile, *slot) {
                    SlotStatus::Occupied(s) => Some(manual_note(&s).to_owned()),
                    _ => None,
                }
            } else {
                None
            };
            (
                if zh {
                    "请输入存档备注"
                } else {
                    "セーブコメントを入力"
                },
                default.unwrap_or_default(),
            )
        };
        values.insert("popup_message".into(), prompt.into());
        values.insert("popup_input_default".into(), note.into());
        avail.insert(Confirm.to_target());
        avail.insert(Cancel.to_target());
    }

    if st.screen != Screen::SaveLoadWnd {
        return 0;
    }
    let mut cursor_row = 0;
    if modal.is_none() {
        avail.extend([Back, ToggleAuto, Up, Down, Left, Right, Prev, Next].map(|a| a.to_target()));
        avail.extend((0..10).map(|i| Page(Digit(i)).to_target()));
    }
    variants.insert(
        "saveload_mode".into(),
        if st.saveload_save_mode {
            "save".into()
        } else {
            "load".into()
        },
    );
    let base = base(st);
    values.insert("cursor_page".into(), base.into());
    let mut rows = Vec::new();
    let mut selected = None;
    let (slot_label, auto_label, route_label, no_data, corrupt, season_label) = if zh {
        ("存档", "自动", "正篇", "暂无数据", "数据损坏", "赛季")
    } else {
        (
            "セーブ",
            "自動",
            "本編",
            "データなし",
            "破損データ",
            "シーズン",
        )
    };
    let mut newest = None;
    let mut preview = format!("{}  {no_data}", if zh { "当前" } else { "現在" });
    for i in 0..10u8 {
        let slot = base + i;
        let name = if slot >= 100 {
            format!("{auto_label} {:02}", slot - 100)
        } else {
            format!("{slot_label} {slot:02}")
        };
        let result = slot_summary(data, profile, slot);
        let manual = st.saveload_save_mode && !st.saveload_auto_mode;
        let (label, enabled) = match &result {
            SlotStatus::Occupied(save) => {
                let sequence = save.details.sequence;
                let priority = (last_manual == Some(slot), sequence);
                if newest.is_none_or(|n| priority > n) {
                    newest = Some(priority);
                    cursor_row = i;
                }
                let label = if hide_notes {
                    format!("{name} [{}]", if zh { "已隐藏" } else { "非表示" })
                } else if slot >= 100 || manual_note(save).is_empty() {
                    format!("{name} ({route_label})")
                } else {
                    format!("{name}: {}", save.note)
                };
                (label, true)
            }
            SlotStatus::Empty => (format!("{name} - {no_data}"), manual),
            SlotStatus::Corrupt => (format!("{name} [{corrupt}]"), false),
        };
        let mut row = ListItem::new(format!("slot_{slot}"), "slot", &label);
        row.enabled = enabled;
        row.selected = st.selected_slot == Some(slot);
        if modal.is_none() && !matches!(result, SlotStatus::Corrupt) {
            avail.insert(select_target(i));
            if row.selected {
                let occupied = matches!(result, SlotStatus::Occupied(_));
                if (manual && can_save) || (!st.saveload_save_mode && occupied) {
                    avail.insert(Commit.to_target());
                }
                if !st.saveload_auto_mode && occupied {
                    avail.insert(Delete.to_target());
                }
            }
        }
        if row.selected
            && let SlotStatus::Occupied(save) = result
        {
            preview = if !hide_notes && slot < 100 && !manual_note(&save).is_empty() {
                format!("{name}: {route_label} — {}", save.note)
            } else {
                label.clone()
            };
            if let Some(time) = save
                .saved_at
                .and_then(|s| jiff::Timestamp::from_second(s).ok())
            {
                let local = time.to_zoned(jiff::tz::TimeZone::system());
                preview = format!("{}  {preview}", local.strftime("%Y-%m-%d %H:%M"));
            }
            selected = Some(save.details);
        }
        rows.push(row);
        values.insert(format!("slot_label_{i}"), label.into());
    }
    lists.insert("slots".into(), rows);
    let saved = selected.as_ref();
    let current = st.saveload_save_mode && !st.saveload_auto_mode;
    values.insert("filled_slot".into(), saved.is_some().into());
    values.insert(
        "deletable_slot".into(),
        (saved.is_some() && !st.saveload_auto_mode).into(),
    );
    variants.insert(
        "campaign_details".into(),
        if current || saved.is_some() {
            "on"
        } else {
            "off"
        }
        .into(),
    );
    let last_auto = 100 + (profile.global.next_auto % 10 + 9) % 10;
    let summary = match slot_summary(data, profile, last_auto) {
        SlotStatus::Occupied(auto) => {
            let c = &auto.details;
            let date = data
                .tables
                .weeks
                .get(c.week)
                .map(|d| format!("{} / {} / {}", d.year, d.month, d.week_of_month))
                .unwrap_or_default();
            format!(
                "{auto_label} {:02}\n\n{season_label} {}\n\n{} P\n\n{}",
                last_auto - 100,
                c.season,
                c.points,
                date
            )
        }
        SlotStatus::Empty => no_data.into(),
        SlotStatus::Corrupt => format!("[{corrupt}]"),
    };
    values.insert("auto_summary".into(), summary.into());
    if current && saved.is_none() {
        preview = if zh { "当前" } else { "現在" }.into();
    }
    if current {
        values.extend(slot_panel(data, &st.campaign));
    } else if let Some(saved) = saved {
        values.extend(saved.panel.clone());
    }
    values.insert("selected_slot_info".into(), preview.into());

    cursor_row
}

#[cfg(test)]
mod tests {
    use super::*;
    use aoi_core::session::SemanticAction;
    use aoi_runtime_crux::Session;
    use serde_json::json;

    #[test]
    fn targets_are_canonical_and_bounded() {
        for target in [
            "open:save",
            "open:load",
            "nav:up",
            "nav:down",
            "nav:left",
            "nav:right",
            "nav:l",
            "nav:r",
            "saveload:toggle_auto",
            "back",
            "modal:cancel",
            "modal:confirm",
            "slot:commit",
            "slot:delete",
        ] {
            assert_eq!(SaveLoadAction::parse(target).unwrap().to_target(), target);
        }
        for i in 0..10 {
            for target in [format!("page:{i}"), format!("slot:select:{i}")] {
                assert_eq!(SaveLoadAction::parse(&target).unwrap().to_target(), target);
            }
        }
        for bad in [
            "page:",
            "page:10",
            "page:-1",
            "page:01",
            "slot:select:10",
            "slot:select:+1",
            "slot:select:1:2",
            "slot:delete:1",
            "modal:accept",
            "unknown",
        ] {
            assert_eq!(SaveLoadAction::parse(bad), None);
        }
    }

    fn event(game: &mut Session, target: &str, accepted: bool) -> Value {
        let before = json!(game.observe());
        let action: SemanticAction = serde_json::from_value(
            json!({"target":target,"expected_rev":before["screen_rev"],"value":""}),
        )
        .unwrap();
        let step = game.dispatch(action);
        assert_eq!(
            step.diag.accepted, accepted,
            "{target}: {}",
            step.diag.reason
        );
        let wire = json!(step.view);
        assert_eq!(wire, json!(game.observe()));
        if !accepted {
            assert_eq!(wire, before);
        }
        assert!(!wire.to_string().contains("private memo"));
        wire
    }

    #[test]
    fn cold_v2_window_and_failed_note_commit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let state = KaitouState {
            screen: Screen::OfficeWnd,
            ..Default::default()
        };
        let p = Progress {
            checkpoint: Some("OfficeWnd".into()),
            boundary: Boundary::Custom("OfficeWnd".into()),
            title_state: state.to_value()?,
            ..Default::default()
        };
        profile.save(1, "private memo".into(), &p)?;
        std::fs::write(dir.path().join("slot_02.json"), b"{")?;
        let open = || {
            Session::new(
                Box::new(Data::default()),
                Profile::open(dir.path())?,
                StreamerPolicy {
                    active: true,
                    ..Default::default()
                },
                Default::default(),
            )
        };
        let mut game = open()?;
        event(&mut game, "logo:skip", true);
        let load = event(&mut game, "open:load", true);
        assert_eq!(load["variants"]["saveload_mode"], "load");
        assert_eq!(load["lists"]["slots"][2]["enabled"], false);
        for bad in [
            "slot:select:2",
            "slot:select:10",
            "slot:commit",
            "page:10",
            "modal:confirm",
        ] {
            event(&mut game, bad, false);
        }
        for (target, base) in [
            ("nav:l", 90),
            ("nav:r", 0),
            ("nav:right", 10),
            ("nav:left", 0),
            ("saveload:toggle_auto", 100),
            ("page:0", 0),
        ] {
            assert_eq!(
                event(&mut game, target, true)["values"]["cursor_page"],
                base
            );
        }
        for (target, row) in [("nav:up", 9), ("nav:down", 0), ("slot:select:1", 1)] {
            assert_eq!(
                event(&mut game, target, true)["lists"]["slots"][row]["selected"],
                true
            );
        }
        let office = event(&mut game, "slot:commit", true);
        assert_eq!(office["screen_id"], "OfficeWnd");
        assert_eq!(
            event(&mut game, "office:save", true)["variants"]["saveload_mode"],
            "save"
        );
        event(&mut game, "slot:select:1", true);
        let modal = event(&mut game, "slot:commit", true);
        assert_eq!(modal["modal"], "text_input");
        assert_eq!(modal["values"]["popup_input_default"], "");
        event(&mut game, "back", false);
        assert!(event(&mut game, "modal:cancel", true)["modal"].is_null());
        event(&mut game, "slot:commit", true);
        let blocked = dir.path().join("settings.toml");
        std::fs::create_dir(&blocked)?;
        event(&mut game, "modal:confirm", false);
        assert_eq!(json!(profile.load(1)?.unwrap().progress), json!(p));
        std::fs::remove_dir(blocked)?;
        assert_eq!(
            event(&mut game, "modal:confirm", true)["feedback"],
            "saved:1"
        );
        drop(game);
        let saved = profile.load(1)?.unwrap();
        assert_eq!(saved.note, "private memo");
        assert!(saved.progress.runtime::<KaitouState>().is_none());
        assert_eq!(saved.progress.title_state["screen"], "OfficeWnd");
        assert!(saved.progress.title_state.get("transient").is_none());
        let mut cold = open()?;
        for target in ["logo:skip", "open:load", "slot:select:1"] {
            event(&mut cold, target, true);
        }
        assert_eq!(
            event(&mut cold, "slot:commit", true)["screen_id"],
            "OfficeWnd"
        );
        for target in ["office:load", "slot:select:1", "slot:delete", "back"] {
            event(&mut cold, target, true);
        }
        assert!(profile.load(1)?.is_none());
        Ok(())
    }
}
