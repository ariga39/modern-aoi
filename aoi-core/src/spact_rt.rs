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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackCursor {
    pub pc: usize,
    pub wait: u32,
    pub finished: bool,
    #[serde(default)]
    active: Vec<Tween>,
    #[serde(default)]
    join: bool,
    #[serde(default)]
    children: Vec<u32>,
    #[serde(default)]
    group_wait: u32,
    #[serde(default)]
    free_wait: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MultiTrackState {
    pub tracks: BTreeMap<u32, TrackCursor>,
    #[serde(default)]
    pub sprites: BTreeMap<u32, BTreeMap<u32, MotionSprite>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid {
    pub cols: u32,
    pub rows: u32,
    pub count: u32,
}
impl Grid {
    fn validated(self) -> Result<Self> {
        if self.count == 0 || self.count > self.cols.saturating_mul(self.rows) {
            return Err("invalid sprite grid".into());
        }
        Ok(self)
    }
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            cols: 1,
            rows: 1,
            count: 1,
        }
    }
}

const CELL_TICKS: u32 = 4;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pose {
    pub action: Option<i32>,
    pub direction: Option<[bool; 2]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MotionSprite {
    pub position: [i32; 3],
    pub image: String,
    pub zoom: [f32; 2],
    pub color: [i32; 4],
    pub alpha: i32,
    pub frame: u32,
    pub grid: Grid,
    pub positioned: bool,
    pub pose: Pose,
    looping: bool,
    age: u32,
}
impl MotionSprite {
    fn advance_loop(&mut self, n: u32) {
        if self.looping && !self.image.is_empty() {
            self.age = self.age.wrapping_add(n);
            self.frame = (self.age / CELL_TICKS) % self.grid.count.max(1);
        }
    }
}

impl Default for MotionSprite {
    fn default() -> Self {
        Self {
            position: [0; 3],
            image: String::new(),
            zoom: [1.; 2],
            color: [255, 255, 255, 0],
            alpha: 255,
            frame: 0,
            grid: Grid::default(),
            positioned: false,
            pose: Pose::default(),
            looping: false,
            age: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Change {
    Move {
        from: [i32; 3],
        to: [i32; 3],
        fade: [u32; 2],
        arc: [i32; 3],
        curve: i32,
        movement: [i32; 3],
    },
    Alpha(i32, i32),
    Color([i32; 4], [i32; 4]),
    Zoom([f32; 2], [f32; 2]),
    Frames {
        hide: bool,
    },
    Delete,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Tween {
    slot: u32,
    elapsed: u32,
    duration: u32,
    detached: bool,
    change: Change,
}
impl Tween {
    fn apply(
        &self,
        s: &mut MotionSprite,
        grid: &impl Fn(&str, Pose) -> Result<Grid>,
    ) -> Result<()> {
        let previous = s.pose;
        let t = self.elapsed;
        let n = self.duration;
        let lerp = |a: i32, b: i32| {
            if n == 0 {
                b
            } else {
                (i128::from(a) + (i128::from(b) - i128::from(a)) * i128::from(t) / i128::from(n))
                    as i32
            }
        };
        match self.change {
            Change::Move {
                from,
                to,
                fade,
                arc,
                curve,
                movement: [action, direction, style],
            } => {
                if n > 0 && s.looping && !s.image.is_empty() && (t == 0 || t == n) {
                    if t == 0 {
                        if action == 1 || action == 2 {
                            s.pose.action = Some(style)
                        }
                        if direction == 1 || direction == 2 {
                            s.pose.direction = Some([from[0] < to[0], from[1] < to[1]])
                        }
                    } else {
                        if action == 2 {
                            s.pose.action = None
                        }
                        if direction == 2 {
                            s.pose.direction = None
                        }
                    }
                }

                s.positioned = true;
                for i in 0..3 {
                    let offset = if arc[i] == 0 || n == 0 {
                        0
                    } else {
                        let (step, len) = match (curve, n) {
                            // A one-tick jump ends at its peak, like a rising arc.
                            (0, 1) | (1, _) => (n - t, n),
                            (2, _) => (t, n),
                            (0, _) => {
                                // Each half spans floor(n / 2) ticks. Odd jumps peak twice.
                                let half = n / 2;
                                (half - t.min(n - t), half)
                            }
                            _ => (n, n),
                        };
                        let delta = (f64::from(arc[i]) * (f64::from(step) / f64::from(len)).powi(2))
                            .round() as i32;
                        arc[i].saturating_sub(delta)
                    };
                    s.position[i] = lerp(from[i], to[i]).saturating_add(offset);
                }
                if fade != [0, 0] && n > 0 {
                    let alpha = |step: u32, span: u32| {
                        if span == 0 {
                            255
                        } else {
                            (255 * u64::from(step) / u64::from(span.min(n))).min(255) as i32
                        }
                    };
                    s.alpha = alpha(t, fade[0]).min(alpha(n - t, fade[1]));
                }
            }
            Change::Alpha(a, b) => s.alpha = lerp(a, b),
            Change::Color(a, b) => s.color = std::array::from_fn(|i| lerp(a[i], b[i])),
            Change::Zoom(a, b) => {
                s.zoom = if t == n {
                    b
                } else {
                    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t as f32 / n as f32)
                }
            }
            Change::Frames { hide } => {
                let count = s.grid.validated()?.count;
                s.frame = if t == n {
                    count - 1
                } else {
                    (t / CELL_TICKS) % count
                };
                if hide && t == n {
                    s.image.clear();
                }
            }
            Change::Delete => {
                s.alpha = lerp(255, 0);
                if t == n {
                    s.image.clear();
                    s.alpha = 255;
                }
            }
        }
        if previous != s.pose {
            s.grid = grid(&s.image, s.pose)?.validated()?;
            s.age = 0;
            s.frame = 0;
        }
        Ok(())
    }
}

impl TrackCursor {
    fn start(
        &mut self,
        s: &mut MotionSprite,
        slot: u32,
        command: &str,
        mode: SpActMode,
        grid: &impl Fn(&str, Pose) -> Result<Grid>,
    ) -> Result<()> {
        let mut args = command.split_ascii_whitespace();
        let op = args.next().ok_or("missing sprite operation")?;
        let mut next = || args.next().ok_or("missing sprite argument");
        let (change, duration) = match op {
            "POS" | "POSSPD" | "JMP" => {
                let to = [
                    next()?.parse()?,
                    next()?.parse()?,
                    args.next().unwrap_or("0").parse()?,
                ];
                let speed = args.next().unwrap_or("0").parse::<u32>()?;
                let duration = if op == "POSSPD" && speed > 0 {
                    let dx = f64::from(s.position[0]) - f64::from(to[0]);
                    let dy = f64::from(s.position[1]) - f64::from(to[1]);
                    (f64::from(dx.hypot(dy) as f32) * 10. / f64::from(speed)) as u32
                } else {
                    speed
                };
                let mut param = || args.next().unwrap_or("0").parse::<i32>();
                let movement = [param()?, param()?, param()?];
                let fade = [param()?.try_into()?, param()?.try_into()?];
                let arc = [param()?, param()?, param()?];
                (
                    Change::Move {
                        from: s.position,
                        to,
                        fade,
                        arc,
                        curve: param()?,
                        movement,
                    },
                    duration,
                )
            }
            "ALPHA" => (Change::Alpha(s.alpha, next()?.parse()?), next()?.parse()?),
            "ZOOM" => {
                let zoom = [next()?.parse::<f32>()?, next()?.parse::<f32>()?];
                if !zoom.iter().all(|v| v.is_finite()) {
                    return Err("invalid sprite zoom".into());
                }
                (Change::Zoom(s.zoom, zoom), next()?.parse()?)
            }
            "COLOR" => (
                Change::Color(
                    s.color,
                    [
                        next()?.parse()?,
                        next()?.parse()?,
                        next()?.parse()?,
                        next()?.parse()?,
                    ],
                ),
                next()?.parse()?,
            ),
            "DEL" => (Change::Delete, args.next().unwrap_or("0").parse()?),
            _ => {
                let image = match op {
                    "LOAD" | "SPANI" => next()?,
                    _ if args.clone().next().is_none() => op,
                    _ => return Err("invalid sprite operation".into()),
                };
                let sheet = grid(image, Pose::default())?.validated()?;
                self.active.retain(|a| {
                    a.slot != slot || !matches!(a.change, Change::Frames { .. } | Change::Delete)
                });
                s.image = image.into();
                s.grid = sheet;
                s.frame = 0;
                s.pose = Pose::default();
                s.age = 0;
                s.looping = true;
                if op == "SPANI" {
                    let cycles = args.next().unwrap_or("1").parse::<u32>()?;
                    let hide = args.next().unwrap_or("0").parse::<u32>()? != 0;
                    if cycles == 0 {
                        return Ok(());
                    }
                    s.looping = false;
                    (
                        Change::Frames { hide },
                        sheet
                            .count
                            .checked_mul(CELL_TICKS)
                            .and_then(|n| n.checked_mul(cycles))
                            .ok_or("animation too long")?,
                    )
                } else {
                    let duration = args.next().unwrap_or("0").parse()?;
                    if duration == 0 {
                        return Ok(());
                    }
                    (Change::Alpha(0, 255), duration)
                }
            }
        };
        let tween = Tween {
            slot,
            elapsed: 0,
            duration,
            detached: mode == SpActMode::Free,
            change,
        };
        tween.apply(s, grid)?;
        if duration > 0 {
            self.active.push(tween);
            self.join = matches!(mode, SpActMode::Plain | SpActMode::Play);
        }
        Ok(())
    }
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
    // Preserve the event API's serial WAIT and fire-and-forget TLPLAY contract.
    execute(
        script,
        state,
        n,
        |_, _| Ok(Grid::default()),
        Scheduling::Events,
    )
}

/// NEXT starts a concurrent command. PLAY joins the outstanding group, while
/// FREE commands continue independently until the track drains.
pub fn step_with_grid(
    script: &Script,
    state: &mut MultiTrackState,
    Tick(n): Tick,
    grid: impl Fn(&str, Pose) -> Result<Grid>,
) -> Result<Vec<SpActEvent>> {
    execute(script, state, n, grid, Scheduling::Playback)
}

#[derive(Clone, Copy, PartialEq)]
enum Scheduling {
    Events,
    Playback,
}

fn execute(
    script: &Script,
    state: &mut MultiTrackState,
    n: u32,
    grid: impl Fn(&str, Pose) -> Result<Grid>,
    scheduling: Scheduling,
) -> Result<Vec<SpActEvent>> {
    let mut events = Vec::new();
    for tick in 0..n {
        if state.tracks.is_empty() {
            let id = *script.tracks.keys().next().ok_or("missing track")?;
            state.tracks.insert(id, TrackCursor::default());
        }
        let mut queue: Vec<_> = state
            .tracks
            .iter()
            .filter_map(|(&id, c)| (!c.finished).then_some(id))
            .collect();
        // LOAD and unbounded SPANI cycles outlive the command task.
        let elapsed = if queue.is_empty() { n - tick } else { 1 };
        for sprite in state
            .sprites
            .values_mut()
            .flat_map(|slots| slots.values_mut())
        {
            sprite.advance_loop(elapsed);
        }
        if queue.is_empty() {
            break;
        }
        let mut index = 0;
        while let Some(&track) = queue.get(index) {
            index += 1;
            let lines = script.tracks.get(&track).ok_or("missing track")?;
            let mut cursor = state.tracks.remove(&track).ok_or("missing track cursor")?;
            let slots = state.sprites.entry(track).or_default();
            for a in &mut cursor.active {
                if a.elapsed >= a.duration {
                    return Err("invalid animation progress".into());
                }
                a.elapsed += 1;
                a.apply(slots.entry(a.slot).or_default(), &grid)?;
            }
            cursor.active.retain(|a| a.elapsed < a.duration);
            cursor.children.retain(|child| queue.contains(child));
            cursor.join &= cursor.group_wait > 0
                || !cursor.children.is_empty()
                || cursor.active.iter().any(|a| !a.detached);
            while !cursor.join && cursor.wait == 0 && cursor.pc < lines.len() {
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
                    "WAIT" => {
                        let delay = arg.parse()?;
                        match (scheduling, mode) {
                            (Scheduling::Playback, SpActMode::Free) => {
                                cursor.free_wait = cursor.free_wait.max(delay)
                            }
                            (Scheduling::Playback, SpActMode::Next) => {
                                cursor.group_wait = cursor.group_wait.max(delay)
                            }
                            _ => {
                                cursor.wait = delay;
                                cursor.join = delay > 0;
                            }
                        }
                    }
                    "TLPLAY" => {
                        let id = arg.parse()?;
                        if script.tracks.contains_key(&id) && !queue.contains(&id) {
                            state.tracks.insert(id, TrackCursor::default());
                            queue.push(id);
                            if scheduling == Scheduling::Playback && mode != SpActMode::Free {
                                cursor.children.push(id);
                                cursor.join = mode != SpActMode::Next;
                            }
                        }
                    }
                    "SP" if !tail.is_empty() => {
                        let slot = arg.parse()?;
                        cursor.start(slots.entry(slot).or_default(), slot, tail, mode, &grid)?;
                        events.push(SpActEvent::Sprite {
                            track,
                            mode,
                            slot,
                            command: tail.into(),
                        });
                    }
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
                        let slot = rest.parse()?;
                        cursor.active.retain(|a| a.slot != slot);
                        slots.remove(&slot);
                        events.push(SpActEvent::Sprite {
                            track,
                            mode,
                            slot,
                            command: "DEL".into(),
                        })
                    }
                    _ => return Err("invalid animation command".into()),
                }
            }
            cursor.wait = cursor.wait.saturating_sub(1);
            cursor.group_wait = cursor.group_wait.saturating_sub(1);
            cursor.free_wait = cursor.free_wait.saturating_sub(1);
            cursor.finished = cursor.pc == lines.len()
                && cursor.wait == 0
                && cursor.active.is_empty()
                && cursor.children.is_empty()
                && cursor.group_wait == 0
                && cursor.free_wait == 0;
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

#[test]
fn arc_moves_preserve_odd_peaks_and_curve_endpoints() {
    for (curve, offsets) in [
        (0, &[0, 8, 8, 0][..]),
        (0, &[0, 6, 8, 6, 0]),
        (0, &[0, 6, 8, 8, 6, 0]),
        (0, &[0, 8]),
        (1, &[0, 4, 7, 8]),
        (1, &[0, 3, 5, 7, 8, 8]),
        (1, &[0, 8]),
        (2, &[8, 7, 4, 0]),
        (2, &[8, 8, 7, 5, 3, 0]),
        (2, &[8, 0]),
    ] {
        let n = offsets.len() - 1;
        let source = format!(
            ";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\nPLAY SP 0 JMP 15 15 0 {n} 0 0 0 0 0 8 -8 0 {curve}"
        );
        let script = aoi_assets::spact::script(source.as_bytes()).unwrap();
        let mut state = MultiTrackState::default();
        for (t, &offset) in offsets.iter().enumerate() {
            step_with_grid(&script, &mut state, Tick(1), |_, _| Ok(Grid::default())).unwrap();
            let linear = (15 * t / n) as i32;
            assert_eq!(
                state.sprites[&0][&0].position,
                [linear + offset, linear - offset, 0],
                "curve {curve}, tick {t}/{n}"
            );
        }
    }
}

#[test]
fn timed_group_resumes_with_independent_channels() {
    let script = aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 8 1\nFREE TLPLAY 1\nFREE SP 0 ALPHA 55 10\nNEXT SP 0 POSSPD 12 16 60 50 2 1 1 0 0\nNEXT SP 0 COLOR 55 155 255 200 4\nPLAY SP 0 ZOOM 2 3 2\nVOICE done\nTL 1 2 1\nNEXT SP 0 SPANI sheet 2 0\nPLAY SP 0 JMP 8 0 0 4 2 1 1 0 0 0 -8 0 2").unwrap();
    let mut s = MultiTrackState::default();
    let run = |s: &mut MultiTrackState, n| {
        step_with_grid(&script, s, Tick(n), |_, _| {
            Ok(Grid {
                cols: 2,
                rows: 2,
                count: 3,
            })
        })
    };
    run(&mut s, 3).unwrap();
    let a = &s.sprites[&0][&0];
    assert_eq!(
        (a.position, a.alpha, a.zoom, a.color),
        ([6, 8, 30], 215, [2., 3.], [155, 205, 255, 100])
    );
    let b = &s.sprites[&1][&0];
    assert_eq!((b.position, b.frame), ([4, -6, 0], 0));
    let mut cold = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(run(&mut cold, 1).unwrap().is_empty());
    assert!(matches!(
        run(&mut cold, 1).unwrap().as_slice(),
        [SpActEvent::Voice { .. }]
    ));
    assert_eq!(cold.sprites[&1][&0].frame, 1);
    assert!(!cold.is_finished());
    run(&mut cold, 8).unwrap();
    assert_eq!(cold.sprites[&1][&0].frame, 0);
    run(&mut cold, 12).unwrap();
    assert_eq!(cold.sprites[&1][&0].frame, 2);
    assert!(cold.is_finished());
    run(&mut s, 22).unwrap();
    assert_eq!(s, cold);
}

#[test]
fn load_delete_and_background_cycles_have_independent_clocks() {
    let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 3 2\nSP 1 SPANI loop 0 0\nPLAY SP 0 LOAD tile 4\nPLAY SP 0 DEL 4").unwrap();
    let mut state = MultiTrackState::default();
    let run = |s: &mut MultiTrackState, n| {
        step_with_grid(&script, s, Tick(n), |_, _| {
            Ok(Grid {
                cols: 2,
                rows: 1,
                count: 2,
            })
        })
        .unwrap()
    };
    run(&mut state, 3);
    assert_eq!(state.sprites[&0][&0].alpha, 127);
    run(&mut state, 4);
    assert_eq!(state.sprites[&0][&0].alpha, 128);
    assert_eq!(state.sprites[&0][&1].frame, 1);
    run(&mut state, 2);
    assert!(state.is_finished());
    assert!(state.sprites[&0][&0].image.is_empty());
    assert_eq!(state.sprites[&0][&1].frame, 0);
    run(&mut state, 4);
    assert_eq!(state.sprites[&0][&1].frame, 1);
}

#[test]
fn timed_waits_overlap_and_play_restarts_the_child_after_join() {
    let script=aoi_assets::spact::script(b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 7 1\nFREE WAIT 9\nNEXT WAIT 3\nSP 0 LOAD first 0\nPLAY WAIT 1\nPLAY TLPLAY 1\nPLAY TLPLAY 1\nVOICE done\nTL 1 2 1\nWAVE beat\nPLAY WAIT 2").unwrap();
    let mut s = MultiTrackState::default();
    let step = |s: &mut MultiTrackState, n| {
        step_with_grid(&script, s, Tick(n), |_, _| Ok(Grid::default())).unwrap()
    };
    assert!(matches!(
        step(&mut s, 1).as_slice(),
        [SpActEvent::Sprite { .. }]
    ));
    assert!(step(&mut s, 2).is_empty());
    assert!(matches!(
        step(&mut s, 1).as_slice(),
        [SpActEvent::Wave { .. }]
    ));
    let mut cold = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert!(matches!(
        step(&mut cold, 2).as_slice(),
        [SpActEvent::Wave { .. }]
    ));
    assert!(matches!(
        step(&mut cold, 2).as_slice(),
        [SpActEvent::Voice { .. }]
    ));
    assert!(!cold.is_finished());
    assert!(step(&mut cold, 1).is_empty());
    assert!(cold.is_finished());
}
