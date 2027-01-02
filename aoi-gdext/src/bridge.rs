use crate::{
    media,
    movie::MovieSession,
    profile_stats::Profiler,
    registry::{self, Reader},
};
use aoi_assets::vfs_mount::Overrides;
use aoi_core::{
    adapter::Result,
    blueprint::MediaId,
    portable::{self, PortableConfig},
    profile::Profile,
    session::{AudioCmd, SemanticAction},
    streamer::{AudioPolicy, StreamerPolicy},
    text::{self, Translations},
};
use aoi_runtime_crux::Session;
use godot::prelude::*;
use serde_json::json;
use std::{collections::HashMap, fs, path::Path, time::Instant};

fn response(result: Result<serde_json::Value>) -> GString {
    let value = result.unwrap_or_else(|e| json!({"ok":false,"error":e.to_string()}));
    value.to_string().as_str().into()
}

fn read_translations(path: &str) -> Result<Translations> {
    if path.is_empty() {
        return Ok(Translations::default());
    }
    Ok(Translations::parse(&fs::read_to_string(path)?)?)
}

fn open_hd(path: &str) -> Result<Option<Overrides>> {
    if path.is_empty() {
        return Ok(None);
    }
    Ok(Some(Overrides::open(Path::new(path))?))
}

struct Runtime {
    title_id: String,
    hd_path: String,
    tsv_path: String,
    game_root: std::path::PathBuf,
    movie: Option<MovieSession>,
    thumbnails: crate::thumbnails::Queue,
    session: Session,
    hd: Option<Overrides>,
    read: Reader,
    cache: HashMap<(u64, MediaId), VarDictionary>,
    audio: Vec<AudioCmd>,
    audio_cache: HashMap<(u64, String, String), Variant>,
    profiler: Profiler,
}
impl Runtime {
    fn open(
        title: &str,
        game: &Path,
        profiles: &Path,
        tsv: &str,
        hd: &str,
        on: bool,
    ) -> Result<Self> {
        let boot = Instant::now();
        let mut profiler = Profiler::new(boot);
        let (adapter, read) = registry::open(title, game)?;
        profiler.stats.registry_open_ms = profiler.boot("registry_open", boot);
        let start = Instant::now();
        let translations = read_translations(tsv)?;
        profiler.stats.translations_ms = profiler.boot("translations", start);
        let start = Instant::now();
        let pack = open_hd(hd)?;
        profiler.stats.hd_scan_ms = profiler.boot("hd_scan", start);
        let start = Instant::now();
        let policy = StreamerPolicy {
            root: game.into(),
            active: on,
            ..Default::default()
        };
        let mut session = Session::new(
            adapter,
            Profile::open_title(profiles, title)?,
            policy,
            translations,
        )?;
        profiler.stats.session_new_ms = profiler.boot("session_new", start);
        let thumbnails = crate::thumbnails::Queue::new(read.clone())?;
        profiler.stats.boot_total_ms = profiler.boot("boot_total", boot);
        Ok(Self {
            thumbnails,
            profiler,
            audio_cache: HashMap::new(),
            game_root: game.canonicalize()?,
            movie: None,
            audio: session.take_initial_audio(),
            session,
            title_id: title.into(),
            hd_path: hd.into(),
            tsv_path: tsv.into(),
            hd: pack,
            read,
            cache: HashMap::new(),
        })
    }
    fn dispatch(&mut self, a: SemanticAction) -> GString {
        let start = Instant::now();
        let result = self.session.dispatch(a);
        if result.diag.accepted {
            self.thumbnails.clear();
        }
        self.audio.extend(result.audio);
        let response = json!({"view":result.view,"diag":result.diag})
            .to_string()
            .as_str()
            .into();
        self.profiler.dispatch(start);
        response
    }
    fn clear_caches(&mut self) {
        self.movie = None;
        self.clear_generation_caches();
    }
    fn clear_generation_caches(&mut self) {
        self.cache.clear();
        self.audio_cache.clear();
        self.thumbnails.clear();
    }
}
#[derive(GodotClass)]
#[class(base=RefCounted,init)]
pub struct AoiBridge {
    base: Base<RefCounted>,
    runtime: Option<Runtime>,
}
#[godot_api]
impl AoiBridge {
    #[func]
    fn boot(
        &mut self,
        title: GString,
        game_dir: GString,
        profile_dir: GString,
        tsv_path: GString,
        hd_pack_dir: GString,
        streamer: bool,
    ) -> GString {
        self.runtime = None;
        match Runtime::open(
            &title.to_string(),
            Path::new(&game_dir.to_string()),
            Path::new(&profile_dir.to_string()),
            &tsv_path.to_string(),
            &hd_pack_dir.to_string(),
            streamer,
        ) {
            Ok(rt) => {
                self.runtime = Some(rt);
                GString::new()
            }
            Err(e) => e.to_string().as_str().into(),
        }
    }
    #[func]
    fn clear_caches(&mut self) {
        if let Some(rt) = &mut self.runtime {
            rt.clear_caches();
        }
    }
    #[func]
    fn set_hd_pack(&mut self, hd_pack_dir: GString) -> GString {
        response((|| {
            let rt = self.runtime.as_mut().ok_or("runtime unavailable")?;
            let path = hd_pack_dir.to_string();
            rt.hd = open_hd(&path)?;
            rt.hd_path = path;
            rt.clear_generation_caches();
            let view = rt.session.bump_visual_gen();
            Ok(json!({"ok":true,"view":view,"hd_active":rt.hd.is_some()}))
        })())
    }

    #[func]
    fn set_translations(&mut self, tsv_path: GString) -> GString {
        response((|| {
            let rt = self.runtime.as_mut().ok_or("runtime unavailable")?;
            let path = tsv_path.to_string();
            let parsed = read_translations(&path)?;
            rt.tsv_path = path;
            rt.clear_generation_caches();
            let view = rt.session.set_translations(parsed);
            Ok(json!({"ok":true,"view":view,"translation_path":rt.tsv_path}))
        })())
    }

    #[func]
    fn import_original_saves_json(
        &mut self,
        source_dir: GString,
        overwrite_slots: bool,
    ) -> GString {
        response((|| {
            let rt = self.runtime.as_mut().ok_or("runtime unavailable")?;
            let source = rt
                .session
                .legacy_save_dir()
                .ok_or("original saves unavailable")?;
            if source != Path::new(&source_dir.to_string()) {
                return Err("original save directory changed".into());
            }
            let (report, view) = rt.session.import_legacy_saves(
                &source,
                &aoi_core::adapter::ImportOptions {
                    overwrite_existing_slots: overwrite_slots,
                    import_options: true,
                },
            )?;
            rt.clear_generation_caches();
            Ok(json!({"ok":true,"report":report,"view":view}))
        })())
    }

    #[func]
    fn runtime_info_json(&self) -> GString {
        let Some(rt) = &self.runtime else {
            return response(Err("runtime unavailable".into()));
        };
        let root = &rt.session.policy().root;
        let legacy = rt.session.legacy_save_dir();
        let mut config_error = None;
        let cfg = portable::load_config(root).unwrap_or_else(|error| {
            config_error = Some(error.to_string());
            PortableConfig::default()
        });
        let assets = portable::discover_assets(root, &cfg);
        response(Ok(json!({
            "app_version":env!("CARGO_PKG_VERSION"),
            "git_commit":option_env!("MODERN_AOI_GIT_COMMIT").unwrap_or("dev"),
            "license":"PolyForm-Noncommercial-1.0.0",
            "title_id":rt.title_id,"game_dir":rt.game_root,
            "save_import_available":legacy.is_some(),"legacy_save_dir":legacy,
            "hd_active":rt.hd.is_some(),"hd_path":rt.hd_path,
            "hd_available":rt.hd.is_some() || assets.hd_available,"hd_dir":assets.hd_dir,
            "available_translations":assets.available_translations,
            "config_error":config_error,
            "translation_path":rt.tsv_path,"streamer":rt.session.policy().active,
        })))
    }

    #[func]
    fn load_portable_setup_json(&self, base_dir: GString) -> GString {
        response((|| {
            let base = base_dir.to_string();
            let root = Path::new(&base);
            let cfg = portable::load_config(root)?;
            let detected = match cfg.title.as_deref() {
                Some(id) => registry::lookup(id).map(|_| id),
                None => registry::detect_title(root),
            };
            let title = match detected {
                Ok(id) => id,
                Err(error) => {
                    return Ok(json!({
                        "ok": false, "error": error.to_string(), "config": cfg
                    }));
                }
            };
            let mut setup = serde_json::to_value(portable::discover_assets(root, &cfg))?;
            setup["detected_title"] = json!(title);
            setup["config"] = json!(cfg);
            setup["ok"] = json!(true);
            setup["error"] = json!("");
            Ok(setup)
        })())
    }

    #[func]
    fn save_portable_config_json(&self, base_dir: GString, config_json: GString) -> GString {
        response((|| {
            // Godot decodes all JSON numbers as floats, including the schema version.
            let mut value: serde_json::Value = serde_json::from_str(&config_json.to_string())?;
            if let Some(version) = value.get_mut("schema_version")
                && let Some(n) = version.as_f64()
                && n.fract() == 0.0
                && (0.0..=u32::MAX as f64).contains(&n)
            {
                *version = json!(n as u32);
            }
            let cfg: PortableConfig = serde_json::from_value(value)?;
            portable::save_config(Path::new(&base_dir.to_string()), &cfg)?;
            Ok(json!({"ok":true,"error":""}))
        })())
    }

    #[func]
    fn movie_close(&mut self) {
        if let Some(rt) = &mut self.runtime {
            rt.movie = None;
        }
    }

    #[func]
    fn movie_open(&mut self, file: GString, request_id: i64) -> VarDictionary {
        self.movie_close();
        let result = (|| -> Result<_> {
            let rt = self.runtime.as_mut().ok_or("runtime unavailable")?;
            let name = file.to_string();
            if rt.session.policy().resolve_audio("movie", &name) == AudioPolicy::Suppress {
                return Err("movie blocked by policy".into());
            }
            let movie = MovieSession::open(&rt.game_root, &name, request_id)?;
            let format = movie.format;
            rt.movie = Some(movie);
            Ok(format)
        })();
        let error = result
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let format = result.unwrap_or_default();
        vdict! {"ok"=>error.is_empty(),"error"=>error.as_str(),"width"=>format.width,"height"=>format.height,
        "sample_rate"=>format.sample_rate,"request_id"=>request_id}
    }

    #[func]
    fn movie_poll(&mut self, elapsed_sec: f64) -> VarDictionary {
        let movie = self.runtime.as_mut().and_then(|rt| rt.movie.as_mut());
        let (id, format) = movie.as_ref().map(|m| (m.id, m.format)).unwrap_or_default();
        let result: Result<_> = movie
            .ok_or_else(|| Box::<dyn std::error::Error>::from("movie closed"))
            .and_then(|m| m.poll(elapsed_sec));
        let error = result
            .as_ref()
            .err()
            .map(ToString::to_string)
            .unwrap_or_default();
        let out = result.unwrap_or_default();
        let pcm: PackedVector2Array = out
            .pcm
            .into_iter()
            .map(|[x, y]| Vector2::new(x, y))
            .collect();
        vdict! {"request_id"=>id,"error"=>error.as_str(),"width"=>format.width,"height"=>format.height,
        "has_frame"=>!out.frame.is_empty(),"frame"=>&PackedByteArray::from(out.frame.as_slice()),"pcm"=>&pcm,"eof"=>out.eof}
    }

    #[func]
    fn profiler_json(&self) -> GString {
        self.runtime.as_ref().map_or_else(
            || "{}".into(),
            |rt| json!(rt.profiler.stats).to_string().as_str().into(),
        )
    }
    #[func]
    fn export_trace_json(&self) -> GString {
        self.runtime
            .as_ref()
            .map_or_else(|| "[]".into(), |rt| rt.profiler.trace().as_str().into())
    }
    #[func]
    fn blueprint_json(&self, screen_id: GString) -> GString {
        self.runtime.as_ref().map_or_else(GString::new, |rt| {
            match rt.session.blueprint(&screen_id.to_string()) {
                Ok(bp) => json!(bp).to_string().as_str().into(),
                Err(e) => json!({"error":e.to_string()}).to_string().as_str().into(),
            }
        })
    }
    #[func]
    fn observe_json(&self) -> GString {
        self.runtime.as_ref().map_or_else(GString::new, |rt| {
            json!(rt.session.observe()).to_string().as_str().into()
        })
    }
    #[func]
    fn dispatch_json(&mut self, action_json: GString) -> GString {
        let Some(rt) = &mut self.runtime else {
            return GString::new();
        };
        match serde_json::from_str(&action_json.to_string()) {
            Ok(a) => rt.dispatch(a),
            Err(e) => {
                let diag = json!({"accepted": false, "reason": e.to_string()});
                json!({"view": rt.session.observe(), "diag": diag})
                    .to_string()
                    .as_str()
                    .into()
            }
        }
    }
    #[func]
    fn tick(&mut self, n: i64) -> GString {
        self.runtime.as_mut().map_or_else(GString::new, |rt| {
            rt.dispatch(SemanticAction {
                target: "tick".into(),
                value: n.into(),
                ..Default::default()
            })
        })
    }
    #[signal]
    fn policy_changed(snapshot: GString);

    #[func(gd_self)]
    fn set_streamer(mut this: Gd<Self>, on: bool) -> GString {
        let snapshot = {
            let mut bridge = this.bind_mut();
            let Some(rt) = &mut bridge.runtime else {
                return GString::new();
            };
            if rt.session.policy().active == on {
                return bridge.observe_json();
            }
            let view = rt.session.set_streamer(on);
            rt.clear_caches();
            rt.audio.retain(|cmd| cmd.allowed(rt.session.policy()));
            GString::from(json!(view).to_string().as_str())
        };
        // Release the mutable borrow before listeners reload media.
        this.emit_signal("policy_changed", &[snapshot.to_variant()]);
        snapshot
    }
    #[func]
    fn audio_settings_json(&self) -> GString {
        self.runtime.as_ref().map_or_else(GString::new, |rt| {
            let settings = rt.session.settings();
            json!({"volumes": settings.volumes, "muted": settings.muted})
                .to_string()
                .as_str()
                .into()
        })
    }
    #[func]
    fn drain_audio_json(&mut self) -> GString {
        self.runtime.as_mut().map_or_else(
            || "[]".into(),
            |rt| {
                json!(std::mem::take(&mut rt.audio))
                    .to_string()
                    .as_str()
                    .into()
            },
        )
    }
    #[func]
    fn load_sprite(&mut self, archive: GString, entry: GString) -> VarDictionary {
        self.sprite(archive, entry, true)
    }
    #[func]
    fn load_transient_sprite(&mut self, archive: GString, entry: GString) -> VarDictionary {
        self.sprite(archive, entry, false)
    }
    fn sprite(&mut self, archive: GString, entry: GString, cache: bool) -> VarDictionary {
        let Some(rt) = &mut self.runtime else {
            return VarDictionary::new();
        };
        let start = Instant::now();
        let policy = rt.session.policy();
        let key = (
            policy.policy_gen,
            MediaId {
                archive: archive.to_string(),
                entry: entry.to_string(),
            },
        );
        if let Some(data) = rt.cache.get(&key) {
            rt.profiler.sprite("load_sprite", start, true);
            return data.duplicate_shallow();
        }
        let source = policy.resolve(&key.1.archive, &key.1.entry, rt.hd.as_ref());
        let output = match media::decode(&rt.read, &key.1, source)
            .and_then(|sprite| media::upload(sprite, key.0))
        {
            Ok(data) => {
                if cache {
                    rt.cache.insert(key, data.duplicate_shallow());
                }
                data
            }
            Err(e) => {
                godot_error!("sprite load failed: {e}");
                VarDictionary::new()
            }
        };
        rt.profiler.sprite("load_sprite", start, false);
        output
    }
    #[func]
    fn poll_thumbnail(&mut self, archive: GString, entry: GString) -> VarDictionary {
        let Some(rt) = &mut self.runtime else {
            return VarDictionary::new();
        };
        let start = Instant::now();
        let policy = rt.session.policy();
        let id = MediaId {
            archive: archive.to_string(),
            entry: entry.to_string(),
        };
        let key = (policy.policy_gen, id.clone());
        if let Some(hit) = rt.cache.get(&key) {
            rt.profiler.sprite("poll_thumbnail", start, true);
            return hit.duplicate_shallow();
        }
        let result = rt.thumbnails.poll(id.clone(), || {
            policy.resolve(&id.archive, &id.entry, rt.hd.as_ref())
        });
        let output =
            match result.and_then(|s| s.map(|sprite| media::upload(sprite, key.0)).transpose()) {
                Ok(None) => VarDictionary::new(),
                Ok(Some(data)) => {
                    rt.cache.insert(key, data.duplicate_shallow());
                    data
                }
                Err(err) => {
                    godot_error!("thumbnail load failed: {err}");
                    vdict! {"error"=>true}
                }
            };
        rt.profiler.sprite("poll_thumbnail", start, false);
        output
    }
    #[func]
    fn audio_allowed(&self, source: GString, cue: GString) -> bool {
        self.runtime.as_ref().is_some_and(|rt| {
            rt.session
                .policy()
                .resolve_audio(&source.to_string(), &cue.to_string())
                == AudioPolicy::Allow
        })
    }
    #[func]
    fn load_audio(&mut self, source: GString, cue: GString) -> Variant {
        if !self.audio_allowed(source.clone(), cue.clone()) {
            return Variant::nil();
        }
        let Some(rt) = &mut self.runtime else {
            return Variant::nil();
        };
        let start = Instant::now();
        let source = source.to_string();
        let cue = cue.to_string();
        let name = match source.as_str() {
            "voice" => {
                let Some(name) = rt.session.voice(&cue) else {
                    return Variant::nil();
                };
                name
            }
            "bgm" => {
                let Some(name) = rt.session.bgm(&cue) else {
                    return Variant::nil();
                };
                name
            }
            _ => cue,
        };
        if rt.session.policy().resolve_audio(&source, &name) == AudioPolicy::Suppress {
            return Variant::nil();
        }
        let key = (rt.session.policy().policy_gen, source, name);
        if let Some(stream) = rt.audio_cache.get(&key) {
            rt.profiler.audio(start, true);
            return stream.clone();
        }
        let output = match (rt.read.full)(&key.1, &key.2)
            .map_err(Into::into)
            .and_then(media::audio)
        {
            Ok(stream) => {
                rt.audio_cache.insert(key, stream.clone());
                stream
            }
            Err(e) => {
                godot_error!("audio load failed: {e}");
                Variant::nil()
            }
        };
        rt.profiler.audio(start, false);
        output
    }
    #[func]
    fn spans_json(&self, raw: GString) -> GString {
        let spans: Vec<_> = text::spans(&raw.to_string())
            .into_iter()
            .map(|s| {
                json!({
                    "text": s.text, "size": s.style.size, "weight": s.style.weight,
                    "underline": s.style.underline, "color": s.style.color, "edge": s.style.edge
                })
            })
            .collect();
        json!(spans).to_string().as_str().into()
    }
}
