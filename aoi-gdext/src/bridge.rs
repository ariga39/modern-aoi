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
    profile::Profile,
    session::{AudioCmd, GameSession, SemanticAction},
    streamer::{AudioPolicy, StreamerPolicy},
    text::{self, Translations},
};
use godot::prelude::*;
use serde_json::json;
use std::{collections::HashMap, fs, path::Path, time::Instant};

struct Runtime {
    game_root: std::path::PathBuf,
    movie: Option<MovieSession>,
    thumbnails: crate::thumbnails::Queue,
    session: GameSession,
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
        let translations = if tsv.is_empty() {
            Translations::default()
        } else {
            Translations::parse(&fs::read_to_string(tsv)?)?
        };
        profiler.stats.translations_ms = profiler.boot("translations", start);
        let start = Instant::now();
        let hd = if hd.is_empty() {
            None
        } else {
            Some(Overrides::open(Path::new(hd))?)
        };
        profiler.stats.hd_scan_ms = profiler.boot("hd_scan", start);
        let start = Instant::now();
        let policy = StreamerPolicy {
            root: game.into(),
            active: on,
            ..Default::default()
        };
        let mut session = GameSession::new(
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
            hd,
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
                rt.cache.insert(key, data.duplicate_shallow());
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
