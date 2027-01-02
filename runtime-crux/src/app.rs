//! Only this module holds live progress. Shell effects never receive a mutable model.
use aoi_core::{
    adapter::{ImportOptions, ImportReport, Result as AoiResult, TitleAdapter},
    profile::{Profile, Progress, Settings},
    script_rt::{self, ExecutionScope},
    session::{AudioCmd, Rules, SemanticAction, SemanticSnapshot},
    streamer::StreamerPolicy,
    text::Translations,
};
use crux_core::{App, Command, capability::Operation, macros::effect};
use std::{path::PathBuf, rc::Rc};

pub(super) type Response<T> = std::result::Result<T, String>;
pub(super) struct Persist(Profile);
pub(super) struct Committed {
    profile: Profile,
    merged: bool,
}
impl Persist {
    pub fn execute(self) -> Response<Box<Committed>> {
        let counts = |p: &Profile| (p.global.read.len(), p.global.unlocked.len());
        let before = counts(&self.0);
        let profile = self.0.persist().map_err(|e| e.to_string())?;
        Ok(Box::new(Committed {
            merged: counts(&profile) != before,
            profile,
        }))
    }
}
impl Operation for Persist {
    type Output = Response<Box<Committed>>;
}
pub(super) struct Movie(pub u64);
pub(super) enum Playback {
    Complete(SemanticAction),
    Skip(SemanticAction),
    Cancel,
}
impl Operation for Movie {
    type Output = Playback;
}
pub(super) struct Output {
    pub audio: Vec<AudioCmd>,
    pub report: Option<ImportReport>,
}
pub(super) struct Present(pub Response<Output>);
impl Operation for Present {
    type Output = ();
}
#[effect]
pub(super) enum Effect {
    Persist(Persist),
    Movie(Movie),
    Present(Present),
}

// Only the continuations below can construct completion events. A shell can
// resolve an outstanding request but cannot issue a completion as user input.
pub(super) struct Saved(Response<Box<Committed>>);
pub(super) struct Played(u64, Playback);

pub(super) enum Event {
    Start,
    Input(SemanticAction),
    Streamer(bool),
    Translations(Translations),
    Invalidate,
    Import(PathBuf, ImportOptions),
    Saved(Saved),
    Playback(Played),
}

type Cmd = Command<Effect, Event>;
pub(super) struct Flow;
pub(super) struct View {
    pub snapshot: SemanticSnapshot,
    pub settings: Settings,
    pub policy: Rc<StreamerPolicy>,
    pub playing: Option<u64>,
}
struct Candidate {
    progress: Progress,
    view: Rc<View>,
    output: Output,
}
pub(super) struct Model {
    title: Rc<dyn TitleAdapter>,
    progress: Progress,
    profile: Profile,
    translations: Translations,
    view: Rc<View>,
    pending: Option<Candidate>,
    requested: Option<u64>,
}
fn present(out: Response<Output>) -> Cmd {
    Command::notify_shell(Present(out)).into()
}
fn empty() -> Output {
    Output {
        audio: Vec::new(),
        report: None,
    }
}
fn project(
    title: &dyn TitleAdapter,
    p: &Progress,
    profile: &Profile,
    policy: Rc<StreamerPolicy>,
    translations: &Translations,
    rev: u64,
) -> AoiResult<Rc<View>> {
    let rules = Rules {
        adapter: title,
        policy: &policy,
        translations,
    };
    let projection = rules.validate_with(p, profile)?;
    let snapshot = rules.present(p, projection, rev);
    let playing = matches!(p.boundary, aoi_core::vm::runtime::Boundary::Movie(_))
        .then_some(p.media_request_id);
    Ok(Rc::new(View {
        snapshot,
        settings: profile.settings.clone(),
        policy,
        playing,
    }))
}
impl Model {
    pub fn new(
        title: Rc<dyn TitleAdapter>,
        profile: Profile,
        mut progress: Progress,
        policy: StreamerPolicy,
        translations: Translations,
    ) -> AoiResult<Self> {
        title.prepare_progress(&mut progress)?;
        let view = project(
            title.as_ref(),
            &progress,
            &profile,
            Rc::new(policy),
            &translations,
            1,
        )?;
        Ok(Self {
            title,
            progress,
            profile,
            translations,
            view,
            pending: None,
            requested: None,
        })
    }
    fn rules(&self) -> Rules<'_> {
        Rules {
            adapter: self.title.as_ref(),
            policy: &self.view.policy,
            translations: &self.translations,
        }
    }
    fn publish(&mut self, c: Candidate, profile: Profile) -> Cmd {
        self.progress = c.progress;
        self.profile = profile;
        self.view = c.view;
        self.output(c.output)
    }
    fn output(&mut self, mut out: Output) -> Cmd {
        out.audio.retain(|cmd| cmd.allowed(&self.view.policy));
        self.with_movie(present(Ok(out)))
    }
    fn with_movie(&mut self, cmd: Cmd) -> Cmd {
        let old = self.requested;
        self.requested = self.view.playing;
        if self.view.playing != old
            && let Some(id) = self.view.playing
        {
            return cmd.and(
                Command::request_from_shell(Movie(id))
                    .then_send(move |reply| Event::Playback(Played(id, reply))),
            );
        }
        cmd
    }
    fn stage(&mut self, mut progress: Progress, profile: Profile, out: Output) -> AoiResult<Cmd> {
        let mut policy = self.view.policy.clone();
        self.title.prepare_progress(&mut progress)?;
        if out.report.is_some() {
            profile.refresh_slot_summaries();
            Rc::make_mut(&mut policy).policy_gen += 1;
        }
        let view = project(
            self.title.as_ref(),
            &progress,
            &profile,
            policy,
            &self.translations,
            self.view.snapshot.screen_rev + 1,
        )?;
        let next = Candidate {
            progress,
            view,
            output: out,
        };
        if !profile.has_pending_writes() {
            return Ok(self.publish(next, profile.finish_read_only()));
        }
        self.pending = Some(next);
        Ok(Command::request_from_shell(Persist(profile))
            .then_send(|reply| Event::Saved(Saved(reply))))
    }
    fn advance(
        &self,
        mut p: Progress,
        staged: &mut Profile,
        a: &SemanticAction,
    ) -> AoiResult<(Progress, Vec<AudioCmd>)> {
        let watermark = p.media_request_id;
        let audio = if let Some(handled) =
            self.title
                .apply_action(&mut p, staged, &self.view.policy, a)?
        {
            handled
        } else {
            let ready = match a.target.as_str() {
                "begin" => {
                    p.route = a.value.as_str().ok_or("missing route")?.into();
                    self.title.begin(&mut p.vm, &p.route)?;
                    true
                }
                "restore" => {
                    p = staged.load(0)?.ok_or("empty slot")?.progress;
                    script_rt::preserve_media_watermark(&mut p, watermark)?;
                    false
                }
                "save" => {
                    staged.save(0, a.value.as_str().unwrap_or_default().into(), &p)?;
                    staged.flush()?;
                    false
                }
                "tick" => script_rt::tick_boundary(
                    &mut p,
                    staged,
                    aoi_core::adapter::serde_json::from_value(a.value.clone())?,
                    false,
                    false,
                ),
                _ if script_rt::complete_generic(&mut p, a)? => true,
                _ => return Err("unsupported action".into()),
            };
            if ready {
                script_rt::run_once(
                    self.title.program(),
                    self.title.as_ref(),
                    &mut p,
                    staged,
                    ExecutionScope::Main,
                )?
            } else {
                Vec::new()
            }
        };
        // Also guard progress replacements performed by adapters.
        if p.media_request_id < watermark {
            script_rt::preserve_media_watermark(&mut p, watermark)?;
        }
        Ok((p, audio))
    }
    fn input(&mut self, a: SemanticAction) -> AoiResult<Cmd> {
        let v = &self.view.snapshot;
        if a.expected_rev.is_some_and(|r| r != v.screen_rev)
            || a.policy_gen.is_some_and(|g| g != v.policy_gen)
        {
            return Err("stale event".into());
        }
        self.rules().check(&self.progress, &v.projection, &a)?;
        if a.target == "tick" && a.value.as_u64() == Some(0) {
            return Ok(present(Ok(empty())));
        }
        let mut staged = self.profile.staged();
        let (p, audio) = self.advance(self.progress.clone(), &mut staged, &a)?;
        self.stage(
            p,
            staged,
            Output {
                audio,
                report: None,
            },
        )
    }
    fn visual(&mut self, on: Option<bool>, translations: Option<Translations>) -> AoiResult<Cmd> {
        let mut policy = self.view.policy.clone();
        let mut rev = self.view.snapshot.screen_rev;
        let mut profile = self.profile.staged();
        if let Some(on) = on {
            if !Rc::make_mut(&mut policy).toggle(on) {
                return Ok(present(Ok(empty())));
            }
            profile.settings.streamer = on;
            rev += 1;
        } else {
            profile.refresh_slot_summaries();
            Rc::make_mut(&mut policy).policy_gen += 1;
        }

        self.view = project(
            self.title.as_ref(),
            &self.progress,
            &profile,
            policy,
            translations.as_ref().unwrap_or(&self.translations),
            rev,
        )?;
        self.profile = profile.finish_read_only();
        if let Some(t) = translations {
            self.translations = t;
        }
        Ok(self.output(empty()))
    }
    fn transition(&mut self, event: Event) -> AoiResult<Cmd> {
        if self.pending.is_some() && !matches!(event, Event::Saved(_)) {
            return Err("write pending".into());
        }
        match event {
            Event::Start => {
                let audio =
                    self.title
                        .initial_audio(&self.progress, &self.profile, &self.view.policy);
                Ok(self.output(Output {
                    audio,
                    report: None,
                }))
            }
            Event::Input(a) if matches!(a.target.as_str(), "movie:complete" | "movie:skip") => {
                Err("stale movie request".into())
            }
            Event::Input(a) => self.input(a),
            Event::Playback(Played(_, Playback::Cancel)) => Ok(Command::done()),
            Event::Playback(Played(id, reply)) => {
                if self.view.playing != Some(id) {
                    return Err("stale movie request".into());
                }
                self.requested = None;
                let a = match reply {
                    Playback::Complete(a) if a.target == "movie:complete" => a,
                    Playback::Skip(a) if a.target == "movie:skip" => a,
                    _ => return Err("invalid movie reply".into()),
                };
                if a.value.as_u64() != Some(id) {
                    return Err("stale movie request".into());
                }
                self.input(a)
            }
            Event::Saved(Saved(result)) => {
                let mut next = self.pending.take().ok_or("unexpected save response")?;
                let Committed { profile, merged } = *result?;
                if merged {
                    // The union on disk may change the title's read and unlock indicators.
                    let view = Rc::get_mut(&mut next.view).expect("unpublished candidate");
                    let rules = Rules {
                        adapter: self.title.as_ref(),
                        policy: &view.policy,
                        translations: &self.translations,
                    };
                    let projection = rules.validate_with(&next.progress, &profile)?;
                    view.snapshot =
                        rules.present(&next.progress, projection, view.snapshot.screen_rev);
                }
                Ok(self.publish(next, profile))
            }
            Event::Streamer(on) => self.visual(Some(on), None),
            Event::Translations(t) => self.visual(None, Some(t)),
            Event::Invalidate => self.visual(None, None),
            Event::Import(source, options) => {
                let (progress, profile, report) =
                    self.rules()
                        .import(&self.progress, &self.profile, &source, &options)?;
                self.stage(
                    progress,
                    profile,
                    Output {
                        audio: vec![],
                        report: Some(report),
                    },
                )
            }
        }
    }
}

impl App for Flow {
    type Model = Model;
    type Event = Event;
    type Effect = Effect;
    type ViewModel = Rc<View>;
    fn view(&self, m: &Model) -> Rc<View> {
        m.view.clone()
    }
    fn update(&self, event: Event, m: &mut Model) -> Cmd {
        m.transition(event)
            .unwrap_or_else(|e| m.with_movie(present(Err(e.to_string()))))
    }
}
