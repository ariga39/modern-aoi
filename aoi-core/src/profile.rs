use crate::vm::{
    calc::Bank,
    runtime::{Boundary, Message, Vm},
};
use serde::{Deserialize, Serialize};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// A staged action owns an independent copy of its adapter's state.
trait RuntimeValue: Any + Send + Sync {
    fn duplicate(&self) -> Box<dyn RuntimeValue>;
    fn snapshot(&self) -> serde_json::Result<serde_json::Value>;
}
impl<T: Any + Clone + Serialize + Send + Sync> RuntimeValue for T {
    fn duplicate(&self) -> Box<dyn RuntimeValue> {
        Box::new(self.clone())
    }
    fn snapshot(&self) -> serde_json::Result<serde_json::Value> {
        serde_json::to_value(self)
    }
}

#[derive(Default)]
pub struct RuntimeState(Option<Box<dyn RuntimeValue>>);
impl Clone for RuntimeState {
    fn clone(&self) -> Self {
        Self(self.0.as_deref().map(RuntimeValue::duplicate))
    }
}
impl Serialize for RuntimeState {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        if let Some(state) = self.0.as_deref() {
            map.serialize_entry(
                "title_state",
                &state.snapshot().map_err(serde::ser::Error::custom)?,
            )?;
        }
        map.end()
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub vm: Vm,
    pub history: Vec<Message>,
    pub boundary: Boundary,
    pub revealed: usize,
    pub elapsed: u32,
    #[serde(default)]
    pub media_request_id: u64,
    pub was_read: bool,
    pub route: String,
    pub checkpoint: Option<String>,
    /// Session-only adapter data, excluded from all save slots.
    #[serde(skip)]
    pub transient: serde_json::Value,
    /// When populated, replaces title_state on the wire. Hydrated by the adapter.
    #[serde(flatten, skip_deserializing)]
    pub runtime: RuntimeState,
    /// Opaque adapter data. Older slots and titles without state use null.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub title_state: serde_json::Value,
}
impl Progress {
    pub fn set_runtime<T: Any + Clone + Serialize + Send + Sync>(&mut self, state: T) {
        self.title_state = serde_json::Value::Null;
        self.runtime.0 = Some(Box::new(state));
    }
    pub fn runtime<T: Any>(&self) -> Option<&T> {
        (self.runtime.0.as_deref()? as &dyn Any).downcast_ref()
    }
    pub fn take_runtime<T: Any>(&mut self) -> Option<T> {
        self.runtime::<T>()?;
        let state: Box<dyn Any> = self.runtime.0.take()?;
        Some(*state.downcast().ok()?)
    }
    fn valid_for_save(&self) -> bool {
        self.vm.valid()
            && matches!(
                (&self.boundary, self.checkpoint.is_some()),
                (Boundary::End | Boundary::Custom(_), true)
                    | (Boundary::Line(_) | Boundary::Movie(_), false)
            )
    }
}
const SAVE_VERSION: u32 = 2;
#[derive(Clone, Serialize, Deserialize)]
pub struct Save {
    version: u32,
    pub note: String,
    /// Unix seconds from the source slot, when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_at: Option<i64>,
    pub progress: Progress,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Global {
    pub read: BTreeSet<String>,
    pub unlocked: BTreeSet<String>,
    #[serde(deserialize_with = "deserialize_bank")]
    pub vars: Bank,
    pub next_auto: u8,
    #[serde(default)]
    pub title_global: serde_json::Value,
}
// Serde flatten buffers keys as strings. Use JSON's numeric map-key handling
// when reading a profile with a populated variable bank.
fn deserialize_bank<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Bank, D::Error> {
    serde_json::from_value(serde_json::Value::deserialize(d)?).map_err(serde::de::Error::custom)
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub fullscreen: bool,
    pub auto_save: bool,
    pub font: Option<String>,
    pub text_speed: u8,
    pub auto_speed: u8,
    pub skip_all: bool,
    #[serde(deserialize_with = "audio_channels")]
    pub volumes: [u8; 4],
    #[serde(deserialize_with = "audio_channels")]
    pub muted: [bool; 4],
    pub streamer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "bindings")]
    pub key_bindings: Option<serde_json::Value>,
    #[serde(default)]
    pub key_tab: usize,
    #[serde(
        default,
        skip_serializing_if = "serde_json::Value::is_null",
        with = "json_value"
    )]
    pub title_settings: serde_json::Value,
}
// Older profiles shared their third setting between effects and dialogue.
fn audio_channels<'de, D: serde::Deserializer<'de>, T: Deserialize<'de> + Copy>(
    d: D,
) -> std::result::Result<[T; 4], D::Error> {
    let values = Vec::<T>::deserialize(d)?;
    match *values.as_slice() {
        [a, b, c] => Ok([a, b, c, c]),
        [a, b, c, d] => Ok([a, b, c, d]),
        _ => Err(serde::de::Error::invalid_length(
            values.len(),
            &"three or four audio channels",
        )),
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            fullscreen: false,
            auto_save: true,
            font: None,
            text_speed: 0,
            auto_speed: 30,
            skip_all: false,
            volumes: [80, 80, 80, 100],
            muted: [false; 4],
            streamer: false,
            key_bindings: None,
            key_tab: 0,
            title_settings: serde_json::Value::Null,
        }
    }
}
#[test]
fn previous_settings_keep_their_values_and_receive_new_defaults() {
    let mut settings: Settings = toml::from_str(
        r#"
        text_speed = 3
        auto_speed = 20
        skip_all = true
        volumes = [50, 60, 70]
        muted = [false, true, false]
        streamer = false
    "#,
    )
    .unwrap();
    assert_eq!(settings.text_speed, 3);
    assert!(settings.skip_all && settings.auto_save);
    assert_eq!(settings.auto_speed, 20);
    assert_eq!(settings.volumes, [50, 60, 70, 70]);
    assert_eq!(settings.muted, [false, true, false, false]);
    assert!(!settings.fullscreen && !settings.streamer);
    assert!(settings.font.is_none() && settings.key_bindings.is_none());
    assert_eq!(settings.key_tab, 0);
    assert!(settings.title_settings.is_null());
    for value in [
        serde_json::json!(null),
        serde_json::json!(false),
        serde_json::json!(42),
        serde_json::json!({"items": [null, true, "a", 1.5]}),
    ] {
        settings.title_settings = value;
        let saved = toml::to_string(&settings).unwrap();
        let restored: Settings = toml::from_str(&saved).unwrap();
        assert_eq!(restored.title_settings, settings.title_settings);
    }
}

mod json_value {
    use serde::{Deserialize, Deserializer, Serializer};
    use serde_json::Value;
    pub fn serialize<S: Serializer>(value: &Value, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&value.to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Value, D::Error> {
        serde_json::from_str(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

// Older profiles stored adapter fields alongside engine fields.
#[derive(Deserialize)]
struct Stored<T> {
    #[serde(flatten)]
    engine: T,
    #[serde(flatten)]
    extra: serde_json::Map<String, serde_json::Value>,
}
impl<T> Stored<T> {
    fn migrate(mut self, slot: impl FnOnce(&mut T) -> &mut serde_json::Value) -> T {
        let value = slot(&mut self.engine);
        if value.is_null() && !self.extra.is_empty() {
            *value = serde_json::Value::Object(self.extra);
        }
        self.engine
    }
}

// TOML arrays cannot represent unassigned keys (JSON null).
mod bindings {
    use serde::{Deserialize, Deserializer, Serializer};
    use serde_json::Value;
    pub fn serialize<S: Serializer>(value: &Option<Value>, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&value.as_ref().unwrap().to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
        serde_json::from_str(&String::deserialize(d)?)
            .map(Some)
            .map_err(serde::de::Error::custom)
    }
}
#[derive(Debug)]
pub enum ProfileError {
    Corrupt(PathBuf),
    Io(io::Error),
    InvalidSlot,
    InvalidProgress,
}
impl From<io::Error> for ProfileError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl std::fmt::Display for ProfileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ProfileError {}
type Result<T> = std::result::Result<T, ProfileError>;
#[derive(Clone)]
pub enum SlotStatus<T = ()> {
    Empty,
    Occupied(SlotSummary<T>),
    Corrupt,
}

#[derive(Clone)]
pub struct SlotSummary<T = ()> {
    pub note: String,
    pub saved_at: Option<i64>,
    pub route: String,
    pub details: T,
}

// Title-specific summaries are identified by their details type.
type Summaries = Arc<BTreeMap<u8, Arc<dyn Any + Send + Sync>>>;

enum DiskOp {
    Save(u8, Box<Save>),
    Delete(u8),
}
#[derive(Default)]
struct Overlay {
    base_summaries: Option<Summaries>,
    staged_slots: BTreeMap<u8, Option<Save>>,
    pending_ops: Vec<DiskOp>,
}
#[cfg(test)]
thread_local! {static SLOT_READS: Cell<usize> = const {Cell::new(0)};}
pub struct Profile {
    summaries: RefCell<Summaries>,
    staged: bool,
    overlay: RefCell<Overlay>,
    dirty_global: bool,
    dirty_settings: Cell<bool>,
    dir: PathBuf,
    pub settings: Settings,
    pub global: Global,
}
fn prepare(path: &Path, data: &[u8]) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    prepare(path, data)?.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => serde_json::from_slice(&b)
            .map(Some)
            .map_err(|_| ProfileError::Corrupt(path.into())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn publish(path: &Path, file: Option<tempfile::NamedTempFile>) -> io::Result<()> {
    if let Some(file) = file {
        file.persist(path).map_err(|e| e.error)?;
    } else if let Err(e) = fs::remove_file(path)
        && e.kind() != io::ErrorKind::NotFound
    {
        return Err(e);
    }
    Ok(())
}

// Prepare every replacement and rollback image before publishing any change.
fn publish_batch(files: BTreeMap<PathBuf, Option<Vec<u8>>>) -> Result<()> {
    let mut batch = Vec::new();
    for (path, data) in files {
        let old = match fs::read(&path) {
            Ok(bytes) => Some(prepare(&path, &bytes)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let new = data
            .as_deref()
            .map(|bytes| prepare(&path, bytes))
            .transpose()?;
        batch.push((path, old, new));
    }
    let mut applied: Vec<(PathBuf, _)> = Vec::new();
    for (path, old, new) in batch {
        if let Err(mut error) = publish(&path, new) {
            for (target, backup) in applied.into_iter().rev() {
                if let Err(e) = publish(&target, backup) {
                    error = io::Error::other(format!("{error}; rollback failed: {e}"))
                }
            }
            return Err(error.into());
        }
        applied.push((path, old));
    }
    Ok(())
}
impl Profile {
    pub(crate) fn directory(&self) -> &Path {
        &self.dir
    }

    pub fn staged(&self) -> Self {
        Self {
            dir: self.dir.clone(),
            settings: self.settings.clone(),
            global: self.global.clone(),
            staged: true,
            summaries: self.summaries.clone(),
            overlay: RefCell::new(Overlay {
                base_summaries: Some(self.summaries.borrow().clone()),
                ..Default::default()
            }),
            dirty_global: false,
            dirty_settings: Cell::new(false),
        }
    }
    pub fn commit(&mut self, mut staged: Self) -> Result<()> {
        if self.staged || !staged.staged || staged.dir != self.dir {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "invalid profile transaction").into(),
            );
        }
        let overlay = staged.publish_writes()?;
        // Keep pages populated during staged validation unless the parent changed
        // independently while the transaction was open.
        if overlay
            .base_summaries
            .is_some_and(|base| Arc::ptr_eq(&base, self.summaries.get_mut()))
        {
            self.summaries = staged.summaries;
        } else {
            for slot in overlay.staged_slots.keys() {
                self.invalidate_slot(*slot);
            }
        }
        self.settings = staged.settings;
        self.global = staged.global;
        Ok(())
    }

    pub fn has_pending_writes(&self) -> bool {
        self.dirty_global
            || self.dirty_settings.get()
            || !self.overlay.borrow().pending_ops.is_empty()
    }

    /// Keep in-memory changes and cached previews without retaining the transaction baseline.
    pub fn finish_read_only(mut self) -> Self {
        assert!(self.staged && !self.has_pending_writes());
        self.overlay.take();
        self.staged = false;
        self
    }

    /// Commit an exclusively owned transaction, retaining its validated slot previews.
    pub fn persist(mut self) -> Result<Self> {
        if !self.staged {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "expected staged profile").into(),
            );
        }
        self.publish_writes()?;
        self.staged = false;
        self.dirty_global = false;
        self.dirty_settings.set(false);
        Ok(self)
    }

    fn publish_writes(&mut self) -> Result<Overlay> {
        let mut files = BTreeMap::new();
        if self.dirty_global {
            let path = self.merge_global()?;
            files.insert(
                path,
                Some(serde_json::to_vec(&self.global).map_err(io::Error::other)?),
            );
        }
        if self.dirty_settings.get() {
            files.insert(
                self.dir.join("settings.toml"),
                Some(
                    toml::to_string(&self.settings)
                        .map_err(io::Error::other)?
                        .into_bytes(),
                ),
            );
        }
        // Only the final operation on each slot is externally visible.
        let mut overlay = self.overlay.take();
        for op in overlay.pending_ops.drain(..) {
            match op {
                DiskOp::Save(n, save) => files.insert(
                    self.slot(n)?,
                    Some(serde_json::to_vec(&save).map_err(io::Error::other)?),
                ),
                DiskOp::Delete(n) => files.insert(self.slot(n)?, None),
            };
        }
        publish_batch(files)?;
        Ok(overlay)
    }

    pub fn open_title(dir: &Path, title: &str) -> Result<Self> {
        if title.is_empty()
            || !title
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid title").into());
        }
        Self::open(&dir.join(title))
    }
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let p = dir.join("settings.toml");
        let settings = if p.try_exists()? {
            toml::from_str::<Stored<Settings>>(&fs::read_to_string(&p)?)
                .map_err(|_| ProfileError::Corrupt(p))?
                .migrate(|s| &mut s.title_settings)
        } else {
            Settings::default()
        };
        let global = read::<Stored<Global>>(&dir.join("global.json"))?
            .map(|g| g.migrate(|g| &mut g.title_global))
            .unwrap_or_default();
        Ok(Self {
            dir: dir.into(),
            staged: false,
            summaries: Default::default(),
            overlay: Default::default(),
            dirty_global: false,
            dirty_settings: Cell::new(false),
            settings,
            global,
        })
    }
    fn slot(&self, n: u8) -> Result<PathBuf> {
        Ok(self.dir.join(match n {
            0..=99 => format!("slot_{n:02}.json"),
            100..=109 => format!("auto_{:02}.json", n - 100),
            _ => return Err(ProfileError::InvalidSlot),
        }))
    }
    pub fn refresh_slot_summaries(&self) {
        self.summaries.replace(Default::default());
    }

    fn invalidate_slot(&self, n: u8) {
        let mut cache = self.summaries.borrow_mut();
        if cache.contains_key(&n) {
            Arc::make_mut(&mut cache).remove(&n);
        }
    }

    pub fn slot_summary(&self, n: u8) -> SlotStatus {
        self.slot_summary_with(n, |_| Some(()))
    }

    /// Use a distinct details type per title validator. Return None for an
    /// invalid save. Refresh after external changes to slots or title data.
    pub fn slot_summary_with<T: Clone + Send + Sync + 'static>(
        &self,
        n: u8,
        validate: impl FnOnce(&mut Progress) -> Option<T>,
    ) -> SlotStatus<T> {
        if let Some(status) = self
            .summaries
            .borrow()
            .get(&n)
            .and_then(|entry| entry.downcast_ref::<SlotStatus<T>>())
        {
            return status.clone();
        }
        let status = match self.load(n) {
            Ok(None) => SlotStatus::Empty,
            Ok(Some(mut save)) => match validate(&mut save.progress) {
                Some(details) => SlotStatus::Occupied(SlotSummary {
                    note: save.note,
                    saved_at: save.saved_at,
                    route: save.progress.route,
                    details,
                }),
                None => SlotStatus::Corrupt,
            },
            Err(_) => SlotStatus::Corrupt,
        };
        Arc::make_mut(&mut self.summaries.borrow_mut()).insert(n, Arc::new(status.clone()));
        status
    }

    pub fn load(&self, n: u8) -> Result<Option<Save>> {
        if self.staged
            && let Some(slot) = self.overlay.borrow().staged_slots.get(&n)
        {
            return Ok(slot.clone());
        }
        let path = self.slot(n)?;
        #[cfg(test)]
        SLOT_READS.set(SLOT_READS.get() + 1);
        let s: Option<Save> = read(&path)?;
        if let Some(save) = &s
            && (save.version != SAVE_VERSION || !save.progress.valid_for_save())
        {
            return Err(ProfileError::Corrupt(path));
        }
        Ok(s)
    }
    pub fn save(&self, n: u8, note: String, progress: &Progress) -> Result<()> {
        self.save_with_timestamp(n, note, progress, None)
    }
    pub fn save_with_timestamp(
        &self,
        n: u8,
        note: String,
        progress: &Progress,
        saved_at: Option<i64>,
    ) -> Result<()> {
        self.load(n)?;
        if !progress.valid_for_save() {
            return Err(ProfileError::InvalidProgress);
        }
        // Staged readers must see the same persistent fields as cold readers.
        let mut progress = progress.clone();
        if let Some(state) = progress.runtime.0.take() {
            progress.title_state = state.snapshot().map_err(io::Error::other)?;
        }
        let save = Save {
            version: SAVE_VERSION,
            note,
            saved_at,
            progress,
        };
        if self.staged {
            let mut overlay = self.overlay.borrow_mut();
            overlay.staged_slots.insert(n, Some(save.clone()));
            overlay.pending_ops.push(DiskOp::Save(n, Box::new(save)));
            self.invalidate_slot(n);
            return Ok(());
        }
        atomic(
            &self.slot(n)?,
            &serde_json::to_vec(&save).map_err(io::Error::other)?,
        )?;
        self.invalidate_slot(n);
        Ok(())
    }
    pub fn delete(&self, n: u8) -> Result<()> {
        let path = self.slot(n)?;
        if self.staged {
            let mut overlay = self.overlay.borrow_mut();
            overlay.staged_slots.insert(n, None);
            overlay.pending_ops.push(DiskOp::Delete(n));
        } else {
            publish(&path, None)?;
        }
        self.invalidate_slot(n);
        Ok(())
    }
    pub fn autosave(&mut self, p: &Progress) -> Result<()> {
        let n = self.global.next_auto % 10;
        self.save(100 + n, format!("Auto {n}"), p)?;
        self.global.next_auto = (n + 1) % 10;
        self.flush()
    }
    fn merge_global(&mut self) -> Result<PathBuf> {
        let path = self.dir.join("global.json");
        if let Some(old) = read::<Global>(&path)? {
            self.global.read.extend(old.read);
            self.global.unlocked.extend(old.unlocked)
        }
        Ok(path)
    }
    pub fn flush(&mut self) -> Result<()> {
        if self.staged {
            self.dirty_global = true;
            return Ok(());
        }
        let path = self.merge_global()?;
        atomic(
            &path,
            &serde_json::to_vec(&self.global).map_err(io::Error::other)?,
        )
    }
    pub fn settings_changed(&self) -> Result<()> {
        if self.staged {
            self.dirty_settings.set(true);
            return Ok(());
        }
        atomic(
            &self.dir.join("settings.toml"),
            toml::to_string(&self.settings)
                .map_err(io::Error::other)?
                .as_bytes(),
        )
    }
}
#[test]
fn title_state_survives_reopen_and_autosave_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile = Profile::open(dir.path()).unwrap();
    let mut progress = Progress {
        checkpoint: Some("Hub".into()),
        ..Default::default()
    };
    profile.save(0, String::new(), &progress).unwrap();
    let legacy: serde_json::Value = read(&profile.slot(0).unwrap()).unwrap().unwrap();
    assert!(legacy["progress"].get("title_state").is_none());

    let state = |i: u8| serde_json::json!({"index": i, "items": [true, null, {"value": -2}]});
    progress.title_state = state(42);
    profile.save(1, String::new(), &progress).unwrap();
    for i in 0..10 {
        progress.title_state = state(i);
        profile.autosave(&progress).unwrap();
    }
    drop(profile);
    let mut profile = Profile::open(dir.path()).unwrap();
    progress.title_state = state(10);
    profile.autosave(&progress).unwrap();
    drop(profile);
    let profile = Profile::open(dir.path()).unwrap();
    let load = |slot| profile.load(slot).unwrap().unwrap().progress.title_state;
    assert!(load(0).is_null());
    assert_eq!(load(1), state(42));
    for i in 1..=10 {
        assert_eq!(load(100 + i % 10), state(i));
    }
}

#[test]
fn warmed_page_survives_staging_without_slot_reads() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    let p = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    profile.save(0, "memo".into(), &p)?;
    fs::write(profile.slot(2)?, b"{")?;
    let page = |profile: &Profile| {
        for n in 0..10 {
            profile.slot_summary(n);
        }
    };
    let staged = profile.staged();
    let start = SLOT_READS.get();
    page(&staged);
    assert_eq!(SLOT_READS.get() - start, 10);
    profile.commit(staged)?;
    page(&profile);
    page(&profile.staged());
    assert_eq!(SLOT_READS.get() - start, 10);
    profile.save(1, "added".into(), &p)?;
    let start = SLOT_READS.get();
    page(&profile);
    page(&profile);
    assert_eq!(SLOT_READS.get() - start, 1);
    Ok(())
}

#[test]
fn read_only_refresh_releases_baseline_and_reuses_summaries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    assert!(matches!(profile.slot_summary(0), SlotStatus::Empty));
    let reads = SLOT_READS.get();
    let cache = Arc::as_ptr(&profile.summaries.borrow());
    let mut staged = profile.staged();
    staged.settings.streamer = true;
    profile = staged.finish_read_only();

    assert!(!profile.staged);
    assert!(profile.settings.streamer);
    assert_eq!(Arc::strong_count(&profile.summaries.borrow()), 1);
    assert!(matches!(profile.slot_summary(0), SlotStatus::Empty));
    assert_eq!(SLOT_READS.get(), reads);
    assert!(matches!(profile.slot_summary(1), SlotStatus::Empty));
    assert_eq!(Arc::as_ptr(&profile.summaries.borrow()), cache);
    Ok(())
}

#[test]
fn slot_summaries_follow_committed_changes_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    let p = Progress {
        route: "test".into(),
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    assert!(matches!(profile.slot_summary(0), SlotStatus::Empty));
    profile.save_with_timestamp(0, "original".into(), &p, Some(42))?;
    let SlotStatus::Occupied(original) = profile.slot_summary(0) else {
        panic!()
    };
    assert_eq!(original.note, "original");
    assert_eq!(original.route, "test");
    assert_eq!(original.saved_at, Some(42));
    let staged = profile.staged();
    staged.delete(0)?;
    staged.save(1, "discard".into(), &p)?;
    assert!(matches!(staged.slot_summary(0), SlotStatus::Empty));
    assert!(matches!(staged.slot_summary(1), SlotStatus::Occupied(_)));
    drop(staged);
    fs::write(profile.slot(0)?, b"{")?;
    assert!(matches!(profile.load(0), Err(ProfileError::Corrupt(_))));
    let staged = profile.staged();
    assert!(matches!(staged.slot_summary(1), SlotStatus::Empty));
    staged.save(1, "new".into(), &p)?;
    profile.commit(staged)?;
    assert!(matches!(profile.slot_summary(0), SlotStatus::Occupied(s) if s.note=="original"));
    assert!(matches!(profile.slot_summary(1), SlotStatus::Occupied(s) if s.note=="new"));
    profile.refresh_slot_summaries();
    assert!(matches!(profile.slot_summary(0), SlotStatus::Corrupt));
    profile.delete(0)?;
    assert!(matches!(profile.slot_summary(0), SlotStatus::Empty));
    Ok(())
}

#[test]
fn recovery() {
    let d = tempfile::tempdir().unwrap();
    let mut p = Profile::open(d.path()).unwrap();
    let progress = Progress {
        checkpoint: Some("Hub".into()),
        ..Default::default()
    };
    p.save(0, "ok".into(), &progress).unwrap();
    fs::write(p.slot(1).unwrap(), b"{").unwrap();
    assert!(matches!(p.load(1), Err(ProfileError::Corrupt(_))));
    assert!(p.save(1, "".into(), &progress).is_err());
    assert_eq!(p.load(0).unwrap().unwrap().note, "ok");
    p.global.vars.insert(42, 7);
    p.global.read.insert("a".into());
    p.global.unlocked.insert("extra".into());
    p.flush().unwrap();
    assert_eq!(Profile::open(d.path()).unwrap().global.vars[&42], 7);
    p.global = Global::default();
    p.flush().unwrap();
    let p = Profile::open(d.path()).unwrap();
    assert!(p.global.read.contains("a") && p.global.unlocked.contains("extra"))
}

#[test]
fn staged_rotation_and_delete_are_visible_only_at_commit() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    let p = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    profile.save(0, "old".into(), &p)?;
    fs::write(profile.slot(2)?, b"{")?;
    let mut staged = profile.staged();
    assert!(staged.save(2, String::new(), &p).is_err());
    staged.delete(0)?;
    staged.save(1, "new".into(), &p)?;
    staged.autosave(&p)?;
    assert!(staged.load(0)?.is_none());
    assert_eq!(staged.load(1)?.unwrap().note, "new");
    assert!(profile.load(0)?.is_some() && profile.load(100)?.is_none());
    profile.commit(staged)?;
    let reopened = Profile::open(dir.path())?;
    assert!(reopened.load(0)?.is_none() && reopened.load(100)?.is_some());
    assert_eq!(reopened.global.next_auto, 1);
    Ok(())
}

#[cfg(windows)]
#[test]
fn locked_last_file_rolls_back_published_files() -> Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    let p = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    profile.save(0, "old".into(), &p)?;
    profile.save(1, "old".into(), &p)?;
    assert!(matches!(profile.slot_summary(0), SlotStatus::Occupied(_)));
    assert!(matches!(profile.slot_summary(1), SlotStatus::Occupied(_)));
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(profile.slot(1)?)?;
    let mut staged = profile.staged();
    staged.autosave(&p)?;
    staged.delete(0)?;
    staged.save(1, "new".into(), &p)?;
    assert!(profile.commit(staged).is_err());
    let start = SLOT_READS.get();
    for n in 0..2 {
        assert!(matches!(profile.slot_summary(n),SlotStatus::Occupied(s) if s.note=="old"));
    }
    assert_eq!(SLOT_READS.get(), start);
    assert_eq!(profile.global.next_auto, 0);
    assert_eq!(profile.load(0)?.unwrap().note, "old");
    assert_eq!(profile.load(1)?.unwrap().note, "old");
    assert_eq!(fs::read_dir(dir.path())?.count(), 2);
    Ok(())
}

#[test]
fn typed_progress_preserves_v2_wire_and_isolates_staged_changes() -> Result<()> {
    #[derive(Clone, Serialize)]
    struct State {
        score: u32,
        #[serde(skip)]
        hover: bool,
    }
    let dir = tempfile::tempdir()?;
    let mut profile = Profile::open(dir.path())?;
    let mut p = Progress {
        checkpoint: Some("hub".into()),
        ..Default::default()
    };
    p.set_runtime(State {
        score: 7,
        hover: true,
    });
    let mut staged = p.clone();
    let mut changed = staged.take_runtime::<State>().unwrap();
    changed.score = 42;
    staged.set_runtime(changed);
    assert_eq!(p.runtime::<State>().unwrap().score, 7);
    assert!(p.runtime::<State>().unwrap().hover);
    let json = serde_json::json!(staged);
    assert_eq!(json["title_state"], serde_json::json!({"score":42}));
    assert!(json.get("runtime").is_none());
    let pending = profile.staged();
    pending.save(1, "sample".into(), &staged)?;
    let saved = pending.load(1)?.unwrap();
    assert_eq!(saved.version, 2);
    assert!(saved.progress.runtime::<State>().is_none());
    assert_eq!(serde_json::json!(saved.progress), json);
    profile.commit(pending)?;
    let cold = Profile::open(dir.path())?.load(1)?.unwrap();
    assert_eq!(serde_json::json!(cold), serde_json::json!(saved));
    Ok(())
}
