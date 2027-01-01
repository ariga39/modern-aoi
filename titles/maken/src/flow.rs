use super::*;
use aoi_core::{
    script_rt::{self, ExecutionScope},
    session::ListItem,
};
use screens::{EXTRA, TABS};

fn screen(p: &Progress) -> &str {
    p.transient["panel"]
        .as_str()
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
    p.route == "Start" && matches!(p.boundary, Boundary::Line(_))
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
                                format!(
                                    "{} {}",
                                    tr.label(&m.path, &m.speaker),
                                    tr.dialogue(&m.path, m.end, &m.text)
                                )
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
                        let save = profile.load(n);
                        if save.is_ok() && (saving || matches!(save, Ok(Some(_)))) {
                            a.insert(format!("slot:{i}"));
                        }
                        let note = match save {
                            Ok(Some(save)) if !policy.notes_hidden() => save.note,
                            Ok(Some(_)) => "[Hidden]".into(),
                            Ok(None) => String::new(),
                            Err(_) => "Invalid save".into(),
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
                v.lists
                    .insert("items".into(), self.extras(name, profile, policy));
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
                let day = p.vm.vars.get((2, 30)).wrapping_add(1);
                p.vm.vars.set((2, 30), day);
                p.vm.vars.set((2, 39), day);
                script_rt::prepare_event_slot(
                    &self.program,
                    p,
                    0,
                    script_rt::SlotInvokeMode::Standalone,
                    false,
                    "day start",
                )?;
                audio.extend(script_rt::run_once(&self.program, self, p, profile, scope)?);
            }
            if !replay {
                self.record_progress(p, profile);
                if can_save(p) && profile.settings.auto_save && p.history.len() == 1 {
                    profile.autosave(p)?;
                }
                profile.flush()?;
            }
            if matches!(p.boundary, Boundary::End | Boundary::Title) {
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
        profile.global.title_global["events"] = p.title_state["global_events"].clone();
    }
}
