use crate::adapter::Result;
use aoi_assets::spact::Script;

/// The title maps emitted instructions to media. WAIT consumes logical ticks.
pub struct Timeline<'a> {
    lines: &'a [String],
    pc: usize,
    wait: u32,
}
pub struct Tick(pub u32);
impl<'a> Timeline<'a> {
    pub fn new(script: &'a Script, track: u32) -> Result<Self> {
        Ok(Self {
            lines: script.tracks.get(&track).ok_or("missing track")?,
            pc: 0,
            wait: 0,
        })
    }
    pub fn step(&mut self, Tick(mut n): Tick) -> Result<Vec<&'a str>> {
        let mut out = Vec::new();
        while n > 0 && self.pc < self.lines.len() {
            if self.wait > 0 {
                let elapsed = n.min(self.wait);
                self.wait -= elapsed;
                n -= elapsed;
                if self.wait > 0 || n == 0 {
                    break;
                }
            }
            let line = &self.lines[self.pc];
            if let Some(delay) = line.strip_prefix("WAIT ") {
                self.wait = delay.trim().parse()?
            } else {
                out.push(line.as_str());
            }
            self.pc += 1;
        }
        Ok(out)
    }
}
#[test]
fn freeze() {
    let script = aoi_assets::spact::script(
        b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\nSP 0 A\nWAIT 2\nSP 0 B",
    )
    .unwrap();
    let mut t = Timeline::new(&script, 0).unwrap();
    assert!(t.step(Tick(0)).unwrap().is_empty());
    assert_eq!(t.step(Tick(1)).unwrap(), ["SP 0 A"]);
    assert!(t.step(Tick(1)).unwrap().is_empty());
    assert_eq!(t.step(Tick(1)).unwrap(), ["SP 0 B"]);
}

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackCursor {
    pub pc: usize,
    pub wait: u32,
    pub finished: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiTrackState {
    pub tracks: BTreeMap<u32, TrackCursor>,
}

impl MultiTrackState {
    pub fn is_finished(&self) -> bool {
        !self.tracks.is_empty() && self.tracks.values().all(|c| c.finished && c.wait == 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpActMode {
    Plain,
    Free,
    Play,
    Next,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpActEvent {
    Sprite {
        track: u32,
        mode: SpActMode,
        slot: u32,
        command: String,
    },
    Voice {
        track: u32,
        cue: String,
        flags: String,
    },
    Wave {
        track: u32,
        file: String,
        flags: String,
    },
}

fn word(line: &str) -> (&str, &str) {
    let (head, tail) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    (head, tail.trim_start())
}

/// New tracks join the current tick after its existing tracks, regardless of ID.
/// A wait includes the tick that issued it. Each track runs at most once per tick.
pub fn step_multi(
    script: &Script,
    state: &mut MultiTrackState,
    Tick(n): Tick,
) -> Result<Vec<SpActEvent>> {
    let mut events = Vec::new();
    for _ in 0..n {
        if state.tracks.is_empty() {
            let id = *script.tracks.keys().next().ok_or("missing track")?;
            state.tracks.insert(id, TrackCursor::default());
        }
        let mut queue: Vec<_> = state
            .tracks
            .iter()
            .filter_map(|(&id, c)| (!c.finished).then_some(id))
            .collect();
        if queue.is_empty() {
            break;
        }
        let mut index = 0;
        while let Some(&track) = queue.get(index) {
            index += 1;
            let lines = script.tracks.get(&track).ok_or("missing track")?;
            let mut cursor = state.tracks[&track].clone();
            while cursor.wait == 0 && cursor.pc < lines.len() {
                let (first, rest) = word(&lines[cursor.pc]);
                cursor.pc += 1;
                let (mode, (op, args)) = match first {
                    "FREE" => (SpActMode::Free, word(rest)),
                    "PLAY" => (SpActMode::Play, word(rest)),
                    "NEXT" => (SpActMode::Next, word(rest)),
                    _ => (SpActMode::Plain, (first, rest)),
                };
                let (arg, tail) = word(args);
                match op {
                    "WAIT" => cursor.wait = arg.parse()?,
                    "TLPLAY" => {
                        let id = arg.parse()?;
                        if script.tracks.contains_key(&id) && !queue.contains(&id) {
                            state.tracks.insert(id, TrackCursor::default());
                            queue.push(id);
                        }
                    }
                    "SP" if !tail.is_empty() => events.push(SpActEvent::Sprite {
                        track,
                        mode,
                        slot: arg.parse()?,
                        command: tail.into(),
                    }),
                    "VOICE" if !arg.is_empty() => events.push(SpActEvent::Voice {
                        track,
                        cue: arg.into(),
                        flags: tail.into(),
                    }),
                    "WAVE" if !arg.is_empty() => events.push(SpActEvent::Wave {
                        track,
                        file: arg.into(),
                        flags: tail.into(),
                    }),
                    _ if mode == SpActMode::Free && rest.parse::<u32>().is_ok() => {
                        events.push(SpActEvent::Sprite {
                            track,
                            mode,
                            slot: rest.parse()?,
                            command: "DEL".into(),
                        })
                    }
                    _ => return Err("invalid animation command".into()),
                }
            }
            cursor.wait = cursor.wait.saturating_sub(1);
            cursor.finished = cursor.pc == lines.len() && cursor.wait == 0;
            state.tracks.insert(track, cursor);
        }
    }
    Ok(events)
}

#[test]
fn tracks_share_ticks_and_resume_without_replaying_cues() {
    use SpActEvent::*;
    let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 4\nTL 0 1 1\nFREE TLPLAY 3\nPLAY WAIT 2\nNEXT SP 2 LOAD end 0\nTL 3 1 1\nPLAY TLPLAY 1\nFREE SP 0 POS 1 2\nWAIT 1\nVOICE 9 1 2\nTL 1 1 1\nFREE TLPLAY 0\nFREE TLPLAY 2\nPLAY SP 1 LOAD x\nNEXT WAIT 1\nWAVE tone.wav\nFREE WAIT 3").unwrap();
    let mut state = MultiTrackState::default();
    assert!(step_multi(&script, &mut state, Tick(0)).unwrap().is_empty());
    let mut all = step_multi(&script, &mut state, Tick(1)).unwrap();
    assert_eq!(
        all,
        [
            Sprite {
                track: 3,
                mode: SpActMode::Free,
                slot: 0,
                command: "POS 1 2".into()
            },
            Sprite {
                track: 1,
                mode: SpActMode::Play,
                slot: 1,
                command: "LOAD x".into()
            }
        ]
    );
    let mut saved = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
    assert_eq!(state, saved);
    let next = step_multi(&script, &mut saved, Tick(2)).unwrap();
    assert_eq!(
        next,
        [
            Wave {
                track: 1,
                file: "tone.wav".into(),
                flags: String::new()
            },
            Voice {
                track: 3,
                cue: "9".into(),
                flags: "1 2".into()
            },
            Sprite {
                track: 0,
                mode: SpActMode::Next,
                slot: 2,
                command: "LOAD end 0".into()
            }
        ]
    );
    all.extend(next);
    assert!(!saved.is_finished());
    assert!(step_multi(&script, &mut saved, Tick(1)).unwrap().is_empty());
    assert!(saved.is_finished());
    let mut batched = MultiTrackState::default();
    assert_eq!(step_multi(&script, &mut batched, Tick(4)).unwrap(), all);
    assert_eq!(saved, batched);
}

#[test]
fn later_tick_can_replay_a_finished_track() {
    let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 4\nTL 2 1 1\nPLAY TLPLAY 3\nWAIT 2\nFREE TLPLAY 3\nTL 3 1 1\nFREE TLPLAY 3\nVOICE beep").unwrap();
    let mut state = MultiTrackState::default();
    let events = step_multi(&script, &mut state, Tick(3)).unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], events[1]);
    assert!(state.is_finished());
}
