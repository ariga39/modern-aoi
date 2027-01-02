use super::*;
use aoi_core::{
    script_rt::{self, ExecutionScope},
    session::ListItem,
};
use campaign::{CampaignState, Slot, int, name as label};
use screens::{EXTRA, OFFICE, TABS};
pub(super) fn number(p: &Progress, index: u16) -> i32 {
    p.vm.vars
        .scenario
        .get(&(2 << 16 | u32::from(index)))
        .copied()
        .unwrap_or(0)
}
pub(super) fn enabled(p: &Progress, index: i32) -> bool {
    (0..5000).contains(&index)
        && p.vm
            .vars
            .scenario
            .get(&(4 << 16 | index as u32))
            .is_some_and(|v| *v != 0)
}

fn screen(p: &Progress) -> &str {
    if let Boundary::Custom(n) = &p.boundary {
        return n;
    }
    p.transient["panel"]
        .as_str()
        .or(p.checkpoint.as_deref())
        .unwrap_or(if p.route.is_empty() { "Logo" } else { &p.route })
}
fn panel(p: &mut Progress, name: &str) {
    p.transient = json!({"panel":name});
}
fn reset(p: &mut Progress, route: &str) {
    *p = Progress {
        route: route.into(),
        title_state: json!({"route":route}),
        media_request_id: p.media_request_id,
        ..Default::default()
    };
}
fn sound(channel: &str, cue: &str) -> AudioCmd {
    AudioCmd {
        channel: channel.into(),
        source: None,
        cue: cue.into(),
    }
}
pub(super) fn flag(profile: &Profile, index: u32) -> bool {
    profile
        .global
        .vars
        .get(&((0x44 << 16) | index))
        .is_some_and(|v| *v != 0)
}
fn extra(profile: &Profile) -> bool {
    flag(profile, 11) || (20..28).any(|i| flag(profile, i))
}
fn slot(p: &Progress, i: u8) -> u8 {
    p.transient["page"].as_u64().unwrap_or_default() as u8 * 10 + i
}
fn can_save(p: &Progress) -> bool {
    p.route == "Start"
        && (matches!(p.boundary, Boundary::Line(_))
            || matches!(p.boundary, Boundary::End)
                && matches!(p.checkpoint.as_deref(), Some("Office" | "Dungeon")))
}
fn bindings(profile: &Profile) -> Vec<serde_json::Value> {
    profile
        .settings
        .key_bindings
        .as_ref()
        .and_then(|v| v.as_array())
        .filter(|a| a.len() == 10)
        .cloned()
        .unwrap_or_else(|| vec![json!(null); 10])
}

impl Data {
    pub(super) fn view(
        &self,
        p: &Progress,
        profile: &Profile,
        policy: &StreamerPolicy,
        tr: &Translations,
    ) -> TitleProjection {
        let name = screen(p);
        let mut v = TitleProjection {
            screen_id: if name == "Quit" { "Title" } else { name }.into(),
            ..Default::default()
        };
        let s = &profile.settings;
        let keys = bindings(profile);
        v.values.insert("key_bindings".into(), json!(keys));
        v.values.insert("fullscreen".into(), json!(s.fullscreen));
        let a = &mut v.available_actions;
        if name != "Quit" && p.transient["slot"].is_null() {
            a.insert("ui:fullscreen".into());
        }
        let actions: &[&str] = match name {
            "Logo" => {
                v.values.insert(
                    "logo_frame".into(),
                    json!((p.elapsed / FRAME_TICKS).min(23)),
                );
                v.values.insert("wait_active".into(), json!(true));
                &["logo:skip", "tick"]
            }
            "Title" => {
                v.values.insert("extra".into(), json!(extra(profile)));
                if extra(profile) {
                    a.insert("title:extra".into());
                }
                &[
                    "title:prologue",
                    "title:start",
                    "title:load",
                    "title:option",
                    "title:manual",
                    "title:quit",
                    "open:option",
                ]
            }
            "Office" | "Dungeon" => {
                let confirming = p.transient["return_prompt"].is_string();
                if name == "Dungeon"
                    && let Some(board) = self.board_view(p)
                {
                    let selected = board["selected"].as_u64();
                    let enemy = board["actors"]
                        .as_object()
                        .and_then(|m| {
                            m.values()
                                .find(|v| selected.is_some() && v["tile"].as_u64() == selected)
                        })
                        .map_or_else(String::new, |v| format!("   Enemy HP {}", v["hp"]));
                    v.values.insert(
                        "board_status".into(),
                        json!(format!(
                            "HP {}/{}   Fatigue {}   Curse {}   Clock {}{}",
                            number(p, 100),
                            number(p, 101),
                            number(p, 106),
                            number(p, 103),
                            number(p, 220),
                            enemy
                        )),
                    );
                    let battle = &p.title_state["battle"];
                    v.values.insert(
                        "board_log".into(),
                        json!(format!(
                            "{}   {}   {}",
                            battle["previous"].as_str().unwrap_or_default(),
                            battle["log"].as_str().unwrap_or_default(),
                            battle["reward"].as_str().unwrap_or_default()
                        )),
                    );
                    v.values.insert("board".into(), board);
                    if !confirming {
                        a.insert("board:select".into());
                        if self.by_id("numdata.obj", 261).is_some() {
                            a.insert("board:wait".into());
                            v.values.insert("board:wait".into(), json!(true));
                            v.values.insert("board_wait_label".into(), json!("Wait"));
                        }
                        let commands = self.commands(p).unwrap_or_else(|err| {
                            v.values.insert("board_log".into(), json!(err.to_string()));
                            vec![]
                        });
                        if commands
                            .windows(2)
                            .any(|pair| pair[0].target == pair[1].target)
                        {
                            a.insert("board:next".into());
                            v.values.insert("board:next".into(), json!(true));
                            v.values
                                .insert("board_next_label".into(), json!("Next action"));
                        }
                        for cmd in commands {
                            let target = format!("board:{}", cmd.target);
                            if !a.insert(target.clone()) {
                                continue;
                            }
                            v.values.insert(target, json!(true));
                            v.values
                                .insert(format!("board_{}_label", cmd.target), json!(cmd.label));
                        }
                    }
                    for (action, show, label) in [
                        ("return", enabled(p, 44) && !confirming, "Return to town"),
                        ("confirm", confirming, "Confirm return"),
                        ("cancel", confirming, "Cancel"),
                    ] {
                        let target = format!("board:{action}");
                        v.values.insert(target.clone(), json!(show));
                        if show {
                            a.insert(target);
                            v.values
                                .insert(format!("board_{action}_label"), json!(label));
                        }
                    }
                } else if !policy.active
                    && let Some(m) =
                        self.media
                            .sprite(p.title_state["office_bg"].as_str().unwrap_or(
                                if number(p, 40) == 1 {
                                    "bg007a00"
                                } else {
                                    "bg001a00"
                                },
                            ))
                {
                    v.tracks.insert("backdrop".into(), m);
                }
                v.values.insert(
                    "calendar".into(),
                    json!(format!(
                        "{name}    {}    {}/{}/{}   {:02}:{:02}    {}",
                        number(p, 30),
                        number(p, 32),
                        number(p, 33),
                        number(p, 34),
                        number(p, 223),
                        number(p, 224),
                        number(p, 50)
                    )),
                );
                if name == "Office" {
                    for (i, &target) in OFFICE.iter().enumerate() {
                        if enabled(p, if i < 5 { 11 + i as i32 } else { 15 + i as i32 }) {
                            a.insert(target.into());
                        }
                    }
                    a.insert("open:log".into());
                }
                if confirming {
                    &[]
                } else {
                    &["open:save", "open:load", "open:option"]
                }
            }
            "Map" => {
                for n in 1..=12 {
                    let target = format!("enter:{n}");
                    let visible = self.location(p, n).is_some()
                        && self.media.sprite(&format!("adv_c{n:02}")).is_some();
                    if visible {
                        a.insert(target.clone());
                    }
                    v.values.insert(target, json!(visible));
                }
                &["back"]
            }
            "Carryover" => {
                v.lists.insert("items".into(), self.management(p, name));
                &["manage"]
            }
            n if OFFICE.contains(&n) || n == "Quests" => {
                let mut rows = self.management(p, n);
                if policy.active {
                    for row in &mut rows {
                        row.label = "[Hidden]".into();
                    }
                }
                v.lists.insert("items".into(), rows);
                &["back", "manage"]
            }
            "Quit" => {
                v.feedback = "quit".into();
                &[]
            }
            "Start" | "Prologue" | "Replay" => {
                self.dialogue(p, profile, policy, tr, &mut v);
                return v;
            }
            "BackLogWnd" => {
                v.lists.insert(
                    "items".into(),
                    p.history
                        .iter()
                        .enumerate()
                        .rev()
                        .map(|(i, m)| {
                            let label = if policy.active {
                                "[Hidden]".into()
                            } else {
                                format!("{} {}", tr.label(&m.path, &m.speaker), m.render(tr))
                            };
                            let mut item = ListItem::new(i.to_string(), "history", label);
                            item.enabled = !policy.active && self.voice(&m.voice).is_some();
                            item
                        })
                        .collect(),
                );
                &["back", "history:voice", "ui:auto", "ui:skip"]
            }
            "Save" | "Load" => {
                let saving = name == "Save";
                if p.transient["slot"].is_number() {
                    v.modal = Some("note".into());
                    v.values
                        .insert("note_slot".into(), p.transient["slot"].clone());
                    &["save:confirm", "modal:cancel"]
                } else {
                    if can_save(p) {
                        a.insert("open:save".into());
                    }
                    if !saving {
                        a.insert("page:10".into());
                    }
                    for i in 0..10 {
                        a.insert(format!("page:{i}"));
                        let n = slot(p, i);
                        use aoi_core::profile::SlotStatus;
                        let save = profile.slot_summary(n);
                        if matches!(save, SlotStatus::Occupied(_))
                            || (saving && matches!(save, SlotStatus::Empty))
                        {
                            a.insert(format!("slot:{i}"));
                        }
                        let note = match save {
                            SlotStatus::Occupied(save) if !policy.notes_hidden() => save.note,
                            SlotStatus::Occupied(_) => "[Hidden]".into(),
                            SlotStatus::Empty => String::new(),
                            SlotStatus::Corrupt => "Invalid save".into(),
                        };
                        v.values
                            .insert(format!("note{i}"), json!(format!("{n:02}  {note}")));
                    }
                    &["back", "open:load"]
                }
            }
            "Manual" => {
                let page = p.transient["page"].as_u64().unwrap_or(0);
                if !policy.active
                    && let Some(m) = self.media.sprite(&format!("hlp_c{page:02}"))
                {
                    v.tracks.insert("page".into(), m);
                }
                for i in 0..12 {
                    a.insert(format!("manual:{i}"));
                }
                &["back"]
            }
            "ExtraMain" => {
                a.extend(EXTRA.map(String::from));
                &["back"]
            }
            "Gallery" => {
                if !policy.active
                    && let Some(m) = p.transient["picture"]
                        .as_str()
                        .and_then(|n| self.media.sprite(n))
                {
                    v.tracks.insert("picture".into(), m);
                }
                &["back"]
            }
            name if EXTRA.contains(&name) => {
                let mut items = self.extras(name, profile, policy);
                if name == "ExtraUnit"
                    && let Some(i) = p.transient["unit"]
                        .as_str()
                        .and_then(|v| v.parse::<usize>().ok())
                    && let Some(row) = self.tables["unit.obj"].rows().nth(i)
                    && let Some(item) = items
                        .iter_mut()
                        .find(|item| item.enabled && item.instance_id == i.to_string())
                {
                    let count = &profile.global.title_global["units"][int(row, 0).to_string()];
                    item.label.push_str(&format!(" ({count})"));
                }
                v.lists.insert("items".into(), items);
                &["back", "extra:select"]
            }
            name if TABS.contains(&name) => {
                a.extend(TABS.map(String::from));
                for tab in TABS {
                    v.values.insert(tab.into(), json!(name == tab));
                }
                if name == "OptionWnd" {
                    if can_save(p) {
                        a.insert("open:save".into());
                    }
                    a.insert("open:load".into());
                    for key in ["fullscreen", "autosave"] {
                        for i in 0..2 {
                            a.insert(format!("{key}:{i}"));
                            v.values.insert(
                                format!("{key}:{i}"),
                                json!(if key == "fullscreen" {
                                    s.fullscreen == (i == 1)
                                } else {
                                    s.auto_save == (i == 0)
                                }),
                            );
                        }
                    }
                } else if name == "OptionText" {
                    for key in ["alpha", "speed", "auto", "skip"] {
                        for i in 0..if key == "skip" { 2 } else { 5 } {
                            a.insert(format!("{key}:{i}"));
                            let selected = match key {
                                "alpha" => {
                                    s.title_settings["alpha"].as_u64().unwrap_or(4) == i as u64
                                }
                                "auto" => s.auto_speed == (5 - i) * 10,
                                "speed" => s.text_speed == i,
                                _ => s.skip_all == (i == 1),
                            };
                            v.values.insert(format!("{key}:{i}"), json!(selected));
                        }
                    }
                } else if name == "OptionSound" {
                    for i in 0..4 {
                        v.values.insert(format!("mute:{i}"), json!(s.muted[i]));
                        v.values.insert(format!("unmute:{i}"), json!(!s.muted[i]));
                        for key in ["down", "up", "mute", "unmute"] {
                            a.insert(format!("{key}:{i}"));
                        }
                        v.values.insert(
                            format!("volume{i}"),
                            json!(if s.muted[i] {
                                "Off".into()
                            } else {
                                s.volumes[i].to_string()
                            }),
                        );
                    }
                } else {
                    for (i, key) in keys.iter().enumerate() {
                        a.insert(format!("bind:{i}"));
                        v.values.insert(
                            format!("key{i}"),
                            json!(if p.transient["listening"] == i {
                                "…"
                            } else {
                                key.as_str().unwrap_or(
                                    [
                                        "Up", "Down", "Left", "Right", "Q", "E", "Enter", "Escape",
                                        "Ctrl", "O",
                                    ][i],
                                )
                            }),
                        );
                    }
                    if let Some(i) = p.transient["listening"].as_u64() {
                        v.values.insert("keyconfig_listening".into(), json!(i));
                        a.insert(format!("keyconfig:rebind:{i}"));
                    }
                }
                &[
                    "back",
                    "return:title",
                    "title:quit",
                    "title:manual",
                    "settings:reset",
                ]
            }
            _ => &[],
        };
        a.extend(actions.iter().map(|s| s.to_string()));
        v
    }

    fn dialogue(
        &self,
        p: &Progress,
        profile: &Profile,
        policy: &StreamerPolicy,
        tr: &Translations,
        v: &mut TitleProjection,
    ) {
        let s = &profile.settings;
        let show = matches!(p.boundary, Boundary::Line(_) | Boundary::Popup { .. })
            && p.transient["hide"] != true
            && p.title_state["frame_out"] != true;
        v.variants.insert(
            "show_message_box".into(),
            if show { "on" } else { "off" }.into(),
        );
        let values = &mut v.values;
        values.insert("show_message_box".into(), json!(show));
        values.insert("was_read".into(), json!(p.was_read));
        values.insert("skip_all".into(), json!(s.skip_all));
        values.insert("indicator".into(), json!(u8::from(p.was_read)));
        values.insert("history_len".into(), json!(p.history.len()));
        values.insert(
            "text_speed_cps".into(),
            json!([10, 22, 45, 90, 0][s.text_speed.min(4) as usize]),
        );
        values.insert(
            "window_alpha_opacity".into(),
            json!(
                [0.35, 0.5, 0.625, 0.8, 1.]
                    [s.title_settings["alpha"].as_u64().unwrap_or(4).min(4) as usize]
            ),
        );
        values.insert("auto_mode".into(), json!(p.transient["auto"] == true));
        values.insert("skip_mode".into(), json!(p.transient["skip"] == true));
        values.insert("auto_voice_wait".into(), json!(true));
        if !policy.active {
            let stage = &p.vm.stage;
            if let Some(m) = self.media.sprite(&stage.bg) {
                v.tracks.insert("bg".into(), m);
            }
            let mut portraits: Vec<_> = stage.portraits.values().collect();
            portraits.sort_by_key(|c| c.z);
            for (i, c) in portraits.iter().enumerate() {
                if let Some(m) = self.media.sprite(&c.file) {
                    if let (Some(x), Some(origin)) = (
                        [38, 188, 339, 490, 640, 790, 941, 1091, 1242, 0]
                            .get(c.pos.rem_euclid(10) as usize),
                        self.media.origins.get(&c.file),
                    ) {
                        let [dx, dy, percent] = host::pose(&p.title_state, c.pos, p.elapsed);
                        let scale = percent as f64 / 100.;
                        values.insert(format!("track_scale:portrait_{i}"), json!(scale));
                        values.insert(
                            format!("track_pos:portrait_{i}"),
                            json!([
                                f64::from(*x) + dx as f64 - f64::from(origin[0]) * scale,
                                720. + dy as f64 - f64::from(origin[1]) * scale
                            ]),
                        );
                    }
                    v.tracks.insert(format!("portrait_{i}"), m);
                }
            }
        }
        let a = &mut v.available_actions;
        let mut choices = vec![];
        match &p.boundary {
            Boundary::Movie(file) => {
                values.insert("movie_active".into(), json!(true));
                values.insert("movie_file".into(), json!(file));
                values.insert("media_request_id".into(), json!(p.media_request_id));
                a.extend(["movie:skip".into(), "movie:complete".into()]);
            }
            Boundary::Choices(items) | Boundary::PopSel { choices: items, .. } => {
                for (i, item) in items.iter().enumerate() {
                    choices.push(ListItem::new(
                        format!("choice_{i}"),
                        "choice",
                        if policy.active {
                            "[Hidden]"
                        } else {
                            tr.label(
                                item.id.split_once('#').map_or(&item.id, |(path, _)| path),
                                &item.label,
                            )
                        },
                    ));
                }
                a.insert("choose".into());
            }
            Boundary::Line(m) => {
                let speaker = tr.label(&m.path, &m.speaker);
                values.insert("speaker".into(), json!(speaker));
                values.insert("has_speaker".into(), json!(!speaker.is_empty()));
                values.insert("line_id".into(), json!(m.id()));
                if !policy.active
                    && !m.face.is_empty()
                    && let Some(face) = self.media.sprite(&m.face)
                {
                    v.tracks.insert("face".into(), face);
                }
                if !policy.active && self.voice(&m.voice).is_some() {
                    a.insert("voice:repeat".into());
                }
                if can_save(p) {
                    a.insert("open:save".into());
                }
                a.extend(
                    [
                        "advance",
                        "tick",
                        "ui:auto",
                        "ui:skip",
                        "open:log",
                        "open:option",
                        "open:load",
                        "ui:hide_box",
                        "return:title",
                    ]
                    .map(String::from),
                );
            }
            Boundary::Wait(_) => {
                values.insert("wait_active".into(), json!(true));
                a.extend(["advance".into(), "tick".into()]);
            }
            Boundary::Popup { text, .. } => {
                values.insert("message".into(), json!(text));
                a.insert("advance".into());
            }
            _ => {}
        }
        v.lists.insert("choices".into(), choices);
    }
}

impl Data {
    pub(super) fn act(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        policy: &StreamerPolicy,
        action: &SemanticAction,
    ) -> Result<Vec<AudioCmd>> {
        let target = action.target.as_str();
        let mut audio = vec![];
        let mut run = false;
        match target {
            "board:cancel" => p.transient = json!(null),
            "board:return" if screen(p) == "Dungeon" && enabled(p, 44) => {
                p.transient = json!({"return_prompt":"command"});
            }
            "board:confirm" if screen(p) == "Dungeon" => {
                let command = p.transient["return_prompt"]
                    .as_str()
                    .ok_or("missing return prompt")?
                    == "command";
                p.transient = json!(null);
                p.title_state["room_phase"] = json!("leave");
                if command {
                    p.vm.vars.set((2, 240), 1);
                }
                run = (command && self.invoke_slot(p, 14)?) || self.resume_room(p)?;
            }
            "board:next" if screen(p) == "Dungeon" => {
                p.transient["skill_index"] = json!(
                    p.transient["skill_index"]
                        .as_u64()
                        .unwrap_or_default()
                        .wrapping_add(1)
                );
            }
            "board:wait" if screen(p) == "Dungeon" => run = self.wait_turn(p)?,
            "board:attack" | "board:skill" | "board:item" if screen(p) == "Dungeon" => {
                let cmd = self
                    .commands(p)?
                    .into_iter()
                    .find(|c| target.strip_prefix("board:") == Some(c.target))
                    .ok_or("unavailable combat action")?;
                run = self.perform(p, cmd)?;
            }
            "board:select" if screen(p) == "Dungeon" => {
                let pos = serde_json::from_value(action.value.clone())?;
                run = self.select_tile(p, pos)?;
            }
            "logo:skip" | "tick" if screen(p) == "Logo" => {
                if target == "tick" {
                    p.elapsed = p
                        .elapsed
                        .saturating_add(serde_json::from_value(action.value.clone())?);
                    if p.elapsed < LOGO_TICKS {
                        return Ok(audio);
                    }
                }
                audio.push(sound("stop-se", ""));
                if profile.global.unlocked.contains(SEEN) || flag(profile, 10) {
                    reset(p, "Title");
                } else {
                    reset(p, "Prologue");
                    self.begin(&mut p.vm, "Prologue")?;
                    run = true;
                }
            }
            "title:start" | "title:prologue" => {
                let route = if target == "title:start" {
                    "Start"
                } else {
                    "Prologue"
                };
                reset(p, route);
                if route == "Start" {
                    p.vm.vars.set((4, 0), 1);
                    p.vm.vars.set((4, 1), 1);
                    p.title_state["carryover"] = profile.global.title_global["carryover"].clone();
                    p.vm.vars.set((2, 303), 1);
                    if self.by_id("numdata.obj", 210).is_some() {
                        for (k, n) in [
                            (45, 1),
                            (
                                110,
                                self.parameter(210, 0)
                                    .clamp(1, self.parameter(100, 1).max(1)),
                            ),
                            (111, self.parameter(210, 1)),
                            (52, self.parameter(100, 2).clamp(0, 1)),
                            (54, self.parameter(100, 3).clamp(0, 1)),
                        ] {
                            p.vm.vars.set((2, k), n);
                        }
                        p.vm.vars.set((4, 51), 1);
                    }
                }
                if route == "Start" && self.by_id("weapon.obj", 1).is_some() {
                    let mut campaign = CampaignState::default();
                    if self.by_id("unit.obj", 1).is_some() {
                        campaign.units.insert(0, 1);
                    }
                    campaign.weapons.insert(
                        1,
                        campaign::Gear {
                            owned: true,
                            level: 1,
                        },
                    );
                    campaign.equipped = Some(1);
                    campaign.store(&mut p.title_state);
                }
                self.begin(&mut p.vm, route)?;
                run = true;
            }
            "ui:fullscreen" => {
                profile.settings.fullscreen = !profile.settings.fullscreen;
                profile.settings_changed()?;
            }
            "title:quit" => reset(p, "Quit"),
            "return:title" => {
                reset(p, "Title");
                audio.push(sound("stop-bgm", ""));
            }
            name if OFFICE.contains(&name) => {
                let j = OFFICE.iter().position(|&n| n == name).unwrap() as u16;
                let command = if j < 5 { j + 1 } else { j + 5 };
                for (key, value) in [
                    (300, i32::from(command)),
                    (301, 0),
                    (302, 0),
                    (550, i32::from(command)),
                ] {
                    p.vm.vars.set((2, key), value);
                }
                if j <= 4 && p.vm.boxes.contains_key(&2) {
                    p.title_state["after_slot"] = json!(name);
                    run = self.invoke_slot(p, 2)?;
                } else {
                    panel(p, name);
                }
            }
            "manage" => {
                let id = action.item_id.as_deref().ok_or("missing selection")?;
                run = self.manage(p, profile, id)?;
            }
            t if t.starts_with("enter:") => {
                let row = self.location(p, t[6..].parse()?).ok_or("locked location")?;
                for (k, n) in [
                    (200, int(row, 0)),
                    (350, int(row, 0)),
                    (555, int(row, 0)),
                    (290, int(row, 14)),
                    (291, int(row, 15)),
                    (301, 1),
                ] {
                    p.vm.vars.set((2, k), n);
                }
                p.title_state["enter"] = json!(int(row, 0));
                p.transient = json!(null);
                run = self.invoke_slot(p, 7)? || self.next_office_event(p)?;
            }
            "title:load" | "open:load" => panel(p, "Load"),
            "open:save" => panel(p, "Save"),
            "title:option" | "open:option" => panel(p, "OptionWnd"),
            "open:log" => panel(p, "BackLogWnd"),
            "title:manual" => panel(p, "Manual"),
            "title:extra" => panel(p, "ExtraMain"),
            name if TABS.contains(&name) || EXTRA.contains(&name) => panel(p, name),
            "back" => match screen(p).to_owned().as_str() {
                "Gallery" => panel(p, "ExtraCG"),
                name if EXTRA.contains(&name) => {
                    panel(p, "ExtraMain");
                    if name == "ExtraSound" {
                        audio.push(sound("stop-bgm", ""));
                    }
                }
                _ => p.transient = json!(null),
            },
            "modal:cancel" => p.transient["slot"] = json!(null),
            "save:confirm" => {
                let n: u8 = serde_json::from_value(p.transient["slot"].clone())?;
                let note = action.value.as_str().ok_or("missing note")?;
                if n >= 100 || !can_save(p) || note.chars().count() > 128 {
                    return Err("invalid save".into());
                }
                profile.save(n, note.into(), p)?;
                profile.flush()?;
                p.transient = json!(null);
            }
            "ui:hide_box" => p.transient["hide"] = json!(p.transient["hide"] != true),
            "ui:auto" | "ui:skip" => {
                let (mode, other) = if target == "ui:auto" {
                    ("auto", "skip")
                } else {
                    ("skip", "auto")
                };
                if !p.transient.is_object() {
                    p.transient = json!({});
                }
                let enabled = p.transient[mode] != true;
                p.transient[mode] = json!(enabled);
                if enabled {
                    p.transient[other] = json!(false);
                }
                p.elapsed = 0;
            }
            "tick" => {
                run = script_rt::tick_boundary(
                    p,
                    profile,
                    serde_json::from_value(action.value.clone())?,
                    p.transient["auto"] == true,
                    p.transient["skip"] == true,
                );
            }
            "voice:repeat" | "history:voice" => {
                let m = if target == "voice:repeat" {
                    p.history.last()
                } else {
                    p.history.get(
                        action
                            .item_id
                            .as_deref()
                            .ok_or("missing history")?
                            .parse::<usize>()?,
                    )
                }
                .ok_or("missing message")?;
                if !policy.active && self.voice(&m.voice).is_some() {
                    audio.push(sound("voice", &m.voice));
                }
            }
            "extra:select" => {
                let id = action.item_id.as_deref().ok_or("missing item")?;
                let panel = screen(p);
                if !self
                    .extras(panel, profile, policy)
                    .iter()
                    .any(|item| item.enabled && item.instance_id == id)
                {
                    return Err("unavailable extra item".into());
                }
                match panel {
                    "ExtraUnit" => p.transient["unit"] = json!(id),
                    "ExtraSound" => audio.push(sound("bgm", id)),
                    "ExtraCG" => p.transient = json!({"panel":"Gallery","picture":id}),
                    "ExtraEvnt" => {
                        let (file, n) = id.split_once('/').ok_or("invalid replay")?;
                        reset(p, "Replay");
                        p.vm.start_at(file, n.parse()?);
                        run = true;
                    }
                    _ => return Err("no selection".into()),
                }
            }
            "advance" if p.transient["hide"] == true => p.transient = json!(null),
            "advance" | "choose" | "movie:complete" | "movie:skip" => {
                run = script_rt::complete_generic(p, action)?;
            }
            "settings:reset" => {
                let s = &mut profile.settings;
                *s = aoi_core::profile::Settings {
                    streamer: s.streamer,
                    font: s.font.clone(),
                    ..Default::default()
                };
                profile.settings_changed()?;
            }
            _ => {
                let (key, i) = target.rsplit_once(':').ok_or("invalid control")?;
                let i = i.parse::<usize>()?;
                match key {
                    "manual" | "page" => p.transient["page"] = json!(i),
                    "slot" => {
                        let n = slot(p, i as u8);
                        if screen(p) == "Save" {
                            p.transient["slot"] = json!(n);
                        } else {
                            let mut save = profile.load(n)?.ok_or("empty slot")?;
                            if !save.progress.vm.valid_for(&self.program)
                                || !can_save(&save.progress)
                            {
                                return Err("invalid script position".into());
                            }
                            script_rt::preserve_media_watermark(
                                &mut save.progress,
                                p.media_request_id,
                            )?;
                            *p = save.progress;
                            p.vm.vars.global.clone_from(&profile.global.vars);
                            p.title_state["global_events"] =
                                profile.global.title_global["events"].clone();
                            p.title_state["carryover"] =
                                profile.global.title_global["carryover"].clone();
                            audio.push(sound("stop-bgm", ""));
                            if let Some(id) = p.vm.bgm {
                                audio.push(sound("bgm", &id.to_string()));
                            }
                        }
                    }
                    "bind" => p.transient["listening"] = json!(i),
                    "keyconfig:rebind" => {
                        let mut keys = bindings(profile);
                        let name = action
                            .value
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .ok_or("invalid key")?;
                        for k in &mut keys {
                            if k == name {
                                *k = json!(null);
                            }
                        }
                        keys[i] = json!(name);
                        profile.settings.key_bindings = Some(json!(keys));
                        profile.settings_changed()?;
                        p.transient["listening"] = json!(null);
                    }
                    _ => {
                        let s = &mut profile.settings;
                        match key {
                            "fullscreen" => s.fullscreen = i == 1,
                            "autosave" => s.auto_save = i == 0,
                            "down" => s.volumes[i] = s.volumes[i].saturating_sub(5),
                            "up" => s.volumes[i] = s.volumes[i].saturating_add(5).min(100),
                            "mute" | "unmute" => s.muted[i] = key == "mute",
                            "alpha" => s.title_settings["alpha"] = json!(i),
                            "speed" => s.text_speed = i as u8,
                            "auto" => s.auto_speed = (5 - i as u8) * 10,
                            "skip" => s.skip_all = i == 1,
                            _ => return Err("invalid setting".into()),
                        }
                        profile.settings_changed()?;
                    }
                }
            }
        }
        if run {
            let replay = p.route == "Replay";
            let scope = if replay {
                ExecutionScope::Replay
            } else {
                ExecutionScope::Main
            };
            if !replay {
                p.title_state["global_events"] = profile.global.title_global["events"].clone();
            }
            if let Some(slot) = p.title_state["motion_slot"].as_i64() {
                p.vm.present();
                if !p.vm.stage.portraits.contains_key(&(slot as i32)) {
                    p.title_state["transforms"][slot.to_string()] = json!(null);
                }
                p.title_state["motion_slot"] = json!(null);
            }
            p.title_state["frame_out"] = json!(false);
            audio.extend(script_rt::run_once(&self.program, self, p, profile, scope)?);
            if p.route == "Start"
                && matches!(p.boundary, Boundary::End)
                && p.vm.boxes.contains_key(&0)
                && p.title_state["day_started"] != true
            {
                p.title_state["day_started"] = json!(true);
                p.title_state["day_slots"] = json!([0, 1, 8]);
            }
            while matches!(p.boundary, Boundary::End)
                && p.route == "Start"
                && self.next_office_event(p)?
            {
                audio.extend(script_rt::run_once(&self.program, self, p, profile, scope)?);
            }
            if p.route == "Start"
                && matches!(p.boundary, Boundary::End)
                && p.title_state["day_started"] == true
                && p.checkpoint.is_none()
            {
                self.event_counts(p);
                p.vm.vars.set((2, 5), 1);
                p.transient = json!(null);
                p.checkpoint = Some("Office".into());
                if let Some(name) = p.title_state["after_slot"].take().as_str() {
                    panel(p, name);
                }
            }
            if !replay {
                self.record_progress(p, profile);
                if can_save(p) && profile.settings.auto_save && p.history.len() == 1 {
                    profile.autosave(p)?;
                }
                profile.flush()?;
            }
            if p.checkpoint.is_none() && matches!(p.boundary, Boundary::End | Boundary::Title) {
                reset(p, "Title");
                if replay {
                    panel(p, "ExtraEvnt");
                }
                audio.push(sound("stop-bgm", ""));
            }
        }
        audio.retain_mut(|c| self.media.route(c));
        Ok(audio)
    }

    fn record_progress(&self, p: &mut Progress, profile: &mut Profile) {
        if matches!(p.boundary, Boundary::End | Boundary::Title) && p.route == "Prologue" {
            profile.global.unlocked.insert(SEEN.into());
        }
        if matches!(p.boundary, Boundary::Line(_)) {
            let bg = &p.vm.stage.bg;
            if let Some(&flag) = self.cg_flags.get(bg) {
                p.vm.vars.set((0x44, flag), 1);
                profile.global.vars.clone_from(&p.vm.vars.global);
            }
        }
        if let Some(value) = p
            .title_state
            .as_object_mut()
            .and_then(|map| map.remove("saved_carryover"))
        {
            profile.global.title_global["carryover"] = value;
        }
        profile.global.title_global["events"] = p.title_state["global_events"].clone();
    }
}

impl Data {
    fn invoke_slot(&self, p: &mut Progress, slot: i32) -> Result<bool> {
        if matches!(slot, 10..=16 | 18 | 19) && number(p, 5) == 2 {
            p.vm.vars.set((2, 242), slot);
            let actor = [
                number(p, 214),
                1,
                0,
                number(p, 211),
                number(p, 212),
                number(p, 213),
                i32::from(number(p, 100) > 0),
                number(p, 102),
            ];
            for (i, n) in actor.into_iter().enumerate() {
                p.vm.vars.set((2, 260 + i as u16), n);
            }
        }
        if slot == 16 && self.program.contains_key("ev16.box") {
            p.vm.boxes.entry(slot).or_insert_with(|| "ev16.box".into());
        }
        let started = script_rt::prepare_event_slot(
            &self.program,
            p,
            slot,
            script_rt::SlotInvokeMode::Standalone,
            true,
            "office",
        )? == script_rt::SlotStart::Started;
        if started {
            p.checkpoint = None;
            p.transient = json!(null);
        }
        Ok(started)
    }
    fn next_office_event(&self, p: &mut Progress) -> Result<bool> {
        if !p.title_state["room_phase"].is_null() {
            return self.resume_room(p);
        }
        if let Some(id) = p.title_state["enter"].take().as_i64() {
            let dungeon = self
                .by_id("dungeon.obj", id as i32)
                .ok_or("missing dungeon")?;
            for (k, n) in [
                (200, int(dungeon, 0)),
                (290, int(dungeon, 14)),
                (291, int(dungeon, 15)),
                (5, 2),
                (240, 0),
                (220, 0),
                (221, 0),
                (228, 0),
                (230, 0),
                (231, 0),
                (276, 0),
                (277, 0),
                (278, 0),
                (279, 0),
                (202, 0),
                (233, int(dungeon, 7)),
            ] {
                p.vm.vars.set((2, k), n);
            }
            for k in [201, 203, 204, 205, 210, 211, 212, 213] {
                p.vm.vars.set((2, k), -1);
            }
            p.vm.vars.set((4, 50), 0);
            p.title_state["entrance_pending"] = json!(true);
            if self.invoke_slot(p, 10)? {
                return Ok(true);
            }
        }
        if p.title_state["entrance_pending"].take() == true {
            let dungeon = self
                .by_id("dungeon.obj", number(p, 200))
                .ok_or("invalid dungeon")?;
            self.enter_dungeon(p, dungeon)?;
            p.title_state["room_phase"] = json!("enter");
            return self.resume_room(p);
        }
        if let Some(id) = p.title_state["training_result"].take().as_i64() {
            let r = self
                .by_id("training.obj", id as i32)
                .ok_or("missing training")?;
            if self.training_result(p, r)? {
                return Ok(true);
            }
        }
        if !p.title_state["training_end"].is_null() {
            let (id, col): (i32, usize) =
                serde_json::from_value(p.title_state["training_end"].take())?;
            if !matches!(col, 24 | 41 | 58) {
                return Err("invalid training event".into());
            }
            let r = self.by_id("training.obj", id).ok_or("missing training")?;
            return self.start_record(p, r, col);
        }
        if p.title_state["end_day"].take() == true {
            p.vm.vars.set((2, 301), 1);
            p.title_state["day_slots"] = json!([7, 9, 39, 0, 1, 8]);
        }
        while let Some(slot) = p.title_state["day_slots"]
            .as_array_mut()
            .filter(|list| !list.is_empty())
            .map(|list| list.remove(0))
        {
            let slot = slot.as_i64().ok_or("invalid event slot")? as i32;
            if slot == 1 {
                p.vm.vars.set((2, 5), 1);
            }
            if slot == 8 {
                for k in [300, 301] {
                    p.vm.vars.set((2, k), 0);
                }
            }
            if slot == 0 {
                let delta = number(p, 303);
                self.add_turn(&mut p.vm, delta);
                p.vm.vars.set((2, 303), 1);
                let day = number(p, 30);
                p.vm.vars.set((2, 39), day);
            }
            if self.invoke_slot(p, slot)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn finish_move(&self, p: &mut Progress, goal: i32, event: i32) -> Result<bool> {
        p.title_state["room_phase"] = json!("move");
        p.title_state["room_goal"] = json!(goal);
        if event != 0 {
            p.vm.vars.set((2, 241), event);
            if self.invoke_slot(p, 15)? {
                return Ok(true);
            }
        }
        self.resume_room(p)
    }

    fn adjacent_room(&self, p: &Progress) -> Option<[i32; 3]> {
        let (dx, dy) = match number(p, 205) {
            0 => (0, -1),
            1 => (1, 0),
            2 => (0, 1),
            3 => (-1, 0),
            _ => return None,
        };
        let x = number(p, 203).checked_add(dx)?;
        let y = number(p, 204).checked_add(dy)?;
        if !(0..16).contains(&x) || !(0..16).contains(&y) {
            return None;
        }
        let table = format!("dn_{:04}.obj", number(p, 201));
        let room = int(self.by_id(&table, y)?, 2 + x as usize);
        (room >= 0).then_some([x, y, room])
    }

    // Save the continuation before starting a script. A line or dialog may
    // suspend the slot, including across a cold load.
    pub(super) fn resume_room(&self, p: &mut Progress) -> Result<bool> {
        loop {
            let (next, slot) = match p.title_state["room_phase"].take().as_str() {
                Some("move") => {
                    self.place_units(p)?;
                    let goal: i32 = serde_json::from_value(p.title_state["room_goal"].take())?;
                    if enabled(p, 50) {
                        p.vm.vars.set((2, 205), number(p, 285));
                    } else if goal > 0 {
                        p.vm.vars.set((2, 205), goal - 1);
                    } else {
                        break;
                    }
                    if !enabled(p, 50) && self.adjacent_room(p).is_none() {
                        if enabled(p, 44) {
                            p.transient = json!({"return_prompt":"exit"});
                            p.checkpoint = Some("Dungeon".into());
                            return Ok(false);
                        }
                        break;
                    }
                    ("travel", 18)
                }
                Some("travel") => {
                    self.travel_charge(p)?;
                    if !enabled(p, 50) {
                        let [x, y, room] = self.adjacent_room(p).ok_or("missing adjacent room")?;
                        if !enabled(p, 55) {
                            let old = number(p, 226);
                            let seconds = battle::percent(self.clock_seconds(22), number(p, 238));
                            p.vm.vars.set((2, 226), old.wrapping_add(seconds));
                            self.set_time(&mut p.vm, old);
                        }
                        for (key, value) in [
                            (203, x),
                            (204, y),
                            (210, room),
                            (230, 0),
                            (231, 0),
                            (211, -1),
                            (212, -1),
                            (213, -1),
                        ] {
                            p.vm.vars.set((2, key), value);
                        }
                    }
                    let dungeon = self
                        .by_id("dungeon.obj", number(p, 200))
                        .ok_or("invalid dungeon")?;
                    self.load_room(p, dungeon)?;
                    p.vm.vars.set((2, 228), number(p, 228).wrapping_add(1));
                    p.title_state["room_phase"] = json!("enter");
                    continue;
                }
                Some("enter") => {
                    p.title_state["actors"] = json!(null);
                    p.title_state["battle"]["reward"] = json!(null);
                    p.title_state["battle"]["log"] = json!(null);
                    p.title_state["battle"]["previous"] = json!(null);
                    p.vm.vars.set((4, 56), 0);
                    for key in 273..=275 {
                        p.vm.vars.set((2, key), 0);
                    }
                    self.place_units(p)?;
                    ("place", 11)
                }
                Some("place") => {
                    self.place_units(p)?;
                    ("ready", 12)
                }
                Some("defeat") => {
                    p.vm.vars.set((2, 240), 2);
                    ("settle", 18)
                }
                // Slot 16 observes kills. Its script gates the exit, and recovery checks the room separately.
                Some("kill") => ("after_kill", 16),
                Some("after_kill") => {
                    self.place_units(p)?;
                    if number(p, 100) <= 0 {
                        p.title_state["room_phase"] = json!("defeat");
                        continue;
                    }
                    if number(p, 240) != 0 {
                        p.title_state["room_phase"] = json!("leave");
                        continue;
                    }
                    let player_action = p.title_state["battle"]["hits"].is_array();
                    if self.resolve_hits(p)? || (player_action && self.poison_leader(p)?) {
                        continue;
                    }
                    self.clear_recovery(p)?;
                    let recovery =
                        serde_json::from_value(p.title_state["battle"]["recovery"].take())?;
                    if self.elapse(p, recovery)? {
                        continue;
                    }
                    break;
                }
                Some("leave") => ("settle", 18),
                Some("settle") => ("office", 19),
                Some("office") => {
                    let mut c = CampaignState::read(&p.title_state)?;
                    c.units.retain(|&slot, _| slot == 0);
                    c.store(&mut p.title_state);
                    for key in [
                        "unit_positions",
                        "actors",
                        "battle",
                        "deferred_units",
                        "phase_masks",
                        "units_changed",
                        "visited_rooms",
                    ] {
                        p.title_state[key] = json!(null);
                    }
                    let index = number(p, 141).clamp(0, 15) as usize;
                    p.vm.vars.set((2, 303), self.parameter(132, index));
                    p.vm.vars.set((2, 5), 1);
                    p.vm.vars.set((2, 219), 0);
                    p.vm.vars.set((4, 55), 0);
                    p.transient = json!(null);
                    p.checkpoint = Some("Office".into());
                    self.event_counts(p);
                    return Ok(false);
                }
                Some("ready") => {
                    self.place_units(p)?;
                    if number(p, 240) != 0 {
                        p.title_state["room_phase"] = json!("leave");
                        continue;
                    }
                    break;
                }
                _ => return Err("invalid dungeon continuation".into()),
            };
            p.title_state["room_phase"] = json!(next);
            if self.invoke_slot(p, slot)? {
                return Ok(true);
            }
        }
        p.transient = json!(null);
        p.checkpoint = Some("Dungeon".into());
        Ok(false)
    }

    fn location(&self, p: &Progress, n: i32) -> Option<&[aoi_assets::obj::Cell]> {
        self.tables
            .get("dungeon.obj")?
            .rows()
            .find(|r| int(r, 5) == n && enabled(p, int(r, 4)))
    }
    fn enter_dungeon(&self, p: &mut Progress, r: &[aoi_assets::obj::Cell]) -> Result<()> {
        self.load_room(p, r)?;
        self.initialize_leader(p)?;
        let start = self.clock_seconds(21);
        p.vm.vars.set((2, 226), start);
        self.set_time(&mut p.vm, start);
        for (k, n) in [(238, int(r, 12)), (239, int(r, 13))] {
            p.vm.vars.set((2, k), n);
        }
        let mut c = CampaignState::read(&p.title_state)?;
        c.units.insert(0, 1);
        self.seed_dungeon(p, &mut c)?;
        let count = c.visits.entry(int(r, 0)).or_default();
        *count = count.saturating_add(1);
        c.store(&mut p.title_state);
        Ok(())
    }
    fn load_room(&self, p: &mut Progress, r: &[aoi_assets::obj::Cell]) -> Result<()> {
        if enabled(p, 50) {
            let previous = number(p, 213);
            for (key, source) in [
                (203, 280),
                (204, 281),
                (211, 282),
                (212, 283),
                (213, 284),
                (205, 285),
            ] {
                p.vm.vars.set((2, key), number(p, source));
            }
            if number(p, 205) == 7 && number(p, 213) == -1 {
                p.vm.vars.set((2, 213), previous);
            }
            p.vm.vars.set((2, 210), -1);
            p.vm.vars.set((4, 50), 0);
            p.title_state["campaign"]["warp"] = json!(null);
        }
        let selected = |key, default| match number(p, key) {
            -1 => default,
            n => n,
        };
        let layout = selected(201, int(r, 3));
        let table = format!("dn_{layout:04}.obj");
        let start = self.by_id(&table, 1000).ok_or("missing dungeon entrance")?;
        let (x, y) = (selected(203, int(start, 2)), selected(204, int(start, 3)));
        if !(0..16).contains(&x) || !(0..16).contains(&y) {
            return Err("invalid entrance".into());
        }
        let map = selected(
            210,
            int(
                self.by_id(&table, y).ok_or("missing layout row")?,
                2 + x as usize,
            ),
        );
        let direction = selected(205, int(start, 4));
        if map < 0 {
            return Err("empty entrance".into());
        }
        for (k, n) in [
            (201, layout),
            (203, x),
            (204, y),
            (205, direction),
            (210, map),
        ] {
            p.vm.vars.set((2, k), n);
        }
        self.enter_board(p)
    }
    fn management(&self, p: &Progress, panel: &str) -> Vec<ListItem> {
        let Ok(c) = CampaignState::read(&p.title_state) else {
            return vec![];
        };
        let mut rows = vec![];
        let mut add = |id: String, text: String, enabled: bool| {
            let mut item = ListItem::new(id, "entry", text);
            item.enabled = enabled;
            rows.push(item);
        };
        match panel {
            "Carryover" => {
                for (j, title) in [
                    "Level",
                    "Skills",
                    "Weapons",
                    "Items",
                    "Funds",
                    "Materials",
                    "Minimap",
                ]
                .iter()
                .enumerate()
                {
                    add(
                        format!("option:{j}"),
                        format!("{title}    {}", p.title_state["selection"][j]),
                        true,
                    );
                }
                add("apply".into(), "Apply".into(), true);
                add("skip".into(), "Skip".into(), true);
            }
            "Party" => {
                add("quests".into(), "Quests".into(), true);
                for (slot, id) in &c.units {
                    if let Some(r) = self.by_id("unit.obj", *id) {
                        add(format!("unit:{slot}"), label(r, 1).into(), false);
                    }
                }
                for (id, s) in &c.materials {
                    if let Some(r) = self.by_id("material.obj", *id) {
                        add(
                            format!("material:{id}"),
                            format!("{}   × {}", label(r, 1), s.count),
                            false,
                        );
                    }
                }
            }
            "Quests" => {
                add("check".into(), "Check quests".into(), true);
                if let Some(table) = self.tables.get("quest.obj") {
                    for (j, r) in table.rows().enumerate() {
                        if let Some(status) = c.quests.get(&j) {
                            add(
                                format!("quest:{j}"),
                                format!(
                                    "{}   {}",
                                    if *status == 2 { "✓" } else { "•" },
                                    label(r, 8)
                                ),
                                false,
                            );
                        }
                    }
                }
            }
            "Learn" => {
                if let Some(table) = self.tables.get("skill.obj") {
                    for r in table.rows() {
                        if let Some((_, price, level)) = self.skill_price(p, &c, r) {
                            add(
                                format!("learn:{}", int(r, 0)),
                                format!("{}    Lv. {level}    {price}", label(r, 1)),
                                true,
                            );
                        }
                    }
                }
            }
            "Equipment" | "Skills" => {
                for (table, bank, kind) in [
                    ("weapon.obj", &c.weapons, "weapon"),
                    ("item.obj", &c.items, "item"),
                    ("skill.obj", &c.skills, "skill"),
                ] {
                    if (kind == "skill") != (panel != "Equipment") {
                        continue;
                    }
                    for (&id, g) in bank.iter().filter(|(_, g)| g.owned) {
                        let Some(r) = self.by_id(table, id) else {
                            continue;
                        };
                        let equipped = kind == "weapon" && c.equipped == Some(id);
                        let carried = match kind {
                            "weapon" => c.pack.contains(&Slot::Weapon(id)) || c.special == Some(id),
                            "item" => {
                                c.pack.contains(&Slot::Item(id))
                                    || c.accessories.contains(&Slot::Item(id))
                            }
                            _ => c.abilities.contains(&Slot::Skill(id)),
                        };
                        let action = if equipped {
                            "Equipped"
                        } else if carried && kind == "weapon" {
                            "Equip"
                        } else if carried {
                            "Remove"
                        } else {
                            "Carry"
                        };
                        add(
                            format!("{kind}:{id}"),
                            format!("{action}    {}   Lv. {}", label(r, 1), g.level),
                            !equipped,
                        );
                    }
                }
            }
            "Training" | "Rest" => {
                if let Some(t) = self.tables.get("training.obj") {
                    for r in t.rows().filter(|r| {
                        int(r, 2) == i32::from(panel == "Rest") && enabled(p, int(r, 3))
                    }) {
                        add(
                            format!("train:{}", int(r, 0)),
                            format!(
                                "{}    × {}",
                                label(r, 1),
                                c.training.get(&int(r, 0)).unwrap_or(&0)
                            ),
                            true,
                        );
                    }
                }
            }
            "Smith" | "Items" => {
                let weapon = panel == "Smith";
                if let Some(t) = self
                    .tables
                    .get(if weapon { "weapon.obj" } else { "item.obj" })
                {
                    for r in t.rows() {
                        if let Some(recipe) = self.recipe(p, &c, r, weapon) {
                            let costs = recipe
                                .materials
                                .iter()
                                .filter_map(|(id, n)| {
                                    self.by_id("material.obj", *id)
                                        .map(|m| format!("{} × {n}", label(m, 1)))
                                })
                                .collect::<Vec<_>>()
                                .join("  ");
                            add(
                                format!("craft:{}", int(r, 0)),
                                format!(
                                    "{}   Lv. {}   {costs}   {}",
                                    label(r, 1),
                                    recipe.level,
                                    recipe.price
                                ),
                                true,
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        rows
    }
    fn manage(&self, p: &mut Progress, profile: &mut Profile, id: &str) -> Result<bool> {
        let current = screen(p).to_owned();
        if !self
            .management(p, &current)
            .iter()
            .any(|r| r.enabled && r.instance_id == id)
        {
            return Err("unavailable selection".into());
        }
        if current == "Carryover" {
            if id == "skip" {
                return Ok(true);
            }
            if id == "apply" {
                let selection = serde_json::from_value(p.title_state["selection"].clone())?;
                // Script resumption reloads the global bank from the live profile.
                let live = p.route != "Replay";
                if live {
                    p.vm.vars.global.clone_from(&profile.global.vars);
                }
                self.restore_carryover(&mut p.vm, &mut p.title_state, 100, selection)?;
                if live {
                    profile.global.vars.clone_from(&p.vm.vars.global);
                }
                return Ok(true);
            }
            let j = id[7..].parse::<usize>()?;
            p.title_state["selection"][j] = json!(
                (p.title_state["selection"][j]
                    .as_u64()
                    .ok_or("missing option")?
                    + 1)
                    % if j < 2 { 3 } else { 2 }
            );
            return Ok(false);
        }
        if id == "quests" {
            panel(p, "Quests");
            return Ok(false);
        }
        let mut c = CampaignState::read(&p.title_state)?;
        if id == "check" {
            c.quest_check(self, &mut p.vm, &p.title_state);
            c.store(&mut p.title_state);
            return Ok(false);
        }
        let (kind, key) = id.split_once(':').ok_or("invalid selection")?;
        let key = key.parse()?;
        match kind {
            "learn" => {
                let r = self.by_id("skill.obj", key).ok_or("missing skill")?;
                let (pool, price, level) = self.skill_price(p, &c, r).ok_or("unavailable skill")?;
                p.vm.vars.set((2, pool), number(p, pool) - price);
                c.skills.insert(key, campaign::Gear { level, owned: true });
                c.store(&mut p.title_state);
            }
            "train" => {
                let r = self.by_id("training.obj", key).ok_or("missing training")?;
                let count = c.training.entry(key).or_default();
                *count = count.saturating_add(1);
                for (k, n) in [
                    (310, key),
                    (311, *count),
                    (if current == "Rest" { 554 } else { 551 }, key),
                ] {
                    p.vm.vars.set((2, k), n);
                }
                c.store(&mut p.title_state);
                if label(r, 10) != "*" {
                    let dungeon = self.tables["dungeon.obj"]
                        .rows()
                        .find(|s| label(s, 1) == label(r, 10))
                        .ok_or("unknown training dungeon")?;
                    p.vm.vars.set((2, 312), int(dungeon, 0));
                    p.title_state["enter"] = json!(int(dungeon, 0));
                }
                p.title_state["training_result"] = json!(key);
                if label(r, 8) != "*" {
                    return self.start_record(p, r, 8);
                }
                return self.next_office_event(p);
            }
            "craft" => {
                let weapon = current == "Smith";
                let r = self
                    .by_id(if weapon { "weapon.obj" } else { "item.obj" }, key)
                    .ok_or("missing recipe")?;
                let recipe = self.recipe(p, &c, r, weapon).ok_or("unavailable recipe")?;
                for (id, n) in recipe.materials {
                    c.materials.get_mut(&id).ok_or("missing material")?.count -= n;
                }
                if let Some(old) = recipe.previous {
                    c.weapons.get_mut(&old).ok_or("missing weapon")?.owned = false;
                    if let Some(slot) = c.pack.iter_mut().find(|s| **s == Slot::Weapon(old)) {
                        *slot = Slot::Weapon(key);
                    }
                    if c.equipped == Some(old) {
                        c.equipped = Some(key);
                    }
                }
                let (bank, base, xp, last, event) = if weapon {
                    (
                        &mut c.weapons,
                        320,
                        53,
                        552,
                        if recipe.upgrade { 28 } else { 17 },
                    )
                } else {
                    (
                        &mut c.items,
                        330,
                        55,
                        553,
                        if recipe.upgrade { 23 } else { 16 },
                    )
                };
                if weapon && int(r, 2) == 0 {
                    c.special = Some(key);
                    p.vm.vars.set((2, 57), key);
                }
                bank.insert(
                    key,
                    campaign::Gear {
                        owned: true,
                        level: recipe.level,
                    },
                );
                for (k, n) in [
                    (base, key),
                    (base + 1, recipe.level),
                    (base + 2, i32::from(recipe.upgrade)),
                    (last, key),
                    (
                        xp,
                        number(p, xp)
                            .saturating_add(recipe.experience)
                            .clamp(0, 99999999),
                    ),
                    (50, number(p, 50) - recipe.price),
                ] {
                    p.vm.vars.set((2, k), n);
                }
                c.store(&mut p.title_state);
                p.transient = json!(null);
                self.crafting_level(p, weapon);
                p.title_state["end_day"] = json!(true);
                if label(r, event) != "*" {
                    return self.start_record(p, r, event);
                }
                return self.next_office_event(p);
            }
            "weapon" | "item" | "skill" => {
                let slot = match kind {
                    "weapon" => Slot::Weapon(key),
                    "item" => Slot::Item(key),
                    _ => Slot::Skill(key),
                };
                if kind == "weapon" && (c.pack.contains(&slot) || c.special == Some(key)) {
                    c.equipped = Some(key);
                } else if !c.remove(self, &slot) && !c.carry(self, slot, false) {
                    return Err("no available slot".into());
                }
                c.store(&mut p.title_state);
            }
            _ => return Err("invalid management action".into()),
        }
        Ok(false)
    }
    fn start_record(
        &self,
        p: &mut Progress,
        row: &[aoi_assets::obj::Cell],
        col: usize,
    ) -> Result<bool> {
        let name = label(row, col).to_lowercase();
        let index = int(row, col + 1);
        let (file, entry) = if index == -1 {
            self.events.get(&name).cloned().ok_or("unknown event")?
        } else {
            (
                if name.ends_with(".box") {
                    name
                } else {
                    format!("{name}.box")
                },
                usize::try_from(index)?,
            )
        };
        if self.program.get(&file).and_then(|s| s.get(entry)).is_none() {
            return Err("invalid event".into());
        }
        p.vm.start_at(&file, entry);
        p.transient = json!(null);
        p.checkpoint = None;
        Ok(true)
    }
    fn training_result(&self, p: &mut Progress, r: &[aoi_assets::obj::Cell]) -> Result<bool> {
        let result = number(p, 302);
        if !(0..3).contains(&result) {
            return Err("invalid training result".into());
        }
        let start = 11 + 17 * result as usize;
        p.vm.vars.set((2, 303), int(r, start));
        for j in 1..=10 {
            let (k, limit) = match j {
                1 => (50, self.parameter(100, 0)),
                2 | 3 => (if j == 2 { 103 } else { 106 }, self.player_limit(8 - j)),
                _ => (126 + j as u16, 99999999),
            };
            let n = number(p, k).saturating_add(int(r, start + j)).min(limit);
            p.vm.vars.set((2, k), if k == 50 { n } else { n.max(0) });
        }
        p.transient = json!(null);
        p.title_state["end_day"] = json!(true);
        if label(r, start + 13) != "*" {
            p.title_state["training_end"] = json!([int(r, 0), start + 13]);
        }
        if label(r, start + 11) != "*" {
            return self.start_record(p, r, start + 11);
        }
        Ok(false)
    }
}
struct Recipe {
    level: i32,
    upgrade: bool,
    experience: i32,
    price: i32,
    previous: Option<i32>,
    materials: BTreeMap<i32, i32>,
}
impl Data {
    fn skill_price(
        &self,
        p: &Progress,
        c: &CampaignState,
        r: &[aoi_assets::obj::Cell],
    ) -> Option<(u16, i32, i32)> {
        let group = int(r, 13);
        if !(0..7).contains(&group) {
            return None;
        }
        let pool = 130 + group as u16;
        let old = c.skills.get(&int(r, 0));
        let (price, level) = if let Some(g) = old.filter(|g| g.owned) {
            if g.level >= int(r, 12) {
                return None;
            }
            (
                self.curve(r, 15, 17, g.level + 1, 2, int(r, 12))
                    .ok()?
                    .max(0),
                g.level + 1,
            )
        } else {
            for col in [6, 9] {
                if !enabled(p, int(r, col)) {
                    return None;
                }
                if label(r, col + 1) != "*" {
                    let prior = self
                        .tables
                        .get("skill.obj")?
                        .rows()
                        .find(|s| label(s, 1) == label(r, col + 1))?;
                    let g = c.skills.get(&int(prior, 0))?;
                    if !g.owned || g.level < int(r, col + 2) {
                        return None;
                    }
                }
            }
            (int(r, 14), old.map_or(1, |g| g.level))
        };
        (price >= 0 && price <= number(p, pool)).then_some((pool, price, level))
    }
    fn crafting_level(&self, p: &mut Progress, weapon: bool) {
        let (curve, key, cap) = if weapon { (500, 52, 2) } else { (501, 54, 3) };
        let Some(r) = self.by_id("numdata.obj", curve) else {
            return;
        };
        let limit = self.parameter(100, cap).min(int(r, 9));
        let mut level = number(p, key);
        let mut xp = number(p, key + 1);
        while level < limit && level.saturating_add(1) >= int(r, 2) {
            let mut needed = int(r, 10);
            for j in 3..=9 {
                let count = (level + 1).min(int(r, j)).saturating_sub(int(r, j - 1));
                needed = needed.saturating_add(count.saturating_mul(int(r, j + 8)));
                if level < int(r, j) {
                    break;
                }
            }
            if needed <= 0 || xp < needed {
                break;
            }
            xp -= needed;
            level += 1;
        }
        p.vm.vars.set((2, key), level);
        p.vm.vars.set((2, key + 1), xp);
    }
    fn smith_unlocked(&self, c: &CampaignState, weapon: &[aoi_assets::obj::Cell]) -> bool {
        let Some(t) = self.tables.get("smith.obj") else {
            return true;
        };
        let rows = t.rows().collect::<Vec<_>>();
        for (i, r) in rows.iter().enumerate() {
            for col in (2..=10).step_by(2) {
                if label(r, col) != label(weapon, 1) {
                    continue;
                }
                if int(r, col - 1) == 0 || col == 2 {
                    return true;
                }
                let prior = rows[..=i]
                    .iter()
                    .rev()
                    .find(|s| label(s, 0) == label(r, 0) && label(s, col - 2) != "*");
                return prior
                    .and_then(|s| {
                        self.tables["weapon.obj"]
                            .rows()
                            .find(|w| label(w, 1) == label(s, col - 2))
                    })
                    .is_none_or(|w| c.weapons.get(&int(w, 0)).is_some_and(|g| g.owned));
            }
        }
        true
    }
    fn recipe(
        &self,
        p: &Progress,
        c: &CampaignState,
        r: &[aoi_assets::obj::Cell],
        weapon: bool,
    ) -> Option<Recipe> {
        let id = int(r, 0);
        let bank = if weapon { &c.weapons } else { &c.items };
        let gear = bank.get(&id);
        let upgrade = gear.is_some_and(|g| g.owned);
        let level = gear.map_or(1, |g| g.level.saturating_add(i32::from(upgrade)));
        let max = int(r, if weapon { 19 } else { 18 });
        if level > max {
            return None;
        }
        let mut materials = BTreeMap::<i32, i32>::new();
        let mut previous = None;
        let (experience, price) = if weapon {
            if !upgrade {
                if int(r, 8) == 0
                    || !enabled(p, int(r, 9))
                    || number(p, 52) < int(r, 10)
                    || !self.smith_unlocked(c, r)
                {
                    return None;
                }
                if label(r, 11) != "*" {
                    let old = self
                        .tables
                        .get("weapon.obj")?
                        .rows()
                        .find(|s| label(s, 1) == label(r, 11))?;
                    if !bank.get(&int(old, 0))?.owned {
                        return None;
                    }
                    previous = Some(int(old, 0));
                }
            }
            for j in 0..2 {
                let col = if upgrade { 20 + 3 * j } else { 12 + 2 * j };
                if label(r, col) == "*" {
                    continue;
                }
                let m = self
                    .tables
                    .get("material.obj")?
                    .rows()
                    .find(|s| label(s, 1) == label(r, col))?;
                let need = if upgrade {
                    self.curve(r, col + 1, 26, level, 2, max).ok()?
                } else {
                    int(r, col + 1)
                };
                let material = int(m, 0);
                let total = materials.entry(material).or_default();
                *total = total.checked_add(need)?;
                if need < 0 || c.materials.get(&material)?.count < *total {
                    return None;
                }
            }
            (int(r, if upgrade { 27 } else { 16 }), 0)
        } else {
            if number(p, 60) != 0 && number(p, 60) != id {
                return None;
            }
            let price = if upgrade {
                self.curve(r, 19, 21, level, 2, max).ok()?.max(0)
            } else {
                if !enabled(p, int(r, 8)) || number(p, 54) < int(r, 9) {
                    return None;
                }
                if label(r, 10) != "*" {
                    let prior = self
                        .tables
                        .get("item.obj")?
                        .rows()
                        .find(|s| label(s, 1) == label(r, 10))?;
                    let g = bank.get(&int(prior, 0))?;
                    if !g.owned || g.level < int(r, 11) {
                        return None;
                    }
                }
                int(r, 14)
            };
            if price > number(p, 50) {
                return None;
            }
            (int(r, if upgrade { 22 } else { 15 }), price)
        };
        Some(Recipe {
            level,
            upgrade,
            experience,
            price,
            previous,
            materials,
        })
    }
}

impl Data {
    pub(super) fn event_counts(&self, p: &mut Progress) {
        let Some(events) = self.tables.get("evntlist.obj") else {
            return;
        };
        // Event IDs group by hundreds. Refresh only the first four counters of each five-slot block.
        let mut groups = [[0; 4]; 8];
        let mut priorities = [0; 8];
        for row in events.rows() {
            let id = int(row, 1);
            let group = (id / 100 - 1) as usize;
            let Some(counts) = groups.get_mut(group) else {
                continue;
            };
            let mut status = -1;
            for j in [0, 2, 1] {
                let col = 6 + 5 * j;
                let file = label(row, col).to_lowercase();
                let entry = int(row, col + 1);
                let event = if entry == -1 {
                    self.events.get(&file).map(|(f, n)| format!("{f}/{n}"))
                } else if file != "*" && (0..64).contains(&entry) {
                    Some(format!("{}.box/{entry}", file.trim_end_matches(".box")))
                } else {
                    None
                };
                if enabled(p, int(row, col + 2))
                    || event
                        .as_ref()
                        .is_some_and(|key| p.title_state["events"][key]["complete"] == true)
                {
                    status = j as i32;
                    break;
                }
                if enabled(p, 5)
                    && event
                        .is_some_and(|key| p.title_state["global_events"][key]["complete"] == true)
                {
                    status = -2;
                }
            }
            if status == 0 && int(row, 19) >= priorities[group] {
                priorities[group] = int(row, 19);
                counts[3] = id;
            }
            if int(row, 2) != -1 {
                counts[0] += 1;
                match status {
                    0 => counts[1] += 1,
                    2 => counts[2] += 1,
                    _ => {}
                }
            }
        }
        for (j, counts) in groups.iter().enumerate() {
            for (k, &n) in counts.iter().enumerate() {
                p.vm.vars.set((2, (750 + j * 5 + k) as u16), n);
            }
        }
    }
}
