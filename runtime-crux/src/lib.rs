//! Godot's Rust shell exposes commands and immutable presentation data.
//! A caller cannot obtain a mutable engine or publish a proposed transition.
//!
//! ```compile_fail,E0609
//! fn bypass(s: &mut aoi_runtime_crux::Session) { let _ = &mut s.engine; }
//! ```
//! ```compile_fail,E0616
//! fn forge(s: &mut aoi_runtime_crux::Session) { let _ = &mut s.core; }
//! ```
//! ```compile_fail,E0594
//! fn mutate(s: &mut aoi_runtime_crux::Session) { s.settings().streamer = true; }
//! ```
#![forbid(unsafe_code)]
mod app;
#[cfg(test)]
mod contract;
#[cfg(test)]
#[path = "../../aoi-core/tests/support/orbit.rs"]
mod orbit;
#[cfg(test)]
mod tests;
use aoi_core::{
    adapter::{ImportOptions, ImportReport, Result, TitleAdapter},
    blueprint::ScreenBlueprint,
    profile::{Profile, Progress, Settings},
    script_rt,
    session::{
        AudioCmd, DiagSnapshot, SemanticAction, SemanticSnapshot, StepResult, TitleProjection,
    },
    streamer::StreamerPolicy,
    text::Translations,
};
use app::{Effect, Event, Flow, Model, Movie, Output, Playback, Response, View};
use crux_core::{Core, Request};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
};

/// Inspect a fresh projection without touching a player's profile.
pub fn preview(adapter: Box<dyn TitleAdapter>) -> Result<(ScreenBlueprint, TitleProjection)> {
    let dir = tempfile::tempdir()?;
    let session = Session::new(
        adapter,
        Profile::open(dir.path())?,
        Default::default(),
        Default::default(),
    )?;
    let view = session.observe().projection;
    Ok((session.blueprint(&view.screen_id)?, view))
}

pub struct Session {
    title: Rc<dyn TitleAdapter>,
    core: Core<Flow>,
    view: Rc<View>,
    initial_audio: Vec<AudioCmd>,
    movie: Option<Request<Movie>>,
}
impl Session {
    pub fn new(
        adapter: Box<dyn TitleAdapter>,
        mut storage: Profile,
        mut policy: StreamerPolicy,
        translations: Translations,
    ) -> Result<Self> {
        adapter.classify(&mut policy);
        storage.settings.streamer = policy.active;
        let mut progress = Progress::default();
        if adapter.autoload_slot0()
            && let Some(save) = storage.load(0)?
        {
            progress = save.progress;
            script_rt::preserve_media_watermark(&mut progress, 0)?;
        }
        Self::start(adapter, storage, progress, policy, translations)
    }
    fn start(
        adapter: Box<dyn TitleAdapter>,
        storage: Profile,
        progress: Progress,
        policy: StreamerPolicy,
        translations: Translations,
    ) -> Result<Self> {
        let title: Rc<dyn TitleAdapter> = adapter.into();
        let model = Model::new(title.clone(), storage, progress, policy, translations)?;
        let core = Core::new_with(Flow, model);
        let mut session = Self {
            title,
            view: core.view(),
            core,
            movie: None,
            initial_audio: vec![],
        };
        session.initial_audio = session.event(Event::Start)?.audio;
        Ok(session)
    }
    pub fn observe(&self) -> SemanticSnapshot {
        self.view.snapshot.clone()
    }
    pub fn movie_request_id(&self) -> Option<u64> {
        self.movie.as_ref().map(|r| r.operation.0)
    }
    pub fn settings(&self) -> &Settings {
        &self.view.settings
    }
    pub fn policy(&self) -> &StreamerPolicy {
        &self.view.policy
    }
    pub fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        self.title.blueprint(id)
    }
    pub fn voice(&self, cue: &str) -> Option<String> {
        self.title.voice(cue)
    }
    pub fn bgm(&self, cue: &str) -> Option<String> {
        self.title.bgm(cue)
    }
    pub fn legacy_save_dir(&self) -> Option<PathBuf> {
        self.title.detect_legacy_save_dir(&self.policy().root)
    }
    pub fn take_initial_audio(&mut self) -> Vec<AudioCmd> {
        std::mem::take(&mut self.initial_audio)
    }
    fn visual(&mut self, event: Event) -> SemanticSnapshot {
        self.event(event).expect("valid visual change");
        self.initial_audio
            .retain(|cmd| cmd.allowed(&self.view.policy));
        self.observe()
    }
    pub fn set_translations(&mut self, t: Translations) -> SemanticSnapshot {
        self.visual(Event::Translations(t))
    }
    pub fn set_streamer(&mut self, on: bool) -> SemanticSnapshot {
        self.visual(Event::Streamer(on))
    }
    pub fn bump_visual_gen(&mut self) -> SemanticSnapshot {
        self.visual(Event::Invalidate)
    }
    pub fn import_legacy_saves(
        &mut self,
        source: &Path,
        options: &ImportOptions,
    ) -> Result<(ImportReport, SemanticSnapshot)> {
        let output = self.event(Event::Import(source.to_owned(), options.clone()))?;
        Ok((
            output.report.ok_or("missing import report")?,
            self.observe(),
        ))
    }
    fn event(&mut self, event: Event) -> Response<Output> {
        self.run(self.core.process_event(event))
    }
    pub fn dispatch(&mut self, a: SemanticAction) -> StepResult {
        let result = if matches!(a.target.as_str(), "movie:complete" | "movie:skip")
            && self.movie.is_some()
        {
            let mut request = self.movie.take().unwrap();
            let reply = if a.target == "movie:complete" {
                Playback::Complete(a)
            } else {
                Playback::Skip(a)
            };
            self.run(
                self.core
                    .resolve(&mut request, reply)
                    .expect("owned movie request"),
            )
        } else {
            self.event(Event::Input(a))
        };
        let (accepted, reason, audio) = match result {
            Ok(out) => (true, String::new(), out.audio),
            Err(reason) => (false, reason, vec![]),
        };
        StepResult {
            view: self.observe(),
            diag: DiagSnapshot { accepted, reason },
            audio,
        }
    }
    fn run(&mut self, effects: Vec<Effect>) -> Response<Output> {
        let mut requests = VecDeque::from(effects);
        let mut outcome = None;
        while let Some(effect) = requests.pop_front() {
            match effect {
                Effect::Persist(r) => {
                    let (op, mut handle) = r.split();
                    let reply = op.execute();
                    requests.extend(
                        self.core
                            .resolve(&mut handle, reply)
                            .expect("owned persistence request"),
                    );
                }
                Effect::Movie(request) => {
                    self.cancel_movie();
                    self.movie = Some(request);
                }
                Effect::Present(r) => outcome = Some(r.operation.0),
            }
        }
        self.view = self.core.view();
        if self.view.playing.is_none() {
            self.cancel_movie()
        }
        outcome.expect("one presentation per event")
    }
    fn cancel_movie(&mut self) {
        if let Some(mut r) = self.movie.take() {
            let remaining = self
                .core
                .resolve(&mut r, Playback::Cancel)
                .expect("owned movie request");
            debug_assert!(remaining.is_empty());
        }
    }
}
