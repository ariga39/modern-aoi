use crate::{
    adapter::{Result, TitleAdapter},
    blueprint::{MediaId, ScreenBlueprint},
    profile::{Profile, Progress},
    script_rt::{self, ExecutionScope},
    streamer::{AudioPolicy, StreamerPolicy},
    text::Translations,
    vm::runtime::Boundary,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct SemanticAction {
    pub target: String,
    pub expected_rev: Option<u64>,
    pub policy_gen: Option<u64>,
    pub item_id: Option<String>,
    #[serde(default)]
    pub value: Value,
}
#[derive(Serialize, Clone)]
pub struct ListItem {
    pub instance_id: String,
    pub template_id: String,
    pub thumbnail: Option<MediaId>,
    pub label: String,
    pub enabled: bool,
    pub selected: bool,
}

impl ListItem {
    pub fn new(
        instance_id: impl Into<String>,
        template_id: impl Into<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            instance_id: instance_id.into(),
            template_id: template_id.into(),
            thumbnail: None,
            label: label.into(),
            enabled: true,
            selected: false,
        }
    }
}
#[derive(Serialize, Default)]
pub struct TitleProjection {
    pub screen_id: String,
    pub modal: Option<String>,
    pub lists: BTreeMap<String, Vec<ListItem>>,
    pub values: BTreeMap<String, Value>,
    pub variants: BTreeMap<String, String>,
    pub available_actions: BTreeSet<String>,
    pub feedback: String,
    pub tracks: BTreeMap<String, MediaId>,
}
#[derive(Serialize)]
pub struct SemanticSnapshot {
    pub screen_rev: u64,
    pub policy_gen: u64,
    #[serde(flatten)]
    pub projection: TitleProjection,
}
#[derive(Serialize, Deserialize)]
pub struct AudioCmd {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub channel: String,
    pub cue: String,
}

impl AudioCmd {
    pub fn allowed(&self, policy: &StreamerPolicy) -> bool {
        let channel = self
            .channel
            .split_once(':')
            .map_or(self.channel.as_str(), |(name, _)| name);
        let source = self
            .source
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(channel);
        !(policy.active && channel.eq_ignore_ascii_case("voice"))
            && policy.resolve_audio(source, &self.cue) == AudioPolicy::Allow
    }
}
#[derive(Serialize)]
pub struct DiagSnapshot {
    pub accepted: bool,
    pub reason: String,
}
#[derive(Serialize)]
pub struct StepResult {
    pub view: SemanticSnapshot,
    pub audio: Vec<AudioCmd>,
    pub diag: DiagSnapshot,
}

/// Inspect a fresh projection without touching a player's profile.
pub fn preview(adapter: Box<dyn TitleAdapter>) -> Result<(ScreenBlueprint, TitleProjection)> {
    let dir = tempfile::tempdir()?;
    let session = GameSession::new(
        adapter,
        Profile::open(dir.path())?,
        Default::default(),
        Default::default(),
    )?;
    let view = session.observe().projection;
    Ok((session.blueprint(&view.screen_id)?, view))
}

pub struct GameSession {
    initial_audio: Vec<AudioCmd>,
    adapter: Box<dyn TitleAdapter>,
    progress: Progress,
    profile: Profile,
    policy: StreamerPolicy,
    screen_rev: u64,
    translations: Translations,
}
impl GameSession {
    pub fn new(
        adapter: Box<dyn TitleAdapter>,
        mut profile: Profile,
        mut policy: StreamerPolicy,
        translations: Translations,
    ) -> Result<Self> {
        adapter.classify(&mut policy);
        profile.settings.streamer = policy.active;
        let mut s = Self {
            initial_audio: Vec::new(),
            adapter,
            profile,
            policy,
            progress: Progress::default(),
            screen_rev: 1,
            translations,
        };
        if s.adapter.autoload_slot0()
            && let Some(save) = s.profile.load(0)?
        {
            s.progress = save.progress;
            script_rt::preserve_media_watermark(&mut s.progress, 0)?;
        }
        s.validate_with(&s.progress, &s.profile)?;
        s.initial_audio = s.adapter.initial_audio(&s.progress, &s.profile, &s.policy);
        s.initial_audio.retain(|cmd| cmd.allowed(&s.policy));
        Ok(s)
    }
    pub fn legacy_save_dir(&self) -> Option<std::path::PathBuf> {
        self.adapter.detect_legacy_save_dir(&self.policy.root)
    }

    pub fn import_legacy_saves(
        &mut self,
        source: &std::path::Path,
        options: &crate::adapter::ImportOptions,
    ) -> Result<(crate::adapter::ImportReport, SemanticSnapshot)> {
        let source = source.canonicalize()?;
        let dest = self.profile.directory().canonicalize()?;
        if dest.starts_with(&source) || source.starts_with(&dest) {
            return Err("save directories overlap".into());
        }
        let mut staged = self.profile.staged();
        let mut read = BTreeSet::new();
        let mut progress = self.progress.clone();
        let mut report = self.adapter.import_legacy_saves(
            &source,
            &mut staged,
            options,
            &mut read,
            &mut progress,
        )?;
        let current_read =
            matches!(&self.progress.boundary, Boundary::Line(line) if read.contains(&line.id()));
        report.source_dir = source.display().to_string();
        report.read_imported = read.difference(&staged.global.read).count();
        staged.global.read.extend(read);
        report.unlocks_imported = staged
            .global
            .unlocked
            .difference(&self.profile.global.unlocked)
            .count();
        staged.flush()?;
        if report.options_imported {
            staged.settings_changed()?;
        }
        for slot in &report.slots_imported {
            let save = staged.load(*slot)?.ok_or("missing imported slot")?;
            if !save.progress.vm.valid_for(self.adapter.program()) {
                return Err("invalid imported script position".into());
            }
            self.validate_with(&save.progress, &staged)?;
        }
        progress.was_read |= current_read;
        self.validate_with(&progress, &staged)?;
        self.profile.commit(staged)?;
        self.progress = progress;
        self.screen_rev += 1;
        Ok((report, self.bump_visual_gen()))
    }

    pub fn take_initial_audio(&mut self) -> Vec<AudioCmd> {
        std::mem::take(&mut self.initial_audio)
    }
    pub fn settings(&self) -> &crate::profile::Settings {
        &self.profile.settings
    }
    pub fn policy(&self) -> &StreamerPolicy {
        &self.policy
    }
    pub fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        self.adapter.blueprint(id)
    }
    pub fn voice(&self, cue: &str) -> Option<String> {
        self.adapter.voice(cue)
    }
    pub fn bgm(&self, cue: &str) -> Option<String> {
        self.adapter.bgm(cue)
    }
    fn validate_with(&self, p: &Progress, profile: &Profile) -> Result<()> {
        self.adapter.validate_state(&p.title_state)?;
        let proj = self
            .adapter
            .project(p, profile, &self.policy, &self.translations);
        let mut ids = BTreeSet::new();
        for item in proj.lists.values().flatten() {
            if item.instance_id.is_empty() || !ids.insert(&item.instance_id) {
                return Err("invalid instance id".into());
            }
        }
        Ok(())
    }
    pub fn observe(&self) -> SemanticSnapshot {
        let mut projection = self.adapter.project(
            &self.progress,
            &self.profile,
            &self.policy,
            &self.translations,
        );
        if self.policy.active || matches!(self.progress.boundary, Boundary::Line(_)) {
            match self.adapter.blueprint(&projection.screen_id) {
                Ok(bp) => {
                    if let (Boundary::Line(line), Some(key)) =
                        (&self.progress.boundary, bp.roles.dialogue_value_key)
                    {
                        let text = projection
                            .values
                            .entry(key)
                            .or_insert_with(|| line.render(&self.translations).into());
                        if self.policy.masked(&line.id()) {
                            *text = "[Hidden]".into();
                        }
                    }
                    if self.policy.active {
                        for key in bp.roles.streamer_text_keys {
                            if let Some(text) = projection.values.get_mut(&key) {
                                *text = "[Hidden]".into();
                            }
                        }
                    }
                }
                Err(_) => {
                    if let Boundary::Line(line) = &self.progress.boundary
                        && self.policy.masked(&line.id())
                    {
                        for text in projection
                            .values
                            .values_mut()
                            .filter(|value| value.is_string())
                        {
                            *text = "[Hidden]".into();
                        }
                    }
                }
            }
        }
        SemanticSnapshot {
            screen_rev: self.screen_rev,
            policy_gen: self.policy.policy_gen,
            projection,
        }
    }
    pub fn set_translations(&mut self, translations: Translations) -> SemanticSnapshot {
        self.translations = translations;
        self.bump_visual_gen()
    }

    pub fn bump_visual_gen(&mut self) -> SemanticSnapshot {
        self.policy.policy_gen += 1;
        self.observe()
    }

    pub fn set_streamer(&mut self, on: bool) -> SemanticSnapshot {
        if self.policy.toggle(on) {
            self.profile.settings.streamer = on;
            self.initial_audio.retain(|cmd| cmd.allowed(&self.policy));
            self.screen_rev += 1;
        }
        self.observe()
    }
    pub fn dispatch(&mut self, a: SemanticAction) -> StepResult {
        let result = self.apply(a);
        let accepted = result.is_ok();
        let (audio, reason) = match result {
            Ok(v) => (v, String::new()),
            Err(e) => (vec![], e.to_string()),
        };
        StepResult {
            view: self.observe(),
            audio,
            diag: DiagSnapshot { accepted, reason },
        }
    }
    fn apply(&mut self, a: SemanticAction) -> Result<Vec<AudioCmd>> {
        if a.expected_rev.is_some_and(|r| r != self.screen_rev)
            || a.policy_gen.is_some_and(|g| g != self.policy.policy_gen)
        {
            return Err("stale event".into());
        }
        let v = self.observe().projection;
        if a.target == "advance" {
            script_rt::require_no_choice(&self.progress)?;
        }
        if !v.available_actions.contains(&a.target) {
            return Err("unavailable action or item".into());
        }
        if let Some(id) = &a.item_id {
            let (list, item) = v
                .lists
                .iter()
                .find_map(|(list, items)| {
                    items
                        .iter()
                        .find(|item| &item.instance_id == id)
                        .map(|item| (list, item))
                })
                .ok_or("unavailable action or item")?;
            if !item.enabled {
                return Err("item disabled".into());
            }
            if let Ok(bp) = self.adapter.blueprint(&v.screen_id)
                && !crate::ui::contract::permits_item(&bp, &v, &a.target, list)
            {
                return Err("item outside action list".into());
            }
        }
        if a.target == "tick" && a.value.as_u64() == Some(0) {
            return Ok(vec![]);
        }
        let mut p = self.progress.clone();
        let mut staged = self.profile.staged();
        let mut audio = if let Some(handled) =
            self.adapter
                .apply_action(&mut p, &mut staged, &self.policy, &a)?
        {
            handled
        } else {
            let ready = match a.target.as_str() {
                "begin" => {
                    p.route = a.value.as_str().ok_or("missing route")?.into();
                    self.adapter.begin(&mut p.vm, &p.route)?;
                    true
                }
                "restore" => {
                    p = staged.load(0)?.ok_or("empty slot")?.progress;
                    script_rt::preserve_media_watermark(&mut p, self.progress.media_request_id)?;
                    false
                }
                "save" => {
                    staged.save(0, a.value.as_str().unwrap_or_default().into(), &p)?;
                    staged.flush()?;
                    false
                }
                "tick" => script_rt::tick_boundary(
                    &mut p,
                    &staged,
                    serde_json::from_value(a.value.clone())?,
                    false,
                    false,
                ),
                _ if script_rt::complete_generic(&mut p, &a)? => true,
                _ => return Err("unsupported action".into()),
            };
            if ready {
                script_rt::run_once(
                    self.adapter.program(),
                    self.adapter.as_ref(),
                    &mut p,
                    &mut staged,
                    ExecutionScope::Main,
                )?
            } else {
                Vec::new()
            }
        };
        // Also guard progress replacements performed by adapters.
        if p.media_request_id < self.progress.media_request_id {
            script_rt::preserve_media_watermark(&mut p, self.progress.media_request_id)?;
        }
        self.validate_with(&p, &staged)?;
        self.profile.commit(staged)?;
        self.progress = p;
        self.screen_rev += 1;
        audio.retain(|cmd| cmd.allowed(&self.policy));
        Ok(audio)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::runtime::{Message, Program, Vm, VmHost};

    #[test]
    fn audio_regression_streamer_policy_uses_base_channel() {
        let mut policy = StreamerPolicy::default();
        policy.sensitive.insert("se/private.wav".into());
        for source in [None, Some("unit".into())] {
            let cmd = AudioCmd {
                source,
                channel: "voice:5".into(),
                cue: "line.wav".into(),
            };
            policy.toggle(false);
            assert!(cmd.allowed(&policy));
            policy.toggle(true);
            assert!(!cmd.allowed(&policy));
        }
        let mut effect = AudioCmd {
            source: None,
            channel: "se:13".into(),
            cue: "private.wav".into(),
        };
        assert!(!effect.allowed(&policy));
        effect.source = Some("unit".into());
        assert!(effect.allowed(&policy));
    }

    struct TestAdapter(Program);
    impl VmHost for TestAdapter {}
    impl TitleAdapter for TestAdapter {
        fn program(&self) -> &Program {
            &self.0
        }
        fn begin(&self, _: &mut Vm, _: &str) -> Result<()> {
            Ok(())
        }
        fn classify(&self, _: &mut StreamerPolicy) {}
        fn voice(&self, _: &str) -> Option<String> {
            None
        }
        fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
            use crate::ui::{controls::SpriteBtn, grid::ScrollPanel, scene::UiComponent};
            if id == "NoBlueprint" {
                return Err("no blueprint".into());
            }
            let panel = ScrollPanel {
                rect: [0, 0, 100, 100],
                row_height: 20,
                list_key: "page".into(),
                item_template: SpriteBtn::new(
                    "button",
                    MediaId {
                        archive: "art".into(),
                        entry: "icon".into(),
                    },
                    "select",
                )
                .hover_target("hover")
                .build(0),
            };
            Ok(ScreenBlueprint {
                roles: crate::blueprint::ScreenRoles {
                    dialogue_value_key: (id.is_empty() || id == "Reader").then(|| "body".into()),
                    ..Default::default()
                },
                screen_id: id.into(),
                canvas: (100, 100),
                nodes: panel.build(0),
            })
        }
        fn project(
            &self,
            p: &Progress,
            profile: &Profile,
            _: &StreamerPolicy,
            _: &Translations,
        ) -> TitleProjection {
            let mut v = TitleProjection {
                screen_id: p.route.clone(),
                available_actions: ["save", "fail", "invalid", "commit"]
                    .map(String::from)
                    .into(),
                ..Default::default()
            };
            v.available_actions
                .extend(["select", "hover", "direct"].map(String::from));
            let mut disabled = ListItem::new("locked", "test", "");
            disabled.enabled = false;
            v.lists.insert(
                "page".into(),
                vec![disabled, ListItem::new("shown", "test", "")],
            );
            v.lists
                .insert("catalog".into(), vec![ListItem::new("hidden", "test", "")]);
            if p.route == "invalid" && profile.load(1).unwrap().is_some() {
                v.lists
                    .insert("items".into(), vec![ListItem::new("", "test", "")]);
            }
            if matches!(p.route.as_str(), "Reader" | "NoBlueprint") {
                v.values.insert("body".into(), "private".into());
            }
            v
        }
        fn apply_action(
            &self,
            p: &mut Progress,
            profile: &mut Profile,
            _: &StreamerPolicy,
            a: &SemanticAction,
        ) -> Result<Option<Vec<AudioCmd>>> {
            if matches!(a.target.as_str(), "direct" | "select" | "hover") {
                return Ok(Some(vec![]));
            }
            if a.target == "save" {
                return Ok(None);
            }
            p.route = a.target.clone();
            profile.global.unlocked.insert("item".into());
            profile.flush()?;
            profile.settings.text_speed = 9;
            profile.settings_changed()?;
            profile.delete(0)?;
            profile.delete(3)?;
            assert!(profile.load(0)?.is_none());
            profile.save(1, "new".into(), p)?;
            profile.autosave(p)?;
            if a.target == "fail" {
                return Err("failed".into());
            }
            Ok(Some(vec![]))
        }
    }
    #[test]
    fn item_scope_and_availability() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = GameSession::new(
            Box::new(TestAdapter(Default::default())),
            Profile::open(dir.path())?,
            Default::default(),
            Default::default(),
        )?;
        let mut apply = |target: &str, id: &str| {
            session.apply(SemanticAction {
                target: target.into(),
                item_id: Some(id.into()),
                ..Default::default()
            })
        };
        assert_eq!(
            apply("select", "locked").err().unwrap().to_string(),
            "item disabled"
        );
        for action in ["select", "hover"] {
            assert!(apply(action, "hidden").is_err());
            assert!(apply(action, "missing").is_err());
            apply(action, "shown")?;
        }
        apply("direct", "hidden")?;
        Ok(())
    }
    #[test]
    fn action_validation_and_disk_failures_preserve_session() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut profile = Profile::open(dir.path())?;
        profile.flush()?;
        profile.settings_changed()?;
        let mut session = GameSession::new(
            Box::new(TestAdapter(Default::default())),
            profile,
            Default::default(),
            Default::default(),
        )?;
        session.progress.checkpoint = Some("hub".into());
        let action = |target: &str| SemanticAction {
            target: target.into(),
            ..Default::default()
        };
        session.apply(action("save"))?;
        let contents = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .filter(|e| e.path().is_file())
                .map(|e| (e.file_name(), std::fs::read(e.path()).unwrap()))
                .collect::<BTreeMap<_, _>>()
        };
        let before = contents();
        assert_eq!(before.len(), 3);
        for target in ["fail", "invalid", "commit"] {
            if target == "commit" {
                std::fs::create_dir(dir.path().join("slot_03.json"))?;
            }
            assert!(session.apply(action(target)).is_err());
            assert_eq!(session.screen_rev, 2);
            assert_eq!(session.progress.route, "");
            assert_eq!(
                session.profile.settings.text_speed,
                crate::profile::Settings::default().text_speed
            );
            assert!(session.profile.global.unlocked.is_empty());
            assert_eq!(session.profile.global.next_auto, 0);
            assert_eq!(contents(), before);
        }
        Ok(())
    }
    #[test]
    fn dialogue_uses_only_captured_values_after_translation() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = GameSession::new(
            Box::new(TestAdapter(Default::default())),
            Profile::open(dir.path())?,
            Default::default(),
            Translations::parse(
                "context\tsource\ttarget\nstory#7\t&C001& / &C002&\tB=&C002&, A=&C001&, &C003&",
            )?,
        )?;
        let mut line = Message {
            path: "story".into(),
            end: 7,
            ..Default::default()
        };
        let vars = &mut session.progress.vm.vars;
        vars.set((2, 1), -3);
        vars.set((2, 3), 42);
        line.append_text("&C001& / &C002&", vars);
        vars.set((2, 1), 10);
        session.policy.sensitive.insert(line.id());
        session.progress.boundary = Boundary::Line(line);
        assert_eq!(
            session.observe().projection.values["body"],
            "B=0, A=-3, &C003&"
        );
        assert_eq!(
            session.set_streamer(true).projection.values["body"],
            "[Hidden]"
        );
        Ok(())
    }

    #[test]
    fn refresh_preserves_progress() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = GameSession::new(
            Box::new(TestAdapter(Default::default())),
            Profile::open(dir.path())?,
            Default::default(),
            Default::default(),
        )?;
        let line = Message {
            path: "story".into(),
            end: 7,
            text: "Hello".into(),
            ..Default::default()
        };
        session.progress.history.push(line.clone());
        session.progress.boundary = Boundary::Line(line);
        session.progress.transient = serde_json::json!({"nav":["home"],"modal":"save"});
        let before = serde_json::to_value(&session.progress)?;
        let transient = session.progress.transient.clone();
        let view = session.observe();
        let translated = session.set_translations(Translations::parse(
            "context\tsource\ttarget\nstory#7\tHello\tHi",
        )?);
        assert_eq!(translated.projection.values["body"], "Hi");
        assert_eq!(translated.policy_gen, view.policy_gen + 1);
        let refreshed = session.bump_visual_gen();
        assert_eq!(refreshed.policy_gen, view.policy_gen + 2);
        assert_eq!(refreshed.screen_rev, view.screen_rev);
        assert_eq!(refreshed.projection.values["body"], "Hi");
        assert_eq!(serde_json::to_value(&session.progress)?, before);
        assert_eq!(session.progress.transient, transient);
        Ok(())
    }

    #[test]
    fn snapshot_filters_adapter_text_and_skips_other_screens() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = GameSession::new(
            Box::new(TestAdapter(Default::default())),
            Profile::open(dir.path())?,
            Default::default(),
            Default::default(),
        )?;
        let line = Message {
            text: "private".into(),
            ..Default::default()
        };
        session.policy.sensitive.insert(line.id());
        session.progress.boundary = Boundary::Line(line);
        assert_eq!(
            session.set_streamer(true).projection.values["body"],
            "[Hidden]"
        );
        session.progress.route = "Reader".into();
        assert_eq!(session.observe().projection.values["body"], "[Hidden]");
        session.progress.route = "NoBlueprint".into();
        assert_eq!(session.observe().projection.values["body"], "[Hidden]");
        session.progress.route = "Options".into();
        assert!(!session.observe().projection.values.contains_key("body"));
        session.progress.boundary = Boundary::Choices(vec![]);
        assert_eq!(
            session
                .dispatch(SemanticAction {
                    target: "advance".into(),
                    ..Default::default()
                })
                .diag
                .reason,
            "choice required"
        );
        Ok(())
    }
}
