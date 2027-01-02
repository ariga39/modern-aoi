use super::{
    Data,
    blueprints::option_buttons,
    flow_extra, flow_office, flow_raid, flow_saveload, script_flow,
    state::{KaitouState, ModalState, Screen, ScriptOwner, TitleGlobal, TitleSettings, extension},
};
use aoi_core::{
    adapter::Result,
    blueprint::MediaId,
    profile::{Profile, Progress},
    session::{AudioCmd, ListItem, SemanticAction, TitleProjection},
    streamer::StreamerPolicy,
    text::Translations,
    vm::runtime::Boundary,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

flow_office::action_targets!(KeyAction {
    Back => "keyconfig:back",
    Reset => "keyconfig:reset",
    Apply => "keyconfig:apply",
} {
    Tab(usize) => "keyconfig:tab",
    Binding(usize) => "keyconfig:binding",
    Rebind(usize) => "keyconfig:rebind",
});

const LOG_ROWS: usize = 672 / 76;

pub(super) fn cycle(current: Option<usize>, len: usize, forward: bool) -> usize {
    match (current, forward) {
        (Some(i), true) => (i + 1) % len,
        (Some(i), false) => (i + len - 1) % len,
        (None, true) => 0,
        (None, false) => len - 1,
    }
}

use flow_extra::ExtraAction;
use flow_office::OfficeAction;
use flow_raid::RaidAction;
use flow_saveload::SaveLoadAction;

pub(super) fn building_id(item: Option<&str>) -> Result<i32> {
    item.and_then(|s| s.strip_prefix("bld_"))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| "missing building id".into())
}

enum Route<'a> {
    MapBack,
    Office(OfficeAction),
    Raid(RaidAction),
    Extra(ExtraAction),
    Save(SaveLoadAction),
    Scroll { up: bool, page: bool },
    Shell(&'a str),
}

fn nav_alias(screen: &Screen, key: &str) -> Option<Route<'static>> {
    use Route::{Extra, Office};
    use Screen::*;
    Some(match (screen, key) {
        (OfficeWnd | OfficeGatherMap, "nav:up") => Office(OfficeAction::Up),
        (OfficeWnd | OfficeGatherMap, "nav:down") => Office(OfficeAction::Down),
        (OfficeWnd | OfficeGatherMap, "nav:l") => Office(OfficeAction::TabGather),
        (OfficeWnd | OfficeGatherMap, "nav:r") => Office(OfficeAction::TabRaid),
        (ExtraSound, "nav:left" | "nav:up" | "nav:l") => Extra(ExtraAction::PreviousTrack),
        (ExtraSound, "nav:right" | "nav:down" | "nav:r") => Extra(ExtraAction::NextTrack),
        (ExtraCg | ExtraEvnt, "nav:left" | "nav:l") => Extra(ExtraAction::Prev),
        (ExtraCg | ExtraEvnt, "nav:right" | "nav:r") => Extra(ExtraAction::Next),
        (CardCtrl | TreasureList | ComboList | RankingWnd, "nav:left" | "nav:l") => {
            Office(OfficeAction::ListPrev)
        }
        (CardCtrl | TreasureList | ComboList | RankingWnd, "nav:right" | "nav:r") => {
            Office(OfficeAction::ListNext)
        }
        _ => return None,
    })
}

fn route<'a>(st: &KaitouState, target: &'a str) -> Result<Route<'a>> {
    use Route::*;
    use Screen::*;
    if matches!(target, "tick" | "ui:fullscreen") {
        return Ok(Shell(target));
    }
    match st.modal {
        ModalState::None => {}
        _ if !matches!(target, "modal:confirm" | "modal:cancel") => {
            return Err("modal active".into());
        }
        ModalState::Confirm { .. } => return Ok(Shell(target)),
        ModalState::SaveNoteInput { .. } => {
            return Ok(Save(
                SaveLoadAction::parse(target).ok_or("invalid note action")?,
            ));
        }
    }
    if st.screen == SaveLoadWnd || matches!(target, "open:save" | "open:load") {
        return Ok(Save(
            SaveLoadAction::parse(target).ok_or("invalid save action")?,
        ));
    }
    if st.screen == BackLogWnd
        && matches!(
            target,
            "backlog:up" | "backlog:down" | "nav:up" | "nav:down" | "nav:l" | "nav:r"
        )
    {
        return Ok(Scroll {
            up: matches!(target, "backlog:up" | "nav:up" | "nav:l"),
            page: matches!(target, "nav:l" | "nav:r"),
        });
    }
    let idle = st.script_owner == ScriptOwner::None;
    if target.starts_with("nav:") {
        if !idle && matches!(st.screen, OfficeWnd | OfficeGatherMap) {
            return Err("office event active".into());
        }
        if let Some(alias) = nav_alias(&st.screen, target) {
            return Ok(alias);
        }
        return match st.screen {
            OfficeWnd | OfficeGatherMap | OfficeMapView => Ok(Office(
                OfficeAction::parse(target).ok_or("invalid office navigation")?,
            )),
            InfiltrationWnd if idle => Ok(Raid(
                RaidAction::parse(target).ok_or("invalid raid navigation")?,
            )),
            _ => Err("invalid navigation".into()),
        };
    }
    if st.screen == OfficeMapView && target == "back" {
        return Ok(MapBack);
    }
    if target.starts_with("raid:") {
        let action = RaidAction::parse(target).ok_or("invalid raid action")?;
        let screen = match action {
            RaidAction::Launch => OfficeMapView,
            RaidAction::Finish | RaidAction::Prev | RaidAction::Next => BuildResult,
            _ => InfiltrationWnd,
        };
        if st.screen != screen || !idle {
            return Err("invalid raid context".into());
        }
        return Ok(Raid(action));
    }
    if target == "open:extra" || target.starts_with("extra:") {
        return Ok(Extra(
            ExtraAction::parse(target).ok_or("invalid extra action")?,
        ));
    }
    Ok(match OfficeAction::parse(target) {
        Some(OfficeAction::Save) => Save(SaveLoadAction::OpenSave),
        Some(OfficeAction::Load) => Save(SaveLoadAction::OpenLoad),
        Some(OfficeAction::Title) => Shell("open:title"),
        Some(OfficeAction::Option) => Shell("open:option"),
        Some(
            OfficeAction::Gather
            | OfficeAction::TabGather
            | OfficeAction::TabRaid
            | OfficeAction::Prepara
            | OfficeAction::Ranking,
        ) if !idle || !matches!(st.screen, OfficeWnd | OfficeGatherMap) => {
            return Err("invalid office context".into());
        }
        Some(action) => Office(action),
        None => Shell(target),
    })
}

pub(crate) const AUTO_SPEED: [u8; 5] = [10, 20, 30, 45, 65];

#[cfg(test)]
fn save_allowed(p: &Progress) -> bool {
    KaitouState::from_progress(p).is_ok_and(|st| can_save(p, &st))
}

pub(crate) fn can_save(p: &Progress, st: &KaitouState) -> bool {
    p.route != "prologue"
        && p.route != "extra_replay"
        && matches!(
            st.script_owner,
            ScriptOwner::None | ScriptOwner::CampaignWeek | ScriptOwner::WeeklyEvent(_)
        )
        && match (&p.boundary, p.checkpoint.as_deref()) {
            (Boundary::Line(_), None) => true,
            (Boundary::Custom(name), Some("OfficeWnd")) => name == "OfficeWnd",
            _ => false,
        }
}

pub use script_flow::advance_campaign_week;

pub fn validate_state(v: &Value) -> Result<()> {
    validated_state(v).map(|_| ())
}

pub(super) fn validated_state(v: &Value) -> Result<KaitouState> {
    let st = KaitouState::from_value(v)?;
    validate_runtime(&st)?;
    Ok(st)
}

pub(super) fn validate_runtime(st: &KaitouState) -> Result<()> {
    if (st.script_owner == ScriptOwner::ExtraReplay) != st.replay_backup.is_some() {
        return Err("invalid replay continuation".into());
    }
    Ok(())
}

pub(super) fn restore_bindings(st: &mut KaitouState, profile: &Profile) -> Result<()> {
    if let Some(keys) = &profile.settings.key_bindings {
        st.ui.bindings = serde_json::from_value(keys.clone())?;
        st.ui.applied_key_tab = profile.settings.key_tab.min(2);
    }
    Ok(())
}
fn cursor_target(
    st: &KaitouState,
    p: &Progress,
    profile: &Profile,
    proj: &TitleProjection,
    slot_row: u8,
    last_manual: Option<u8>,
) -> Option<String> {
    let enabled = |target: &str| proj.available_actions.contains(target);
    let target = match st.modal {
        ModalState::Confirm { .. } => "modal:confirm".into(),
        ModalState::SaveNoteInput { .. } => return None,
        ModalState::None if st.office.detail.is_some() => return None,
        ModalState::None => match st.screen {
            Screen::Title if last_manual.is_some() => "open:load".into(),
            Screen::Title => "route:new_game".into(),
            Screen::OfficeWnd => "office:tab_gather".into(),
            Screen::OfficeGatherMap => {
                let preferred = p.vm.vars.scenario.get(&((2 << 16) | 155));
                let building = st
                    .campaign
                    .buildings
                    .iter()
                    .filter(|b| b.is_open())
                    .min_by_key(|b| Some(&b.id) != preferred)?;
                format!("office:select:{}", building.id)
            }
            Screen::OfficeMapView if st.office.view_only => "back".into(),
            Screen::OfficeMapView if !st.office.browse => "map:confirm".into(),
            Screen::PreparaWnd => std::iter::once(st.prepara_selected)
                .chain(0..9)
                .map(|i| format!("prepara:pick:{i}"))
                .find(|t| enabled(t))?,
            Screen::RankingWnd => "ranking:close".into(),
            Screen::KeyConfig => "keyconfig:back".into(),
            Screen::OptionWnd if st.nav_stack.last() == Some(&Screen::Title) => "open:title".into(),
            Screen::OptionWnd => "back".into(),
            Screen::SaveLoadWnd => flow_saveload::select_target(slot_row),
            Screen::ExtraMain => [
                "cg",
                "evnt_a",
                "sound",
                "evnt_b",
                "combos",
                "treasures",
                "hint",
            ]
            .iter()
            .enumerate()
            .find_map(|(i, name)| {
                let flag = (68 << 16) | (20 + i as u32);
                (profile.global.vars.get(&flag).copied().unwrap_or_default() != 0)
                    .then(|| format!("extra:{name}"))
            })?,
            Screen::ExtraSound => format!("extra:bgm:{}", st.sound_track),
            Screen::ExtraCg if st.active_cg.is_none() && proj.lists["cg_page"].first()?.enabled => {
                "extra:cg_view".into()
            }
            Screen::ExtraEvnt if proj.lists["event_page"].first()?.enabled => {
                "extra:evnt_play".into()
            }
            _ => return None,
        },
    };
    enabled(&target).then_some(target)
}

pub fn project_session(
    data: &Data,
    p: &Progress,
    profile: &Profile,
    policy: &StreamerPolicy,
    translations: &Translations,
) -> TitleProjection {
    let cold;
    let st = if let Some(state) = p.runtime::<KaitouState>() {
        state
    } else {
        cold = KaitouState::from_progress(p).unwrap_or_default();
        &cold
    };
    let save_allowed = can_save(p, st);
    let mut values: BTreeMap<String, Value> = BTreeMap::new();
    values.insert(
        "wait_active".into(),
        matches!(p.boundary, Boundary::Wait(_)).into(),
    );
    values.insert(
        "movie_active".into(),
        matches!(p.boundary, Boundary::Movie(_)).into(),
    );
    if matches!(p.boundary, Boundary::Movie(_)) {
        values.insert("media_request_id".into(), p.media_request_id.into());
    }
    values.insert(
        "movie_file".into(),
        match &p.boundary {
            Boundary::Movie(file) => file.as_str(),
            _ => "",
        }
        .into(),
    );
    let settings = &profile.settings;
    let options: TitleSettings = extension(&settings.title_settings).unwrap_or_default();
    for (key, value) in [
        (
            "text_speed_cps",
            [0., 90., 45., 22., 10.][settings.text_speed.min(4) as usize],
        ),
        (
            "window_alpha_opacity",
            [0.35, 0.50, 0.625, 0.80, 1.][options.window_alpha.min(4) as usize],
        ),
        (
            "cursor_hide_secs",
            [3., 5., 10., 20., 0.][options.cursor_hide.min(4) as usize],
        ),
        (
            "inactive_audio_db",
            [0., -12., -80.][options.inactive_audio.min(2) as usize],
        ),
    ] {
        values.insert(key.into(), value.into());
    }
    for (key, enabled) in [
        ("click_all", options.click_all),
        ("auto_voice_wait", options.auto_voice_wait),
        ("right_click_hide", options.right_click_hide),
        ("page_voice_keep", options.page_voice_keep),
        ("skip_all", settings.skip_all),
        ("was_read", p.was_read),
        ("effect_on", options.effect_on),
        ("frame_keep", options.frame_keep),
        ("act_fast", options.act_fast),
    ] {
        values.insert(key.into(), enabled.into());
    }
    values.insert("game_speed".into(), options.game_speed.into());
    let mut lists: BTreeMap<String, Vec<ListItem>> = BTreeMap::new();
    let mut variants: BTreeMap<String, String> = BTreeMap::new();
    let mut tracks: BTreeMap<String, MediaId> = BTreeMap::new();
    let mut avail: BTreeSet<String> = BTreeSet::new();

    let zh = !translations.is_empty();
    let modal = match &st.modal {
        ModalState::None => {
            variants.insert("modal_kind".into(), "none".into());
            None
        }
        ModalState::Confirm { message, action } => {
            let prompt = match (action.as_str(), zh) {
                ("confirm:title", true) => "确定返回标题画面吗？".into(),
                ("confirm:title", false) => "タイトルに戻りますか？".into(),
                ("confirm:quit", true) => "确定退出游戏吗？".into(),
                ("confirm:quit", false) => "ゲームを終了しますか？".into(),
                ("confirm:nop", true) => "操作说明：左键/空格推进，右键/Esc 返回或打开设置，F9 切换直播模式，F11 全屏。".into(),
                ("confirm:nop", false) => "操作説明：左クリック/スペースで進む、右クリック/Escで戻るか設定を開く、F9で配信モード切替、F11で全画面。".into(),
                (a, _) if a.starts_with("confirm:prepara:") => {
                    let name = translations.label("prepara.obj", message);
                    if zh { format!("确定执行「{name}」吗？") } else { format!("「{name}」でよろしいですか？") }
                }
                _ => message.clone(),
            };
            variants.insert("modal_kind".into(), "confirm".into());
            values.insert("popup_message".into(), prompt.into());
            avail.insert("modal:confirm".into());
            avail.insert("modal:cancel".into());
            Some("confirm".into())
        }
        ModalState::SaveNoteInput { .. } => Some("text_input".into()),
    };

    let in_game = st.nav_stack.last() != Some(&Screen::Title);
    let extra_unlocked = profile.global.unlocked.contains("extra");
    if modal.is_none() {
        avail.insert("tick".into());
        avail.insert("ui:fullscreen".into());
        match st.screen {
            Screen::Logo => {
                avail.insert("logo:skip".into());
            }
            Screen::Title => {
                avail.extend(
                    (0..7)
                        .filter(|&i| i != 4 || extra_unlocked)
                        .map(|i| format!("title:hover:{i}")),
                );
                if extra_unlocked {
                    avail.insert("open:extra".into());
                }
                for a in [
                    "route:prologue",
                    "route:new_game",
                    "open:load",
                    "open:option",
                    "open:manual",
                    "open:logo",
                    "quit",
                ] {
                    avail.insert(a.into());
                }
            }
            Screen::MessageWnd => {
                if matches!(p.boundary, Boundary::Movie(_)) {
                    avail.extend(
                        ["movie:complete", "movie:skip", "advance", "back"].map(String::from),
                    );
                } else {
                    for a in [
                        "ui:hide_box",
                        "ui:auto",
                        "ui:skip",
                        "open:backlog",
                        "ui:repeat_voice",
                        "open:option",
                        "open:load",
                    ] {
                        avail.insert(a.into());
                    }
                    if save_allowed {
                        avail.insert("open:save".into());
                    }
                    if matches!(p.boundary, Boundary::Choices(_) | Boundary::PopSel { .. }) {
                        avail.insert("choose".into());
                    } else {
                        avail.insert("advance".into());
                    }
                }
            }
            Screen::BackLogWnd => {
                if st.transient.backlog_scroll < p.history.len().saturating_sub(LOG_ROWS) {
                    avail.extend(["backlog:up", "nav:up", "nav:l"].map(String::from));
                }
                if st.transient.backlog_scroll > 0 {
                    avail.extend(["backlog:down", "nav:down", "nav:r"].map(String::from));
                }
                for a in ["back", "ui:auto", "ui:skip"] {
                    avail.insert(a.into());
                }
            }
            Screen::OptionWnd => {
                if in_game {
                    avail.insert("opt:tab_other".into());
                }
                avail.extend(option_buttons().map(|(_, _, target)| target.to_owned()));
                for a in [
                    "back",
                    "open:title",
                    "quit",
                    "open:manual",
                    "opt:tab_sys",
                    "opt:tab_key",
                    "option:keyconfig",
                ] {
                    avail.insert(a.into());
                }
                if save_allowed {
                    avail.insert("open:save".into());
                }
            }
            Screen::KeyConfig => {
                avail.insert("back".into());
                avail.extend(
                    [KeyAction::Back, KeyAction::Reset, KeyAction::Apply].map(|a| a.to_target()),
                );
                avail.extend(["opt:automouse:on", "opt:automouse:off"].map(String::from));
                avail.extend((0..3).map(|i| KeyAction::Tab(i).to_target()));
                for i in 0..10 {
                    avail.insert(KeyAction::Binding(i).to_target());
                    avail.insert(KeyAction::Rebind(i).to_target());
                }
            }
            _ => {}
        }
    }

    if matches!(
        st.screen,
        Screen::MessageWnd | Screen::BackLogWnd | Screen::CalendarTransition
    ) {
        if !p.vm.stage.bg.is_empty() {
            tracks.insert(
                "bg".into(),
                MediaId {
                    archive: if data
                        .assets
                        .contains(&("build".into(), p.vm.stage.bg.to_ascii_lowercase()))
                    {
                        "build"
                    } else {
                        "ev"
                    }
                    .into(),
                    entry: p.vm.stage.bg.to_ascii_lowercase(),
                },
            );
        } else if st.screen == Screen::CalendarTransition {
            tracks.insert(
                "bg".into(),
                MediaId {
                    archive: "ev".into(),
                    entry: "bg014a0.agf".into(),
                },
            );
        }
        if st.screen != Screen::CalendarTransition {
            const SLOT_X: [i32; 9] = [38, 188, 339, 490, 640, 790, 941, 1091, 1242];
            const X_FINE: [i32; 9] = [0, 0, -112, -74, -37, 0, 37, 74, 112];
            const Y_SHIFT: [i32; 8] = [0, 252, 173, 83, 0, -83, -173, -252];
            let mut portraits: Vec<_> =
                p.vm.stage
                    .portraits
                    .iter()
                    .filter(|(_, portrait)| !portrait.file.is_empty())
                    .collect();
            portraits.sort_unstable_by_key(|&(&slot, portrait)| (portrait.z, slot));
            for (idx, (_, portrait)) in portraits.into_iter().enumerate() {
                let lower = portrait.file.to_ascii_lowercase();
                let (ox, oy, fw, fh) = data
                    .portrait_meta
                    .get(&lower)
                    .copied()
                    .unwrap_or((0, 0, 520, 720));
                let pos = portrait.pos;
                let d0 = pos.rem_euclid(10).min(8) as usize;
                let d1 = (pos / 10).rem_euclid(10).min(8) as usize;
                let d2 = (pos / 100).rem_euclid(10).min(7) as usize;
                let x = SLOT_X[d0] + X_FINE[d1] - if ox != 0 { ox } else { fw / 2 };
                let y = 720 + Y_SHIFT[d2] - if oy != 0 { oy } else { fh };
                values.insert(format!("track_pos:portrait_{idx}"), json!([x, y]));
                tracks.insert(
                    format!("portrait_{idx}"),
                    MediaId {
                        archive: "std".into(),
                        entry: lower,
                    },
                );
            }
        }
    }
    match st.screen {
        Screen::Title => {
            values.insert("extra_unlocked".into(), extra_unlocked.into());
            let mut tiles = Vec::new();
            if let Some(btn) = st.ui.title_hover {
                let global: TitleGlobal =
                    extension(&profile.global.title_global).unwrap_or_default();
                let board = global.title_tiles();
                for i in 0..143 {
                    let mut tile = ListItem::new(format!("tile_{i}"), i.to_string(), "");
                    tile.enabled = match board {
                        Some(tiles) => tiles[i],
                        None => (i % 13 + 2 * (i / 13) + usize::from(btn)) % 7 < 3,
                    };
                    tiles.push(tile);
                }
            }
            lists.insert("title_tiles".into(), tiles);
        }
        Screen::Logo => {
            values.insert("logo_frame".into(), (st.logo_ticks / 3).min(23).into());
        }
        Screen::KeyConfig => {
            values.insert("opt:automouse:on".into(), options.auto_mouse.into());
            values.insert("opt:automouse:off".into(), (!options.auto_mouse).into());
            values.insert("keyconfig_listening".into(), json!(st.ui.key_row));
            for i in 0..3 {
                values.insert(
                    format!("keyconfig:tab:{i}"),
                    (i != 0 && st.ui.key_tab == i).into(),
                );
            }
            for (i, key) in st.ui.draft[st.ui.key_tab.min(2)].iter().enumerate() {
                const DEFAULT_KEYS: [&str; 10] = [
                    "Num<8>", "Num<2>", "Num<4>", "Num<6>", "Num<7>", "Num<9>", "Num<.>", "Num<0>",
                    "Num<1>", "Num<3>",
                ];
                let label = key.as_deref().unwrap_or(DEFAULT_KEYS[i]);
                values.insert(
                    format!("binding_{i}"),
                    if st.ui.key_row == Some(i) {
                        format!("> {label}")
                    } else {
                        label.into()
                    }
                    .into(),
                );
            }
        }
        Screen::MessageWnd => {
            values.insert("has_speaker".into(), false.into());
            values.insert("read_lamp_frame".into(), i32::from(p.was_read).into());
            values.insert("auto_mode".into(), st.auto_mode.into());
            values.insert("skip_mode".into(), st.skip_mode.into());
            values.insert("text_speed".into(), profile.settings.text_speed.into());
            variants.insert(
                "show_message_box".into(),
                if st.hide_box { "off" } else { "on" }.into(),
            );
            if let Boundary::Line(line) = &p.boundary {
                let raw_speaker = translations.label(&line.path, &line.speaker);
                let filtered_text = if policy.active {
                    "[Hidden]".to_string()
                } else {
                    line.render(translations)
                };
                values.insert(
                    "speaker".into(),
                    if raw_speaker.is_empty() {
                        "".into()
                    } else {
                        policy.filter(&line.id(), raw_speaker).into()
                    },
                );
                values.insert("has_speaker".into(), (!raw_speaker.is_empty()).into());
                values.insert("dialogue".into(), filtered_text.into());
                values.insert("line_id".into(), line.id().into());
                if let Some(kao) = data.face(&line.speaker, &p.vm.stage.portraits) {
                    tracks.insert(
                        "face".into(),
                        MediaId {
                            archive: "kao".into(),
                            entry: kao,
                        },
                    );
                }
            } else {
                values.insert("speaker".into(), "".into());
                let text = if let Boundary::Popup { text, id } = &p.boundary {
                    policy.filter(id, text)
                } else {
                    String::new()
                };
                values.insert("dialogue".into(), text.into());
            }
            let choice_items: Vec<_> = if let Boundary::Choices(choices)
            | Boundary::PopSel { choices, .. } = &p.boundary
            {
                choices
                    .iter()
                    .enumerate()
                    .map(|(i, c)| {
                        ListItem::new(
                            format!("choice_{i}"),
                            "choice",
                            policy.filter(&c.id, translations.dialogue(&c.id, c.pc, &c.label)),
                        )
                    })
                    .collect()
            } else {
                vec![]
            };
            variants.insert(
                "has_choices".into(),
                if choice_items.is_empty() { "off" } else { "on" }.into(),
            );
            lists.insert("choices".into(), choice_items);
        }
        Screen::BackLogWnd => {
            let end = p
                .history
                .len()
                .saturating_sub(st.transient.backlog_scroll)
                .max(LOG_ROWS.min(p.history.len()));
            let log_items: Vec<ListItem> = p.history[..end]
                .iter()
                .enumerate()
                .skip(end.saturating_sub(LOG_ROWS))
                .map(|(idx, m)| {
                    let sp = translations.label(&m.path, &m.speaker);
                    let txt = if policy.active {
                        "[Hidden]".to_string()
                    } else {
                        m.render(translations)
                    };
                    let label = if sp.is_empty() {
                        txt
                    } else {
                        format!("{}: {txt}", policy.filter(&m.id(), sp))
                    };
                    ListItem::new(format!("log_{idx}"), "backlog_row", label)
                })
                .collect();
            lists.insert("backlog".into(), log_items);
        }
        Screen::OptionWnd => {
            for (_, _, target) in option_buttons() {
                if !target.starts_with("opt:vol:") {
                    values.insert(target.into(), false.into());
                }
            }
            values.insert("opt:tab_other".into(), st.ui.option_other.into());
            values.insert("in_game".into(), in_game.into());
            let s = &profile.settings;

            for (enabled, on, off) in [
                (s.fullscreen, "opt:fullscreen", "opt:window"),
                (options.effect_on, "opt:eff:on", "opt:eff:off"),
                (options.frame_keep, "opt:frame:on", "opt:frame:off"),
                (options.click_all, "opt:click:all", "opt:click:page"),
                (
                    options.auto_voice_wait,
                    "opt:auto_voice:wait",
                    "opt:auto_voice:nowait",
                ),
                (s.skip_all, "opt:skip:all", "opt:skip:read"),
                (
                    options.right_click_hide,
                    "opt:rclick:hide",
                    "opt:rclick:skip",
                ),
                (options.auto_mouse, "opt:automouse:on", "opt:automouse:off"),
                (
                    options.page_voice_keep,
                    "opt:pagevoice:keep",
                    "opt:pagevoice:stop",
                ),
                (options.act_fast, "opt:act:fast", "opt:act:simple"),
                (s.auto_save, "opt:autosave:on", "opt:autosave:off"),
            ] {
                values.insert(if enabled { on } else { off }.into(), true.into());
            }
            for (index, choices) in [
                (
                    options.confirm_level,
                    ["opt:confirm:all", "opt:confirm:imp", "opt:confirm:min"],
                ),
                (
                    options.inactive_audio,
                    ["opt:inactive:same", "opt:inactive:low", "opt:inactive:mute"],
                ),
            ] {
                values.insert(choices[usize::from(index.min(2))].into(), true.into());
            }
            for (key, index) in [
                ("alpha", options.window_alpha),
                ("text_speed", s.text_speed),
                (
                    "auto_speed",
                    AUTO_SPEED
                        .iter()
                        .position(|&delay| delay == s.auto_speed)
                        .map_or_else(|| s.auto_speed.clamp(10, 50) / 10 - 1, |i| i as u8),
                ),
                ("cursor", options.cursor_hide),
                ("popspd", options.popup_speed),
                ("gamespd", options.game_speed),
            ] {
                values.insert(format!("opt:{key}:{index}"), true.into());
            }
            for (i, muted) in s.muted.iter().enumerate() {
                let state = if *muted { "on" } else { "off" };
                values.insert(format!("opt:mute:{i}:{state}"), true.into());
            }
            for (i, &volume) in s.volumes.iter().enumerate() {
                values.insert(format!("opt_vol_{i}"), volume_step(volume).into());
            }
            values.insert("settings".into(), json!(profile.settings));
        }
        _ => {}
    }

    values.insert("fullscreen".into(), profile.settings.fullscreen.into());
    let bindings = if st.screen == Screen::KeyConfig {
        json!(st.ui.draft[st.ui.key_tab.min(2)])
    } else if let Some(keys) = &profile.settings.key_bindings {
        keys[profile.settings.key_tab.min(2)].clone()
    } else {
        json!(st.ui.bindings[st.ui.applied_key_tab.min(2)])
    };
    values.insert("key_bindings".into(), bindings);
    values.insert("show_message_box".into(), (!st.hide_box).into());
    values.insert("route".into(), p.route.clone().into());
    values.insert("save_allowed".into(), save_allowed.into());
    values.insert("history_len".into(), (p.history.len() as u64).into());

    let mut proj = TitleProjection {
        screen_id: st.screen_id().into(),
        modal: modal.clone(),
        lists,
        values,
        variants,
        available_actions: avail,
        feedback: st.feedback.clone(),
        tracks,
    };
    let cursor_row = flow_saveload::populate_projection(
        data,
        st,
        profile,
        flow_saveload::ViewOptions {
            zh,
            last_manual: options.last_manual_slot,
            hide_notes: policy.notes_hidden(),
            can_save: save_allowed,
        },
        &mut proj,
    );
    flow_office::populate_projection(
        data,
        st,
        &p.vm.vars,
        modal.is_some(),
        translations,
        &mut proj,
    );
    flow_raid::populate_projection(data, st, modal.is_some(), translations, &mut proj);
    flow_extra::populate_projection(
        data,
        st,
        profile,
        policy,
        modal.is_some(),
        translations,
        &mut proj,
    );
    if options.auto_mouse
        && let Some(target) =
            cursor_target(st, p, profile, &proj, cursor_row, options.last_manual_slot)
    {
        if target == "office:select:21" {
            proj.values.insert("cursor_offset".into(), json!([150, 51]));
        }
        proj.values.insert("cursor_target".into(), target.into());
    }
    for key in [
        "nav:left",
        "nav:right",
        "nav:up",
        "nav:down",
        "nav:l",
        "nav:r",
    ] {
        let target = match nav_alias(&st.screen, key) {
            Some(Route::Office(action)) => action.to_target(),
            Some(Route::Extra(action)) => action.to_target(),
            _ => continue,
        };
        if proj.available_actions.contains(&target) {
            proj.available_actions.insert(key.into());
        }
    }
    proj
}

pub(super) fn sound(channel: &str, cue: impl ToString) -> AudioCmd {
    AudioCmd {
        source: None,
        channel: channel.into(),
        cue: cue.to_string(),
    }
}

fn logo_sound() -> AudioCmd {
    AudioCmd {
        source: Some("logo".into()),
        ..sound("se", "logo.wav")
    }
}

fn screen_bgm(screen: &Screen) -> Option<i32> {
    match screen {
        Screen::Title => Some(2),
        Screen::ExtraMain | Screen::ExtraHint => Some(14),
        Screen::ExtraCg | Screen::ExtraEvnt => Some(11),
        _ => None,
    }
}

// Transient windows inherit their parent's music. The VM owns script and sound-room playback.
fn active_bgm(st: &KaitouState, p: &Progress) -> Option<i32> {
    for screen in std::iter::once(&st.screen).chain(st.nav_stack.iter().rev()) {
        match screen {
            Screen::OptionWnd
            | Screen::KeyConfig
            | Screen::SaveLoadWnd
            | Screen::TreasureList
            | Screen::ComboList => continue,
            Screen::ExtraSound => return p.vm.bgm,
            _ => return screen_bgm(screen),
        }
    }
    None
}

pub fn initial_audio(p: &Progress) -> Vec<AudioCmd> {
    let Ok(st) = KaitouState::from_progress(p) else {
        return vec![];
    };
    if st.screen == Screen::Logo {
        return vec![logo_sound()];
    }
    active_bgm(&st, p)
        .or(p.vm.bgm)
        .map(|id| sound("bgm", id))
        .into_iter()
        .collect()
}

// Direct fixture callers inspect and edit the wire representation between actions.
#[cfg(test)]
pub(crate) fn apply_inspected(
    data: &Data,
    p: &mut Progress,
    profile: &mut Profile,
    policy: &StreamerPolicy,
    a: &SemanticAction,
) -> Result<Option<Vec<AudioCmd>>> {
    let result = apply_session(data, p, profile, policy, a)?;
    if let Some(st) = p.take_runtime::<KaitouState>() {
        let ui = &st.transient;
        p.transient = json!((ui.hovered, ui.backlog_scroll, ui.preparation_preview));
        p.title_state = st.to_value()?;
    }
    Ok(result)
}

pub fn apply_session(
    data: &Data,
    p: &mut Progress,
    profile: &mut Profile,
    policy: &StreamerPolicy,
    a: &SemanticAction,
) -> Result<Option<Vec<AudioCmd>>> {
    let hydrated = p.runtime::<KaitouState>().is_some();
    let mut st = KaitouState::take(p)?;
    let feedback = std::mem::take(&mut st.feedback);
    let result = dispatch(data, &mut st, p, profile, policy, a);
    if !matches!(result, Ok(Some(_))) {
        st.feedback = feedback;
    }
    if hydrated || result.is_ok() {
        p.set_runtime(st);
    }
    result
}

fn dispatch(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    policy: &StreamerPolicy,
    a: &SemanticAction,
) -> Result<Option<Vec<AudioCmd>>> {
    let mut active = active_bgm(st, p);
    let was_logo = st.screen == Screen::Logo;
    let mut audio = Vec::new();

    use Route::*;
    match route(st, &a.target)? {
        MapBack if st.script_owner == ScriptOwner::None => st.pop_screen(),
        MapBack => {
            if !matches!(&p.boundary, Boundary::Custom(name) if name == "OfficeMapView") {
                return Err("invalid map continuation".into());
            }
            audio = script_flow::resume_script(data, st, p, profile)?;
        }
        Office(action) => audio = flow_office::apply_action(data, st, p, profile, a, action)?,
        Raid(action) => {
            audio = flow_raid::apply_action(data, st, p, profile, action, a.item_id.as_deref())?
        }
        Extra(action) => audio = flow_extra::apply_action(data, st, p, profile, a, action)?,
        Save(action) => {
            audio = flow_saveload::apply(data, st, p, profile, policy, action, &a.value)?;
        }
        Shell(t) if t.starts_with("keyconfig:") => {
            match KeyAction::parse(t).ok_or("invalid key action")? {
                KeyAction::Back | KeyAction::Apply => {
                    st.ui.applied_key_tab = st.ui.key_tab;
                    st.ui.bindings = st.ui.draft.clone();
                    profile.settings.key_bindings = Some(json!(st.ui.bindings));
                    profile.settings.key_tab = st.ui.applied_key_tab;
                    profile.settings_changed()?;
                    st.pop_screen();
                }
                KeyAction::Reset => {
                    st.ui.draft = Default::default();
                    st.ui.key_row = None;
                }
                KeyAction::Tab(tab) => {
                    if tab >= 3 {
                        return Err("invalid key tab".into());
                    }
                    st.ui.key_tab = tab;
                    st.ui.key_row = None;
                }
                KeyAction::Binding(row) | KeyAction::Rebind(row) => {
                    let slot = st
                        .ui
                        .draft
                        .get_mut(st.ui.key_tab)
                        .and_then(|tab| tab.get_mut(row))
                        .ok_or("invalid binding")?;
                    match &a.value {
                        Value::Null => st.ui.key_row = Some(row),
                        Value::String(key) if !key.trim().is_empty() => {
                            *slot = Some(key.clone());
                            st.ui.key_row = None;
                        }
                        _ => return Err("invalid key name".into()),
                    }
                }
            }
        }

        Shell("tick") => {
            let n = a.value.as_u64().unwrap_or(0) as u32;
            let n = if st.screen == Screen::InfiltrationWnd {
                let options: TitleSettings = extension(&profile.settings.title_settings)?;
                let mult = 1 + u32::from(options.game_speed.min(2)) + u32::from(options.act_fast);
                n.saturating_mul(mult)
            } else {
                n
            };
            if matches!(st.screen, Screen::InfiltrationWnd | Screen::BuildResult) {
                audio = flow_raid::tick(data, st, n)?;
            } else if st.screen == Screen::MessageWnd {
                let n = if let Boundary::Wait(frames) = p.boundary
                    && !extension::<TitleSettings>(&profile.settings.title_settings)?.effect_on
                {
                    frames
                } else {
                    n
                };
                audio = script_flow::tick(data, st, p, profile, n)?;
            } else if st.screen == Screen::Logo {
                st.logo_ticks = st.logo_ticks.saturating_add(n);
                if st.logo_ticks >= 90 {
                    st.reset_nav(Screen::Title);
                }
            }
        }
        Shell(t) if t.starts_with("title:hover:") => {
            let i = t["title:hover:".len()..].parse::<u8>()?;
            if i >= 7 {
                return Err("invalid title button".into());
            }
            st.ui.title_hover = Some(i);
        }
        Shell("logo:skip") => st.reset_nav(Screen::Title),
        Shell("open:logo") => {
            st.reset_nav(Screen::Logo);
            st.logo_ticks = 0;
            audio.extend([sound("stop-bgm", ""), logo_sound()]);
        }
        Shell("route:prologue" | "route:new_game") => {
            let route = if a.target == "route:prologue" {
                "prologue"
            } else {
                "new_game"
            };
            *p = Progress {
                media_request_id: p.media_request_id,
                ..Default::default()
            };
            p.route = route.into();
            let bindings = std::mem::take(&mut st.ui.bindings);
            let key_tab = st.ui.applied_key_tab;
            *st = KaitouState::with_tables(&data.tables);
            st.ui.bindings = bindings;
            st.ui.applied_key_tab = key_tab;
            restore_bindings(st, profile)?;
            if route == "prologue" {
                p.vm.start("pro.box");
                audio = script_flow::start_script(ScriptOwner::Prologue, data, st, p, profile)?;
            } else {
                audio = script_flow::start_campaign(data, st, p, profile)?;
            }
        }
        Shell("back") if st.office.detail.is_some() => st.office.detail = None,
        Shell("back") if st.screen == Screen::CardCtrl => {
            if let Some(deck) = st.office.deck_before.take() {
                st.campaign.deck = deck;
            }
            st.pop_screen();
        }
        Shell(
            target @ ("choose" | "advance" | "calendar:confirm" | "movie:complete" | "movie:skip"
            | "back" | "ranking:close"),
        ) => {
            if let Some(commands) = script_flow::complete(data, st, p, profile, a)? {
                audio = commands;
            } else if target == "back"
                || (target == "ranking:close" && st.screen == Screen::RankingWnd)
            {
                st.pop_screen();
            } else {
                return Ok(None);
            }
        }
        Shell("open:backlog") => {
            st.transient.backlog_scroll = 0;
            st.push_screen(Screen::BackLogWnd);
        }
        Shell("open:option") => st.push_screen(Screen::OptionWnd),
        Shell("opt:tab_sys" | "opt:tab_other") => st.ui.option_other = a.target == "opt:tab_other",
        Shell("opt:tab_key" | "option:keyconfig") => {
            restore_bindings(st, profile)?;
            st.ui.key_tab = st.ui.applied_key_tab;
            st.ui.draft = st.ui.bindings.clone();
            st.ui.key_row = None;
            st.push_screen(Screen::KeyConfig);
        }
        Shell("open:title") => {
            st.modal = ModalState::Confirm {
                message: String::new(),
                action: "confirm:title".into(),
            };
        }
        Shell("open:manual") => {
            st.modal = ModalState::Confirm {
                message: String::new(),
                action: "confirm:nop".into(),
            };
        }
        Shell("quit") => {
            st.modal = ModalState::Confirm {
                message: String::new(),
                action: "confirm:quit".into(),
            }
        }
        Shell("ui:hide_box") => st.hide_box = !st.hide_box,
        Scroll { up, page } => {
            let step = if page { LOG_ROWS } else { 1 };
            let scroll = &mut st.transient.backlog_scroll;
            *scroll = if up {
                scroll
                    .saturating_add(step)
                    .min(p.history.len().saturating_sub(LOG_ROWS))
            } else {
                scroll.saturating_sub(step)
            };
        }
        Shell("ui:fullscreen") => {
            profile.settings.fullscreen = !profile.settings.fullscreen;
            profile.settings_changed()?;
        }
        Shell("ui:auto") => st.auto_mode = !st.auto_mode,
        Shell("ui:skip") => st.skip_mode = !st.skip_mode,
        Shell("ui:repeat_voice") => {
            if let Boundary::Line(line) = &p.boundary
                && !line.voice.is_empty()
            {
                audio.push(AudioCmd {
                    source: None,
                    channel: "voice".into(),
                    cue: line.voice.clone(),
                });
            }
        }
        Shell("modal:cancel") => st.modal = ModalState::None,
        Shell("modal:confirm") => match st.modal.clone() {
            ModalState::Confirm { action, .. } => {
                st.modal = ModalState::None;
                if action == "confirm:quit" {
                    st.feedback = "quit".into();
                } else if action == "confirm:title" {
                    st.script_owner = ScriptOwner::None;
                    st.replay_backup = None;
                    p.boundary = Boundary::Title;
                    p.checkpoint = Some("Title".into());
                    st.reset_nav(Screen::Title);
                } else if let Some(rest) = action.strip_prefix("confirm:prepara:")
                    && let Ok(idx) = rest.parse::<usize>()
                {
                    audio = flow_office::execute_preparation(data, st, p, profile, idx)?;
                }
            }
            ModalState::SaveNoteInput { .. } => unreachable!("handled by save window"),
            ModalState::None => return Err("no active modal".into()),
        },
        Shell(t) if t.starts_with("opt:") => {
            apply_option(&mut profile.settings, t)?;
            profile.settings_changed()?;
        }
        Shell(_) => return Ok(None),
    }
    if was_logo && st.screen == Screen::Title {
        audio.push(sound("stop-se", ""));
    }
    for cmd in &audio {
        match cmd.channel.as_str() {
            "bgm" => active = cmd.cue.parse().ok(),
            "stop-bgm" => active = None,
            _ => {}
        }
    }
    if st.screen == Screen::ExtraSound {
        p.vm.bgm = active;
    } else if st.ui.sound_paused && screen_bgm(&st.screen).is_some() {
        st.ui.sound_paused = false;
        active = None;
    }
    if let Some(id) = screen_bgm(&st.screen)
        && active != Some(id)
    {
        audio.push(sound("bgm", id));
    }
    Ok(Some(audio))
}

pub(super) fn volume_step(volume: u8) -> u8 {
    (volume.min(100) + 5) / 10
}

fn apply_option(s: &mut aoi_core::profile::Settings, target: &str) -> Result<()> {
    let mut options: TitleSettings = extension(&s.title_settings)?;
    match target {
        "opt:fullscreen" | "opt:window" => s.fullscreen = target == "opt:fullscreen",
        "opt:eff:on" | "opt:eff:off" => options.effect_on = target.ends_with(":on"),
        "opt:frame:on" | "opt:frame:off" => options.frame_keep = target.ends_with(":on"),
        "opt:click:all" | "opt:click:page" => options.click_all = target.ends_with(":all"),
        "opt:auto_voice:wait" | "opt:auto_voice:nowait" => {
            options.auto_voice_wait = target.ends_with(":wait")
        }
        "opt:rclick:hide" | "opt:rclick:skip" => {
            options.right_click_hide = target.ends_with(":hide")
        }
        "opt:automouse:on" | "opt:automouse:off" => options.auto_mouse = target.ends_with(":on"),
        "opt:confirm:all" => options.confirm_level = 0,
        "opt:confirm:imp" => options.confirm_level = 1,
        "opt:confirm:min" => options.confirm_level = 2,
        "opt:inactive:same" => options.inactive_audio = 0,
        "opt:inactive:low" => options.inactive_audio = 1,
        "opt:inactive:mute" => options.inactive_audio = 2,
        "opt:pagevoice:stop" | "opt:pagevoice:keep" => {
            options.page_voice_keep = target.ends_with(":keep")
        }
        "opt:act:simple" | "opt:act:fast" => options.act_fast = target.ends_with(":fast"),
        "opt:autosave:on" | "opt:autosave:off" => s.auto_save = target.ends_with(":on"),
        "opt:skip:all" | "opt:skip:read" => s.skip_all = target.ends_with(":all"),
        _ => {
            let Some((key, value)) = target.rsplit_once(':') else {
                return Ok(());
            };
            if let Ok(index) = value.parse::<u8>() {
                match key {
                    "opt:alpha" => options.window_alpha = index,
                    "opt:cursor" => options.cursor_hide = index,
                    "opt:popspd" => options.popup_speed = index,
                    "opt:gamespd" => options.game_speed = index,
                    "opt:text_speed" => s.text_speed = index,
                    "opt:auto_speed" => s.auto_speed = AUTO_SPEED[index.min(4) as usize],
                    _ => {}
                }
            } else if let Some((control, ch)) = key.rsplit_once(':')
                && let Ok(ch) = ch.parse::<usize>()
                && ch < s.volumes.len()
            {
                let volume = &mut s.volumes[ch];
                match (control, value) {
                    ("opt:vol", "up") => *volume = volume.saturating_add(10).min(100),
                    ("opt:vol", "down") => *volume = volume.saturating_sub(10),
                    ("opt:mute", "on" | "off") => s.muted[ch] = value == "on",
                    _ => {}
                }
            }
        }
    }
    s.title_settings = serde_json::to_value(options)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{
        host,
        tables::{ExEvntDef, WeekDef},
    };
    use super::*;
    use crate::script_flow::{enter_office_with_autosave, finish_campaign};
    use aoi_core::vm::{
        Instruction, Opcode, Operand, Value as Arg, runtime::Script, runtime::Stage,
    };
    use aoi_runtime_crux::Session;

    struct Run {
        data: Data,
        p: Progress,
        profile: Profile,
        _dir: tempfile::TempDir,
    }

    #[test]
    fn auto_mouse_targets_only_active_windows() {
        let mut r = Run::new(Screen::RankingWnd);
        assert!(!r.view().values.contains_key("cursor_target"));
        r.profile.settings.title_settings = json!({"auto_mouse":true});
        assert_eq!(r.view().values["cursor_target"], "ranking:close");
        let mut st = KaitouState::from_progress(&r.p).unwrap();
        st.modal = ModalState::Confirm {
            message: String::new(),
            action: "confirm:nop".into(),
        };
        r.p.title_state = st.to_value().unwrap();
        assert_eq!(r.view().values["cursor_target"], "modal:confirm");
        st.modal = ModalState::SaveNoteInput {
            slot: 0,
            has_existing: false,
        };
        r.p.title_state = st.to_value().unwrap();
        assert!(!r.view().values.contains_key("cursor_target"));
        st.reset_nav(Screen::OfficeWnd);
        r.p.title_state = st.to_value().unwrap();
        assert_eq!(r.view().values["cursor_target"], "office:tab_gather");
        st.reset_nav(Screen::MessageWnd);
        r.p.title_state = st.to_value().unwrap();
        r.p.boundary = Boundary::Choices(vec![]);
        assert!(!r.view().values.contains_key("cursor_target"));
    }

    impl Run {
        fn new(screen: Screen) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let st = KaitouState {
                screen,
                ..Default::default()
            };
            Self {
                data: Data::default(),
                p: Progress {
                    route: "new_game".into(),
                    title_state: st.to_value().unwrap(),
                    ..Default::default()
                },
                profile: Profile::open(dir.path()).unwrap(),
                _dir: dir,
            }
        }

        fn view(&self) -> TitleProjection {
            project_session(
                &self.data,
                &self.p,
                &self.profile,
                &Default::default(),
                &Default::default(),
            )
        }

        fn send(&mut self, target: &str, value: Value, item: Option<&str>) -> Result<()> {
            self.dispatch(target, value, item).map(drop)
        }

        fn dispatch(
            &mut self,
            target: &str,
            value: Value,
            item: Option<&str>,
        ) -> Result<Vec<AudioCmd>> {
            apply_inspected(
                &self.data,
                &mut self.p,
                &mut self.profile,
                &Default::default(),
                &SemanticAction {
                    target: target.into(),
                    value,
                    item_id: item.map(String::from),
                    ..Default::default()
                },
            )?
            .ok_or_else(|| "unhandled".into())
        }

        fn click(&mut self, target: &str) {
            assert!(self.view().available_actions.contains(target), "{target}");
            self.send(target, Value::Null, None).unwrap();
        }

        fn script(&mut self, code: Vec<Instruction>) {
            self.data.scripts.insert(
                "demo.box".into(),
                vec![Script {
                    path: "demo".into(),
                    code,
                }],
            );
            self.p.vm.start("demo.box");
        }
    }

    fn instruction(opcode: Opcode) -> Instruction {
        Instruction {
            pc: 0,
            end_pc: 1,
            opcode,
            operands: vec![],
            target: None,
        }
    }

    #[test]
    fn combo_and_hint_cells_use_only_their_own_table() -> Result<()> {
        use crate::tables::{CardComboDef, ResComboDef, TreaComboDef};
        let mut r = Run::new(Screen::ComboList);
        let t = &mut r.data.tables;
        t.card_combos.push(CardComboDef {
            id: 1,
            name: "Pair".into(),
            desc: "One|Two".into(),
            ..Default::default()
        });
        t.res_combos.push(ResComboDef {
            id: 1,
            name: "Pair".into(),
            desc: "One|Two".into(),
            ..Default::default()
        });
        t.trea_combos.push(TreaComboDef {
            id: 1,
            name: "Pair".into(),
            desc: "One|Two".into(),
            points: 0,
            items: vec![],
        });
        t.hints.push("One|Two".into());
        let mut st = KaitouState::from_progress(&r.p)?;
        st.office.detail = Some(crate::state::Detail::Combo(0));
        st.campaign.card_combo_counts.insert(1, 2);
        st.campaign.res_combo_counts.insert(1, 2);
        st.campaign.trea_combo_counts.insert(1, 2);
        let ui =
            Translations::parse("context\tsource\ttarget\nui\tPair\tWrong\nui\tOne|Two\tWrong")?;
        let tables = Translations::parse(
            "context\tsource\ttarget\n\
            cardcmbo.obj\tPair\tCard\ncardcmbo.obj\tOne|Two\tCard|Detail\n\
            rescmbo.obj\tPair\tResult\nrescmbo.obj\tOne|Two\tResult|Detail\n\
            treacmbo.obj\tPair\tLoot\ntreacmbo.obj\tOne|Two\tLoot|Detail\n\
            exhint.obj\tOne|Two\tHint|Body",
        )?;
        for (tr, translated) in [(&ui, false), (&tables, true)] {
            st.screen = Screen::ComboList;
            for (tab, target) in [("card", "Card"), ("res", "Result"), ("trea", "Loot")] {
                st.combo_tab = tab.into();
                r.p.title_state = st.to_value()?;
                let v = project_session(&r.data, &r.p, &r.profile, &Default::default(), tr);
                let name = if translated { target } else { "Pair" };
                let detail = if translated {
                    format!("{target}\nDetail")
                } else {
                    "One\nTwo".into()
                };
                assert_eq!(v.values["name_0"], name);
                assert_eq!(v.lists["combo_rows"][0].label, format!("{name} (+0P) x2"));
                assert_eq!(v.values["combo_text"], format!("{name}\n{detail}"));
            }
            st.screen = Screen::ExtraHint;
            r.p.title_state = st.to_value()?;
            let v = project_session(&r.data, &r.p, &r.profile, &Default::default(), tr);
            assert_eq!(
                v.lists["extra_hints"][0].label,
                if translated {
                    "#01 Hint\nBody"
                } else {
                    "#01 One\nTwo"
                }
            );
        }
        Ok(())
    }

    #[test]
    fn standing_positions_are_independent_of_depth() {
        let mut r = Run::new(Screen::MessageWnd);
        let set = |pc, file: &str, slot, z| Instruction {
            pc,
            end_pc: pc + 1,
            operands: [
                Arg::Text(file.into()),
                Arg::Integer(slot),
                Arg::Integer(z),
                Arg::Omitted,
                Arg::Omitted,
                Arg::Omitted,
            ]
            .map(|value| Operand {
                tag: 0,
                value,
                indirect: vec![],
            })
            .into(),
            ..instruction(Opcode::Chset)
        };
        r.script(vec![
            set(0, "ta02.agf", 2, 4),
            set(1, "ta01.agf", 6, 5),
            Instruction {
                pc: 2,
                end_pc: 3,
                ..instruction(Opcode::Run)
            },
        ]);
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        script_flow::resume_script(&r.data, &mut st, &mut r.p, &mut r.profile).unwrap();
        assert_eq!(r.p.vm.stage.portraits[&2].z, 4);
        assert_eq!(r.p.vm.stage.portraits[&6].z, 5);
        let view = r.view();
        for (i, file, center) in [(0, "ta02.agf", 339), (1, "ta01.agf", 941)] {
            assert_eq!(view.tracks[&format!("portrait_{i}")].entry, file);
            assert_eq!(
                view.values[&format!("track_pos:portrait_{i}")],
                json!([center - 260, 0])
            );
        }
    }

    #[test]
    fn native_face_coexists_with_the_standing_expression_and_requires_an_asset() {
        let mut data = Data::default();
        data.faces.insert("Guest".into(), vec!["ta01".into()]);
        data.default_faces
            .insert("Guest".into(), vec!["default.agf".into()]);
        let mut stage = Stage::default();
        assert_eq!(data.face("Guest", &stage.portraits), None);
        data.assets.insert(("kao".into(), "default.agf".into()));
        assert_eq!(
            data.face("Guest", &stage.portraits).as_deref(),
            Some("default.agf")
        );
        stage.portraits.insert(4, ("TA01A.agf".into(), 4));
        data.assets.insert(("kao".into(), "ka01a.agf".into()));
        assert_eq!(
            data.face("Guest", &stage.portraits).as_deref(),
            Some("ka01a.agf")
        );
    }

    #[test]
    fn presentation_extremes_and_animation_speed() {
        let mut r = Run::new(Screen::MessageWnd);
        for (i, cps, alpha) in [(0, 0., 0.35), (4, 10., 1.)] {
            for key in ["text_speed", "alpha"] {
                apply_option(&mut r.profile.settings, &format!("opt:{key}:{i}")).unwrap();
            }
            let view = r.view();
            assert_eq!(view.values["text_speed_cps"], cps);
            assert_eq!(view.values["window_alpha_opacity"], alpha);
        }
        let mut r = Run::new(Screen::OptionWnd);
        for (i, delay) in [10, 20, 30, 45, 65].into_iter().enumerate() {
            let target = format!("opt:auto_speed:{i}");
            r.click(&target);
            assert_eq!(r.profile.settings.auto_speed, delay);
            assert_eq!(r.view().values[&target], true);
        }
        let mut r = Run::new(Screen::Logo);
        apply_option(&mut r.profile.settings, "opt:gamespd:2").unwrap();
        apply_option(&mut r.profile.settings, "opt:act:fast").unwrap();
        r.send("tick", json!(3), None).unwrap();
        assert_eq!(r.view().values["logo_frame"], 1);
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.screen = Screen::InfiltrationWnd;
        st.ui.cutin = Some("sample".into());
        r.p.title_state = st.to_value().unwrap();
        r.send("tick", json!(3), None).unwrap();
        let ui = KaitouState::from_value(&r.p.title_state).unwrap().ui;
        assert_eq!(ui.unit_motion.elapsed(), 12);
        assert_eq!(ui.cutin_motion.elapsed(), 12);
    }

    fn start_bonus_campaign(r: &mut Run, first_week: Opcode) {
        for (name, op) in [
            ("init.box", Opcode::Host(host::opcode(0x83).unwrap())),
            ("bo0100.box", first_week),
        ] {
            r.data.scripts.insert(
                name.into(),
                vec![Script {
                    path: name.into(),
                    code: vec![instruction(op)],
                }],
            );
        }
        r.click("route:new_game");
    }

    #[test]
    fn repeated_pickups_count_per_campaign_and_across_new_game_plus() {
        use crate::{campaign::RaidState, raid::settle_raid};
        use aoi_core::vm::{calc::Vars, runtime::VmHost};

        fn pickup(data: &Data, st: &mut KaitouState, items: &[i32]) {
            st.campaign.raid = Some(RaidState {
                collected_treasures: items.to_vec(),
                finished: true,
                ..Default::default()
            });
            settle_raid(&mut st.campaign, &data.tables);
        }
        fn counts(data: &Data, st: &mut KaitouState) -> [i32; 4] {
            let host = host::TypedHost::new(data, st);
            let mut vars = Vars::default();
            [(0xc8, 0), (0xc9, 0), (0xc8, 1), (0xc9, 1)].map(|(op, scope)| {
                let code = aoi_assets::aoimy01::decode_with(
                    &[op, 130, 0, 0, 0, scope, 2, 0, 1],
                    host::opcode,
                )
                .unwrap();
                vars.set((2, 1), -1);
                host.execute(
                    &code[0],
                    &mut vars,
                    &mut Stage::default(),
                    &mut Value::Null,
                    &mut Default::default(),
                )
                .unwrap();
                vars.get((2, 1))
            })
        }
        let mut r = Run::new(Screen::OfficeWnd);
        let mut st = KaitouState::default();
        pickup(&r.data, &mut st, &[4, 7]);
        assert_eq!(counts(&r.data, &mut st), [2, 2, 2, 2]);
        pickup(&r.data, &mut st, &[4]);
        assert_eq!(counts(&r.data, &mut st), [2, 3, 2, 3]);
        finish_campaign(&mut st, &mut r.p, &mut r.profile).unwrap();
        r.profile = Profile::open(r._dir.path()).unwrap();
        r.p.title_state = st.to_value().unwrap();
        start_bonus_campaign(&mut r, Opcode::Host(host::opcode(0x9b).unwrap()));
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        assert_eq!(counts(&r.data, &mut st), [0, 0, 2, 3]);
        pickup(&r.data, &mut st, &[4]);
        assert_eq!(counts(&r.data, &mut st), [1, 1, 2, 4]);
        pickup(&r.data, &mut st, &[4]);
        assert_eq!(counts(&r.data, &mut st), [1, 2, 2, 5]);
        finish_campaign(&mut st, &mut r.p, &mut r.profile).unwrap();
        let persisted = Profile::open(r._dir.path()).unwrap();
        assert_eq!(persisted.global.title_global["loot_counts"]["4"], 4);
        assert_eq!(persisted.global.title_global["loot_counts"]["7"], 1);
    }

    #[test]
    fn campaign_completion_persists_best_bonus_for_succeedload() {
        let mut r = Run::new(Screen::OfficeWnd);
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.campaign.carryover_points = 9;
        st.campaign.total_points = 87;
        st.campaign.global_loot_counts.insert(4, 3);
        advance_campaign_week(&r.data, &mut st, &mut r.p, &mut r.profile).unwrap();
        r.profile = Profile::open(r._dir.path()).unwrap();
        assert_eq!(r.profile.global.title_global["ng_plus_carryover"], 17);
        assert!(r.profile.global.unlocked.contains("extra"));
        r.p.title_state = st.to_value().unwrap();
        start_bonus_campaign(&mut r, Opcode::Gotitle);
        let c = KaitouState::from_value(&r.p.title_state).unwrap().campaign;
        assert_eq!(c.global_loot_counts[&4], 3);
        assert!(c.loot_counts.is_empty());
        assert_eq!(
            (c.ng_plus_carryover, c.total_points, c.carryover_points),
            (17, 17, 17)
        );
        assert_eq!(
            Profile::open(r._dir.path()).unwrap().global.title_global["ng_plus_carryover"],
            18
        );
        finish_campaign(&mut st, &mut r.p, &mut r.profile).unwrap();
        assert_eq!(r.profile.global.title_global["ng_plus_carryover"], 18);
    }

    #[test]
    fn title_hover_reveals_distinct_aligned_tiles() {
        let mut r = Run::new(Screen::Title);
        assert!(r.view().lists["title_tiles"].is_empty());
        assert!(!r.view().available_actions.contains("title:hover:4"));
        r.profile.global.unlocked.insert("extra".into());
        let mut patterns = BTreeSet::new();
        for button in 0..7 {
            r.click(&format!("title:hover:{button}"));
            let view = r.view();
            let tiles = &view.lists["title_tiles"];
            assert_eq!(tiles.len(), 143);
            let mut visible = Vec::new();
            for (i, tile) in tiles.iter().enumerate() {
                assert_eq!(tile.instance_id, format!("tile_{i}"));
                assert_eq!(tile.template_id, i.to_string());
                if tile.enabled {
                    visible.push(i);
                }
            }
            assert!((51..=85).contains(&visible.len()));
            assert!(patterns.insert(visible));
        }
    }

    #[test]
    fn legacy_profile_keeps_flat_options_and_bonus() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("settings.toml"),
            "window_alpha = 4\nfullscreen = true",
        )
        .unwrap();
        let mut old = serde_json::to_value(aoi_core::profile::Global::default()).unwrap();
        old.as_object_mut().unwrap().remove("title_global");
        old["ng_plus_carryover"] = json!(17);
        std::fs::write(dir.path().join("global.json"), old.to_string()).unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        profile.flush().unwrap();
        profile.settings_changed().unwrap();
        let profile = Profile::open(dir.path()).unwrap();
        let options: TitleSettings = extension(&profile.settings.title_settings).unwrap();
        assert!(profile.settings.fullscreen && options.effect_on);
        assert_eq!(options.window_alpha, 4);
        assert_eq!(profile.global.title_global["ng_plus_carryover"], 17);
    }

    #[test]
    fn options_round_trip_and_gate_office_autosave() {
        let mut r = Run::new(Screen::OptionWnd);
        assert_eq!(r.view().values["opt:window"], true);
        for k in [
            "opt:text_speed:0",
            "opt:frame:off",
            "opt:rclick:skip",
            "opt:pagevoice:keep",
            "opt:act:fast",
        ] {
            assert_eq!(r.view().values[k], true, "{k}");
        }
        for (i, n) in [8, 8, 8, 10].into_iter().enumerate() {
            assert_eq!(r.view().values[&format!("opt_vol_{i}")], n);
        }
        for (_, _, target) in option_buttons() {
            r.click(target);
            if !target.starts_with("opt:vol:") {
                assert_eq!(r.view().values[target], true, "{target}");
            }
        }
        r.click("opt:tab_other");
        assert_eq!(r.view().values["opt:tab_other"], true);
        r.click("opt:tab_sys");
        assert_eq!(r.view().values["opt:tab_other"], false);
        r.profile = Profile::open(r._dir.path()).unwrap();
        assert_eq!(r.view().values["fullscreen"], true);
        assert_eq!(r.view().values["opt:window"], false);
        assert!(!r.profile.settings.auto_save);
        let mut st = KaitouState::default();
        enter_office_with_autosave(&mut st, &mut r.p, &mut r.profile).unwrap();
        assert!(r.profile.load(100).unwrap().is_none());
        r.p.set_runtime(st.clone());
        r.click("office:option");
        r.click("opt:autosave:on");
        r.click("ui:fullscreen");
        assert_eq!(r.view().values["opt:window"], true);
        r.click("opt:fullscreen");
        r.click("opt:window");
        assert_eq!(r.view().values["fullscreen"], false);
        enter_office_with_autosave(&mut st, &mut r.p, &mut r.profile).unwrap();
        assert!(r.profile.load(100).unwrap().is_some());
    }

    #[test]
    fn timed_dialogue_respects_read_status_and_choices() {
        for (mode, delay) in [("ui:auto", 90), ("ui:skip", 2)] {
            let mut r = Run::new(Screen::MessageWnd);
            r.script(vec![
                instruction(Opcode::Cr),
                Instruction {
                    pc: 1,
                    end_pc: 2,
                    ..instruction(Opcode::Cr)
                },
            ]);
            r.click("advance");
            r.click(mode);
            if mode == "ui:skip" {
                assert!(!r.p.was_read);
                r.send("tick", json!(2), None).unwrap();
                assert_eq!(r.p.history.len(), 1);
                r.p.was_read = true;
                r.p.elapsed = 0;
            }
            r.send("tick", json!(delay - 1), None).unwrap();
            assert_eq!(r.p.history.len(), 1);
            r.send("tick", json!(1), None).unwrap();
            assert_eq!(r.p.history.len(), 2);
            assert_eq!(r.p.elapsed, 0);
            r.profile.settings.skip_all = true;
            for boundary in [
                Boundary::Choices(vec![]),
                Boundary::PopSel {
                    choices: vec![],
                    key: None,
                },
            ] {
                r.p.boundary = boundary;
                r.send("tick", json!(500), None).unwrap();
                assert!(r.view().available_actions.contains("choose"));
                assert_eq!(r.p.elapsed, 0);
            }
        }
    }

    #[test]
    fn modal_language_tracks_current_translations() {
        let mut r = Run::new(Screen::OptionWnd);
        let zh = Translations::parse("context\tsource\ttarget\nui\tx\ty").unwrap();
        for (action, ja, cn) in [
            (
                "open:title",
                "タイトルに戻りますか？",
                "确定返回标题画面吗？",
            ),
            ("quit", "ゲームを終了しますか？", "确定退出游戏吗？"),
        ] {
            r.click(action);
            assert_eq!(r.view().values["popup_message"], ja);
            let view = project_session(&r.data, &r.p, &r.profile, &Default::default(), &zh);
            assert_eq!(view.values["popup_message"], cn);
            r.click("modal:cancel");
        }
    }

    #[test]
    fn save_labels_hide_route_defaults_and_keep_manual_notes() {
        let mut r = Run::new(Screen::OfficeWnd);
        r.p.boundary = Boundary::Custom("OfficeWnd".into());
        r.p.checkpoint = Some("OfficeWnd".into());
        r.profile.save(0, r.p.route.clone(), &r.p).unwrap();
        r.profile.save(1, "memo".into(), &r.p).unwrap();
        r.click("office:save");
        r.click("slot:select:0");
        let tr = Translations::parse("context\tsource\ttarget\nui\tmemo\tWrong").unwrap();
        let localized =
            |r: &Run| project_session(&r.data, &r.p, &r.profile, &Default::default(), &tr);
        for (v, slot, empty, route) in [
            (r.view(), "セーブ", "データなし", "本編"),
            (localized(&r), "存档", "暂无数据", "正篇"),
        ] {
            assert_eq!(v.values["slot_label_0"], format!("{slot} 00 ({route})"));
            assert_eq!(v.values["slot_label_1"], format!("{slot} 01: memo"));
            assert_eq!(v.values["slot_label_2"], format!("{slot} 02 - {empty}"));
            assert_eq!(v.values["auto_summary"], empty);
            assert_eq!(v.values["selected_slot_info"], v.values["slot_label_0"]);
        }
        r.click("slot:commit");
        assert_eq!(localized(&r).values["popup_input_default"], "");
        r.click("modal:cancel");
        r.click("slot:select:1");
        r.click("slot:commit");
        assert_eq!(localized(&r).values["popup_input_default"], "memo");
    }

    #[test]
    fn speaker_uses_only_the_current_script_entry_in_dialogue_and_history() {
        let mut r = Run::new(Screen::MessageWnd);
        let line = aoi_core::vm::runtime::Message {
            path: "sample.box/part".into(),
            end: 7,
            speaker: "Actor".into(),
            text: "Hi".into(),
            ..Default::default()
        };
        r.p.boundary = Boundary::Line(line.clone());
        r.p.history.push(line);
        let tr = Translations::parse(
            "context\tsource\ttarget\nsample.box/part\tActor\t来客\nsample.box/part#7\tHi\t你好",
        )
        .unwrap();
        let miss = Translations::parse("context\tsource\ttarget\nui\tActor\tWrong\nspeaker\tActor\tWrong\nsample.box/other\tActor\tWrong").unwrap();
        for (tr, speaker, label) in [
            (Translations::default(), "Actor", "Actor: Hi"),
            (tr, "来客", "来客: 你好"),
            (miss, "Actor", "Actor: Hi"),
        ] {
            let view =
                |r: &Run| project_session(&r.data, &r.p, &r.profile, &Default::default(), &tr);
            assert_eq!(view(&r).values["speaker"], speaker);
            r.click("open:backlog");
            assert_eq!(view(&r).lists["backlog"][0].label, label);
            r.click("back");
        }
    }

    #[test]
    fn manual_actions_never_modify_autosaves() {
        let mut r = Run::new(Screen::OfficeWnd);
        r.p.boundary = Boundary::Custom("OfficeWnd".into());
        r.p.checkpoint = Some("OfficeWnd".into());
        r.profile.save(0, "manual note".into(), &r.p).unwrap();
        r.profile.autosave(&r.p).unwrap();
        let original = serde_json::to_value(r.profile.load(100).unwrap().unwrap()).unwrap();
        r.click("office:load");
        r.click("slot:select:0");
        assert_eq!(
            r.view().values["selected_slot_info"],
            "セーブ 00: 本編 — manual note"
        );
        r.click("saveload:toggle_auto");
        assert_eq!(r.view().values["selected_slot_info"], "現在  データなし");
        r.click("slot:select:0");
        assert_eq!(r.p.title_state["selected_slot"], 100);
        for key in ["selected_slot_info", "slot_label_0"] {
            assert_eq!(r.view().values[key], "自動 00 (本編)");
        }
        assert!(r.view().available_actions.contains("slot:commit"));
        assert!(!r.view().available_actions.contains("slot:delete"));
        r.click("back");
        r.click("office:save");
        assert!(r.p.title_state["selected_slot"].is_null());
        r.p.title_state["selected_slot"] = 100.into();
        for action in ["slot:commit", "slot:delete"] {
            assert!(!r.view().available_actions.contains(action));
            assert!(r.send(action, Value::Null, None).is_err());
        }
        r.click("page:1");
        assert!(r.p.title_state["selected_slot"].is_null());
        assert_eq!(
            serde_json::to_value(r.profile.load(100).unwrap().unwrap()).unwrap(),
            original
        );
    }

    fn week() -> WeekDef {
        WeekDef {
            calendar_week: 0,
            banner_idx: None,
            year: 1,
            month: 1,
            week_of_month: 1,
            season: 1,
            actionable: true,
            label: "Week".into(),
        }
    }

    fn op(pc: usize, opcode: Opcode, args: Vec<Arg>) -> Instruction {
        Instruction {
            pc,
            end_pc: pc + 1,
            operands: args
                .into_iter()
                .map(|value| Operand {
                    tag: 0,
                    value,
                    indirect: vec![],
                })
                .collect(),
            ..instruction(opcode)
        }
    }

    fn install_campaign(r: &mut Run, first: Instruction) {
        r.data.tables.weeks.extend([week(), week()]);
        r.data.scripts.insert(
            "init.box".into(),
            vec![Script {
                path: "init".into(),
                code: vec![instruction(Opcode::Non)],
            }],
        );
        r.data.scripts.insert(
            "bo0100.box".into(),
            vec![Script {
                path: "week".into(),
                code: vec![
                    first,
                    op(
                        1,
                        Opcode::Name,
                        vec![
                            Arg::Text("Speaker".into()),
                            Arg::Text("cue".into()),
                            Arg::Omitted,
                        ],
                    ),
                    op(2, Opcode::Text, vec![Arg::Text("First".into())]),
                    op(3, Opcode::Cr, vec![]),
                ],
            }],
        );
    }

    fn campaign(first: Instruction) -> Run {
        let mut r = Run::new(Screen::Title);
        install_campaign(&mut r, first);
        assert!(
            r.dispatch("route:new_game", Value::Null, None)
                .unwrap()
                .is_empty()
        );
        assert!(r.p.history.is_empty());
        assert_eq!(r.p.vm.location(&r.data.scripts).unwrap().pc, 1);
        assert!(!save_allowed(&r.p));
        assert_eq!(r.p.title_state["script_owner"], "CampaignWeek");
        r
    }

    fn office_events() -> Run {
        use crate::tables::{BuildingDef, PreparaDef};
        let mut r = Run::new(Screen::Title);
        r.data.tables.weeks.extend([week(), week(), week()]);
        r.data.tables.buildings.push(BuildingDef {
            id: 1,
            name: "Target".into(),
            short_name: "T".into(),
            sprite_id: 1,
            rank: 0,
            flag: 0,
            start: 0,
            end: -1,
            floors: 1,
            info_max: 10,
        });
        r.data.tables.preparations.push(PreparaDef {
            id: 1,
            name: "Item".into(),
            desc: String::new(),
            gains: [1; 6],
            capacity: 5,
        });
        let mut script = |name: &str, code| {
            r.data.scripts.insert(
                name.into(),
                vec![Script {
                    path: name.into(),
                    code,
                }],
            );
        };
        let init = [1, 19, 4, 5, 6]
            .into_iter()
            .enumerate()
            .map(|(pc, slot)| {
                op(
                    pc,
                    Opcode::Evntset,
                    vec![Arg::Integer(slot), Arg::Text(format!("event{slot}.box"))],
                )
            })
            .collect();
        script("init.box", init);
        script("event1.box", vec![instruction(Opcode::Non)]);
        script(
            "event19.box",
            vec![op(0, Opcode::Calc, vec![Arg::Text("C600=1".into())])],
        );
        for (slot, flag) in [(4, 110), (5, 111), (6, 112)] {
            script(
                &format!("event{slot}.box"),
                vec![
                    op(
                        0,
                        Opcode::If,
                        vec![
                            Arg::Expression(format!("C600==1 && F{flag}==0")),
                            Arg::Integer(4),
                        ],
                    ),
                    op(1, Opcode::Text, vec![Arg::Text(format!("Guide {slot}"))]),
                    op(2, Opcode::Cr, vec![]),
                    op(3, Opcode::Calc, vec![Arg::Text(format!("F{flag}=1"))]),
                ],
            );
        }
        r
    }

    fn register(r: &mut Run, slot: i32, code: Vec<Instruction>) {
        let name = format!("test{slot}.box");
        r.p.vm.boxes.insert(slot, name.clone());
        r.data
            .scripts
            .insert(name.clone(), vec![Script { path: name, code }]);
    }

    fn calc(pc: usize, s: &str) -> Instruction {
        op(pc, Opcode::Calc, vec![Arg::Text(s.into())])
    }

    fn branch(pc: usize, s: &str, skip: i32) -> Instruction {
        op(
            pc,
            Opcode::If,
            vec![Arg::Expression(s.into()), Arg::Integer(skip)],
        )
    }

    fn cold_line(r: &mut Run, slot: i32) {
        assert_eq!(
            r.p.title_state["script_owner"],
            json!(ScriptOwner::WeeklyEvent(slot))
        );
        for a in ["open:save", "slot:select:0", "slot:commit", "modal:confirm"] {
            r.click(a);
        }
        r.profile = Profile::open(r._dir.path()).unwrap();
        r.p = Run::new(Screen::Title).p;
        for a in ["open:load", "slot:select:0", "slot:commit"] {
            r.click(a);
        }
        assert_eq!(
            r.p.title_state["script_owner"],
            json!(ScriptOwner::WeeklyEvent(slot))
        );
        assert_eq!(r.p.vm.vars.get((2, 5)), 1);
        for stale in [
            "raid:finish",
            "calendar:confirm",
            "modal:confirm",
            "office:next_week",
            "raid:launch",
        ] {
            assert!(!r.view().available_actions.contains(stale));
        }
        r.click("advance");
    }

    fn pause(slot: i32) -> Vec<Instruction> {
        vec![
            calc(0, &format!("C{}+=1", 800 + slot)),
            op(1, Opcode::Text, vec![Arg::Text("Pause".into())]),
            op(2, Opcode::Cr, vec![]),
            op(3, Opcode::Exit, vec![]),
        ]
    }

    #[test]
    fn season_ranking_is_unpublished_until_the_first_actionable_result() {
        let mut r = office_events();
        r.data.tables.weeks.push(week());
        for w in &mut r.data.tables.weeks[2..] {
            w.season = 2;
        }
        let mut query = op(
            0,
            Opcode::Host(host::opcode(0x96).unwrap()),
            vec![Arg::Integer(0), Arg::Variable(810)],
        );
        query.operands[1].tag = 2;
        r.data.scripts.get_mut("event1.box").unwrap()[0].code = vec![query];
        r.click("route:new_game");
        r.p.vm.vars.set((2, 201), 7);
        r.p.vm.vars.set((2, 251), 99);
        for (week, rank, label, published) in
            [(1, 1, " 1", true), (2, 50, "--", false), (3, 1, " 1", true)]
        {
            r.send("office:next_week", Value::Null, None).unwrap();
            assert_eq!(r.p.vm.vars.get((2, 30)), week);
            assert_eq!(r.p.vm.vars.get((2, 198)), rank);
            assert_eq!(r.p.vm.vars.get((2, 810)), rank);
            assert_eq!(r.p.vm.vars.get((2, 200)), -1);
            assert_eq!(r.p.vm.vars.get((2, 250)), 0);
            assert_eq!(r.p.vm.vars.get((2, 201)), 0);
            assert_eq!(r.p.vm.vars.get((2, 251)), 0);
            assert_eq!(r.view().values["rank_str"], label);
            r.click("office:ranking");
            let ranking = r.view();
            assert_eq!(
                ranking.variants["ranking_state"],
                if published { "list" } else { "notice" }
            );
            assert_eq!(ranking.lists["ranking_rows"].len(), usize::from(published));
            r.click("ranking:close");
        }
    }

    #[test]
    fn ending_uses_only_the_current_campaign_award() {
        let key = crate::campaign::CG020;
        for (award, expected) in [(None, 11), (Some(17), 17), (Some(10), 10)] {
            let mut r = office_events();
            r.profile.global.vars.insert(key, 10);
            r.data.scripts.get_mut("event19.box").unwrap()[0].code = vec![
                calc(0, "C811=CG020"),
                op(1, Opcode::Host(host::opcode(0x83).unwrap()), vec![]),
            ];
            let mut ending = vec![op(0, Opcode::Non, vec![])];
            if let Some(value) = award {
                ending[0] = calc(0, &format!("CG020={value}"));
            }
            ending.extend([
                op(1, Opcode::Text, vec![Arg::Text("Closing".into())]),
                op(2, Opcode::Cr, vec![]),
                op(3, Opcode::Gotitle, vec![]),
            ]);
            r.data.scripts.get_mut("event1.box").unwrap()[0].code = ending;
            r.click("route:new_game");
            assert_eq!(r.p.vm.vars.get((2, 811)), 10);
            assert_eq!(r.p.vm.vars.get((2, 20)), 10);
            assert_eq!(r.profile.global.vars[&key], award.unwrap_or(10));
            for a in ["open:save", "slot:select:0", "slot:commit", "modal:confirm"] {
                r.click(a);
            }
            r.profile = Profile::open(r._dir.path()).unwrap();
            r.p = Run::new(Screen::Title).p;
            for a in ["open:load", "slot:select:0", "slot:commit", "advance"] {
                r.click(a);
            }
            assert_eq!(r.view().screen_id, "Title");
            assert_eq!(r.profile.global.title_global["ng_plus_carryover"], expected);
            assert_eq!(r.profile.global.vars[&key], award.unwrap_or(10));
        }
    }

    #[test]
    fn max_intel_rejects_gather_before_target_binding_or_slot_7() {
        let mut r = office_events();
        r.click("route:new_game");
        r.click("office:gather");
        r.click("advance");
        let mut event = pause(7);
        event[0] = calc(0, "C700+=1");
        register(&mut r, 7, event);
        let building = &mut r.p.title_state["campaign"]["buildings"][0];
        building["info"] = building["info_max"].clone();
        let before = json!(r.p);
        let err = r
            .send("gather:pick", Value::Null, Some("bld_1"))
            .unwrap_err();
        assert_eq!(err.to_string(), "building intel already max");
        assert_eq!(r.p.vm.vars.get((2, 700)), 0);
        assert_eq!(json!(r.p), before);
    }

    #[test]
    fn weekly_actions_resume_at_each_slot_without_reapplying_effects() {
        let mut r = office_events();
        r.click("route:new_game");
        for slot in [7, 8, 10, 11, 15, 16, 17, 19, 0] {
            register(&mut r, slot, pause(slot));
        }
        r.click("office:gather");
        r.click("advance");
        r.send("gather:pick", Value::Null, Some("bld_1")).unwrap();
        assert_eq!(
            (170..176)
                .map(|i| r.p.vm.vars.get((2, i)))
                .collect::<Vec<_>>(),
            [1, 0, 10, 0, 0, 0]
        );
        for slot in [7, 10, 15, 16, 17, 19, 0] {
            cold_line(&mut r, slot);
        }
        assert_eq!(r.p.title_state["campaign"]["buildings"][0]["info"], 1);
        assert_eq!(r.p.vm.vars.get((2, 30)), 1);
        assert_eq!(r.p.vm.vars.get((2, 170)), 0);
        r.click("office:prepara");
        r.click("advance");
        r.click("prepara:pick:0");
        r.click("modal:confirm");
        assert_eq!([161, 162].map(|i| r.p.vm.vars.get((2, i))), [1, 1]);
        for slot in [8, 11, 15, 16, 17, 19, 0] {
            cold_line(&mut r, slot);
        }
        assert_eq!(r.p.title_state["campaign"]["prepara_stock"][0], 1);
        assert_eq!(r.p.vm.vars.get((2, 30)), 2);
        for slot in [7, 8, 10, 11, 15, 16, 17, 19, 0] {
            assert_eq!(
                r.p.vm.vars.get((2, 800 + slot)),
                if matches!(slot, 7 | 8 | 10 | 11) {
                    1
                } else {
                    2
                }
            );
        }
    }

    #[test]
    fn weekly_decay_and_last_action_reset_are_separate_boundaries() {
        use crate::{campaign::CampaignState, rules::BuildSlot};
        let mut r = office_events();
        let t = &mut r.data.tables;
        t.weeks.extend([week(), week(), week()]);
        t.weeks[5].actionable = false;
        let mut c = CampaignState::new(t);
        let vm = &mut r.p.vm;
        c.begin_week(t, &mut vm.vars, &mut vm.rng);
        c.buildings[0].vigilance = 3;
        c.buildings[0].info = 2;
        c.buildings.push(BuildSlot {
            id: 2,
            force_open: -1,
            vigilance: 5,
            info: 2,
            rival_id: 3,
            ..Default::default()
        });
        for expected in [2, 1, 0, 0] {
            c.advance_week(t, &mut vm.vars, &mut vm.rng);
            assert_eq!(
                (c.buildings[0].vigilance, c.buildings[0].info),
                (expected, 2)
            );
        }
        assert_eq!(vm.vars.get((2, 37)), 4);
        let b = &mut c.buildings[0];
        b.vigilance = 7;
        b.rival_id = -1;
        b.rival_start_week = 3;
        vm.rng = aoi_core::vm::prng::Random::new(1);
        c.rank_week(t, &mut vm.vars, &mut vm.rng);
        assert_eq!(serde_json::to_value(&vm.rng).unwrap()["index"], 1);
        let [b, closed] = &c.buildings[..] else {
            panic!()
        };
        assert_eq!(
            (
                b.info,
                b.vigilance,
                b.rival_id,
                b.rival_start_week,
                b.sabotage
            ),
            (0, 0, 0, 0, 0)
        );
        assert_eq!((closed.info, closed.vigilance, closed.rival_id), (0, 5, 3));
    }

    #[test]
    fn weekly_long_stay_steals_only_placed_loot_and_preserves_draw_order() {
        use crate::{campaign::CampaignState, rules::TreaSlot, tables::TreasureDef};
        let mut r = office_events();
        let t = &mut r.data.tables;
        t.weeks.extend([week(), week(), week()]);
        for id in 1..=4 {
            t.treasures.push(TreasureDef {
                id,
                name: format!("Token {id}"),
                ..Default::default()
            });
        }
        let vm = &mut r.p.vm;
        t.anonymous_rivals.push(1);
        t.rivals.push(crate::tables::RivalDef {
            id: 1,
            name: "Team".into(),
            schedule_count: 0,
            targets: [0; 5],
            var_min: 0,
            var_max: 0,
            cap: 1000,
            base_gain: 0,
            difficulty: 0,
        });
        for (seed, age, hard, stolen, withdrawn, vigilance, draws) in [
            (1, 4, false, true, true, 0, 3),
            (1, 3, false, false, false, 0, 1),
            (4, 4, false, false, true, 0, 3),
            (6, 4, false, false, false, 4, 3),
            (3, 4, true, true, true, 0, 4),
        ] {
            let mut c = CampaignState::new(t);
            c.week = 4;
            c.buildings[0].rival_id = -1;
            c.buildings[0].rival_start_week = 4 - age;
            c.trea_slots = [(1, 1, 1), (2, 2, 0), (3, 1, 2), (4, 1, 1)]
                .map(|(tid, state, build_id)| TreaSlot {
                    tid,
                    state,
                    build_id,
                    ..Default::default()
                })
                .into();
            c.global_loot_counts.insert(1, 1);
            vm.vars.set((2, 30), 4);
            vm.vars.set((2, 37), 5);
            vm.vars.set((2, 90), 100);
            vm.vars.set((68, 5), i32::from(hard));
            vm.rng = aoi_core::vm::prng::Random::new(seed);
            c.rank_week(t, &mut vm.vars, &mut vm.rng);
            assert_eq!(
                c.trea_slots
                    .iter()
                    .filter(|s| s.state != 0)
                    .map(|s| s.tid)
                    .collect::<Vec<_>>(),
                if stolen {
                    vec![1, 2, 3]
                } else {
                    vec![1, 2, 3, 4]
                },
                "seed {seed}"
            );
            assert_eq!(c.rivals[0].points, if stolen { 200 } else { 0 });
            assert_eq!(c.sorted_ranking.iter().find(|row| row.0 == 1).unwrap().1, 0);
            assert_eq!(c.buildings[0].rival_id == 0, withdrawn);
            assert_eq!(c.buildings[0].vigilance, vigilance);
            assert_eq!(serde_json::to_value(&vm.rng).unwrap()["index"], draws);
        }
    }

    #[test]
    fn weekly_sabotage_forces_withdrawal_without_a_second_roll() {
        use crate::{campaign::CampaignState, rules::TreaSlot, tables::TreasureDef};
        let mut r = office_events();
        let t = &mut r.data.tables;
        for id in 1..=2 {
            t.treasures.push(TreasureDef {
                id,
                name: format!("Token {id}"),
                ..Default::default()
            });
        }
        t.protected_treasures.insert(2);
        let vm = &mut r.p.vm;
        for (seed, result, loot, state, draws) in [
            (1, 0, 1, 1, 0),
            (1, 1, 0, 0, 2),
            (1, 2, 1, 0, 2),
            (4, 1, 0, 1, 1),
        ] {
            let mut c = CampaignState::new(t);
            c.buildings[0].rival_id = 1;
            c.trea_slots = [1, 2]
                .map(|tid| TreaSlot {
                    tid,
                    state: 1,
                    build_id: 1,
                    ..Default::default()
                })
                .into();
            for (index, value) in [(170, 1), (175, 1), (454, result), (460, loot), (37, 2)] {
                vm.vars.set((2, index), value);
            }
            vm.rng = aoi_core::vm::prng::Random::new(seed);
            crate::raid::rival_vs_player(&mut c, t, &mut vm.vars, &mut vm.rng);
            assert_eq!(c.buildings[0].sabotage, 1);
            assert_eq!(c.trea_slots[0].state, state);
            assert_eq!(c.trea_slots[1].state, 1);
            c.rank_week(t, &mut vm.vars, &mut vm.rng);
            assert_eq!((c.buildings[0].sabotage, c.buildings[0].rival_id), (0, 0));
            let mut expected = aoi_core::vm::prng::Random::new(seed);
            for _ in 0..draws {
                expected.mt_next();
            }
            assert_eq!(vm.rng.mt_next(), expected.mt_next());
        }
    }

    #[test]
    fn rival_filter_is_independent_from_player_access() {
        use crate::{campaign::CampaignState, rules::TreaSlot, tables::TreasureDef};
        let mut r = office_events();
        let t = &mut r.data.tables;
        t.buildings[0].id = 23;
        t.buildings[0].flag = 150;
        t.treasures.push(TreasureDef {
            desc: String::new(),
            id: 1,
            name: "Token".into(),
            seasons: [1; 6],
            redistribute: false,
            points: 1,
            growth_points: 0,
            rank: 1,
            category: String::new(),
            placement_tags: String::new(),
            placement_rank: 0,
        });
        for (tag, access, expected) in [(0, 1, 0), (4, 1, -1), (4, 0, 0)] {
            let mut c = CampaignState::new(t);
            c.trea_slots.push(TreaSlot {
                tid: 1,
                state: 1,
                build_id: 23,
                floor: 1,
                gx: 1,
                gy: 1,
            });
            let vars = &mut aoi_core::vm::calc::Vars::default();
            vars.set((tag, 90), 1);
            vars.set((4, 150), access);
            c.begin_week(t, vars, &mut r.p.vm.rng);
            assert_eq!(c.buildings[0].is_open(), access == 1);
            assert_eq!(c.buildings[0].rival_id, expected);
        }
    }

    #[test]
    fn encounter_resumes_the_same_guard_and_single_card_play() {
        use crate::{
            campaign::{DeckCard, RaidState},
            tables::{RoomDef, RoomTypeDef},
        };
        let mut r = office_events();
        r.data.tables.rooms.push(RoomDef {
            id: 1,
            build_id: 1,
            floor: 1,
            guard_name: "Watch".into(),
            enc_rate: 100,
            ..Default::default()
        });
        for (id, name) in [(2, "Watch"), (3, "Rival")] {
            r.data.tables.room_types.push(RoomTypeDef {
                id,
                name: name.into(),
                success_percent: id * 10,
                ..Default::default()
            });
        }
        r.click("route:new_game");
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.screen = Screen::InfiltrationWnd;
        st.campaign.raid = Some(RaidState {
            build_id: 1,
            floor: 1,
            current_room_id: 1,
            hand: vec![DeckCard {
                instance_id: "one".into(),
                card_id: 1,
                power: 1000,
                enabled: true,
            }],
            selected_cards: vec!["one".into()],
            ..Default::default()
        });
        r.p.title_state = st.to_value().unwrap();
        for slot in [35, 36, 31, 32] {
            register(&mut r, slot, pause(slot));
        }
        r.data.scripts.get_mut("test35.box").unwrap()[0].code[0] = calc(0, "C364=3");
        r.click("raid:execute");
        assert_eq!(r.p.vm.vars.get((2, 350)), 2);
        for slot in [35, 36, 31, 32] {
            assert_eq!(r.p.vm.vars.get((2, 364)), 3);
            assert_eq!(
                r.p.title_state["campaign"]["raid"]["played_history"]
                    .as_array()
                    .unwrap()
                    .len(),
                usize::from(slot == 32)
            );
            assert!(r.send("raid:execute", Value::Null, None).is_err());
            cold_line(&mut r, slot);
        }
        assert_eq!(r.view().screen_id, "BuildResult");
        assert_eq!(r.p.title_state["campaign"]["total_points"], 300);
        assert_eq!(r.p.vm.vars.get((2, 360)), 1);
    }

    #[test]
    fn raid_launch_and_result_resume_once_for_each_outcome() {
        use crate::{campaign::DeckCard, tables::RoomDef};
        for (bid, result) in [(23, 0), (23, 1), (23, 2), (1, 0)] {
            let mut r = office_events();
            r.data.tables.buildings[0].id = bid;
            r.data.tables.rooms.push(RoomDef {
                id: 1,
                build_id: bid,
                floor: 1,
                ..Default::default()
            });
            r.click("route:new_game");
            let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
            st.campaign.deck.push(DeckCard {
                instance_id: "one".into(),
                card_id: 1,
                power: 10,
                enabled: true,
            });
            st.screen = Screen::OfficeMapView;
            r.p.title_state = st.to_value().unwrap();
            register(
                &mut r,
                9,
                vec![
                    branch(0, "C170==23", 2),
                    calc(1, "F151=1"),
                    op(
                        2,
                        Opcode::Host(host::opcode(0xb3).unwrap()),
                        vec![Arg::Integer(1)],
                    ),
                    op(3, Opcode::Text, vec![Arg::Text("Launch".into())]),
                    op(4, Opcode::Cr, vec![]),
                    op(5, Opcode::Exit, vec![]),
                ],
            );
            register(
                &mut r,
                33,
                vec![
                    branch(0, "C170==23 && C454==0", 2),
                    calc(1, "F152=1"),
                    op(2, Opcode::Text, vec![Arg::Text("Result".into())]),
                    op(3, Opcode::Cr, vec![]),
                    op(4, Opcode::Exit, vec![]),
                ],
            );
            register(&mut r, 30, pause(30));
            register(&mut r, 12, pause(12));
            register(&mut r, 15, pause(15));
            r.send("raid:launch", Value::Null, Some(&format!("bld_{bid}")))
                .unwrap();
            assert_eq!(r.p.vm.vars.get((4, 151)), i32::from(bid == 23));
            assert_eq!(r.p.vm.vars.get((2, 175)), 1);
            assert!(r.p.title_state["campaign"]["raid"].is_null());
            cold_line(&mut r, 9);
            cold_line(&mut r, 30);
            assert_eq!(r.view().screen_id, "InfiltrationWnd");
            let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
            assert_eq!(st.campaign.buildings[0].visited, 1);
            let raid = st.campaign.raid.as_mut().unwrap();
            raid.room_points = 12;
            raid.arrested = result == 2;
            if result != 1 {
                raid.collected_treasures.push(7);
            }
            r.p.title_state = st.to_value().unwrap();
            r.click("raid:retreat");
            assert_eq!(r.p.vm.vars.get((2, 454)), result);
            assert_eq!(
                r.p.vm.vars.get((4, 152)),
                i32::from(result == 0 && bid == 23)
            );
            let settled = r.p.title_state["campaign"].clone();
            assert!(settled["raid"].is_null());
            assert_eq!(settled["buildings"][0]["sabotage"], 0);
            assert_eq!(settled["total_points"], 12);
            assert_eq!(settled["loot_counts"]["7"] == 1, result == 0);
            cold_line(&mut r, 33);
            assert_eq!(r.view().screen_id, "BuildResult");
            assert_eq!(r.p.title_state["campaign"], settled);
            r.click("raid:finish");
            cold_line(&mut r, 12);
            let site = &r.p.title_state["campaign"]["buildings"][0];
            assert_eq!(site["sabotage"], 1);
            assert_eq!(site["vigilance"], 4);
            cold_line(&mut r, 15);
            assert_eq!(r.p.vm.vars.get((2, 454)), 0);
            let site = &r.p.title_state["campaign"]["buildings"][0];
            assert_eq!(site["sabotage"], 0);
            assert_eq!(site["rival_id"], 0);
            assert_eq!(r.p.title_state["campaign"]["total_points"], 12);
            assert_eq!(r.p.title_state["campaign"]["week"], 1);
        }
    }

    #[test]
    fn eligible_rank_is_sampled_before_increment_and_survives_later_drops() {
        use crate::rules::RivalRankingSlot;
        for (start, points, best) in [(116, 10, 1), (116, 0, 2), (92, 10, 1)] {
            let mut r = office_events();
            let t = &mut r.data.tables;
            t.buildings[0].id = 23;
            t.buildings[0].flag = 150;
            t.weeks = (0..=135)
                .map(|i| WeekDef {
                    season: if i >= 121 {
                        6
                    } else if i >= 97 {
                        5
                    } else {
                        4
                    },
                    actionable: matches!(i, 92 | 116 | 121..=134),
                    ..week()
                })
                .collect();
            t.calendar_commands.resize(136, Default::default());
            for i in [92, 116] {
                t.calendar_commands[i].banks[0].push(((4, 123), 1));
                t.calendar_commands[i + 1].banks[0].push(((4, 123), 0));
            }
            let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
            let c = &mut st.campaign;
            *c = crate::campaign::CampaignState::new(t);
            c.week = start;
            c.season_points = points;
            c.rivals.push(RivalRankingSlot {
                id: 1,
                points: 5,
                scheduled_weeks: vec![],
                override_flag: 0,
            });
            r.p.vm.vars.set((4, 30), 1);
            r.p.vm.vars.set((2, 750), 41);
            c.begin_week(t, &mut r.p.vm.vars, &mut r.p.vm.rng);
            register(
                &mut r,
                17,
                vec![
                    branch(0, "F123==1", 5),
                    branch(1, "C198<=C750", 3),
                    calc(2, "C750=C198"),
                    op(3, Opcode::Host(host::opcode(0x9b).unwrap()), vec![]),
                    calc(4, "C810+=1"),
                    op(5, Opcode::Exit, vec![]),
                ],
            );
            register(
                &mut r,
                1,
                vec![
                    branch(0, "C030>=117", 5),
                    branch(1, "C750!=1 || C030>=135", 3),
                    op(2, Opcode::Gotitle, vec![]),
                    calc(3, "F150=1"),
                    op(4, Opcode::Exit, vec![]),
                    op(5, Opcode::Exit, vec![]),
                ],
            );
            advance_campaign_week(&r.data, &mut st, &mut r.p, &mut r.profile).unwrap();
            r.p.title_state = st.to_value().unwrap();
            assert_eq!(r.view().screen_id, "RankingWnd");
            assert_eq!(r.p.vm.vars.get((4, 123)), 1);
            assert_eq!(r.p.vm.vars.get((2, 750)), best);
            if start == 92 {
                r.click("ranking:close");
                assert_eq!(r.p.vm.vars.get((2, 30)), 116);
                r.send("office:next_week", Value::Null, None).unwrap();
            }
            assert_eq!(
                [198, 199].map(|i| r.p.vm.vars.get((2, i))),
                [if start == 92 { 2 } else { best }, 116]
            );
            assert_eq!(r.p.vm.vars.get((2, 750)), best);
            r.click("ranking:close");
            assert_eq!(r.p.vm.vars.get((2, 810)), if start == 92 { 2 } else { 1 });
            assert_eq!(r.p.vm.vars.get((4, 123)), 0);
            assert_eq!(r.p.vm.vars.get((4, 151)), 0);
            if best == 1 {
                assert_eq!(r.view().screen_id, "OfficeWnd");
                assert_eq!(
                    [30, 36, 198].map(|i| r.p.vm.vars.get((2, i))),
                    [121, 121, 50]
                );
                assert_eq!(r.p.vm.vars.get((4, 150)), 1);
                assert_eq!(
                    r.p.title_state["campaign"]["buildings"][0]["open_week"],
                    118
                );
                for _ in 121..=134 {
                    r.send("office:next_week", Value::Null, None).unwrap();
                }
            }
            assert_eq!(r.view().screen_id, "Title");
            assert_eq!(r.p.vm.vars.get((2, 30)), if best == 1 { 135 } else { 117 });
        }
    }

    fn routing_map() -> Run {
        let mut r = office_events();
        r.data.tables.rooms.push(crate::tables::RoomDef {
            id: 1,
            build_id: 1,
            floor: 1,
            ..Default::default()
        });
        r.click("route:new_game");
        r.click("office:raid");
        r
    }

    #[test]
    fn routing_navigation_is_owned_by_the_visible_window() {
        use crate::campaign::{DeckCard, RaidState};
        for screen in [
            Screen::OfficeWnd,
            Screen::OfficeGatherMap,
            Screen::OfficeMapView,
            Screen::InfiltrationWnd,
            Screen::SaveLoadWnd,
            Screen::ExtraSound,
            Screen::ExtraCg,
            Screen::RankingWnd,
            Screen::BackLogWnd,
            Screen::Title,
        ] {
            for key in ["nav:left", "nav:right"] {
                let mut r = routing_map();
                let mut st = KaitouState::from_progress(&r.p).unwrap();
                st.screen = screen.clone();
                let left = key == "nav:left";
                if screen == Screen::ExtraCg {
                    st.extra_cg_page = usize::from(left);
                    r.data.tables.ex_cgs = (0..=crate::bp_extra::CG_PAGE)
                        .map(|i| crate::tables::ExCgDef {
                            file: format!("image{i}"),
                            flag: 0,
                        })
                        .collect();
                }
                if screen == Screen::RankingWnd {
                    st.office.page = usize::from(left);
                    st.campaign.ranking_published = true;
                    st.campaign.sorted_ranking = vec![(1, 1); crate::bp_records::RANKS + 1];
                }
                if screen == Screen::InfiltrationWnd {
                    st.campaign.raid = Some(RaidState {
                        build_id: 1,
                        floor: 1,
                        current_room_id: 1,
                        hand: (0..2)
                            .map(|i| DeckCard {
                                instance_id: i.to_string(),
                                card_id: 1,
                                power: 1,
                                enabled: true,
                            })
                            .collect(),
                        ..Default::default()
                    });
                }
                st.modal = if screen == Screen::SaveLoadWnd {
                    ModalState::SaveNoteInput {
                        slot: 0,
                        has_existing: false,
                    }
                } else {
                    ModalState::Confirm {
                        message: String::new(),
                        action: "confirm:nop".into(),
                    }
                };
                r.p.title_state = st.to_value().unwrap();
                assert!(!r.view().available_actions.contains(key));
                let before = json!(r.p);
                assert!(r.send(key, Value::Null, None).is_err(), "{screen:?} {key}");
                assert_eq!(json!(r.p), before);
                for target in ["map:confirm", "raid:launch", "raid:execute", "raid:retreat"] {
                    assert!(!r.view().available_actions.contains(target));
                    assert!(r.send(target, Value::Null, Some("bld_1")).is_err());
                    assert_eq!(json!(r.p), before);
                }
                st.modal = ModalState::None;
                r.p.title_state = st.to_value().unwrap();
                if matches!(screen, Screen::Title | Screen::BackLogWnd) {
                    assert!(!r.view().available_actions.contains(key));
                    assert!(r.send(key, Value::Null, None).is_err());
                    continue;
                }
                r.click(key);
                let after = KaitouState::from_progress(&r.p).unwrap();
                match screen {
                    Screen::RankingWnd => assert_eq!(after.office.page, usize::from(!left)),
                    Screen::ExtraCg => assert_eq!(after.extra_cg_page, usize::from(!left)),
                    Screen::OfficeWnd | Screen::OfficeGatherMap => {
                        assert_eq!(after.office.selected, Some(1))
                    }
                    Screen::OfficeMapView => assert_eq!(after.office.room, Some(0)),
                    Screen::InfiltrationWnd => {
                        assert_eq!(after.ui.hand_focus, Some(usize::from(left)));
                        assert_eq!(after.office.selected, None);
                    }
                    Screen::SaveLoadWnd => {
                        assert_eq!(after.saveload_page, if left { 9 } else { 1 })
                    }
                    Screen::ExtraSound => assert_eq!(after.sound_track, if left { 37 } else { 2 }),
                    _ => unreachable!(),
                }
            }
        }
    }

    #[test]
    fn routing_script_map_keeps_the_cursor_until_back() {
        for owner in [ScriptOwner::CampaignWeek, ScriptOwner::WeeklyEvent(9)] {
            let mut r = routing_map();
            for key in ["raid:launch", "map:confirm"] {
                assert!(r.view().available_actions.contains(key));
            }
            r.click("back");
            assert_eq!(r.view().screen_id, "OfficeWnd");
            r.click("office:raid");
            r.script(pause(9));
            r.p.boundary = Boundary::Custom("OfficeMapView".into());
            r.p.title_state["script_owner"] = json!(owner);
            let before = json!(r.p);
            for key in ["map:confirm", "raid:launch", "gather:pick"] {
                assert!(!r.view().available_actions.contains(key));
                assert!(r.send(key, Value::Null, Some("bld_1")).is_err());
                assert_eq!(json!(r.p), before);
            }
            r.click("back");
            assert_eq!(r.view().screen_id, "MessageWnd");
            assert_eq!(r.p.title_state["script_owner"], json!(owner));
            assert!(matches!(r.p.boundary, Boundary::Line(_)));
        }
    }

    #[test]
    fn routing_office_event_checkpoint_loads_the_office() {
        let mut r = office_events();
        r.click("route:new_game");
        r.click("office:tab_raid");
        assert!(!save_allowed(&r.p));
        r.click("advance");
        let st = KaitouState::from_progress(&r.p).unwrap();
        assert_eq!(st.screen, Screen::OfficeGatherMap);
        assert_eq!(st.nav_stack, [Screen::OfficeWnd]);
        assert!(save_allowed(&r.p));
        assert_eq!(r.p.checkpoint.as_deref(), Some("OfficeWnd"));
        let count = r.profile.global.next_auto;
        for a in ["open:save", "slot:select:0", "slot:commit", "modal:confirm"] {
            r.click(a);
        }
        r.profile = Profile::open(r._dir.path()).unwrap();
        r.p = Run::new(Screen::Title).p;
        for a in ["open:load", "slot:select:0", "slot:commit"] {
            r.click(a);
        }
        let st = KaitouState::from_progress(&r.p).unwrap();
        assert_eq!(st.screen, Screen::OfficeWnd);
        assert!(st.nav_stack.is_empty());
        assert_eq!(r.profile.global.next_auto, count);
    }

    #[test]
    fn routing_execute_rejects_without_touching_vm() {
        use crate::campaign::RaidState;
        for (pending, finished) in [(false, false), (true, false), (false, true)] {
            let mut r = Run::new(Screen::InfiltrationWnd);
            r.p.title_state["campaign"]["raid"] = json!(RaidState {
                pending_retreat_or_move: pending,
                finished,
                selected_cards: if pending || finished {
                    vec!["one".into()]
                } else {
                    vec![]
                },
                ..Default::default()
            });
            let mut st = KaitouState::from_progress(&r.p).unwrap();
            st.feedback = "prior".into();
            r.p.set_runtime(st);
            let before = json!(r.p);
            assert!(!r.view().available_actions.contains("raid:execute"));
            let action = SemanticAction {
                target: "raid:execute".into(),
                ..Default::default()
            };
            assert!(
                apply_session(
                    &r.data,
                    &mut r.p,
                    &mut r.profile,
                    &Default::default(),
                    &action
                )
                .is_err()
            );
            assert!(r.p.runtime::<KaitouState>().is_some());
            assert_eq!(before, json!(r.p));
        }
    }

    #[test]
    fn office_events_play_once_and_preserve_mode_and_campaign() {
        let mut r = office_events();
        r.click("route:new_game");
        assert_eq!(r.p.vm.vars.get((2, 600)), 1);
        let initial = r.p.title_state["campaign"].clone();
        for (action, screen, flag) in [
            ("office:tab_gather", Screen::OfficeGatherMap, 110),
            ("office:prepara", Screen::PreparaWnd, 111),
            ("office:tab_raid", Screen::OfficeGatherMap, 112),
        ] {
            let lines = r.p.history.len();
            r.click(action);
            assert_eq!(r.view().screen_id, "MessageWnd");
            validate_state(&r.p.title_state).unwrap();
            assert!(!save_allowed(&r.p));
            assert!(!r.view().available_actions.contains("open:save"));
            assert!(r.send("open:save", Value::Null, None).is_err());
            assert_eq!(r.p.vm.vars.get((4, flag)), 0);
            r.click("advance");
            assert_eq!(r.p.vm.vars.get((4, flag)), 1);
            for visit in 0..2 {
                if visit == 1 {
                    r.click(action);
                }
                let st = KaitouState::from_value(&r.p.title_state).unwrap();
                assert_eq!(st.screen, screen);
                assert_eq!(st.nav_stack, [Screen::OfficeWnd]);
                assert_eq!(st.script_owner, ScriptOwner::None);
                assert_eq!(st.office.raid, action == "office:tab_raid");
                assert_eq!(r.p.history.len(), lines + 1);
                assert_eq!(r.p.title_state["campaign"], initial);
                r.click("back");
                assert_eq!(r.view().screen_id, "OfficeWnd");
                assert!(save_allowed(&r.p));
            }
        }
    }

    #[test]
    fn office_events_skip_when_guard_condition_disabled() {
        let mut r = office_events();
        r.click("route:new_game");
        r.p.vm.vars.set((2, 600), 0);
        for (action, screen) in [
            ("office:tab_gather", "OfficeGatherMap"),
            ("office:prepara", "PreparaWnd"),
            ("office:tab_raid", "OfficeGatherMap"),
        ] {
            r.click(action);
            assert_eq!(r.view().screen_id, screen);
            r.click("back");
        }
        assert!(r.p.history.is_empty());
    }

    #[test]
    fn office_events_skip_when_optional_slot_unregistered() {
        let mut r = office_events();
        r.click("route:new_game");
        r.p.vm.boxes.remove(&4);
        r.click("office:gather");
        assert_eq!(r.view().screen_id, "OfficeGatherMap");
        r.p.vm.boxes.remove(&6);
        r.click("office:tab_raid");
        let st = KaitouState::from_value(&r.p.title_state).unwrap();
        assert!(st.office.raid);
        assert_eq!(st.nav_stack, [Screen::OfficeWnd]);
        assert!(r.p.history.is_empty());
    }

    #[test]
    fn office_events_error_and_rollback_when_registered_target_missing() -> Result<()> {
        use std::{collections::BTreeMap, fs};

        for (slot, owner, action, screen) in [
            (4, "OfficeEvent", "office:tab_gather", "OfficeWnd"),
            (19, "PreOffice", "route:new_game", "Title"),
        ] {
            let mut r = office_events();
            let name = format!("event{slot}.box");
            r.data.scripts.remove(&name).unwrap();
            let mut session = Session::new(
                Box::new(r.data),
                r.profile,
                Default::default(),
                Default::default(),
            )?;
            assert!(session.settings().auto_save);
            let click = |target: &str| SemanticAction {
                target: target.into(),
                ..Default::default()
            };
            assert!(session.dispatch(click("logo:skip")).diag.accepted);
            if slot == 4 {
                let diag = session.dispatch(click("route:new_game")).diag;
                assert!(diag.accepted, "{}", diag.reason);
            }
            let files = || {
                fs::read_dir(r._dir.path())
                    .unwrap()
                    .map(|entry| {
                        let path = entry.unwrap().path();
                        let bytes = fs::read(&path).unwrap();
                        (path, bytes)
                    })
                    .collect::<BTreeMap<_, _>>()
            };
            let before = session.observe();
            assert_eq!(before.projection.screen_id, screen);
            let saved = files();
            let diag = session.dispatch(click(action)).diag;
            assert!(!diag.accepted);
            for expected in [format!("slot {slot}"), name, owner.into()] {
                assert!(diag.reason.contains(&expected), "{}", diag.reason);
            }
            assert_eq!(
                serde_json::to_value(session.observe())?,
                serde_json::to_value(before)?
            );
            assert_eq!(files(), saved);
        }
        Ok(())
    }

    #[test]
    fn missing_registered_week_script_does_not_use_default() {
        let mut r = office_events();
        let script = r.data.scripts.remove("event1.box").unwrap();
        r.data.scripts.insert("bo0100.box".into(), script);
        let err = r.send("route:new_game", Value::Null, None).unwrap_err();
        assert!(err.to_string().contains("missing event1.box[0]"), "{err}");
    }

    #[test]
    fn boot_and_screen_music() {
        let mut r = Run::new(Screen::Logo);
        let p = Progress::default();
        assert_eq!(KaitouState::default().screen, Screen::Logo);
        assert_eq!(
            json!(initial_audio(&p)),
            json!([{"source":"logo","channel":"se","cue":"logo.wav"}])
        );
        let title = json!([{"channel":"stop-se","cue":""},{"channel":"bgm","cue":"2"}]);
        assert!(r.dispatch("tick", json!(89), None).unwrap().is_empty());
        assert_eq!(json!(r.dispatch("tick", json!(1), None).unwrap()), title);
        let mut send = |target| json!(r.dispatch(target, Value::Null, None).unwrap());
        assert_eq!(
            send("open:logo"),
            json!([{"channel":"stop-bgm","cue":""},{"source":"logo","channel":"se","cue":"logo.wav"}])
        );
        assert_eq!(send("logo:skip"), title);
        for action in ["title:hover:2", "open:option", "opt:tab_sys", "back"] {
            assert_eq!(send(action), json!([]));
        }
        r.profile.global.unlocked.insert("extra".into());
        for (target, cue) in [
            ("open:extra", "14"),
            ("extra:hint", ""),
            ("extra:back", ""),
            ("extra:cg", "11"),
            ("extra:back", "14"),
            ("extra:evnt", "11"),
            ("extra:back", "14"),
            ("extra:sound", ""),
            ("extra:bgm:stop", "stop"),
            ("extra:back", "14"),
            ("extra:back", "2"),
        ] {
            let result = r.dispatch(target, Value::Null, None).unwrap();
            match cue {
                "" => assert!(result.is_empty()),
                "stop" => assert_eq!(result[0].channel, "stop-bgm"),
                _ => assert_eq!(json!(result), json!([{"channel":"bgm","cue":cue}])),
            }
        }
    }

    #[test]
    fn office_events_survive_cold_load_and_picks_apply_once() {
        let mut r = office_events();
        for action in [
            "route:new_game",
            "office:gather",
            "advance",
            "back",
            "office:save",
            "slot:select:0",
            "slot:commit",
            "modal:confirm",
        ] {
            if action == "office:save" {
                r.p.vm.bgm = Some(8);
            }
            r.click(action);
        }
        let boxes = r.p.vm.boxes.clone();
        r.profile = Profile::open(r._dir.path()).unwrap();
        r.p = Run::new(Screen::Title).p;
        r.click("open:load");
        r.click("slot:select:0");
        assert_eq!(
            json!(r.dispatch("slot:commit", Value::Null, None).unwrap()),
            json!([{"channel":"bgm","cue":"8"}])
        );
        assert_eq!(r.p.vm.boxes, boxes);
        assert_eq!(r.p.vm.vars.get((4, 110)), 1);
        r.click("office:gather");
        assert_eq!(r.view().screen_id, "OfficeGatherMap");
        r.send("gather:pick", Value::Null, Some("bld_1")).unwrap();
        assert_eq!(r.view().screen_id, "OfficeWnd");
        assert_eq!(r.p.title_state["campaign"]["week"], 1);
        assert_eq!(r.p.title_state["campaign"]["buildings"][0]["info"], 1);
        r.click("office:prepara");
        assert_eq!(r.view().screen_id, "MessageWnd");
        r.click("advance");
        r.click("prepara:pick:0");
        r.click("modal:confirm");
        assert_eq!(r.view().screen_id, "OfficeWnd");
        assert_eq!(r.p.title_state["campaign"]["week"], 2);
        assert_eq!(r.p.title_state["campaign"]["prepara_stock"][0], 1);
        assert_eq!(r.p.history.len(), 2);
    }

    #[test]
    fn pre_office_defers_autosave_and_load_replaces_active_event() {
        let mut r = office_events();
        r.data.scripts.get_mut("event19.box").unwrap()[0]
            .code
            .extend([
                op(1, Opcode::Text, vec![Arg::Text("Mode".into())]),
                op(2, Opcode::Cr, vec![]),
            ]);
        r.click("route:new_game");
        assert_eq!(r.p.title_state["script_owner"], "PreOffice");
        assert!(!save_allowed(&r.p));
        assert!(r.profile.load(100).unwrap().is_none());
        r.click("advance");
        let saved = r.profile.load(100).unwrap().unwrap();
        assert!(save_allowed(&saved.progress));
        r.profile.save(0, "office".into(), &saved.progress).unwrap();
        for action in ["office:gather", "open:load", "slot:select:0", "slot:commit"] {
            r.click(action);
        }
        assert_eq!(r.view().screen_id, "OfficeWnd");
        assert_eq!(r.p.title_state["script_owner"], "None");
        for action in [
            "office:gather",
            "open:option",
            "open:title",
            "modal:confirm",
        ] {
            r.click(action);
        }
        assert_eq!(r.view().screen_id, "Title");
        assert_eq!(r.p.title_state["script_owner"], "None");
    }

    fn week_effect() -> Instruction {
        op(
            0,
            Opcode::Host(host::opcode(0x82).unwrap()),
            vec![Arg::Integer(1)],
        )
    }

    fn check_line(r: &mut Run, target: &str, n: usize) {
        assert!(r.view().available_actions.contains(target));
        let audio = r.dispatch(target, json!(1), None).unwrap();
        assert_eq!(audio.len(), 1);
        assert_eq!(audio[0].channel, "voice");
        assert_eq!(audio[0].cue, "cue");
        assert_eq!(r.view().screen_id, "MessageWnd");
        assert_eq!(r.p.history.len(), n);
        assert_eq!(r.p.history.last().unwrap().text, "First");
        assert_eq!(r.p.elapsed, 0);
        assert!(save_allowed(&r.p));
    }

    #[test]
    fn first_and_subsequent_weeks_suspend_before_dialogue() {
        let mut r = campaign(week_effect());
        for n in 1..=2 {
            assert_eq!(r.view().screen_id, "CalendarTransition");
            assert!(matches!(&r.p.boundary,Boundary::Custom(name) if name=="WeekEffect"));
            assert_eq!(r.p.history.len(), n - 1);
            check_line(&mut r, "calendar:confirm", n);
            assert!(r.send("calendar:confirm", Value::Null, None).is_err());
            r.click("advance");
            assert_eq!(r.view().screen_id, "OfficeWnd");
            assert_eq!(r.p.title_state["script_owner"], "None");
            if n == 1 {
                r.send("office:next_week", Value::Null, None).unwrap();
            }
        }
    }

    #[test]
    fn non_actionable_week_continues_to_next_script() {
        let mut r = campaign(week_effect());
        r.data.tables.weeks[0].actionable = false;
        check_line(&mut r, "back", 1);
        r.click("advance");
        assert_eq!(r.view().screen_id, "CalendarTransition");
        check_line(&mut r, "advance", 2);
        r.click("advance");
        assert_eq!(r.view().screen_id, "OfficeWnd");
    }

    #[test]
    fn effects_off_finishes_wait_on_first_tick() {
        for enabled in [false, true] {
            let mut r = campaign(op(0, Opcode::Wait, vec![Arg::Integer(50)]));
            r.click("open:option");
            r.click(if enabled { "opt:eff:on" } else { "opt:eff:off" });
            r.click("back");
            r.send("tick", json!(1), None).unwrap();
            assert_eq!(r.view().values["effect_on"], enabled);
            assert_eq!(matches!(r.p.boundary, Boundary::Wait(_)), enabled);
            assert_eq!(r.p.history.len(), usize::from(!enabled));
        }
    }

    #[test]
    fn read_status_and_backlog_window_follow_progress() {
        let mut r = Run::new(Screen::MessageWnd);
        assert_eq!(r.view().values["read_lamp_frame"], 0);
        r.p.was_read = true;
        assert_eq!(r.view().values["read_lamp_frame"], 1);
        r.p.history.resize(20, Default::default());
        r.click("open:backlog");
        for (target, start) in [
            ("backlog:up", 11),
            ("nav:up", 10),
            ("nav:l", 2),
            ("nav:l", 0),
            ("nav:r", 8),
            ("nav:down", 9),
            ("backlog:down", 10),
        ] {
            r.click(target);
            let v = r.view();
            assert_eq!(v.lists["backlog"].len(), 8);
            assert_eq!(v.lists["backlog"][0].instance_id, format!("log_{start}"));
        }
        assert!(r.p.title_state["ui"].get("backlog_scroll").is_none());
        r.click("back");
        r.click("open:backlog");
        assert_eq!(r.view().lists["backlog"][7].instance_id, "log_19");
    }

    #[test]
    fn gallery_navigation_respects_page_boundaries() {
        use crate::bp_extra::{CG_PAGE, EVENT_PAGE};
        use crate::tables::ExCgDef;
        let mut r = Run::new(Screen::ExtraMain);
        for i in 0..=CG_PAGE {
            r.data.tables.ex_cgs.push(ExCgDef {
                file: format!("image{i}"),
                flag: 0,
            });
        }
        for i in 0..=EVENT_PAGE {
            r.data.tables.ex_evnts_a.push(ExEvntDef {
                title: format!("scene{i}"),
                flag: 0,
                archive: "demo".into(),
                entry: 0,
                thumb: "*".into(),
            });
        }
        for (target, key) in [("extra:cg", "cg_page"), ("extra:evnt", "event_page")] {
            r.click(target);
            assert!(!r.view().available_actions.contains("nav:l"));
            r.click("nav:right");
            assert_eq!(r.view().lists[key].len(), 1);
            assert!(!r.view().available_actions.contains("nav:r"));
            r.click("nav:l");
            assert!(r.view().lists[key].len() > 1);
            r.click("extra:back");
        }
    }

    #[test]
    fn slot_and_sound_navigation() {
        let mut r = Run::new(Screen::SaveLoadWnd);
        for (target, slot) in [("nav:down", 0), ("nav:up", 9), ("nav:down", 0)] {
            r.click(target);
            assert_eq!(r.p.title_state["selected_slot"], slot);
        }
        for (target, page) in [
            ("nav:left", 9),
            ("nav:r", 0),
            ("nav:right", 1),
            ("nav:l", 0),
        ] {
            r.click(target);
            assert_eq!(r.p.title_state["saveload_page"], page);
            assert!(r.p.title_state["selected_slot"].is_null());
        }
        let mut r = Run::new(Screen::ExtraSound);
        for (key, track) in [
            ("nav:l", 37),
            ("nav:right", 1),
            ("nav:up", 37),
            ("nav:r", 1),
            ("nav:left", 37),
            ("nav:down", 1),
        ] {
            r.click(key);
            assert_eq!(r.p.title_state["sound_track"], track);
        }
        for channel in ["pause-bgm", "resume-bgm", "pause-bgm"] {
            let audio = r.dispatch("extra:bgm:pause", Value::Null, None).unwrap();
            assert_eq!(audio[0].channel, channel);
            assert_eq!(r.p.vm.bgm, Some(2));
        }
        r.click("nav:right");
        assert_eq!(r.p.title_state["ui"]["sound_paused"], false);
        assert_eq!(r.p.vm.bgm, Some(3));
    }

    #[test]
    fn wait_ticks_or_skips_once() {
        for action in ["tick", "advance", "ui:skip"] {
            let mut r = campaign(op(0, Opcode::Wait, vec![Arg::Integer(5)]));
            assert_eq!(r.view().values["wait_active"], true);
            assert!(!r.view().available_actions.contains("open:save"));
            if action == "ui:skip" {
                r.click(action);
            } else {
                r.send("tick", json!(4), None).unwrap();
                assert_eq!(r.p.elapsed, 4);
                assert!(r.p.history.is_empty());
            }
            check_line(
                &mut r,
                if action == "advance" {
                    "advance"
                } else {
                    "tick"
                },
                1,
            );
            assert_eq!(r.view().values["wait_active"], false);
        }
    }

    #[test]
    fn movie_waits_for_completion_or_skip() {
        for action in ["movie:complete", "movie:skip", "advance", "back"] {
            let mut r = campaign(op(0, Opcode::Movie, vec![Arg::Text("demo.wmv".into())]));
            r.send("tick", json!(500), None).unwrap();
            assert_eq!(r.view().values["movie_active"], true);
            assert_eq!(r.view().values["movie_file"], "demo.wmv");
            assert!(!r.view().available_actions.contains("open:save"));
            check_line(&mut r, action, 1);
            assert_eq!(r.view().values["movie_active"], false);
            assert_eq!(r.view().values["movie_file"], "");
            assert!(r.send("movie:complete", Value::Null, None).is_err());
            assert_eq!(r.p.history.len(), 1);
        }
    }

    #[test]
    fn consecutive_movies_reject_stale_callbacks() {
        for action in ["movie:complete", "movie:skip"] {
            let mut r = campaign(op(0, Opcode::Movie, vec![Arg::Text("first".into())]));
            r.data.scripts.get_mut("bo0100.box").unwrap()[0].code[1] =
                op(1, Opcode::Movie, vec![Arg::Text("second".into())]);
            let first = r.view().values["media_request_id"].clone();
            r.send(action, first.clone(), None).unwrap();
            let second = r.view().values["media_request_id"].clone();
            assert_ne!(first, second);
            assert!(r.send("movie:complete", first, None).is_err());
            assert_eq!(r.view().values["movie_file"], "second");
            assert!(r.p.history.is_empty());
            r.send("movie:complete", second, None).unwrap();
            assert_eq!(r.p.history.len(), 1);
        }
    }

    #[test]
    fn script_windows_resume_and_interactive_windows_return() {
        let mut r = campaign(instruction(Opcode::Host(host::opcode(0x9b).unwrap())));
        assert_eq!(r.view().screen_id, "RankingWnd");
        check_line(&mut r, "ranking:close", 1);
        r.click("advance");
        assert_eq!(r.view().screen_id, "OfficeWnd");
        r.click("office:ranking");
        r.click("back");
        assert_eq!(r.view().screen_id, "OfficeWnd");
        assert_eq!(r.p.history.len(), 1);
        let mut r = campaign(week_effect());
        r.p.boundary = Boundary::Custom("OfficeMapView".into());
        r.p.title_state["screen"] = json!("OfficeMapView");
        r.p.title_state["office"]["raid"] = json!(true);
        check_line(&mut r, "back", 1);
        assert_eq!(r.p.title_state["office"]["raid"], false);
    }

    #[test]
    fn replay_wait_movie_restores_backup() {
        let mut r = Run::new(Screen::ExtraEvnt);
        r.data.tables.ex_evnts_a.push(ExEvntDef {
            title: "Event".into(),
            flag: 0,
            archive: "demo".into(),
            entry: 0,
            thumb: "*".into(),
        });
        r.profile.global.unlocked.insert("demo".into());
        r.script(vec![
            op(0, Opcode::Wait, vec![Arg::Integer(1)]),
            op(1, Opcode::Movie, vec![Arg::Text("demo.wmv".into())]),
        ]);
        let mut before = serde_json::to_value(&r.p).unwrap();
        r.send("extra:evnt_play", Value::Null, Some("evnt_0"))
            .unwrap();
        assert_eq!(r.p.title_state["script_owner"], "ExtraReplay");
        assert!(matches!(r.p.boundary, Boundary::Wait(1)));
        r.p.vm.vars.global.insert(99, 1);
        r.send("tick", json!(1), None).unwrap();
        assert!(matches!(r.p.boundary, Boundary::Movie(_)));
        assert_eq!(r.p.vm.vars.global.get(&99), Some(&1));
        let replay_id = r.p.media_request_id;
        before["media_request_id"] = json!(replay_id);
        r.click("movie:complete");
        assert_eq!(r.view().screen_id, "ExtraEvnt");
        assert_eq!(serde_json::to_value(&r.p).unwrap(), before);
        assert!(!r.profile.global.vars.contains_key(&99));

        install_campaign(
            &mut r,
            op(0, Opcode::Movie, vec![Arg::Text("opening".into())]),
        );
        r.send("route:new_game", Value::Null, None).unwrap();
        assert!(matches!(r.p.boundary, Boundary::Movie(_)));
        let campaign_id = r.p.media_request_id;
        assert!(campaign_id > replay_id);
        assert!(r.send("movie:complete", json!(replay_id), None).is_err());
        r.send("movie:complete", json!(campaign_id), None).unwrap();
        assert_eq!(r.p.history.len(), 1);
    }

    #[test]
    fn weekly_save_restores_owner_including_legacy_lines() {
        let mut r = campaign(week_effect());
        r.click("calendar:confirm");
        for action in [
            "open:save",
            "slot:select:0",
            "slot:commit",
            "modal:confirm",
            "back",
        ] {
            r.click(action);
        }
        let mut saved = r.profile.load(0).unwrap().unwrap().progress;
        let st = KaitouState::from_value(&saved.title_state).unwrap();
        assert_eq!(st.script_owner, ScriptOwner::CampaignWeek);
        assert_eq!(st.screen, Screen::MessageWnd);
        assert!(st.nav_stack.is_empty());
        saved
            .title_state
            .as_object_mut()
            .unwrap()
            .remove("script_owner");
        r.profile.save(1, "legacy".into(), &saved).unwrap();
        r.p.media_request_id = 12;
        for slot in ["slot:select:0", "slot:select:1"] {
            r.click("open:load");
            r.click(slot);
            r.click("slot:commit");
            assert_eq!(r.p.media_request_id, 12);
            assert_eq!(r.p.title_state["script_owner"], "CampaignWeek");
            r.click("advance");
            assert_eq!(r.view().screen_id, "OfficeWnd");
        }
    }

    #[test]
    fn choice_restores_replay_or_enters_ranking() {
        let mut r = Run::new(Screen::ExtraEvnt);
        r.data.tables.ex_evnts_a.push(ExEvntDef {
            title: "Event".into(),
            flag: 0,
            archive: "demo".into(),
            entry: 0,
            thumb: "*".into(),
        });
        let choice = |pc| Instruction {
            operands: [Arg::Integer(pc), Arg::Text("Next".into()), Arg::Omitted]
                .map(|value| Operand {
                    tag: 0,
                    value,
                    indirect: vec![],
                })
                .into(),
            ..instruction(Opcode::Select)
        };
        r.script(vec![choice(1)]);
        r.profile.global.unlocked.insert("demo".into());
        let before = serde_json::to_value(&r.p).unwrap();
        r.send("extra:evnt_play", Value::Null, Some("evnt_0"))
            .unwrap();
        assert_eq!(r.p.route, "extra_replay");
        r.send("choose", Value::Null, Some("choice_0")).unwrap();
        assert_eq!(r.view().screen_id, "ExtraEvnt");
        assert_eq!(serde_json::to_value(&r.p).unwrap(), before);

        let mut r = Run::new(Screen::MessageWnd);
        r.data.tables.weeks.push(week());
        r.p.title_state["script_owner"] = json!(ScriptOwner::CampaignWeek);
        r.script(vec![
            choice(2),
            Instruction {
                pc: 1,
                end_pc: 2,
                ..instruction(Opcode::Cr)
            },
            Instruction {
                pc: 2,
                end_pc: 3,
                ..instruction(Opcode::Host(host::opcode(0x9b).unwrap()))
            },
        ]);
        r.click("advance");
        assert!(!r.view().available_actions.contains("advance"));
        assert!(r.view().available_actions.contains("choose"));
        assert_eq!(
            r.send("advance", Value::Null, None)
                .unwrap_err()
                .to_string(),
            "choice required"
        );
        assert!(r.send("choose", Value::Null, Some("choice_1")).is_err());
        r.send("choose", Value::Null, Some("choice_0")).unwrap();
        assert_eq!(r.view().screen_id, "RankingWnd");
        r.click("back");
        assert_eq!(r.view().screen_id, "OfficeWnd");
    }

    #[test]
    fn popup_selection_and_dialogue_have_distinct_recovery() -> Result<()> {
        let mut r = Run::new(Screen::MessageWnd);
        let arg = |value| Operand {
            value,
            tag: 0,
            indirect: vec![],
        };
        r.script(vec![
            Instruction {
                operands: vec![arg(Arg::Text("A\nB".into())), arg(Arg::Variable(7))],
                ..instruction(Opcode::Popsel)
            },
            Instruction {
                pc: 1,
                end_pc: 2,
                operands: vec![arg(Arg::Text("prompt".into()))],
                ..instruction(Opcode::Popup)
            },
            Instruction {
                pc: 2,
                end_pc: 3,
                ..instruction(Opcode::Cr)
            },
        ]);
        r.click("advance");
        let policy = StreamerPolicy {
            active: true,
            sensitive: ["demo#0", "demo#1", "demo#3"].map(String::from).into(),
            ..Default::default()
        };
        let view =
            |r: &Run| project_session(&r.data, &r.p, &r.profile, &policy, &Default::default());
        let v = view(&r);
        assert!(v.available_actions.contains("choose") && !v.available_actions.contains("advance"));
        assert_eq!(v.variants["has_choices"], "on");
        assert_eq!(v.lists["choices"][1].label, "[Hidden]");
        assert_eq!(
            r.send("advance", Value::Null, None)
                .unwrap_err()
                .to_string(),
            "choice required"
        );
        assert!(r.send("choose", Value::Null, Some("choice_2")).is_err());
        r.send("choose", Value::Null, Some("choice_1"))?;
        assert_eq!(r.p.vm.vars.get((0, 7)), 1);
        assert_eq!(r.view().values["dialogue"], "prompt");
        assert_eq!(view(&r).values["dialogue"], "[Hidden]");
        r.click("advance");
        let Boundary::Line(line) = &mut r.p.boundary else {
            panic!()
        };
        line.speaker = "Actor".into();
        let v = view(&r);
        assert_eq!(v.values["speaker"], "[Hidden]");
        assert!(v.available_actions.contains("advance") && !v.available_actions.contains("choose"));
        Ok(())
    }

    #[test]
    fn cached_slot_selection_revalidates_on_restore() -> Result<()> {
        let mut r = Run::new(Screen::MessageWnd);
        r.script(vec![instruction(Opcode::Cr)]);
        r.click("advance");
        r.profile
            .save_with_timestamp(1, "memo".into(), &r.p, Some(1234567890))?;
        std::fs::write(r._dir.path().join("slot_02.json"), b"{")?;
        let mut session = Session::new(
            Box::new(r.data),
            r.profile,
            Default::default(),
            Default::default(),
        )?;
        let action = |target: &str| SemanticAction {
            target: target.into(),
            ..Default::default()
        };
        for target in ["logo:skip", "open:load", "slot:select:1"] {
            assert!(session.dispatch(action(target)).diag.accepted);
        }
        let before = session.observe().projection;
        assert!(
            before.values["selected_slot_info"]
                .as_str()
                .unwrap()
                .contains("memo")
        );
        assert!(!before.lists["slots"][2].enabled);
        let hidden = session.set_streamer(true);
        assert!(!serde_json::to_string(&hidden)?.contains("memo"));
        assert_eq!(
            serde_json::to_value(session.set_streamer(false).projection)?,
            serde_json::to_value(&before)?
        );
        for i in 0..10 {
            std::fs::write(r._dir.path().join(format!("slot_{i:02}.json")), b"{")?;
        }
        std::fs::write(r._dir.path().join("auto_09.json"), b"{")?;
        assert!(session.dispatch(action("slot:select:0")).diag.accepted);
        let selected = session.dispatch(action("slot:select:1"));
        assert!(selected.diag.accepted);
        assert_eq!(
            serde_json::to_value(selected.view.projection)?,
            serde_json::to_value(before)?
        );
        assert!(!session.dispatch(action("slot:commit")).diag.accepted);
        Ok(())
    }

    #[test]
    fn hidden_notes_survive_empty_confirmations() -> Result<()> {
        let mut r = Run::new(Screen::MessageWnd);
        r.script(vec![instruction(Opcode::Cr)]);
        r.click("advance");
        r.profile.save(1, "SecretNote".into(), &r.p)?;
        let mut session = Session::new(
            Box::new(r.data),
            r.profile,
            StreamerPolicy {
                active: true,
                ..Default::default()
            },
            Default::default(),
        )?;
        let mut send = |target: &str, value: Value| {
            let result = session.dispatch(SemanticAction {
                target: target.into(),
                value,
                ..Default::default()
            });
            assert!(result.diag.accepted, "{target}: {}", result.diag.reason);
            assert!(
                !serde_json::to_string(&result.view)
                    .unwrap()
                    .contains("SecretNote")
            );
            assert!(
                !result.view.projection.values.contains_key("dialogue")
                    || result.view.projection.screen_id == "MessageWnd"
            );
            result.view.projection
        };
        for target in [
            "logo:skip",
            "open:load",
            "slot:select:1",
            "slot:commit",
            "open:save",
            "slot:select:1",
        ] {
            send(target, Value::Null);
        }
        for value in [json!(""), Value::Null] {
            let v = send("slot:commit", Value::Null);
            assert_eq!(v.values["popup_input_default"], "");
            send("modal:confirm", value);
            assert_eq!(
                Profile::open(r._dir.path())?.load(1)?.unwrap().note,
                "SecretNote"
            );
        }
        Ok(())
    }

    #[test]
    fn corrupt_future_and_invalid_vm_slots_are_unavailable() -> Result<()> {
        let mut r = Run::new(Screen::MessageWnd);
        r.script(vec![instruction(Opcode::Cr)]);
        r.click("advance");
        std::fs::write(r._dir.path().join("slot_02.json"), b"{")?;
        let mut saved = r.p.clone();
        saved.vm.jump(42);
        r.profile.save(3, String::new(), &saved)?;
        saved = r.p.clone();
        saved.title_state["schema_version"] = json!(2);
        assert!(validate_state(&saved.title_state).is_err());
        r.profile.save(4, String::new(), &saved)?;
        saved.title_state["schema_version"] = json!(0);
        validate_state(&saved.title_state)?;
        saved
            .title_state
            .as_object_mut()
            .unwrap()
            .remove("schema_version");
        assert_eq!(
            KaitouState::from_value(&saved.title_state)?.schema_version,
            1
        );
        for target in ["open:load", "open:save"] {
            r.click(target);
            let v = r.view();
            assert_eq!(v.lists["slots"][0].enabled, target == "open:save");
            for (n, row) in v.lists["slots"].iter().enumerate().take(5).skip(2) {
                assert_eq!(row.label, format!("セーブ {n:02} [破損データ]"));
                assert!(!row.enabled);
                r.p.title_state["selected_slot"] = json!(n);
                assert!(!r.view().available_actions.contains("slot:commit"));
                assert!(r.send("slot:commit", Value::Null, None).is_err());
            }
            r.click("back");
        }
        Ok(())
    }

    #[test]
    fn natural_gallery_flags_survive_reopen_and_replay_is_isolated() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let open = || -> Result<Session> {
            let mut r = Run::new(Screen::Title);
            install_campaign(&mut r, op(0, Opcode::Calc, vec![Arg::Text("FG5=1".into())]));
            r.data.tables.weeks.truncate(1);
            r.data.tables.weeks[0].actionable = false;
            let bg = |pc, opcode, name: &str| {
                let mut i = op(pc, opcode, vec![Arg::Text(name.into()), Arg::Omitted]);
                i.operands[0].tag = 0x88;
                i
            };
            for (file, flag) in [
                ("first.agf", 20),
                ("second.agf", 21),
                ("paired.agf", 21),
                ("locked.agf", 22),
                ("FIRST.AGF", 23),
            ] {
                r.data.tables.ex_cgs.push(crate::tables::ExCgDef {
                    file: file.into(),
                    flag,
                });
            }
            let week = &mut r.data.scripts.get_mut("bo0100.box").unwrap()[0].code;
            week.truncate(1);
            week.extend([
                bg(1, Opcode::Bgset, "First.AGF"),
                bg(2, Opcode::Bgseto, "SECOND.agf"),
                bg(3, Opcode::Bgset, "locked"),
                bg(4, Opcode::Bgset, "scenery.agf"),
                op(5, Opcode::Cr, vec![]),
            ]);
            r.script(vec![
                op(0, Opcode::Calc, vec![Arg::Text("FG6=1".into())]),
                bg(1, Opcode::Bgset, "locked.agf"),
                op(2, Opcode::Cr, vec![]),
            ]);
            for flag in [5, 5, 6] {
                r.data.tables.ex_evnts_b.push(ExEvntDef {
                    title: format!("Scene {flag}"),
                    flag,
                    archive: "demo".into(),
                    entry: 0,
                    thumb: "*".into(),
                });
            }
            Session::new(
                Box::new(r.data),
                Profile::open(dir.path())?,
                Default::default(),
                Default::default(),
            )
        };
        let send = |s: &mut Session, target: &str, item: Option<&str>| {
            let step = s.dispatch(SemanticAction {
                target: target.into(),
                item_id: item.map(str::to_owned),
                ..Default::default()
            });
            assert!(step.diag.accepted, "{target}: {}", step.diag.reason);
            step.view.projection
        };
        let mut s = open()?;
        send(&mut s, "logo:skip", None);
        assert_eq!(send(&mut s, "route:new_game", None).screen_id, "MessageWnd");
        assert_eq!(send(&mut s, "advance", None).screen_id, "Title");
        drop(s);
        let before = Profile::open(dir.path())?.global;
        for flag in [5, 20, 21] {
            assert_eq!(before.vars[&((68 << 16) | flag)], 1);
        }
        for flag in [6, 22, 23] {
            assert!(!before.vars.contains_key(&((68 << 16) | flag)));
        }
        let mut s = open()?;
        let check_gallery = |s: &mut Session| {
            let gallery = send(s, "extra:cg", None);
            assert_eq!(
                gallery.lists["cg_page"]
                    .iter()
                    .map(|row| row.enabled)
                    .collect::<Vec<_>>(),
                [true, true, true, false, false]
            );
            send(s, "extra:back", None);
        };
        send(&mut s, "logo:skip", None);
        send(&mut s, "open:extra", None);
        check_gallery(&mut s);
        send(&mut s, "extra:evnt_b", None);
        let page = s.observe().projection;
        assert_eq!(
            page.lists["event_page"]
                .iter()
                .map(|row| row.enabled)
                .collect::<Vec<_>>(),
            [true, true, false]
        );
        assert!(
            !s.dispatch(SemanticAction {
                target: "extra:evnt_play".into(),
                item_id: Some("evnt_2".into()),
                ..Default::default()
            })
            .diag
            .accepted
        );
        assert_eq!(
            send(&mut s, "extra:evnt_play", Some("evnt_1")).screen_id,
            "MessageWnd"
        );
        assert_eq!(Profile::open(dir.path())?.global.vars, before.vars);
        let restored = send(&mut s, "advance", None);
        assert_eq!(restored.screen_id, "ExtraEvnt");
        assert_eq!(restored.values, page.values);
        assert!(!restored.lists["event_page"][2].enabled);
        send(&mut s, "extra:back", None);
        check_gallery(&mut s);
        assert_eq!(
            serde_json::to_value(Profile::open(dir.path())?.global)?,
            serde_json::to_value(before)?
        );
        Ok(())
    }

    #[test]
    fn weekly_outcomes_do_not_unlock_gallery() -> Result<()> {
        use super::super::tables::ExCgDef;
        for outcome in [1, 2, 3, 4] {
            let mut r = Run::new(Screen::BuildResult);
            r.p.title_state["ui"]["outcome"] = json!(outcome);
            for week in 1..=2 {
                r.data.tables.weeks.push(WeekDef {
                    calendar_week: week - 1,
                    banner_idx: None,
                    year: 1,
                    month: 1,
                    week_of_month: week,
                    season: 1,
                    actionable: true,
                    label: "Week".into(),
                });
            }
            r.script(vec![instruction(Opcode::Cr)]);
            r.p.vm.boxes.insert(1, "demo.box".into());
            r.send("raid:finish", Value::Null, None)?;
            assert!(r.profile.global.unlocked.is_empty());
            r.p.title_state["screen"] = json!("Title");
            assert!(!r.view().available_actions.contains("open:extra"));
            r.profile.global.unlocked.insert("extra".into());
            r.profile.global.vars.insert(68 << 16, 1);
            for flag in [0, 5] {
                r.data.tables.ex_cgs.push(ExCgDef {
                    file: format!("image{flag}"),
                    flag,
                });
                r.data.tables.ex_evnts_a.push(ExEvntDef {
                    title: "Scene".into(),
                    flag: if flag == 0 { 0 } else { 6 },
                    archive: "demo.box".into(),
                    entry: 0,
                    thumb: "image".into(),
                });
            }
            r.click("open:extra");
            r.click("extra:cg");
            assert!(
                r.view().lists["cg_page"]
                    .iter()
                    .all(|i| !i.enabled && i.thumbnail.is_none())
            );
            assert!(r.send("extra:cg_view", Value::Null, Some("cg_0")).is_err());
            r.profile.global.vars.insert((68 << 16) | 5, 1);
            assert!(r.view().lists["cg_page"][1].enabled);
            r.click("extra:back");
            r.click("extra:evnt");
            assert!(
                r.view().lists["extra_evnts"]
                    .iter()
                    .all(|i| !i.enabled && i.thumbnail.is_none() && i.label.ends_with("[Locked]"))
            );
            assert!(
                r.send("extra:evnt_play", Value::Null, Some("evnt_0"))
                    .is_err()
            );
            r.profile.global.vars.insert((68 << 16) | 6, 1);
            let v = r.view();
            assert!(!v.lists["event_page"][0].enabled);
            assert!(v.lists["event_page"][1].thumbnail.is_some());
            r.send("extra:evnt_play", Value::Null, Some("evnt_1"))?;
        }
        Ok(())
    }

    #[test]
    fn binding_capture_and_direct_binding_apply_together() {
        let mut r = Run::new(Screen::OptionWnd);
        r.p.checkpoint = Some("OfficeWnd".into());
        r.p.boundary = Boundary::Custom("OfficeWnd".into());
        r.profile.save(1, String::new(), &r.p).unwrap();
        r.click("option:keyconfig");
        assert_eq!(r.view().values["keyconfig:tab:0"], false);
        assert_eq!(r.view().values["opt:automouse:off"], true);
        r.click("opt:automouse:on");
        assert_eq!(r.view().values["opt:automouse:on"], true);
        r.click("keyconfig:tab:2");
        r.click("keyconfig:binding:0");
        assert_eq!(r.view().values["keyconfig_listening"], 0);
        r.send("keyconfig:rebind:0", "KeyZ".into(), None).unwrap();
        assert!(r.view().values["keyconfig_listening"].is_null());
        r.click("keyconfig:rebind:1");
        assert_eq!(r.view().values["keyconfig_listening"], 1);
        r.send("keyconfig:rebind:1", "Escape".into(), None).unwrap();
        r.send("keyconfig:rebind:2", "Space".into(), None).unwrap();
        r.click("keyconfig:apply");
        let v = r.view();
        assert_eq!(v.values["key_bindings"][0], "KeyZ");
        assert_eq!(v.values["key_bindings"][1], "Escape");
        assert_eq!(v.values["key_bindings"][2], "Space");
        r.profile = Profile::open(r._dir.path()).unwrap();
        assert_eq!(r.profile.settings.key_tab, 2);
        r.p.title_state["screen"] = json!("Title");
        r.click("open:load");
        r.click("slot:select:1");
        r.click("slot:commit");
        assert_eq!(r.p.title_state["ui"]["bindings"][2][0], "KeyZ");
        assert_eq!(r.view().values["key_bindings"][0], "KeyZ");
        r.click("office:option");
        r.click("option:keyconfig");
        assert_eq!(r.view().values["binding_1"], "Escape");
    }

    fn synthetic_game() -> Result<(tempfile::TempDir, Session)> {
        let dir = tempfile::tempdir()?;
        let mut data = Data::default();
        let code = (0..160)
            .map(|pc| {
                if pc % 2 == 0 {
                    op(pc, Opcode::Text, vec![Arg::Text("Sample".into())])
                } else {
                    op(pc, Opcode::Cr, vec![])
                }
            })
            .collect();
        data.scripts.insert(
            "pro.box".into(),
            vec![Script {
                path: "sample".into(),
                code,
            }],
        );
        let g = Session::new(
            Box::new(data),
            Profile::open(dir.path())?,
            Default::default(),
            Default::default(),
        )?;
        Ok((dir, g))
    }
    fn send(g: &mut Session, target: &str) {
        let step = g.dispatch(SemanticAction {
            target: target.into(),
            value: json!(1),
            ..Default::default()
        });
        assert!(step.diag.accepted, "{target} {}", step.diag.reason);
    }
    #[test]
    #[ignore]
    fn synthetic_dispatch_cost() -> Result<()> {
        for (target, setup) in [
            ("tick", &[][..]),
            ("advance", &["logo:skip", "route:prologue"]),
            ("nav:right", &["logo:skip", "open:load"]),
        ] {
            let mut samples = Vec::new();
            for _ in 0..21 {
                let (_dir, mut g) = synthetic_game()?;
                for a in setup {
                    send(&mut g, a)
                }
                for _ in 0..10 {
                    send(&mut g, target)
                }
                let start = std::time::Instant::now();
                for _ in 0..60 {
                    send(&mut g, target)
                }
                samples.push(start.elapsed().as_nanos() / 60);
                let view = g.observe().projection;
                match target {
                    "tick" => assert_eq!(view.values["logo_frame"], 23),
                    "advance" => assert_eq!(view.screen_id, "MessageWnd"),
                    "nav:right" => assert_eq!(view.values["cursor_page"], 0),
                    _ => unreachable!(),
                }
            }
            samples.sort();
            eprintln!("{target} {} ns", samples[10]);
        }
        Ok(())
    }

    #[test]
    fn ordinary_dispatch_avoids_state_json() -> Result<()> {
        use crate::state::state_io::COUNTS;
        let (_dir, mut g) = synthetic_game()?;
        COUNTS.set((0, 0));
        for a in [
            "tick",
            "logo:skip",
            "title:hover:1",
            "open:load",
            "nav:right",
            "back",
            "route:prologue",
            "advance",
        ] {
            send(&mut g, a)
        }
        assert_eq!(COUNTS.get(), (0, 0));
        let mut progress = Progress::default();
        progress.set_runtime(KaitouState::default());
        let wire = json!(progress);
        KaitouState::from_value(&wire["title_state"])?;
        assert_eq!(COUNTS.get(), (1, 1));
        Ok(())
    }
}
