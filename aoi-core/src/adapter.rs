use crate::{
    streamer::StreamerPolicy,
    vm::runtime::{Program, Vm, VmHost},
};
use aoi_assets::{
    aoimy01::{Instruction, Opcode, OpcodeTable},
    vfs_mount::Mount,
};
use std::{io, path::Path};

// Shared adapters use the same serialization API as Progress.
pub use {serde, serde_json};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Default, Clone)]
pub struct ImportOptions {
    pub overwrite_existing_slots: bool,
    pub import_options: bool,
}

#[derive(Default, serde::Serialize)]
pub struct ImportReport {
    pub source_dir: String,
    pub read_imported: usize,
    pub unlocks_imported: usize,
    pub options_imported: bool,
    pub slots_imported: Vec<u8>,
    pub slots_skipped: Vec<SkippedSlot>,
}

#[derive(serde::Serialize)]
pub struct SkippedSlot {
    pub slot: u8,
    pub reason: String,
}

pub trait TitleAdapter: VmHost {
    fn detect_legacy_save_dir(&self, _game: &Path) -> Option<std::path::PathBuf> {
        None
    }
    fn import_legacy_saves(
        &self,
        _source: &Path,
        _staged: &mut crate::profile::Profile,
        _options: &ImportOptions,
        _read: &mut std::collections::BTreeSet<String>,
        _progress: &mut crate::profile::Progress,
    ) -> Result<ImportReport> {
        Err("save import unsupported".into())
    }

    fn autoload_slot0(&self) -> bool {
        true
    }
    fn initial_audio(
        &self,
        _p: &crate::profile::Progress,
        _profile: &crate::profile::Profile,
        _policy: &StreamerPolicy,
    ) -> Vec<crate::session::AudioCmd> {
        Vec::new()
    }
    fn project(
        &self,
        _p: &crate::profile::Progress,
        _profile: &crate::profile::Profile,
        _policy: &StreamerPolicy,
        _translations: &crate::text::Translations,
    ) -> crate::session::TitleProjection {
        Default::default()
    }
    fn blueprint(&self, screen_id: &str) -> Result<crate::blueprint::ScreenBlueprint> {
        Err(format!("unknown screen {screen_id}").into())
    }
    /// Return `Ok(Some(audio))` when the title handled the action completely, or `Ok(None)`
    /// to delegate to the runtime. Its default actions are `begin`, `advance`, `choose`, `tick`,
    /// `movie:complete`, `movie:skip`, `save`, and `restore`.
    /// When replacing Progress, call [`crate::script_rt::preserve_media_watermark`]
    /// with the previous request ID before resuming playback.
    fn apply_action(
        &self,
        _p: &mut crate::profile::Progress,
        _profile: &mut crate::profile::Profile,
        _policy: &StreamerPolicy,
        _action: &crate::session::SemanticAction,
    ) -> Result<Option<Vec<crate::session::AudioCmd>>> {
        Ok(None)
    }
    /// Hydrate cold progress and validate staged state before projection.
    fn prepare_progress(&self, progress: &mut crate::profile::Progress) -> Result<()> {
        self.validate_state(&progress.title_state)
    }
    fn validate_state(&self, state: &serde_json::Value) -> Result<()> {
        if state.is_null() {
            Ok(())
        } else {
            Err("unexpected title state".into())
        }
    }
    fn program(&self) -> &Program;
    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()>;
    fn voice(&self, cue: &str) -> Option<String>;
    fn bgm(&self, cue: &str) -> Option<String> {
        Some(cue.to_string())
    }
    fn classify(&self, policy: &mut StreamerPolicy);
}

pub struct TitleConfig<T> {
    pub name: &'static str,
    pub mount: fn(&Path) -> io::Result<Mount>,
    pub load: fn(&Mount) -> io::Result<T>,
    pub corpus: Corpus,
}

pub type ReferenceCheck = fn(&Mount, &Instruction) -> Result<Option<(&'static str, bool)>>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    PcmWave,
    OggVorbis,
}

pub type NamedEvents = std::collections::BTreeMap<String, (String, usize)>;

pub struct Corpus {
    pub named_events: fn(&Mount) -> io::Result<NamedEvents>,
    /// Archive entries identifying this title without reading their contents.
    pub detection_markers: &'static [(&'static str, &'static str)],
    pub table_suffix: &'static str,
    pub motion_suffix: &'static str,
    pub playlist_suffix: &'static str,
    pub script_suffix: &'static str,
    pub verify_mount: fn(&Mount) -> Result<()>,
    pub opcode: OpcodeTable,
    pub strategic: fn(Opcode) -> bool,
    pub reference: ReferenceCheck,
    pub music: &'static str,
    pub scripts: &'static [&'static str],
    pub linear_script: Option<&'static str>,
    pub tables: &'static [&'static str],
    pub motions: &'static [&'static str],
    pub audio: &'static [(&'static str, &'static str, AudioFormat)],
}
