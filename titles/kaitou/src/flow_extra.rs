use super::{
    Data,
    bp_extra::{CG_PAGE, EVENT_PAGE},
    script_flow,
    state::{KaitouState, Screen, ScriptOwner, TitleGlobal},
};
use aoi_core::{
    adapter::Result,
    blueprint::MediaId,
    profile::{Profile, Progress},
    session::{AudioCmd, ListItem, SemanticAction, TitleProjection},
    streamer::StreamerPolicy,
    text::Translations,
};

fn unlocked(profile: &Profile, file: &str, flag: u16) -> bool {
    (flag != 0
        && profile
            .global
            .vars
            .get(&((68 << 16) | u32::from(flag)))
            .copied()
            .unwrap_or_default()
            != 0)
        || profile.global.unlocked.contains(file)
}
fn event_unlocked(profile: &Profile, ev: &super::tables::ExEvntDef) -> bool {
    unlocked(profile, &format!("{}:{}", ev.archive, ev.entry), ev.flag)
        || profile.global.unlocked.contains(&ev.archive)
}

fn thumbnail(data: &Data, file: &str) -> MediaId {
    let archive = if data.assets.contains(&("sam".into(), file.into()))
        || !data.assets.contains(&("ev".into(), file.into()))
    {
        "sam"
    } else {
        "ev"
    };
    MediaId {
        archive: archive.into(),
        entry: file.into(),
    }
}

// Page items and their catalog entries coexist in the same snapshot.
fn catalog(mut rows: Vec<ListItem>) -> Vec<ListItem> {
    for row in &mut rows {
        row.instance_id.insert_str(0, "catalog_");
    }
    rows
}

fn item_index(action: &SemanticAction, prefix: &str) -> Option<usize> {
    let id = action.item_id.as_deref()?;
    id.strip_prefix("catalog_")
        .unwrap_or(id)
        .strip_prefix(prefix)?
        .parse()
        .ok()
}

fn counters(
    values: &mut std::collections::BTreeMap<String, serde_json::Value>,
    unlocked: usize,
    total: usize,
) {
    let percent = unlocked * 100 / total.max(1);
    values.insert("completion".into(), percent.into());
    for (key, n) in [
        ("unlocked_str", unlocked),
        ("total_str", total),
        ("completion_str", percent),
    ] {
        values.insert(key.into(), format!("{n:3}").into());
    }
}

pub fn populate_projection(
    data: &Data,
    st: &KaitouState,
    profile: &Profile,
    policy: &StreamerPolicy,
    modal_open: bool,
    translations: &Translations,
    proj: &mut TitleProjection,
) {
    let avail = &mut proj.available_actions;
    let lists = &mut proj.lists;

    let t = &data.tables;

    if !modal_open {
        if matches!(
            st.screen,
            Screen::ExtraMain
                | Screen::ExtraCg
                | Screen::ExtraEvnt
                | Screen::ExtraHint
                | Screen::ExtraSound
        ) {
            avail.insert("extra:back".into());
        }
        match st.screen {
            Screen::ExtraMain => {
                for a in [
                    "back",
                    "extra:cg",
                    "extra:evnt",
                    "extra:evnt_a",
                    "extra:evnt_b",
                    "extra:treasures",
                    "extra:combos",
                    "extra:sound",
                    "extra:bonus",
                    "office:combos",
                    "office:treasures",
                    "extra:hint",
                ] {
                    avail.insert(a.into());
                }
            }
            Screen::ExtraCg => {
                avail.insert("back".into());
                avail.insert("extra:cg_view".into());
            }
            Screen::ExtraEvnt => {
                avail.insert("back".into());
                avail.insert("extra:evnt_play".into());
                avail.insert("extra:mode".into());
            }
            Screen::ExtraSound => {
                avail.insert("back".into());
                avail.extend(["play", "pause", "up", "down"].map(|a| format!("extra:bgm:{a}")));
                avail.insert("extra:bgm:stop".into());
                avail.insert("extra:bgm:prev".into());
                avail.insert("extra:bgm:next".into());
                for i in 1..=37 {
                    avail.insert(format!("extra:bgm:{i}"));
                }
            }
            Screen::ExtraHint => {
                avail.insert("back".into());
            }
            _ => {}
        }
    }

    match st.screen {
        Screen::ExtraCg => {
            let rows: Vec<ListItem> = t
                .ex_cgs
                .iter()
                .enumerate()
                .map(|(i, cg)| {
                    let unlocked = unlocked(profile, &cg.file, cg.flag);
                    let thumb = (unlocked && !policy.active).then(|| thumbnail(data, &cg.file));
                    ListItem {
                        instance_id: format!("cg_{i}"),
                        template_id: "cg".into(),
                        thumbnail: thumb,
                        label: if policy.active {
                            format!("CG #{:03} [Hidden]", i + 1)
                        } else if unlocked {
                            format!("CG #{:03} ({})", i + 1, cg.file)
                        } else {
                            format!("CG #{:03} [Locked]", i + 1)
                        },
                        enabled: unlocked,
                        selected: false,
                    }
                })
                .collect();
            let start = st.extra_cg_page.saturating_mul(CG_PAGE);
            let viewing = st.active_cg.is_some() && !policy.active;
            proj.variants
                .insert("viewing".into(), if viewing { "on" } else { "off" }.into());
            if !modal_open && !viewing {
                if start > 0 {
                    avail.insert("extra:prev".into());
                }
                if start.saturating_add(CG_PAGE) < rows.len() {
                    avail.insert("extra:next".into());
                }
            }
            counters(
                &mut proj.values,
                rows.iter().filter(|r| r.enabled).count(),
                rows.len(),
            );
            lists.insert(
                "cg_page".into(),
                rows.iter().skip(start).take(CG_PAGE).cloned().collect(),
            );
            if let Some(file) = &st.active_cg
                && viewing
            {
                let mut full = ListItem::new("full", "cg", "");
                full.thumbnail = Some(MediaId {
                    archive: "ev".into(),
                    entry: file.clone(),
                });
                lists.insert("cg_full".into(), vec![full]);
            }
            lists.insert("extra_cgs".into(), catalog(rows));
        }
        Screen::ExtraSound => {
            proj.values
                .insert("sound_vol_bar".into(), volume(profile).into());
        }
        Screen::ExtraEvnt => {
            let rows: Vec<ListItem> = t
                .ex_evnts_a
                .iter()
                .chain(t.ex_evnts_b.iter())
                .enumerate()
                .map(|(i, ev)| {
                    let enabled = event_unlocked(profile, ev);
                    let label = if !enabled {
                        format!("Scene #{:03} [Locked]", i + 1)
                    } else if policy.active {
                        format!("Scene #{:03} [Hidden]", i + 1)
                    } else {
                        format!("Scene #{:03}: {}", i + 1, ev.title)
                    };
                    let mut row = ListItem::new(format!("evnt_{i}"), "evnt", label);
                    row.enabled = enabled;
                    if enabled && !policy.active && !ev.thumb.is_empty() && ev.thumb != "*" {
                        row.thumbnail = Some(thumbnail(data, &ev.thumb));
                    }
                    row
                })
                .collect();
            let (mode, offset, events) = if st.ui.event_b {
                ("b", t.ex_evnts_a.len(), &t.ex_evnts_b)
            } else {
                ("a", 0, &t.ex_evnts_a)
            };
            proj.variants.insert("event_mode".into(), mode.into());
            let start = st.extra_evnt_page.saturating_mul(EVENT_PAGE);
            if !modal_open {
                if start > 0 {
                    avail.insert("extra:prev".into());
                }
                if start.saturating_add(EVENT_PAGE) < events.len() {
                    avail.insert("extra:next".into());
                }
            }
            counters(
                &mut proj.values,
                events.iter().filter(|e| event_unlocked(profile, e)).count(),
                events.len(),
            );
            lists.insert(
                "event_page".into(),
                rows[offset..offset + events.len()]
                    .iter()
                    .skip(start)
                    .take(EVENT_PAGE)
                    .cloned()
                    .collect(),
            );
            lists.insert("extra_evnts".into(), catalog(rows));
        }
        Screen::ExtraHint => {
            let rows: Vec<ListItem> = t
                .hints
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let hint = super::flow_office::description(translations, "exhint.obj", h);
                    ListItem::new(format!("hint_{i}"), "hint", format!("#{:02} {hint}", i + 1))
                })
                .collect();
            lists.insert("extra_hints".into(), rows);
        }
        _ => {}
    }
}

fn volume(profile: &Profile) -> u8 {
    super::flow::volume_step(profile.settings.volumes[0])
}

super::flow_office::action_targets!(ExtraAction {
    Open => "open:extra",
    Back => "extra:back",
    Treasures => "extra:treasures",
    Combos => "extra:combos",
    Prev => "extra:prev",
    Next => "extra:next",
    Cg => "extra:cg",
    CgView => "extra:cg_view",
    Event => "extra:evnt",
    EventA => "extra:evnt_a",
    EventB => "extra:evnt_b",
    Mode => "extra:mode",
    Replay => "extra:evnt_play",
    Sound => "extra:sound",
    Hint => "extra:hint",
    Bonus => "extra:bonus",
    Louder => "extra:bgm:up",
    Quieter => "extra:bgm:down",
    Play => "extra:bgm:play",
    Stop => "extra:bgm:stop",
    Pause => "extra:bgm:pause",
    PreviousTrack => "extra:bgm:prev",
    NextTrack => "extra:bgm:next",
} {
    Track(i32) => "extra:bgm",
});

pub(super) fn apply_action(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    a: &SemanticAction,
    action: ExtraAction,
) -> Result<Vec<AudioCmd>> {
    let t = &data.tables;
    let mut audio = Vec::new();
    use ExtraAction::*;
    match action {
        Open => {
            if !profile.global.unlocked.contains("extra") {
                return Err("locked Extra".into());
            }
            TitleGlobal::merge_into(&profile.global.title_global, &mut st.campaign)?;
            st.push_screen(Screen::ExtraMain)
        }
        Back if st.active_cg.is_some() && st.screen == Screen::ExtraCg => st.active_cg = None,
        Back => st.pop_screen(),
        Treasures | Combos => {
            st.office.page = 0;
            st.office.detail = None;
            st.push_screen(if action == Treasures {
                Screen::TreasureList
            } else {
                Screen::ComboList
            });
        }
        Prev | Next => {
            let page = if st.screen == Screen::ExtraCg {
                &mut st.extra_cg_page
            } else {
                &mut st.extra_evnt_page
            };
            *page = if action == Next {
                page.saturating_add(1)
            } else {
                page.saturating_sub(1)
            };
        }
        Cg => {
            st.extra_cg_page = 0;
            st.active_cg = None;
            st.push_screen(Screen::ExtraCg);
        }
        CgView => {
            if st.active_cg.is_some() {
                st.active_cg = None;
            } else {
                let idx = item_index(a, "cg_").ok_or("missing cg index")?;
                let cg = t.ex_cgs.get(idx).ok_or("invalid cg")?;
                if !unlocked(profile, &cg.file, cg.flag) {
                    return Err("locked CG".into());
                }
                st.active_cg = Some(cg.file.clone());
            }
        }
        Event | EventA | EventB => {
            st.ui.event_b = action == EventB;
            st.extra_evnt_page = 0;
            st.push_screen(Screen::ExtraEvnt);
        }
        Mode => {
            st.ui.event_b = !st.ui.event_b;
            st.extra_evnt_page = 0;
        }
        Replay => {
            let idx = item_index(a, "evnt_").ok_or("missing event index")?;
            let ev = t
                .ex_evnts_a
                .iter()
                .chain(t.ex_evnts_b.iter())
                .nth(idx)
                .ok_or("invalid event")?;
            if !event_unlocked(profile, ev) {
                return Err("locked event".into());
            }
            let mut backup = p.clone();
            let mut backup_st = st.clone();
            backup_st.replay_backup = None;
            backup_st.transient = Default::default();
            backup.set_runtime(backup_st);
            st.replay_backup = Some(Box::new(backup));
            p.route = "extra_replay".into();
            let with_box = format!("{}.box", ev.archive);
            let archive = if !ev.archive.ends_with(".box") && data.scripts.contains_key(&with_box) {
                &with_box
            } else {
                &ev.archive
            };
            p.vm.start_at(archive, ev.entry);
            p.vm.vars.global = profile.global.vars.clone();
            p.history.clear();
            audio = script_flow::start_script(ScriptOwner::ExtraReplay, data, st, p, profile)?;
        }
        Sound => {
            st.ui.sound_paused = false;
            st.push_screen(Screen::ExtraSound);
        }
        Hint | Bonus => st.push_screen(Screen::ExtraHint),
        Louder | Quieter => {
            let step = if action == Louder {
                (volume(profile) + 1).min(10)
            } else {
                volume(profile).saturating_sub(1)
            };
            profile.settings.volumes[0] = step * 10;
            profile.settings_changed()?;
        }
        Track(_) | Play | Stop | Pause | PreviousTrack | NextTrack => {
            let channel = match action {
                Pause if st.ui.sound_paused => "resume-bgm",
                Pause => "pause-bgm",
                Stop => "stop-bgm",
                _ => "bgm",
            };
            st.ui.sound_paused = channel == "pause-bgm";
            st.sound_track = match action {
                PreviousTrack => (st.sound_track - 2).rem_euclid(37) + 1,
                NextTrack => st.sound_track % 37 + 1,
                Track(id) => id.clamp(1, 37),
                _ => st.sound_track,
            };
            audio.push(AudioCmd {
                source: None,
                channel: channel.into(),
                cue: if channel != "bgm" {
                    String::new()
                } else {
                    (st.sound_track + 1).to_string()
                },
            });
        }
    }
    Ok(audio)
}

#[test]
fn sound_track_selection_and_wrap_emit_playlist_cues() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile = Profile::open(dir.path()).unwrap();
    let data = Data::default();
    let mut progress = Progress::default();
    let mut st = KaitouState {
        screen: Screen::ExtraSound,
        ..Default::default()
    };
    for (target, track, cue) in [
        ("extra:bgm:1", 1, "2"),
        ("extra:bgm:prev", 37, "38"),
        ("extra:bgm:next", 1, "2"),
        ("extra:bgm:37", 37, "38"),
        ("extra:bgm:play", 37, "38"),
    ] {
        let action = SemanticAction {
            target: target.into(),
            ..Default::default()
        };
        let audio = apply_action(
            &data,
            &mut st,
            &mut progress,
            &mut profile,
            &action,
            ExtraAction::parse(target).unwrap(),
        )
        .unwrap();
        assert_eq!(st.sound_track, track, "{target}");
        assert_eq!(audio.len(), 1);
        assert_eq!(audio[0].channel, "bgm");
        assert_eq!(audio[0].cue, cue, "{target}");
    }
}

#[test]
fn gallery_catalog_and_page_have_distinct_actionable_ids() {
    use super::tables::{ExCgDef, ExEvntDef};
    let dir = tempfile::tempdir().unwrap();
    let profile = Profile::open(dir.path()).unwrap();
    let mut data = Data::default();
    data.tables.ex_cgs.push(ExCgDef {
        file: "sample.agf".into(),
        flag: 0,
    });
    data.tables.ex_evnts_a.push(ExEvntDef {
        title: "Sample".into(),
        flag: 0,
        archive: "sample.box".into(),
        entry: 0,
        thumb: "*".into(),
    });
    for (screen, all, page, prefix) in [
        (Screen::ExtraCg, "extra_cgs", "cg_page", "cg_"),
        (Screen::ExtraEvnt, "extra_evnts", "event_page", "evnt_"),
    ] {
        let st = KaitouState {
            screen,
            ..Default::default()
        };
        let mut proj = TitleProjection::default();
        populate_projection(
            &data,
            &st,
            &profile,
            &Default::default(),
            false,
            &Default::default(),
            &mut proj,
        );
        let ids = [
            &proj.lists[all][0].instance_id,
            &proj.lists[page][0].instance_id,
        ];
        assert_ne!(ids[0], ids[1]);
        for id in ids {
            let action = SemanticAction {
                item_id: Some(id.clone()),
                ..Default::default()
            };
            assert_eq!(item_index(&action, prefix), Some(0));
        }
    }
}

#[test]
fn replay_starts_at_selected_entry_and_restores_campaign() {
    use super::{flow, tables::ExEvntDef};
    use aoi_core::vm::{Instruction, Opcode, runtime::Script};
    let dir = tempfile::tempdir().unwrap();
    let mut profile = Profile::open(dir.path()).unwrap();
    let mut data = Data::default();
    data.tables.ex_evnts_a.push(ExEvntDef {
        title: "Scene".into(),
        flag: 0,
        archive: "sample".into(),
        entry: 1,
        thumb: "*".into(),
    });
    data.scripts.insert(
        "sample.box".into(),
        ["first", "second"]
            .map(|path| Script {
                path: path.into(),
                code: vec![
                    Instruction {
                        pc: 0,
                        end_pc: 1,
                        opcode: Opcode::Set,
                        operands: [
                            aoi_core::vm::Value::Variable(8),
                            aoi_core::vm::Value::Integer(42),
                        ]
                        .map(|value| aoi_core::vm::Operand {
                            value,
                            tag: 64,
                            indirect: vec![],
                        })
                        .into(),
                        target: None,
                    },
                    Instruction {
                        pc: 1,
                        end_pc: 2,
                        opcode: Opcode::Cr,
                        operands: vec![],
                        target: None,
                    },
                ],
            })
            .into(),
    );
    let mut st = KaitouState {
        screen: Screen::ExtraEvnt,
        ..Default::default()
    };
    st.campaign.total_points = 321;
    let mut p = Progress {
        route: "new_game".into(),
        title_state: st.to_value().unwrap(),
        ..Default::default()
    };
    let saved = serde_json::to_value(&p).unwrap();
    let send = |p: &mut Progress, profile: &mut Profile, target: &str, item_id| {
        flow::apply_inspected(
            &data,
            p,
            profile,
            &Default::default(),
            &SemanticAction {
                target: target.into(),
                item_id,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    };
    profile.global.unlocked.insert("sample:1".into());
    send(
        &mut p,
        &mut profile,
        "extra:evnt_play",
        Some("evnt_0".into()),
    );
    assert_eq!(p.route, "extra_replay");
    assert_eq!(p.vm.vars.get((64, 8)), 42);
    assert!(profile.global.vars.is_empty() && profile.global.read.is_empty());
    assert!(
        matches!(&p.boundary,aoi_core::vm::runtime::Boundary::Line(line) if line.path=="second")
    );
    let v = flow::project_session(
        &data,
        &p,
        &profile,
        &Default::default(),
        &Default::default(),
    );
    assert!(!v.available_actions.contains("open:save"));
    assert_eq!(v.values["save_allowed"], false);
    let mut replay = KaitouState::from_value(&p.title_state).unwrap();
    replay.campaign.total_points = 0;
    p.title_state = replay.to_value().unwrap();
    send(&mut p, &mut profile, "advance", None);
    assert_eq!(serde_json::to_value(&p).unwrap(), saved);
    assert!(profile.global.vars.is_empty() && profile.global.read.is_empty());
}
