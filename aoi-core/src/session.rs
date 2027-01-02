use crate::{
    adapter::{Result, TitleAdapter},
    blueprint::MediaId,
    profile::{Profile, Progress},
    script_rt,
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
#[derive(Clone, Serialize, Default)]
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
#[derive(Serialize, Clone)]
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

/// Stateless projection and input checks for a title.
/// Callers own progress, revision checks and publication of staged writes.
pub struct Rules<'a> {
    pub adapter: &'a dyn TitleAdapter,
    pub policy: &'a StreamerPolicy,
    pub translations: &'a Translations,
}
impl Rules<'_> {
    pub fn validate_with(&self, p: &Progress, profile: &Profile) -> Result<TitleProjection> {
        let proj = self
            .adapter
            .project(p, profile, self.policy, self.translations);
        let mut ids = BTreeSet::new();
        for item in proj.lists.values().flatten() {
            if item.instance_id.is_empty() || !ids.insert(&item.instance_id) {
                return Err("invalid instance id".into());
            }
        }
        Ok(proj)
    }
    pub fn present(
        &self,
        p: &Progress,
        mut projection: TitleProjection,
        screen_rev: u64,
    ) -> SemanticSnapshot {
        if self.policy.active || matches!(p.boundary, Boundary::Line(_)) {
            match self.adapter.blueprint(&projection.screen_id) {
                Ok(bp) => {
                    if let (Boundary::Line(line), Some(key)) =
                        (&p.boundary, bp.roles.dialogue_value_key)
                    {
                        let text = projection
                            .values
                            .entry(key)
                            .or_insert_with(|| line.render(self.translations).into());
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
                    if let Boundary::Line(line) = &p.boundary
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
            screen_rev,
            policy_gen: self.policy.policy_gen,
            projection,
        }
    }

    pub fn check(
        &self,
        progress: &Progress,
        v: &TitleProjection,
        a: &SemanticAction,
    ) -> Result<()> {
        if a.target == "advance" {
            script_rt::require_no_choice(progress)?;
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
                && !crate::ui::contract::permits_item(&bp, v, &a.target, list)
            {
                return Err("item outside action list".into());
            }
        }
        Ok(())
    }

    pub fn import(
        &self,
        current: &Progress,
        profile: &Profile,
        source: &std::path::Path,
        options: &crate::adapter::ImportOptions,
    ) -> Result<(Progress, Profile, crate::adapter::ImportReport)> {
        let source = source.canonicalize()?;
        let dest = profile.directory().canonicalize()?;
        if dest.starts_with(&source) || source.starts_with(&dest) {
            return Err("save directories overlap".into());
        }
        let mut staged = profile.staged();
        let mut read = BTreeSet::new();
        let mut progress = current.clone();
        let mut report = self.adapter.import_legacy_saves(
            &source,
            &mut staged,
            options,
            &mut read,
            &mut progress,
        )?;
        let current_read =
            matches!(&current.boundary, Boundary::Line(line) if read.contains(&line.id()));
        report.source_dir = source.display().to_string();
        report.read_imported = read.difference(&staged.global.read).count();
        staged.global.read.extend(read);
        report.unlocks_imported = staged
            .global
            .unlocked
            .difference(&profile.global.unlocked)
            .count();
        staged.flush()?;
        if report.options_imported {
            staged.settings_changed()?;
        }
        for slot in &report.slots_imported {
            let mut save = staged.load(*slot)?.ok_or("missing imported slot")?;
            if !save.progress.vm.valid_for(self.adapter.program()) {
                return Err("invalid imported script position".into());
            }
            self.adapter.prepare_progress(&mut save.progress)?;
            self.validate_with(&save.progress, &staged)?;
        }
        progress.was_read |= current_read;
        Ok((progress, staged, report))
    }
}
