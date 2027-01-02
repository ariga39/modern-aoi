use super::{
    Data,
    bp_office::{B, BUILD, media},
    bp_raid::{HAND, RESULTS, TURNS},
    campaign::{RaidOutcome, RaidState},
    raid::{
        adjacent_rooms, apply_prepara_charge, building_rooms, current_room, execute_decision,
        move_room, preview_difficulty, resolve_play, retreat_raid, roll_guard, room_display_name,
        selected_power_and_combos, settle_raid, start_raid,
    },
    script_flow::{bind_target, weekly_event},
    state::{KaitouState, Screen},
};
use aoi_core::{
    adapter::Result,
    blueprint::MediaId,
    profile::{Profile, Progress},
    session::{AudioCmd, ListItem, TitleProjection},
    spact_rt::{Grid, MotionSprite, Pose},
    text::Translations,
};

struct CutinMotion {
    script: aoi_assets::spact::Script,
    target: Option<(u32, u32)>,
}

fn cutin_motion(data: &Data, name: &str) -> Option<CutinMotion> {
    let family = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let entry = format!("{name}.agf");
    let select = |script: aoi_assets::spact::Script| {
        let target = script.tracks.iter().find_map(|(&track, lines)| {
            lines.iter().find_map(|line| {
                let mut words = line.split_ascii_whitespace();
                let op = match words.next()? {
                    "PLAY" | "NEXT" | "FREE" => words.next()?,
                    op => op,
                };
                if op != "SP" {
                    return None;
                }
                let slot = words.next()?.parse().ok()?;
                let image = match words.next()? {
                    "LOAD" | "SPANI" => words.next()?,
                    image if words.next().is_none() => image,
                    _ => return None,
                };
                (image.eq_ignore_ascii_case(name) || image.eq_ignore_ascii_case(&entry))
                    .then_some((track, slot))
            })
        });
        CutinMotion { script, target }
    };
    data.motion(B, name)
        .or_else(|| data.motion(B, family))
        .map(select)
        .or_else(|| {
            data.motions_for(B, "")
                .map(select)
                .find(|motion| motion.target.is_some())
        })
}

fn unit_entry(data: &Data, image: &str, pose: Pose) -> Option<String> {
    if pose == Pose::default() {
        return data.unit_sprite(image);
    }
    let mut keys = image.strip_prefix("@p:")?.split(',');
    let actor = data.unit_paths.get(&format!("0/{}", keys.next()?))?;
    let action = data.unit_paths.get(&format!("1/{}", keys.next()?))?;
    let facing = data.unit_paths.get(&format!("2/{}", keys.next()?))?;
    let action = pose.action.map_or(action.as_str(), |id| match id {
        0 => "a",
        2 => "ac",
        3 => "ad",
        4 => "ae",
        _ => "b",
    });
    let facing = pose.direction.map_or(facing.as_str(), |dir| match dir {
        [true, true] => "1",
        [true, false] => "0",
        [false, true] => "2",
        [false, false] => "3",
    });
    let entry = format!("{actor}{action}{facing}.agf");
    data.assets
        .contains(&("unit".into(), entry.clone()))
        .then_some(entry)
}

fn unit_grid(data: &Data, image: &str, pose: Pose) -> Result<Grid> {
    let Some(mount) = &data.mount else {
        return Ok(Grid::default());
    };
    let Some(file) = unit_entry(data, image, pose) else {
        return Ok(Grid::default());
    };
    let (bytes, len) = mount.read_prefix("unit", &file, 124)?;
    let h = aoi_assets::agf::header_prefix(&bytes, len)?;
    let [w, hgt] = h.cell;
    let count = u32::from_le_bytes(bytes[100..104].try_into()?);
    if ![w, hgt].iter().all(|x| x.is_finite() && *x >= 1.)
        || h.frame[0] as f32 % w != 0.
        || h.frame[1] as f32 % hgt != 0.
    {
        return Err("invalid motion sheet dimensions".into());
    }
    Ok(Grid {
        cols: (h.frame[0] as f32 / w) as u32,
        rows: (h.frame[1] as f32 / hgt) as u32,
        count,
    })
}

fn motion_variants(cards: &[super::rules::ComboCardView]) -> Vec<i32> {
    // The resolver searches in reverse insertion order. Skills take priority
    // over strict power majorities by owner, then attribute.
    let mut variants = Vec::new();
    let total = cards.iter().map(|c| i64::from(c.power)).sum::<i64>();
    for (offset, range) in [(0, 1..=5), (5, 1..=2)] {
        if let Some(id) = range.into_iter().find(|&id| {
            2 * cards
                .iter()
                .filter(|c| {
                    if offset == 0 {
                        c.attr == id
                    } else {
                        c.owner == id
                    }
                })
                .map(|c| i64::from(c.power))
                .sum::<i64>()
                > total
        }) {
            variants.push(offset + id)
        }
    }
    variants.extend(
        (0..8)
            .filter(|&skill| cards.iter().any(|c| c.skill_flag == skill))
            .map(|skill| 20 + skill),
    );
    variants
}

fn action_motion(data: &Data, id: i32, size: u8, variants: &[i32], margin: i32) -> Option<String> {
    let suffixes: &[char] = match margin {
        10.. => &['c', 'b', 'a'],
        5..=9 => &['b', 'a'],
        0..=4 => &['a'],
        ..=-10 => &['x', 'y', 'z'],
        -9..=-5 => &['y', 'z'],
        _ => &['z'],
    };
    let mut size = size;
    for id in [id, 0] {
        let min = if size <= 2 { 0 } else { size };
        for size in (min..=size).rev() {
            for variant in variants.iter().rev().copied().chain([0]) {
                for suffix in suffixes {
                    let name = format!("ra{id:02}{}{variant:02}{suffix}", char::from(b'a' + size));
                    if data.motion("unit", &name).is_some() {
                        return Some(name);
                    }
                }
            }
        }
        size = min;
    }
    let base = if margin < 0 { "ra00a00z" } else { "ra00a00a" };
    data.motion("unit", base).map(|_| base.into())
}

fn enter_room(data: &Data, st: &mut KaitouState, guard: Option<i32>) {
    let Some(room) = st
        .campaign
        .raid
        .as_ref()
        .and_then(|r| current_room(r, &data.tables))
    else {
        return;
    };
    let id = match guard {
        Some(id) => data.tables.room_types.iter().find(|def| def.id == id),
        None => super::raid::obstacle(room, &data.tables),
    }
    .map_or(0, |def| def.motion_id);
    let size = room.motion_sizes[usize::from(guard.is_some())];
    st.ui.unit_motion = Default::default();
    let base_size = if matches!(size, 2 | 3) { 1 } else { size };
    st.ui.unit_motion.action = [(id, size), (0, base_size), (0, 0)]
        .into_iter()
        .map(|(id, size)| format!("ra{id:02}{}", char::from(b'a' + size)))
        .find(|name| data.motion("unit", name).is_some());
}

pub(super) fn tick(data: &Data, st: &mut KaitouState, n: u32) -> Result<Vec<AudioCmd>> {
    let mut audio = Vec::new();
    if matches!(st.screen, Screen::InfiltrationWnd | Screen::BuildResult) {
        if n == 0
            && st.ui.unit_motion.action.is_none()
            && !st.ui.unit_motion.scripted
            && st.ui.unit_motion.elapsed() == 0
        {
            enter_room(data, st, None);
        }
        let player = &mut st.ui.unit_motion;
        let unit = match &player.action {
            Some(name) => data.motion("unit", name),
            None => data.motions_for("unit", "mu00").next(),
        };
        audio.extend(
            player.advance_selected(unit.as_ref(), None, n, |image, pose| {
                unit_grid(data, image, pose)
            })?,
        );
    }
    if n > 0
        && !st.ui.cutin_motion.scripted
        && st
            .ui
            .cutin
            .as_deref()
            .is_some_and(|name| name.starts_with("acc_c"))
    {
        st.ui.cutin = None;
        st.ui.cutin_motion = Default::default();
    }
    if let Some(name) = &st.ui.cutin {
        let motion = cutin_motion(data, name);
        audio.extend(st.ui.cutin_motion.advance_selected(
            motion.as_ref().map(|m| &m.script),
            motion.as_ref().and_then(|m| m.target),
            n,
            |_, _| Ok(Default::default()),
        )?);
        if (motion.is_none() && st.ui.cutin_motion.elapsed() >= 60)
            || (n > 0 && st.ui.cutin_motion.player.is_finished() && name.starts_with("acc_c"))
        {
            st.ui.cutin = None;
        }
    }
    audio.retain_mut(|cmd| {
        if cmd.source.as_deref() == Some("unit") {
            let Some(file) = data.audio_token(&cmd.cue) else {
                return false;
            };
            cmd.cue = file.to_ascii_lowercase();
            return data.assets.contains(&("unit".into(), cmd.cue.clone()));
        }
        true
    });
    Ok(audio)
}

#[test]
fn unrelated_unit_commands_are_not_map_frames() {
    let mut data = Data::default();
    let script = aoi_assets::spact::script(
        b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 1 1 1\nSP 0 LOAD @actor 0\nWAIT 2",
    )
    .unwrap();
    data.motions.insert(("unit".into(), "actor".into()), script);
    let mut st = KaitouState {
        screen: Screen::InfiltrationWnd,
        ..Default::default()
    };
    tick(&data, &mut st, 0).unwrap();
    assert!(!st.ui.unit_motion.scripted);
    assert!(st.ui.unit_motion.frame.is_none());
}

fn judgment(outcome: &RaidOutcome, tr: &Translations) -> String {
    let zh = !tr.is_empty();
    match outcome {
        RaidOutcome::Started => if zh { "开始潜入" } else { "潜入開始" }.into(),
        RaidOutcome::Cleared { power, target } => {
            format!("突破成功 ({power} >= {target})")
        }
        RaidOutcome::Blocked {
            power,
            target,
            penalty,
        } => {
            let label = if zh { "突破失败" } else { "突破失敗" };
            let reason = penalty
                .as_deref()
                .map_or(if zh { "警报" } else { "警報" }, |p| {
                    tr.label("roomtype.obj", p)
                });
            format!("{label} ({power} < {target})：{reason}")
        }
        RaidOutcome::Exhausted => if zh {
            "牌库耗尽，被捕"
        } else {
            "山札切れで逮捕"
        }
        .into(),
        RaidOutcome::Retreated => if zh {
            "安全撤退"
        } else {
            "無事に撤退"
        }
        .into(),
        RaidOutcome::Unknown => String::new(),
    }
}

#[test]
fn older_raid_snapshots_restore_structured_judgments() {
    let mut st = KaitouState::default();
    st.campaign.raid = Some(RaidState::default());
    let mut saved = st.to_value().unwrap();
    saved["campaign"]["raid"]["last_outcome"] = "Cleared (3 >= 2)".into();
    saved["ui"]["result_last_outcome"] = "Deck exhausted - arrested!".into();
    let restored = KaitouState::from_value(&saved).unwrap();
    assert!(matches!(
        restored.ui.result_last_outcome,
        RaidOutcome::Exhausted
    ));
    assert!(matches!(
        restored.campaign.raid.unwrap().last_outcome,
        RaidOutcome::Cleared {
            power: 3,
            target: 2
        }
    ));
    saved["ui"]["result_last_outcome"] = "Blocked (1 < 3): Alert".into();
    let restored = KaitouState::from_value(&saved).unwrap();
    let tr = Translations::parse("context\tsource\ttarget\nroomtype.obj\tAlert\t警戒").unwrap();
    assert_eq!(
        judgment(&restored.ui.result_last_outcome, &tr),
        "突破失败 (1 < 3)：警戒"
    );
}

pub(super) fn building_hud(
    data: &Data,
    c: &super::campaign::CampaignState,
    id: i32,
    translations: &Translations,
    p: &mut TitleProjection,
) {
    let zh = !translations.is_empty();
    let def = data.tables.buildings.iter().find(|d| d.id == id);
    let slot = c.buildings.iter().find(|s| s.id == id);
    let info = slot.map_or(0, |s| s.info);
    let vigilance = slot.map_or(0, |s| s.vigilance);
    let rival = slot.and_then(|s| {
        data.tables
            .rivals
            .iter()
            .find(|r| i32::from(r.id) == s.rival_id)
    });
    let sprite = def.map_or(id, |d| d.sprite_id);
    if def.is_some() {
        p.tracks
            .insert("landmark".into(), media(B, &format!("landm{sprite:02}x")));
    }
    let v = &mut p.values;
    v.insert("raid_name".into(), (id - 1).clamp(0, 24).into());
    v.insert(
        "raid_vigil".into(),
        def.map_or(0, |d| 6 - d.rank.clamp(0, 6)).into(),
    );
    v.insert(
        "info_max_cell".into(),
        def.map_or(0, |d| (d.info_max - 1).clamp(0, 11)).into(),
    );
    v.insert("info_cell".into(), (info - 1).clamp(0, 11).into());
    v.insert("has_info".into(), (info > 0).into());
    v.insert(
        "building_loot".into(),
        slot.map_or(0, |s| super::flow_office::visible_loot(c, s))
            .into(),
    );
    v.insert(
        "vigilance".into(),
        if vigilance == 0 {
            if zh { "正常" } else { "通常" }.to_string()
        } else {
            format!("警戒 {vigilance}")
        }
        .into(),
    );
    let unknown = if zh { "未确认" } else { "未確認" };
    v.insert(
        "rival".into(),
        rival
            .filter(|_| info > 0)
            .map_or(unknown, |r| translations.label("ranking.obj", &r.name))
            .into(),
    );
}

pub fn populate_projection(
    data: &Data,
    st: &KaitouState,
    modal_open: bool,
    translations: &aoi_core::text::Translations,
    proj: &mut TitleProjection,
) {
    let zh = !translations.is_empty();
    if st.screen == Screen::InfiltrationWnd
        && let Some(name) = &st.ui.cutin
    {
        let player = &st.ui.cutin_motion;
        if !player.scripted {
            proj.tracks.insert("cutin".into(), media(B, name));
        } else {
            let mut extra = 0;
            let mut primary = false;
            for (rank, s) in layers(player)
                .into_iter()
                .filter(|s| !s.image.starts_with('@'))
                .take(super::bp_raid::UNIT_LAYERS)
                .enumerate()
            {
                let image = direct_name(&s.image);
                let key = if !primary && player.frame.as_ref() == Some(&image) {
                    primary = true;
                    "cutin".into()
                } else {
                    extra += 1;
                    format!("cutin_{extra}")
                };
                proj.values
                    .insert(format!("track_order:{key}"), rank.into());
                project_sprite(proj, key, media(B, &image), s, false);
            }
        }
    }
    if st.screen == Screen::InfiltrationWnd
        && let Some(r) = &st.campaign.raid
    {
        building_hud(data, &st.campaign, r.build_id, translations, proj);
    }
    let avail = &mut proj.available_actions;
    let values = &mut proj.values;
    let lists = &mut proj.lists;
    let t = &data.tables;
    let c = &st.campaign;

    if !modal_open && st.script_owner == super::state::ScriptOwner::None {
        match st.screen {
            Screen::InfiltrationWnd => {
                avail.extend(["open:backlog", "open:load", "open:option"].map(String::from));
                if let Some(r) = &c.raid {
                    avail.insert(RaidAction::Retreat.to_target());
                    if execute_decision(r, t).is_some() {
                        avail.insert(RaidAction::Execute.to_target());
                    }
                    avail.insert("raid:toggle_map".into());
                    avail.extend(
                        [
                            "raid:sort",
                            "raid:sort_type",
                            "office:treasures",
                            "office:combos",
                        ]
                        .map(String::from),
                    );
                    if !r.selected_cards.is_empty() {
                        avail.insert("raid:clear_sel".into());
                    }
                    if r.hand.len() > HAND {
                        avail.extend(["raid:hand_page", "nav:l", "nav:r"].map(String::from));
                    }
                    if r.pending_retreat_or_move {
                        if !adjacent_rooms(r, t).is_empty() {
                            avail.extend(["raid:move", "nav:left", "nav:right"].map(String::from));
                            if st.office.room.is_some() {
                                avail.insert("raid:confirm_room".into());
                            }
                        }
                    } else {
                        avail.insert("raid:select_card".into());
                        if !r.hand.is_empty() {
                            avail.extend(["nav:left", "nav:right"].map(String::from));
                            if st.ui.hand_focus.is_some() {
                                avail.insert("raid:confirm_card".into());
                            }
                        }
                    }
                }
                for i in 0..9 {
                    if super::raid::can_prepare(c, i) {
                        avail.insert(format!("raid:prep:{i}"));
                    }
                }
            }
            Screen::BuildResult => {
                avail.insert("raid:finish".into());
                if st.ui.result_page > 0 {
                    avail.insert("raid:prev".into());
                }
                if st.ui.result_page.saturating_add(TURNS) < st.ui.result_turns.len()
                    || st.ui.result_page.saturating_add(1).saturating_mul(RESULTS)
                        < st.ui.result_items.len()
                {
                    avail.insert("raid:next".into());
                }
            }
            _ => {}
        }
    }

    match st.screen {
        Screen::InfiltrationWnd => {
            if let Some(r) = &c.raid {
                if let Some(w) = t.weeks.get(c.week) {
                    values.insert("raid_year".into(), w.year.into());
                    values.insert("raid_month".into(), format!("{:2}", w.month).into());
                    values.insert("raid_week".into(), w.week_of_month.into());
                }
                let lv = c.levels.get(19).copied().unwrap_or(0).min(5);
                for i in 0..9 {
                    let stock = c.prepara_stock.get(i).copied().unwrap_or(0);
                    let visible =
                        stock > 0 || t.preparations.get(i).is_some_and(|pr| pr.gains[lv] > 0);
                    values.insert(format!("prep_visible_{i}"), visible.into());
                    values.insert(
                        format!("raid_stock_{i}"),
                        if visible {
                            stock.to_string()
                        } else {
                            String::new()
                        }
                        .into(),
                    );
                    values.insert(format!("raid_prep_cell_{i}"), (i * 2).into());
                }
                let breakdown = preview_difficulty(c, r, t);
                let target = breakdown.total();
                let (power, combos) = selected_power_and_combos(r, t);
                let b = c.buildings.iter().find(|x| x.id == r.build_id);
                let bdef = t.buildings.iter().find(|x| x.id == r.build_id);
                let rooms = building_rooms(t, r.build_id);
                let (info, info_max) = b.map_or((0, 0), |s| (s.info, s.info_max));
                let rm_name = current_room(r, t)
                    .map(|rm| translations.label("room.obj", room_display_name(rm, info, info_max)))
                    .unwrap_or("脱出");
                values.insert("room_name".into(), rm_name.into());
                let combo_str = if combos.triggered_names.is_empty() {
                    String::new()
                } else {
                    let names = combos
                        .triggered_names
                        .iter()
                        .map(|name| translations.label("cardcmbo.obj", name))
                        .collect::<Vec<_>>();
                    format!(
                        "\n{}: {}",
                        if zh { "连击" } else { "コンボ" },
                        names.join("+")
                    )
                };
                let (deck, loot, target_label, strength, difficulty) = if zh {
                    ("牌库", "财宝", "目标", "战力", "难度")
                } else {
                    ("山札", "財宝", "目標", "戦力", "難度")
                };
                let info_txt = format!(
                    "{}\n{}/{}: {}\n{deck}:{} {loot}:{}\n{}{}",
                    bdef.map_or(target_label, |x| translations.label("build.obj", &x.name)),
                    (r.room_index + 1).min(rooms.len()),
                    rooms.len(),
                    rm_name,
                    r.deck.len(),
                    r.collected_treasures.len(),
                    judgment(&r.last_outcome, translations),
                    combo_str
                );
                values.insert("raid_info".into(), info_txt.into());
                values.insert(
                    "raid_diff_text".into(),
                    format!("{strength} {power} / {difficulty} {target}").into(),
                );
                let map = c.route_view_visible || r.pending_retreat_or_move;
                let powers = super::raid::hand_powers(r, t, map);
                let hand_items: Vec<ListItem> = r
                    .hand
                    .iter()
                    .map(|dc| {
                        let sel = r.selected_cards.contains(&dc.instance_id);
                        ListItem {
                            instance_id: dc.instance_id.clone(),
                            template_id: "hand".into(),
                            thumbnail: Some(card(data, "crd_a", dc.card_id)),
                            label: format!("C{} P{}", dc.card_id, dc.power),
                            enabled: !r.pending_retreat_or_move,
                            selected: sel,
                        }
                    })
                    .collect();
                let start = st.ui.hand_page.min(r.hand.len().saturating_sub(1) / HAND) * HAND;
                for i in 0..HAND {
                    let key = format!("hand_{i}");
                    let row = hand_items.get(start + i);
                    proj.variants.insert(
                        key.clone(),
                        match row {
                            None => "empty",
                            Some(r) if r.selected => "selected",
                            _ => "idle",
                        }
                        .into(),
                    );
                    if let Some(row) = row {
                        let mut slot = row.clone();
                        slot.instance_id = format!("slot_{}", row.instance_id);
                        lists.insert(key.clone(), vec![slot]);
                        let effective = powers[start + i];
                        let color = match effective.cmp(&r.hand[start + i].power) {
                            std::cmp::Ordering::Equal => 0,
                            std::cmp::Ordering::Greater => 14,
                            std::cmp::Ordering::Less => 28,
                        };
                        values.insert(
                            format!("hand_top_{i}"),
                            (color + effective.clamp(0, 9)).into(),
                        );
                        values.insert(key, r.hand[start + i].power.into());
                    }
                }
                lists.insert("raid_hand".into(), hand_items);
                if let Some(card) = st.ui.hand_focus.and_then(|i| r.hand.get(start + i)) {
                    values.insert(
                        "selected_item".into(),
                        format!("slot_{}", card.instance_id).into(),
                    );
                } else if let Some(first_sel) = r.selected_cards.last() {
                    values.insert("selected_item".into(), first_sel.clone().into());
                } else {
                    values.insert("selected_item".into(), "".into());
                }
                let v = &mut proj.variants;
                let tracks = &mut proj.tracks;

                {
                    tracks.insert(
                        "raid_background".into(),
                        data.building_background(&c.building_bg),
                    );
                }
                v.insert("raid_view".into(), if map { "map" } else { "room" }.into());
                v.insert("raid_floor".into(), format!("{}_{}", r.build_id, r.floor));
                v.insert(
                    "hand_overflow".into(),
                    if r.hand.len() > HAND { "on" } else { "off" }.into(),
                );
                values.insert("raid:sort".into(), false.into());
                values.insert("raid:sort_type".into(), false.into());
                values.insert(
                    "raid:clear_sel".into(),
                    (!r.selected_cards.is_empty()).into(),
                );
                let rt = current_room(r, t).and_then(|room| super::raid::obstacle(room, t));
                for (key, n) in [
                    ("floor", r.floor),
                    ("room", r.room_index as i32 + 1),
                    ("alarm", r.alarms_triggered),
                    ("deck", r.deck.len() as i32),
                    ("discard", r.discard.len() as i32),
                    ("treasures", r.collected_treasures.len() as i32),
                    ("power", power),
                    ("difficulty", target),
                    ("margin", power - target),
                ] {
                    values.insert(key.into(), n.into());
                }
                let category = rt.map_or(1, |d| d.category_id.clamp(1, 5));
                values.insert(
                    "held_adjustment".into(),
                    if breakdown.held == 0 {
                        String::new()
                    } else {
                        format!("{:+}", breakdown.held)
                    }
                    .into(),
                );
                for (i, value) in [
                    breakdown.base,
                    breakdown.vigilance,
                    breakdown.alarm,
                    breakdown.rival,
                ]
                .into_iter()
                .enumerate()
                {
                    let bar = if i == 0 { category } else { 5 };
                    v.insert(
                        format!("obstacle_row_{i}"),
                        if value > 0 { "on" } else { "" }.into(),
                    );
                    if value > 0 {
                        tracks.insert(
                            format!("obstacle_bar_{i}"),
                            media(B, &format!("act_g0{bar}")),
                        );
                        values.insert(format!("obstacle_{i}"), value.into());
                    }
                }
                for (i, id) in combos
                    .triggered_ids
                    .iter()
                    .filter(|&&id| (1..=12).contains(&id))
                    .enumerate()
                {
                    tracks.insert(format!("combo_{i}"), media(B, &format!("cdc_a{id:02}")));
                }
                if r.pending_retreat_or_move
                    && let Some(room) = st
                        .office
                        .room
                        .and_then(|i| adjacent_rooms(r, t).get(i).copied())
                {
                    values.insert("selected_item".into(), format!("room_{}", room.id).into());
                }
                project_rooms(
                    data,
                    r,
                    map,
                    (info, info_max),
                    &st.ui.unit_motion,
                    translations,
                    proj,
                );
            }
        }
        Screen::BuildResult => {
            proj.variants
                .insert("outcome".into(), st.ui.outcome.clamp(1, 4).to_string());
            let ui = &st.ui;
            let exhausted = matches!(ui.result_last_outcome, RaidOutcome::Exhausted);
            let status = match (ui.outcome, zh) {
                (1, true) if exhausted => "手牌和牌库耗尽，被捕，行动失败。",
                (1, false) if exhausted => "手札と山札が尽きて逮捕。潜入失敗。",
                (1, true) => "被警卫捕获，行动失败。",
                (1, false) => "警備に捕まり、潜入失敗。",
                (2, true) => "主动撤退，安全脱出。",
                (2, false) => "撤退し、無事に脱出。",
                (4, true) => "成功脱出。",
                (4, false) => "脱出成功。",
                (_, true) => "未突破房间，行动结束。",
                (_, false) => "部屋を突破できず潜入終了。",
            };
            let rooms = ui.result_room_clears;
            let treasures = ui.result_items.len();
            let mut changes = if zh {
                format!("{status}\n突破 {rooms} 间，获得 {treasures} 件财宝。")
            } else {
                format!("{status}\n突破 {rooms} 室、財宝 {treasures} 件獲得。")
            };
            if ui.vigilance_raised {
                changes.push_str(if zh {
                    "警戒度上升。"
                } else {
                    "警戒度上昇。"
                });
            }
            let detail = judgment(&ui.result_last_outcome, translations);
            if !exhausted && !detail.is_empty() && ui.outcome != 2 {
                changes.push_str(if zh {
                    "\n最后判定："
                } else {
                    "\n最終判定："
                });
                changes.push_str(&detail);
            }
            values.insert("result_changes".into(), changes.into());
            let start = ui
                .result_page
                .min(ui.result_turns.len().saturating_sub(TURNS));
            for i in 0..TURNS {
                let key = format!("result_turn_{i}");
                let Some(turn) = ui.result_turns.get(start + i) else {
                    proj.variants.insert(key, "off".into());
                    continue;
                };
                proj.variants.insert(key, "on".into());
                values.insert(
                    format!("result_success_{i}"),
                    i32::from(turn.success).into(),
                );
                if turn.category > 0 {
                    proj.tracks.insert(
                        format!("result_category_{i}"),
                        media(B, &format!("act_g{:02}", turn.category)),
                    );
                }
                for (field, value) in [
                    ("target", format!("{:2}", turn.target)),
                    ("power", format!("{:2}", turn.power)),
                    ("combo", format!("{:3}", turn.combo)),
                    ("score", format!("{:3}", turn.score)),
                ] {
                    values.insert(format!("result_{field}_{i}"), value.into());
                }
            }
            for i in 0..RESULTS {
                let key = format!("result_{i}");
                let tr = st
                    .ui
                    .result_items
                    .get(
                        ui.result_page
                            .min(ui.result_items.len().saturating_sub(1) / RESULTS)
                            * RESULTS
                            + i,
                    )
                    .and_then(|id| t.treasures.iter().find(|x| x.id == *id));
                proj.variants
                    .insert(key.clone(), if tr.is_some() { "on" } else { "off" }.into());
                if let Some(tr) = tr {
                    values.insert(
                        format!("treasure_{i}"),
                        translations.label("treasure.obj", &tr.name).into(),
                    );
                    values.insert(key.clone(), tr.points.into());
                    let thumb = media(BUILD, &format!("tre_a{:03}", tr.id));
                    proj.tracks.insert(key, thumb);
                }
            }
            let labels = if zh {
                [
                    "活动获得P",
                    "动作连击",
                    "结果连击",
                    "财宝P合计",
                    "财宝连击",
                    "合计",
                ]
            } else {
                [
                    "活動中獲得Ｐ",
                    "アクションコンボ",
                    "結果コンボ",
                    "財宝Ｐ合計",
                    "財宝コンボ",
                    "合計",
                ]
            };
            for (i, label) in labels.into_iter().enumerate() {
                values.insert(format!("label_{i}"), label.into());
                values.insert(
                    format!("points_str_{i}"),
                    format!("{:6}", st.ui.result_points[i]).into(),
                );
                values.insert(format!("points_{i}"), st.ui.result_points[i].into());
            }
        }
        _ => {}
    }
}

pub(super) fn card(data: &Data, prefix: &str, id: i32) -> MediaId {
    let entry = data.tables.card_entry(prefix, id);
    if !data.assets.is_empty() && !data.assets.contains(&(B.into(), entry.clone())) {
        return media(B, &format!("{prefix}50"));
    }
    MediaId {
        archive: B.into(),
        entry,
    }
}

fn layers(player: &super::state::SpActPlayer) -> Vec<&MotionSprite> {
    let mut sprites: Vec<_> = player
        .player
        .sprites
        .values()
        .flat_map(|slots| slots.values())
        .filter(|s| !s.image.is_empty())
        .collect();
    sprites.sort_by_key(|s| s.position[2]);
    sprites
}

fn project_sprite(
    proj: &mut TitleProjection,
    key: String,
    media: MediaId,
    s: &MotionSprite,
    map: bool,
) {
    use serde_json::json;
    let [x, y, _] = s.position;
    if s.positioned || s.position != [0; 3] {
        let field = if map { "track_offset" } else { "track_pos" };
        proj.values.insert(format!("{field}:{key}"), json!([x, y]));
    }
    if s.grid.cols > 1 || s.grid.rows > 1 {
        proj.values.insert(
            format!("track_grid:{key}"),
            json!([s.grid.cols, s.grid.rows, s.frame]),
        );
    }
    if s.zoom != [1.; 2] {
        proj.values
            .insert(format!("track_scale:{key}"), json!(s.zoom));
    }
    if s.alpha != 255 || s.color[3] != 0 {
        let [r, g, b, amount] = s.color;
        let channel = |v: i32| 1. - (255 - v) as f64 * amount as f64 / 65025.;
        proj.values.insert(
            format!("track_color:{key}"),
            json!([channel(r), channel(g), channel(b), s.alpha as f64 / 255.]),
        );
    }
    proj.tracks.insert(key, media);
}

fn direct_name(image: &str) -> String {
    let image = image.to_ascii_lowercase();
    image.strip_suffix(".agf").unwrap_or(&image).to_owned()
}

fn project_rooms(
    data: &Data,
    r: &RaidState,
    map: bool,
    (info, info_max): (i32, i32),
    unit: &super::state::SpActPlayer,
    translations: &Translations,
    proj: &mut TitleProjection,
) {
    let t = &data.tables;
    let sprites = layers(unit);
    if !map {
        let resolved = sprites.into_iter().filter_map(|sprite| {
            let entry = unit_entry(data, &sprite.image, sprite.pose).or_else(|| {
                let entry = media("unit", &direct_name(&sprite.image)).entry;
                data.assets
                    .contains(&("unit".into(), entry.clone()))
                    .then_some(entry)
            })?;
            Some((sprite, entry))
        });
        for (i, (sprite, entry)) in resolved.take(super::bp_raid::UNIT_LAYERS).enumerate() {
            project_sprite(
                proj,
                format!("actor_{i}"),
                MediaId {
                    archive: "unit".into(),
                    entry,
                },
                sprite,
                false,
            );
        }
        let tracks = &mut proj.tracks;
        tracks.insert("interior".into(), media(B, "landbg00"));
        if let Some(room) = current_room(r, t) {
            let base = format!("m{:03}", room.interior_id);
            for (key, name) in [
                ("obstacle", format!("{base}s{:02}", room.obstacle_id)),
                ("interior", base),
            ] {
                let m = media(BUILD, &name);
                if data.assets.contains(&(m.archive.clone(), m.entry.clone())) {
                    tracks.insert(key.into(), m);
                }
            }
        }
        return;
    }
    let adjacent = adjacent_rooms(r, t);
    for room in t
        .rooms
        .iter()
        .filter(|rm| rm.build_id == r.build_id && rm.floor == r.floor)
    {
        let id = room.id;
        let movable = r.pending_retreat_or_move && adjacent.iter().any(|rm| rm.id == id);
        proj.variants.insert(
            format!("tile_{id}"),
            if movable { "move" } else { "static" }.into(),
        );
        if movable {
            let mut row = ListItem::new(
                format!("room_{id}"),
                "room",
                translations.label("room.obj", room_display_name(room, info, info_max)),
            );
            row.thumbnail = Some(media(BUILD, &format!("rmap{:03}", room.sprite_id)));
            proj.lists.insert(format!("move_{id}"), vec![row]);
        }
        let current = id == r.current_room_id;
        proj.values.insert(
            format!("current_{id}"),
            (current && !r.pending_retreat_or_move).into(),
        );
        proj.values.insert(
            format!("tint:room_{id}"),
            adjacent.iter().any(|rm| rm.id == id).into(),
        );
        if current {
            // Room actions and map actors use separate media.
            let mut actors = sprites
                .iter()
                .filter(|s| !s.image.starts_with('@') && unit.action.is_none());
            for (prefix, base) in [("unit", "mu00a0"), ("partner", "mu01a0")] {
                let key = format!("{prefix}_{id}");
                if let Some(sprite) = actors.next() {
                    project_sprite(
                        proj,
                        key,
                        media("unit", &direct_name(&sprite.image)),
                        sprite,
                        true,
                    );
                } else if prefix == "partner"
                    || !unit.scripted
                    || unit.action.is_some()
                    || data
                        .assets
                        .contains(&("unit".into(), format!("{base}.agf")))
                {
                    proj.tracks.insert(key, media("unit", base));
                }
            }
        } else if !r.cleared_rooms.contains(&id) {
            proj.tracks
                .insert(format!("marker_{id}"), media(B, "act_g00"));
        }
    }
}

pub(super) fn launch(data: &Data, st: &mut KaitouState, p: &mut Progress) -> Result<()> {
    let bid = st.campaign.target_building.ok_or("missing raid target")?;
    start_raid(&mut st.campaign, &data.tables, bid, &mut p.vm.rng)?;
    Ok(())
}

pub(super) fn play_room(data: &Data, st: &mut KaitouState, p: &mut Progress) -> Result<()> {
    let t = &data.tables;
    let before = st.campaign.raid.as_ref().ok_or("not in raid")?;
    let guard_id = (p.vm.vars.get((2, 350)) == 2).then(|| p.vm.vars.get((2, 364)));
    let building = st
        .campaign
        .buildings
        .iter()
        .position(|b| b.id == before.build_id);
    let vigilance = building.map(|i| (i, st.campaign.buildings[i].vigilance));
    let (_, cards, margin) = resolve_play(&mut st.campaign, t, &mut p.vm.rng, guard_id)
        .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
    st.ui.hand_page = 0;
    st.ui.vigilance_raised |=
        vigilance.is_some_and(|(i, old)| st.campaign.buildings[i].vigilance > old);
    let raid = st.campaign.raid.as_ref().ok_or("not in raid")?;
    let success = raid.played_history.last().is_some_and(|turn| turn.success);
    let (id, size) = raid.motion.unwrap_or_default();
    let variants = motion_variants(&cards);
    let action = action_motion(data, id, size, &variants, margin);
    if let Some(action) = action {
        st.ui.unit_motion = Default::default();
        st.ui.unit_motion.action = Some(action);
    }
    p.vm.vars.set((2, 360), i32::from(success));
    Ok(())
}

pub(super) fn finish_raid(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    outcome: u8,
) -> Result<()> {
    let t = &data.tables;
    let ui = &mut st.ui;
    let raid = st.campaign.raid.as_ref().ok_or("missing raid outcome")?;
    let result = if raid.arrested {
        2
    } else {
        i32::from(raid.collected_treasures.is_empty())
    };
    p.vm.vars.set((2, 454), result);
    ui.result_items = if raid.arrested {
        Vec::new()
    } else {
        raid.collected_treasures.clone()
    };
    ui.result_last_outcome = raid.last_outcome.clone();
    ui.result_room_clears = raid.room_clears;
    ui.result_turns = raid
        .played_history
        .iter()
        .filter_map(|turn| turn.result.clone())
        .collect();
    ui.result_page = 0;
    ui.outcome = outcome;
    ui.cutin = None;
    ui.cutin_motion = Default::default();
    let res = settle_raid(&mut st.campaign, t);
    let action: i32 = ui.result_turns.iter().map(|turn| turn.combo).sum();
    ui.result_points = [
        res.room_points - action,
        action,
        res.res_combo_points,
        res.treasure_points,
        res.trea_combo_points,
        res.total_points,
    ];
    p.vm.vars.set((2, 460), ui.result_items.len() as i32);
    let count = ui.result_items.len() as i32;
    for index in [41, 46] {
        let total = p.vm.vars.get((2, index)).saturating_add(count);
        p.vm.vars.set((2, index), total);
    }
    p.vm.vars.set((2, 40), st.campaign.total_points);
    p.vm.vars.set((2, 45), st.campaign.season_points);
    Ok(())
}

super::flow_office::action_targets!(RaidAction {
    Launch => "raid:launch",
    Sort => "raid:sort",
    SortType => "raid:sort_type",
    ToggleMap => "raid:toggle_map",
    Clear => "raid:clear_sel",
    Left => "nav:left",
    Right => "nav:right",
    HandPage => "raid:hand_page",
    PrevPage => "nav:l",
    NextPage => "nav:r",
    Prev => "raid:prev",
    Next => "raid:next",
    ConfirmRoom => "raid:confirm_room",
    Move => "raid:move",
    SelectCard => "raid:select_card",
    ConfirmCard => "raid:confirm_card",
    Execute => "raid:execute",
    Retreat => "raid:retreat",
    Finish => "raid:finish",
} {
    Prep(usize) => "raid:prep",
});

fn clear_selection_ui(st: &mut KaitouState) {
    st.ui.cutin = None;
    st.ui.cutin_motion = Default::default();
    st.ui.hand_focus = None;
}

pub(super) fn start_launch(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    bid: i32,
) -> Result<Vec<AudioCmd>> {
    if !st.can_commit_map() {
        return Err("invalid raid launch".into());
    }
    bind_target(data, st, p, bid)?;
    clear_selection_ui(st);
    st.campaign.route_view_visible = true;
    st.ui.vigilance_raised = false;
    st.ui.hand_page = 0;
    weekly_event(9, data, st, p, profile)
}

pub(super) fn apply_action(
    data: &Data,
    st: &mut KaitouState,
    p: &mut Progress,
    profile: &mut Profile,
    action: RaidAction,
    item: Option<&str>,
) -> Result<Vec<AudioCmd>> {
    use RaidAction::*;
    let t = &data.tables;
    let mut audio = Vec::new();
    match action {
        Left | Right | PrevPage | NextPage | Launch | Execute | Retreat => {}
        ConfirmCard => {
            st.ui.cutin = None;
            st.ui.cutin_motion = Default::default();
        }
        _ => clear_selection_ui(st),
    }
    match action {
        Launch => return start_launch(data, st, p, profile, super::flow::building_id(item)?),
        Sort | SortType => {
            let r = st.campaign.raid.as_mut().ok_or("not in raid")?;
            r.hand.sort_by_cached_key(|card| {
                let def = t.cards.iter().find(|d| d.id == card.card_id);
                let (first, second) = if action == Sort {
                    (def.map_or(0, |d| d.owner), 0)
                } else {
                    def.map_or((0, 0), |d| (d.skill_flag, d.attr))
                };
                (first, second, card.card_id, card.instance_id.clone())
            });
        }
        ToggleMap => st.campaign.route_view_visible = !st.campaign.route_view_visible,
        Clear => {
            st.campaign
                .raid
                .as_mut()
                .ok_or("not in raid")?
                .selected_cards
                .clear();
        }
        Left | Right => {
            let r = st.campaign.raid.as_ref().ok_or("not in raid")?;
            if r.pending_retreat_or_move {
                let count = adjacent_rooms(r, t).len();
                if count == 0 {
                    return Err("no adjacent room".into());
                }
                st.office.room = Some(super::flow::cycle(st.office.room, count, action == Right));
                return Ok(audio);
            }
            let count = r
                .hand
                .len()
                .saturating_sub(st.ui.hand_page * HAND)
                .min(HAND);
            if count == 0 {
                return Err("empty hand".into());
            }
            st.ui.hand_focus = Some(super::flow::cycle(st.ui.hand_focus, count, action == Right));
        }
        HandPage | PrevPage | NextPage => {
            st.ui.hand_focus = None;
            let pages = st
                .campaign
                .raid
                .as_ref()
                .ok_or("not in raid")?
                .hand
                .len()
                .div_ceil(HAND);
            st.ui.hand_page =
                super::flow::cycle(Some(st.ui.hand_page), pages.max(1), action != PrevPage);
        }
        Prev => st.ui.result_page = st.ui.result_page.saturating_sub(1),
        Next => st.ui.result_page += 1,
        ConfirmRoom => {
            let raid = st.campaign.raid.as_mut().ok_or("not in raid")?;
            let index = st.office.room.take().ok_or("missing room focus")?;
            let id = adjacent_rooms(raid, t).get(index).ok_or("missing room")?.id;
            move_room(raid, t, id)?;
            enter_room(data, st, None);
            st.campaign.route_view_visible = false;
        }
        Move => {
            st.office.room = None;
            let id = item
                .and_then(|x| x.strip_prefix("room_"))
                .ok_or("missing room id")?
                .parse()?;
            move_room(st.campaign.raid.as_mut().ok_or("not in raid")?, t, id)?;
            enter_room(data, st, None);
            st.campaign.route_view_visible = false;
        }
        SelectCard | ConfirmCard => {
            let r = st.campaign.raid.as_mut().ok_or("not in raid")?;
            let iid = if action == ConfirmCard {
                let i = st.ui.hand_focus.ok_or("missing hand focus")?;
                r.hand
                    .get(st.ui.hand_page * HAND + i)
                    .ok_or("missing hand card")?
                    .instance_id
                    .clone()
            } else {
                let raw = item.ok_or("missing hand card")?;
                raw.strip_prefix("slot_").unwrap_or(raw).to_owned()
            };
            if r.pending_retreat_or_move || !r.hand.iter().any(|x| x.instance_id == iid) {
                return Err("invalid card selection".into());
            }
            let previous = selected_power_and_combos(r, t).1.triggered_ids;
            if let Some(pos) = r.selected_cards.iter().position(|x| x == &iid) {
                r.selected_cards.remove(pos);
            } else {
                r.selected_cards.push(iid);
            }
            st.ui.cutin = selected_power_and_combos(r, t)
                .1
                .triggered_ids
                .into_iter()
                .find(|id| (1..=12).contains(id) && !previous.contains(id))
                .map(|id| format!("acc_c{id:02}"));
            audio.extend(tick(data, st, 0)?);
        }
        Prep(idx) => {
            let msg = apply_prepara_charge(&mut st.campaign, idx, &mut p.vm.rng)
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            st.feedback = msg;
        }
        RaidAction::Execute => {
            let decision = st
                .campaign
                .raid
                .as_ref()
                .and_then(|r| execute_decision(r, t))
                .ok_or("cannot execute")?;
            clear_selection_ui(st);
            let r = st.campaign.raid.as_mut().ok_or("not in raid")?;
            match decision {
                super::raid::Execute::Move(id) => {
                    st.office.room = None;
                    move_room(r, t, id)?;
                    enter_room(data, st, None);
                    st.campaign.route_view_visible = false;
                }
                super::raid::Execute::Encounter => {
                    let guard = roll_guard(r, t, &mut p.vm.rng)?;
                    if guard.is_some() {
                        enter_room(data, st, guard);
                    }
                    p.vm.vars.set((2, 364), guard.unwrap_or(0));
                    p.vm.vars.set((2, 350), if guard.is_some() { 2 } else { 1 });
                    p.vm.vars.set((2, 940), 0);
                    audio =
                        weekly_event(if guard.is_some() { 35 } else { 36 }, data, st, p, profile)?;
                }
            }
        }
        Retreat => {
            retreat_raid(&mut st.campaign)
                .map_err(|e| -> Box<dyn std::error::Error> { e.into() })?;
            clear_selection_ui(st);
            finish_raid(data, st, p, 2)?;
            audio = weekly_event(33, data, st, p, profile)?;
        }
        Finish => {
            audio = weekly_event(12, data, st, p, profile)?;
        }
    }
    if let Some(raid) = &st.campaign.raid {
        st.ui.hand_page = st
            .ui
            .hand_page
            .min(raid.hand.len().saturating_sub(1) / HAND);
    }
    Ok(audio)
}

#[test]
fn concurrent_raid_audio_resumes_on_each_track() {
    use aoi_core::adapter::TitleAdapter;
    let mut data = Data::default();
    data.assets.insert(("unit".into(), "effect.wav".into()));
    data.voices.insert(4, vec!["!sample".into()]);
    data.assets.insert(("voice".into(), "sample.aog".into()));
    data.action_voices.insert("0/actor".into(), vec![1]);
    data.action_voices.insert("1/event".into(), vec![5]);
    data.action_lines
        .insert(5, vec!["*".into(), "!sample".into()]);
    let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 1 1\nFREE TLPLAY 1\nSP 0 LOAD idle.agf 0\nVOICE 4\nPLAY WAIT 2\nNEXT SP 0 LOAD end.agf 0\nTL 1 1 1\nSP 0 POS 10 20 30\nSP 0 LOAD @p:friend,idle,left 0\nWAIT 1\nFREE WAVE absent.wav 2\nFREE WAVE effect.wav 0\nWAVE effect.wav 2\nWAIT 2\nVOICE @w:actor,event 3").unwrap();
    data.motions.insert(("unit".into(), "mu00".into()), script);
    let mut st = KaitouState {
        screen: Screen::InfiltrationWnd,
        ..Default::default()
    };
    let first = tick(&data, &mut st, 0).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(data.voice(&first[0].cue).as_deref(), Some("sample.aog"));
    assert_eq!(st.ui.unit_motion.player.tracks.len(), 2);
    let mut restored = KaitouState::from_value(&st.to_value().unwrap()).unwrap();
    data.unit_paths.extend([
        ("0/friend".into(), "unit".into()),
        ("1/idle".into(), "x".into()),
        ("2/left".into(), "1".into()),
    ]);
    data.assets.insert(("unit".into(), "unitx1.agf".into()));
    let mut projection = TitleProjection::default();
    project_rooms(
        &data,
        &RaidState::default(),
        false,
        (0, 0),
        &restored.ui.unit_motion,
        &Translations::default(),
        &mut projection,
    );
    assert_eq!(projection.tracks["actor_0"].entry, "unitx1.agf");
    assert_eq!(
        projection.values["track_pos:actor_0"],
        serde_json::json!([10, 20])
    );
    let wave = tick(&data, &mut restored, 1).unwrap();
    assert_eq!(wave.len(), 1);
    assert_eq!(
        (&*wave[0].channel, wave[0].source.as_deref(), &*wave[0].cue),
        ("se:13", Some("unit"), "effect.wav")
    );
    assert_eq!(restored.ui.unit_motion.frame.as_deref(), Some("idle"));
    assert!(tick(&data, &mut restored, 1).unwrap().is_empty());
    assert_eq!(restored.ui.unit_motion.frame.as_deref(), Some("end"));
    let last = tick(&data, &mut restored, 1).unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0].channel, "voice:5");
    assert_eq!(data.voice(&last[0].cue).as_deref(), Some("sample.aog"));
    assert!(restored.ui.unit_motion.player.is_finished());
    assert!(tick(&data, &mut restored, 5).unwrap().is_empty());
}

#[test]
fn action_voice_draws_before_asset_lookup() {
    use aoi_core::adapter::TitleAdapter;
    let mut data = Data::default();
    data.action_voices.insert("0/a".into(), vec![0]);
    data.action_voices.insert("1/e".into(), vec![1]);
    data.action_lines
        .insert(1, vec!["!first||!missing|!last".into()]);
    for file in ["first.aog", "last.aog"] {
        data.assets.insert(("voice".into(), file.into()));
    }
    let mut rng = aoi_core::vm::prng::Random::default();
    let draws = (0..64)
        .map(|_| {
            rng.aoi_random(0, 0);
            rng.aoi_random(0, 0);
            let expected =
                [Some("first.aog"), None, Some("last.aog")][rng.aoi_random(0, 2) as usize];
            let actual = data.voice("@w:a,e");
            assert_eq!(actual.as_deref(), expected);
            actual
        })
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        draws,
        [Some("first.aog".into()), None, Some("last.aog".into())].into()
    );
}

#[test]
fn audio_regression_leading_silence_is_one_alternative() {
    use aoi_core::adapter::TitleAdapter;
    let mut data = Data::default();
    data.voices.insert(9, vec!["*|!valid".into()]);
    data.assets.insert(("voice".into(), "valid.aog".into()));
    let draws = (0..16)
        .map(|_| data.voice("9"))
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(draws, [None, Some("valid.aog".into())].into());
    assert_eq!(data.audio_token("*"), None);
}

#[test]
fn variant_and_concurrent_tracks_survive_cold_load() {
    let mut data = Data::default();
    for name in ["ra04b00a", "ra04b06b", "ra04b20a"] {
        let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 3 1\nFREE TLPLAY 1\nSP 0 LOAD one.agf 0\nPLAY SP 0 POS 20 40 2 4\nTL 1 2 1\nSP 0 LOAD two.agf 0\nPLAY SP 0 POS 8 4 0 4").unwrap();
        data.motions.insert(("unit".into(), name.into()), script);
    }
    let mut st = KaitouState {
        screen: Screen::InfiltrationWnd,
        ..Default::default()
    };
    use super::rules::ComboCardView;
    let first = ComboCardView {
        card_id: 1,
        owner: 1,
        attr: 2,
        power: 6,
        skill_flag: 0,
    };
    let second = ComboCardView {
        card_id: 2,
        owner: 2,
        attr: 3,
        power: 4,
        skill_flag: -1,
    };
    let variants = motion_variants(&[first, second]);
    assert_eq!(variants, [2, 6, 20]);
    assert_eq!(
        motion_variants(&[ComboCardView { power: 4, ..first }, second]),
        [20]
    );
    assert_eq!(
        action_motion(&data, 4, 2, &[2, 6], 5).as_deref(),
        Some("ra04b06b")
    );
    assert_eq!(
        action_motion(&data, 4, 1, &[2, 6], 4).as_deref(),
        Some("ra04b00a")
    );
    st.ui.unit_motion.action = action_motion(&data, 4, 1, &variants, 10);
    assert_eq!(st.ui.unit_motion.action.as_deref(), Some("ra04b20a"));
    tick(&data, &mut st, 1).unwrap();
    let mut cold = KaitouState::from_value(&st.to_value().unwrap()).unwrap();
    tick(&data, &mut cold, 1).unwrap();
    let sprites = &cold.ui.unit_motion.player.sprites;
    assert_eq!(sprites[&0][&0].position, [10, 20, 1]);
    assert_eq!(sprites[&1][&0].position, [4, 2, 0]);
}
