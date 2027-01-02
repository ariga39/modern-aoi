#![forbid(unsafe_code)]
pub use corpus::CONFIG;
pub mod blueprints;
mod bp_extra;
mod bp_office;
mod bp_raid;
mod bp_records;
pub mod campaign;
mod corpus;
pub mod flow;
pub mod flow_extra;
pub mod flow_office;
pub mod flow_raid;
mod flow_saveload;
pub mod host;
mod legacy_save;
pub mod raid;
pub mod rules;
mod script_flow;
pub mod state;
pub mod tables;
#[cfg(test)]
mod vectors;

use aoi_assets::{
    aoimy01,
    obj::{Cell, Table},
    spact::{self, Script as Motion},
    vfs_mount::Mount,
};
use aoi_core::{
    adapter::{Result, TitleAdapter},
    streamer::StreamerPolicy,
    vm::runtime::{Portrait, Program, Script, Vm},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

fn agf(mut s: String) -> String {
    if !s.is_empty() && !s.contains('.') {
        s.push_str(".agf")
    }
    s
}

type MotionCache = std::sync::Mutex<BTreeMap<(String, String), Option<Motion>>>;

#[derive(Default)]
pub struct Data {
    mount: Option<Mount>,
    motion_cache: MotionCache,
    audio_rng: std::sync::Mutex<aoi_core::vm::prng::Random>,
    pub motions: BTreeMap<(String, String), aoi_assets::spact::Script>,
    pub landmark_cols: BTreeMap<i32, u8>,
    pub landmark_origins: BTreeMap<i32, (i32, i32)>,
    pub portrait_meta: BTreeMap<String, (i32, i32, i32, i32)>,
    pub line_origins: BTreeMap<u8, (i32, i32)>,
    pub line_sizes: BTreeMap<u8, (i32, i32)>,
    pub music: BTreeMap<i32, String>,
    pub scripts: Program,
    script_offsets: BTreeMap<String, Vec<usize>>,
    unit_paths: BTreeMap<String, String>,
    action_voices: BTreeMap<String, Vec<i32>>,
    action_lines: BTreeMap<i32, Vec<String>>,
    pub voices: BTreeMap<i32, Vec<String>>,
    default_faces: BTreeMap<String, Vec<String>>,
    pub faces: BTreeMap<String, Vec<String>>,
    pub assets: BTreeSet<(String, String)>,
    pub tables: tables::Tables,
}

impl Data {
    fn audio_index(&self, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        Some(
            self.audio_rng
                .lock()
                .expect("audio RNG poisoned")
                .aoi_random(0, last as u32) as usize,
        )
    }

    // Select once, before file lookup. Missing alternatives retain their weight.
    fn audio_token<'a>(&self, cell: &'a str) -> Option<&'a str> {
        let mut tokens = cell.split('|').filter(|s| !s.is_empty());
        let index = self.audio_index(tokens.clone().count())?;
        tokens.nth(index).filter(|s| *s != "*")
    }

    fn unit_sprite(&self, reference: &str) -> Option<String> {
        let mut path = String::new();
        for (kind, key) in reference.strip_prefix("@p:")?.split(',').enumerate() {
            path.push_str(self.unit_paths.get(&format!("{kind}/{key}"))?);
        }
        let file = agf(path);
        self.assets
            .contains(&("unit".into(), file.clone()))
            .then_some(file)
    }

    fn building_background(&self, entry: &str) -> aoi_core::blueprint::MediaId {
        for archive in ["build", "ev"] {
            if self.assets.contains(&(archive.into(), entry.into())) {
                return aoi_core::blueprint::MediaId {
                    archive: archive.into(),
                    entry: entry.into(),
                };
            }
        }
        bp_office::media("build", "rmap_bg")
    }

    pub fn motion(&self, archive: &str, name: &str) -> Option<Motion> {
        fn copy(script: &Motion) -> Motion {
            let i = &script.inventory;
            Motion {
                inventory: spact::Inventory {
                    offset: i.offset,
                    slots: i.slots,
                    timelines: i.timelines.clone(),
                    sprites: i.sprites,
                    actions: i.actions,
                },
                tracks: script.tracks.clone(),
            }
        }
        let key = (archive.to_owned(), name.to_owned());
        if let Some(script) = self.motions.get(&key) {
            return Some(copy(script));
        }
        let mut cache = self.motion_cache.lock().expect("motion cache poisoned");
        cache
            .entry(key)
            .or_insert_with(|| {
                let bytes = self
                    .mount
                    .as_ref()?
                    .read(archive, &format!("{name}.txt"))
                    .ok()?;
                if !bytes.trim_ascii_start().starts_with(b";SpAct") {
                    return None;
                }
                spact::script(&bytes).ok()
            })
            .as_ref()
            .map(copy)
    }

    fn motions_for<'a>(
        &'a self,
        archive: &'a str,
        prefix: &'a str,
    ) -> impl Iterator<Item = Motion> + 'a {
        let start = (archive.to_owned(), prefix.to_owned());
        let matches = move |(a, n): &(String, String)| a == archive && n.starts_with(prefix);
        self.motions
            .range(start.clone()..)
            .map(|(key, _)| key)
            .take_while(move |key| matches(key))
            .map(|(_, name)| name.as_str())
            .chain(
                self.assets
                    .range(start..)
                    .take_while(move |key| matches(key))
                    .filter_map(|(_, file)| file.strip_suffix(".txt")),
            )
            .filter_map(move |name| self.motion(archive, name))
    }

    fn load_slot(
        &self,
        profile: &aoi_core::profile::Profile,
        slot: u8,
    ) -> Result<Option<aoi_core::profile::Save>> {
        let mut save = profile.load(slot)?;
        if let Some(s) = &mut save {
            self.validate_slot(&mut s.progress)?;
        }
        Ok(save)
    }

    fn validate_slot(&self, p: &mut aoi_core::profile::Progress) -> Result<state::KaitouState> {
        let mut state = flow::validated_state(&p.title_state)?;
        if !flow::can_save(p, &state) {
            return Err("invalid saved script boundary".into());
        }
        if !p.vm.valid_for(&self.scripts) {
            return Err("invalid saved VM location".into());
        }
        let skills_changed = state.campaign.migrate_skill_cards(&self.tables)?;
        let boosts_changed = p.title_state["campaign"]["raid"]
            .get("hand_boosts")
            .is_none()
            && state.campaign.migrate_hand_boosts(&self.tables);
        if skills_changed {
            p.title_state["campaign"]["deck"] = serde_json::to_value(&state.campaign.deck)?;
        }
        if (skills_changed || boosts_changed)
            && let Some(raid) = &state.campaign.raid
        {
            p.title_state["campaign"]["raid"] = serde_json::to_value(raid)?;
        }
        if p.route == "new_game"
            && matches!(p.boundary, aoi_core::vm::runtime::Boundary::Line(_))
            && p.title_state.get("script_owner").is_none()
        {
            state.script_owner = state::ScriptOwner::CampaignWeek;
            p.title_state["script_owner"] = serde_json::to_value(state::ScriptOwner::CampaignWeek)?;
        }
        Ok(state)
    }

    fn load(m: &Mount) -> io::Result<Self> {
        let mut d = Self {
            mount: Some(m.clone()),
            audio_rng: std::sync::Mutex::new(aoi_core::vm::prng::Random::new(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .subsec_nanos(),
            )),
            ..Self::default()
        };
        let metadata = |a: &str, n: &str| {
            let (buf, total) = m.read_prefix(a, n, 128)?;
            aoi_assets::agf::header_prefix(&buf, total)
        };
        let mut art_widths = BTreeMap::new();
        let mut outline_widths = BTreeMap::new();
        for (a, n) in m.entries() {
            d.assets.insert((a.into(), n.into()));
            if a == "build"
                && let Some(id @ 0..=11) = n
                    .strip_prefix("line")
                    .and_then(|s| s.strip_suffix(".agf"))
                    .and_then(|s| s.parse::<u8>().ok())
            {
                let line = metadata(a, n)?;
                d.line_origins.insert(
                    id,
                    (line.origin[0].round() as i32, line.origin[1].round() as i32),
                );
                d.line_sizes
                    .insert(id, (line.width as i32, line.height as i32));
            }
            if let Some(name) = n.strip_prefix("landm").and_then(|s| s.strip_suffix(".agf"))
                && let Some(id) = match a {
                    "chipb" => name.parse::<i32>().ok(),
                    "chipa" => name.strip_suffix('c').and_then(|s| s.parse().ok()),
                    _ => None,
                }
            {
                let art = metadata(a, n)?;
                let width = match art.frame[0] {
                    0 => art.width,
                    w => w,
                };
                if a == "chipb" {
                    art_widths.insert(id, width);
                    d.landmark_origins.insert(
                        id,
                        (art.origin[0].round() as i32, art.origin[1].round() as i32),
                    );
                } else {
                    outline_widths.insert(id, width);
                }
            }
            if a == "std" && n.ends_with(".agf") {
                let art = metadata(a, n)?;
                d.portrait_meta.insert(
                    n.to_ascii_lowercase(),
                    (
                        art.origin[0].round() as i32,
                        art.origin[1].round() as i32,
                        if art.frame[0] == 0 {
                            art.width
                        } else {
                            art.frame[0]
                        } as i32,
                        if art.frame[1] == 0 {
                            art.height
                        } else {
                            art.frame[1]
                        } as i32,
                    ),
                );
            }
            if a == "bgm" && n.ends_with(".asd") {
                let mut id = None;
                for line in std::str::from_utf8(&m.read(a, n)?)
                    .map_err(io::Error::other)?
                    .lines()
                    .map(str::trim)
                {
                    if let Some(key) = line
                        .strip_prefix("[ASTD_")
                        .and_then(|v| v.strip_suffix(']'))
                    {
                        id = Some(key.parse().map_err(io::Error::other)?);
                    } else if let Some(file) = line.strip_prefix("File = ") {
                        d.music.insert(
                            id.take()
                                .ok_or_else(|| io::Error::other("missing track id"))?,
                            file.into(),
                        );
                    }
                }
            }
            if a == "box" && n.ends_with(".box") {
                let b = m.read(a, n)?;
                let mut scripts = vec![];
                for e in aoimy01::directory(&b)? {
                    d.script_offsets.entry(n.into()).or_default().push(e.offset);
                    scripts.push(Script {
                        path: format!("{n}/{}", e.name),
                        code: e.instructions_with(host::opcode)?,
                    });
                }
                d.scripts.insert(n.into(), scripts);
            }
        }
        for (id, art_w) in art_widths {
            let outline_w = outline_widths.get(&id).copied().unwrap_or(0);
            let cols = if outline_w > 0 && art_w >= outline_w * 2 && art_w.is_multiple_of(outline_w)
            {
                (art_w / outline_w).max(1) as u8
            } else {
                1
            };
            d.landmark_cols.insert(id, cols);
        }
        if let Ok(bytes) = m.read("unit", "unitpath.obj") {
            let table = Table::parse(&bytes)?;
            for row in table.rows() {
                if let [Cell::Int(kind), Cell::Text(key), Cell::Text(value)] = row {
                    d.unit_paths
                        .insert(format!("{kind}/{key}"), value.to_ascii_lowercase());
                }
            }
        }
        if let Ok(bytes) = m.read("unit", "actvoice.obj") {
            let table = Table::parse(&bytes)?;
            for row in table.rows() {
                if let [Cell::Int(kind), Cell::Text(key), ids @ ..] = row {
                    d.action_voices.insert(
                        format!("{kind}/{key}"),
                        ids.iter()
                            .take(10)
                            .map_while(|cell| match cell {
                                Cell::Int(id) if *id >= 0 => Some(*id),
                                _ => None,
                            })
                            .collect(),
                    );
                }
            }
        }
        if let Ok(b) = m.read("obj", "voice.obj") {
            let t = Table::parse(&b)?;
            for row in t.rows() {
                let Some(Cell::Int(id)) = row.first() else {
                    continue;
                };
                let cues: Vec<String> = row
                    .iter()
                    .skip(2)
                    .filter_map(|c| match c {
                        Cell::Text(s) if s != "*" => Some(s.clone()),
                        _ => None,
                    })
                    .collect();
                if !d.action_voices.is_empty() {
                    d.action_lines.insert(
                        *id,
                        row.iter()
                            .skip(2)
                            .map(|cell| match cell {
                                Cell::Text(s) => s.clone(),
                                _ => String::new(),
                            })
                            .collect(),
                    );
                }
                d.voices.insert(*id, cues);
            }
        }
        if let Ok(b) = m.read("obj", "evntface.obj") {
            let t = Table::parse(&b)?;
            for row in t.rows() {
                if let (Some(Cell::Text(name)), Some(Cell::Text(prefix))) =
                    (row.first(), row.get(1))
                {
                    d.faces
                        .entry(name.clone())
                        .or_default()
                        .push(prefix.to_ascii_lowercase());
                    if let Some(Cell::Text(entry)) = row.get(2)
                        && entry != "*"
                        && !entry.is_empty()
                    {
                        d.default_faces
                            .entry(name.clone())
                            .or_default()
                            .push(agf(entry.to_ascii_lowercase()));
                    }
                }
            }
        }
        if m.read("obj", "calend.obj").is_ok() {
            d.tables = tables::Tables::load(m)?;
        }
        Ok(d)
    }

    pub fn face(&self, speaker: &str, portraits: &BTreeMap<i32, Portrait>) -> Option<String> {
        let prefixes = self.faces.get(speaker)?;
        for Portrait { file, .. } in portraits.values() {
            let lower = file.to_ascii_lowercase();
            if prefixes.iter().any(|p| lower.starts_with(p))
                && let Some(rest) = lower.strip_prefix("ta")
            {
                let kao = format!("ka{rest}");
                if self.assets.contains(&("kao".into(), kao.clone())) {
                    return Some(kao);
                }
            }
        }
        self.default_faces
            .get(speaker)?
            .iter()
            .find(|entry| self.assets.contains(&("kao".into(), (*entry).clone())))
            .cloned()
    }
}

impl TitleAdapter for Data {
    fn detect_legacy_save_dir(&self, game: &std::path::Path) -> Option<std::path::PathBuf> {
        legacy_save::detect(game)
    }
    fn import_legacy_saves(
        &self,
        source: &std::path::Path,
        staged: &mut aoi_core::profile::Profile,
        options: &aoi_core::adapter::ImportOptions,
        read: &mut BTreeSet<String>,
        progress: &mut aoi_core::profile::Progress,
    ) -> Result<aoi_core::adapter::ImportReport> {
        let report = legacy_save::import(self, source, staged, options, read)?;
        let mut state = state::KaitouState::take(progress)?;
        state::TitleGlobal::merge_into(&staged.global.title_global, &mut state.campaign)?;
        progress.set_runtime(state);
        Ok(report)
    }
    fn initial_audio(
        &self,
        p: &aoi_core::profile::Progress,
        _: &aoi_core::profile::Profile,
        _: &StreamerPolicy,
    ) -> Vec<aoi_core::session::AudioCmd> {
        flow::initial_audio(p)
    }

    fn autoload_slot0(&self) -> bool {
        false
    }

    fn blueprint(&self, screen_id: &str) -> Result<aoi_core::blueprint::ScreenBlueprint> {
        blueprints::screen_with_data(screen_id, self)
            .ok_or_else(|| format!("unknown screen {screen_id}").into())
    }

    fn prepare_progress(&self, p: &mut aoi_core::profile::Progress) -> Result<()> {
        if let Some(st) = p.runtime::<state::KaitouState>() {
            return flow::validate_runtime(st);
        }
        let st = flow::validated_state(&p.title_state)?;
        p.set_runtime(st);
        Ok(())
    }

    fn validate_state(&self, state: &serde_json::Value) -> Result<()> {
        flow::validate_state(state)
    }

    fn project(
        &self,
        p: &aoi_core::profile::Progress,
        profile: &aoi_core::profile::Profile,
        policy: &StreamerPolicy,
        translations: &aoi_core::text::Translations,
    ) -> aoi_core::session::TitleProjection {
        flow::project_session(self, p, profile, policy, translations)
    }

    fn apply_action(
        &self,
        p: &mut aoi_core::profile::Progress,
        profile: &mut aoi_core::profile::Profile,
        policy: &StreamerPolicy,
        action: &aoi_core::session::SemanticAction,
    ) -> Result<Option<Vec<aoi_core::session::AudioCmd>>> {
        flow::apply_session(self, p, profile, policy, action)
    }

    fn program(&self) -> &Program {
        &self.scripts
    }

    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()> {
        match route {
            "prologue" => vm.start("pro.box"),
            "new_game" => vm.start("init.box"),
            _ => return Err(format!("unknown route: {route}").into()),
        }
        Ok(())
    }

    fn voice(&self, cue: &str) -> Option<String> {
        let cell = if let Some(pair) = cue.strip_prefix("@w:") {
            let (actor, event) = pair.split_once(',')?;
            let actors = self.action_voices.get(&format!("0/{actor}"))?;
            let events = self.action_voices.get(&format!("1/{event}"))?;
            let actor = actors[self.audio_index(actors.len())?] as usize;
            let event = events[self.audio_index(events.len())?];
            self.action_lines.get(&event)?.get(actor)?.as_str()
        } else if cue.starts_with('!') {
            cue
        } else {
            let id: i32 = cue.parse().ok()?;
            self.voices.get(&id)?.first()?
        };
        let token = self.audio_token(cell)?;
        let file = if let Some(stem) = token.strip_prefix('!') {
            format!("{stem}.aog")
        } else {
            token.to_owned()
        }
        .to_ascii_lowercase();
        self.assets
            .contains(&("voice".into(), file.clone()))
            .then_some(file)
    }

    fn bgm(&self, cue: &str) -> Option<String> {
        let id: i32 = cue.parse().ok()?;
        let file = self.music.get(&id)?.to_ascii_lowercase();
        self.assets
            .contains(&("bgm".into(), file.clone()))
            .then_some(file)
    }

    fn classify(&self, policy: &mut StreamerPolicy) {
        policy.hide_notes = true;
        for (a, e) in &self.assets {
            if matches!(a.as_str(), "ev" | "std" | "kao" | "sam") {
                policy.sensitive.insert(format!("{a}/{e}").to_lowercase());
            }
        }
    }
}
