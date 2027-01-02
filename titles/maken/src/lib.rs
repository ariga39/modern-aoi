#![forbid(unsafe_code)]
mod battle;
mod battle_map;
mod campaign;
mod corpus;
mod extras;
mod flow;
mod host;
mod legacy_save;
mod media;
mod screens;
mod tables;
#[cfg(test)]
mod tests;

use aoi_assets::{
    aoimy01::{self, Opcode, Value},
    obj::Table,
    vfs_mount::Mount,
};
use aoi_core::adapter::serde_json::json;
use aoi_core::{
    adapter::{Result, TitleAdapter, serde_json},
    blueprint::ScreenBlueprint,
    profile::{Profile, Progress},
    session::{AudioCmd, SemanticAction, TitleProjection},
    streamer::StreamerPolicy,
    text::Translations,
    vm::runtime::{Boundary, Program, Script, Vm},
};
pub use corpus::CONFIG;
use std::{
    collections::BTreeMap,
    io::{self, Error, ErrorKind::InvalidData},
};

pub struct Data {
    maps: BTreeMap<i32, battle_map::Board>,
    program: Program,
    script_offsets: BTreeMap<String, Vec<usize>>,
    events: aoi_core::adapter::NamedEvents,
    media: media::Catalog,
    sensitive_art: Vec<String>,
    cg_flags: BTreeMap<String, u16>,
    pub tables: BTreeMap<String, Table>,
}

impl Data {
    pub fn load(m: &Mount) -> io::Result<Self> {
        let tables = tables::load(m)?;
        let events = tables::event_index(&tables["evntbox.obj"])?;
        let mut program = Program::new();
        let mut script_offsets = BTreeMap::<String, Vec<usize>>::new();
        for &archive in CONFIG.corpus.scripts {
            let before = program.len();
            for (a, n) in m
                .entries()
                .filter(|(a, n)| *a == archive && n.ends_with(CONFIG.corpus.script_suffix))
            {
                let bytes = m.read(a, n)?;
                let mut scripts = Vec::new();
                for entry in aoimy01::directory(&bytes)? {
                    script_offsets
                        .entry(n.to_owned())
                        .or_default()
                        .push(entry.offset);
                    let mut code = entry.instructions_with(host::opcode)?;
                    // Link named calls to directory indices without changing instruction boundaries.
                    for op in &mut code {
                        if op.opcode == Opcode::Evnt
                            && op.operands[0].indirect.is_empty()
                            && matches!(op.operands[0].value, Value::Integer(-1))
                        {
                            let Value::Text(name) = &op.operands[1].value else {
                                op.opcode = Opcode::Host(host::NAMED_EVENT);
                                continue;
                            };
                            let (file, index) = events
                                .get(&name.to_lowercase())
                                .ok_or_else(|| Error::new(InvalidData, "unknown named event"))?;
                            op.operands[0].value = Value::Integer(*index as i32);
                            op.operands[1].value = Value::Text(file.clone());
                        }
                    }
                    if code.is_empty() {
                        return Err(Error::new(InvalidData, "empty script"));
                    }
                    scripts.push(Script {
                        path: format!("{a}/{n}/{}", entry.name),
                        code,
                    });
                }
                if scripts.is_empty() || program.insert(n.to_owned(), scripts).is_some() {
                    return Err(Error::new(InvalidData, "empty or ambiguous script archive"));
                }
            }
            if program.len() == before {
                return Err(Error::new(
                    InvalidData,
                    format!("missing script archive {archive}"),
                ));
            }
        }
        for (file, index) in events.values() {
            if program
                .get(file)
                .and_then(|scripts| scripts.get(*index))
                .is_none()
            {
                return Err(Error::new(InvalidData, "invalid event target"));
            }
        }
        for file in ["pro.box", "init.box"] {
            if m.origin("obj", file).is_none() {
                return Err(Error::new(InvalidData, "missing boot script"));
            }
        }
        let mut cg_flags = BTreeMap::new();
        for row in tables["excg.obj"].rows() {
            if let [
                aoi_assets::obj::Cell::Text(file),
                aoi_assets::obj::Cell::Int(flag),
                ..,
            ] = row
                && file != "*"
                && !file.is_empty()
            {
                cg_flags
                    .entry(host::image(file))
                    .or_insert(u16::try_from(*flag).map_err(io::Error::other)?);
            }
        }
        const ART_ARCHIVES: [&str; 4] = ["ev", "std", "kao", "sam"];
        let sensitive_art = m
            .entries()
            .filter(|(archive, file)| {
                if ART_ARCHIVES.contains(archive) || file.starts_with("hlp_c") {
                    return true;
                }
                archive.starts_with("up")
                    && file.ends_with(".agf")
                    && (file.starts_with("ev")
                        || cg_flags.contains_key(*file)
                        || ART_ARCHIVES.iter().any(|a| m.origin(a, file).is_some()))
            })
            .map(|(archive, file)| format!("{archive}/{file}"))
            .collect();
        let media = media::Catalog::load(m)?;
        Ok(Self {
            maps: battle_map::load(m, &media)?,
            sensitive_art,
            cg_flags,
            program,
            script_offsets,
            events,
            tables,
            media,
        })
    }
}

const SEEN: &str = "prologue_seen";
const FRAME_TICKS: u32 = 3;
const LOGO_TICKS: u32 = 90;

impl TitleAdapter for Data {
    fn detect_legacy_save_dir(&self, game: &std::path::Path) -> Option<std::path::PathBuf> {
        let dir = game.join("Maken.sav");
        dir.is_dir().then_some(dir)
    }
    fn import_legacy_saves(
        &self,
        source: &std::path::Path,
        staged: &mut Profile,
        options: &aoi_core::adapter::ImportOptions,
        read: &mut std::collections::BTreeSet<String>,
        progress: &mut Progress,
    ) -> Result<aoi_core::adapter::ImportReport> {
        let report = legacy_save::import(self, source, staged, options, read)?;
        progress.vm.vars.global.clone_from(&staged.global.vars);
        if progress.title_state.is_object() {
            progress.title_state["global_events"] = staged.global.title_global["events"].clone();
            progress.title_state["carryover"] = staged.global.title_global["carryover"].clone();
        }
        Ok(report)
    }
    fn program(&self) -> &Program {
        &self.program
    }
    fn autoload_slot0(&self) -> bool {
        false
    }
    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()> {
        vm.start(match route {
            "Prologue" => "pro.box",
            "Start" => "init.box",
            _ => return Err("unknown boot route".into()),
        });
        Ok(())
    }
    fn voice(&self, cue: &str) -> Option<String> {
        self.media.voice(cue)
    }
    fn bgm(&self, cue: &str) -> Option<String> {
        self.media.music.get(&cue.parse().ok()?).cloned()
    }
    fn classify(&self, policy: &mut StreamerPolicy) {
        policy.hide_notes = true;
        policy.sensitive.extend(self.sensitive_art.iter().cloned());
    }
    fn initial_audio(&self, _: &Progress, _: &Profile, _: &StreamerPolicy) -> Vec<AudioCmd> {
        vec![AudioCmd {
            channel: "se".into(),
            source: Some("logo".into()),
            cue: "logo.wav".into(),
        }]
    }
    fn validate_state(&self, state: &serde_json::Value) -> Result<()> {
        if state.is_null()
            || matches!(
                state["route"].as_str(),
                Some("Prologue" | "Start" | "Title" | "Quit" | "Replay")
            )
        {
            campaign::CampaignState::read(state)?;
            Ok(())
        } else {
            Err("invalid screen".into())
        }
    }
    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        screens::blueprint(id, &self.media)
    }
    fn project(
        &self,
        p: &Progress,
        profile: &Profile,
        policy: &StreamerPolicy,
        tr: &Translations,
    ) -> TitleProjection {
        self.view(p, profile, policy, tr)
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        policy: &StreamerPolicy,
        action: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        self.act(p, profile, policy, action).map(Some)
    }
}
