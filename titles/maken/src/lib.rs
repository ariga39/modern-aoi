#![forbid(unsafe_code)]
mod corpus;
mod host;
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
    program: Program,
    pub tables: BTreeMap<String, Table>,
}

impl Data {
    pub fn load(m: &Mount) -> io::Result<Self> {
        let tables = tables::load(m)?;
        let events = tables::event_index(&tables["evntbox.obj"])?;
        let mut program = Program::new();
        for &archive in CONFIG.corpus.scripts {
            let before = program.len();
            for (a, n) in m
                .entries()
                .filter(|(a, n)| *a == archive && n.ends_with(CONFIG.corpus.script_suffix))
            {
                let bytes = m.read(a, n)?;
                let mut scripts = Vec::new();
                for entry in aoimy01::directory(&bytes)? {
                    let mut code = entry.instructions_with(host::opcode)?;
                    // Link named calls to directory indices without changing instruction boundaries.
                    for op in &mut code {
                        if op.opcode == Opcode::Evnt
                            && op.operands[0].indirect.is_empty()
                            && matches!(op.operands[0].value, Value::Integer(-1))
                            && let Value::Text(name) = &op.operands[1].value
                        {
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
        Ok(Self { program, tables })
    }
}

const SEEN: &str = "prologue_seen";
const FRAME_TICKS: u32 = 5;
const LOGO_TICKS: u32 = 24 * FRAME_TICKS;

impl TitleAdapter for Data {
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
    fn voice(&self, _: &str) -> Option<String> {
        None
    }
    fn classify(&self, policy: &mut StreamerPolicy) {
        policy.hide_notes = true;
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
                state.as_str(),
                Some("Prologue" | "Title" | "Start" | "Quit")
            )
        {
            Ok(())
        } else {
            Err("invalid boot state".into())
        }
    }
    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        screens::blueprint(id)
    }
    fn project(
        &self,
        p: &Progress,
        _: &Profile,
        policy: &StreamerPolicy,
        _: &Translations,
    ) -> TitleProjection {
        let mut view = TitleProjection::default();
        let screen = p.title_state.as_str().unwrap_or("Logo");
        let actions: &[&str] = match screen {
            "Logo" => {
                view.values
                    .insert("logo_frame".into(), json!(p.elapsed / FRAME_TICKS));
                view.values.insert("wait_active".into(), true.into());
                &["logo:skip", "tick"]
            }
            "Start" => {
                view.values.insert(
                    "message".into(),
                    "New game preview ends here. Confirm to return to the title.".into(),
                );
                &["advance"]
            }
            "Prologue" => {
                if policy.active {
                    view.values.insert("message".into(), "[Hidden]".into());
                } else if !p.vm.stage.bg.is_empty() {
                    view.tracks
                        .insert("background".into(), screens::media("ev", &p.vm.stage.bg));
                }
                &["advance"]
            }
            "Title" => &["title:prologue", "title:start", "title:quit"],
            "Quit" => {
                view.feedback = "quit".into();
                &[]
            }
            _ => &[],
        };
        view.screen_id = if screen == "Quit" { "Title" } else { screen }.into();
        view.available_actions
            .extend(actions.iter().map(|a| a.to_string()));
        view
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        _: &StreamerPolicy,
        action: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        let mut audio = vec![];
        let next = match action.target.as_str() {
            "logo:skip" | "tick" => {
                if action.target == "tick" {
                    let ticks: u32 = serde_json::from_value(action.value.clone())?;
                    p.elapsed = p.elapsed.saturating_add(ticks);
                    if p.elapsed < LOGO_TICKS {
                        return Ok(Some(audio));
                    }
                }
                audio.push(AudioCmd {
                    channel: "stop-se".into(),
                    source: None,
                    cue: String::new(),
                });
                if profile.global.unlocked.contains(SEEN) {
                    "Title"
                } else {
                    "Prologue"
                }
            }
            "title:prologue" => "Prologue",
            "title:start" => "Start",
            "title:quit" => "Quit",
            "advance" => {
                if p.title_state == "Prologue" {
                    profile.global.unlocked.insert(SEEN.into());
                    profile.flush()?;
                }
                "Title"
            }
            _ => return Ok(None),
        };
        p.elapsed = 0;
        p.title_state = json!(next);
        p.route = next.into();
        p.vm = Vm::default();
        p.boundary = Boundary::End;
        p.checkpoint = None;
        if matches!(next, "Prologue" | "Start") {
            self.begin(&mut p.vm, next)?;
            // Preview only the first VM boundary. Script audio and gameplay resume are outside boot.
            p.boundary = p.vm.run(&self.program, self, &mut Vec::new())?;
        }
        Ok(Some(audio))
    }
}
