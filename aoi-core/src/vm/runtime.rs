use super::{
    Instruction, Opcode, Operand, Value,
    calc::{Bank, Key, Vars, binary},
    prng::Random,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug)]
pub enum VmError {
    UnimplementedOpcode {
        script: String,
        pc: usize,
        opcode: Opcode,
    },
    Invalid(String),
}
impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for VmError {}
type Result<T> = std::result::Result<T, VmError>;
pub struct Script {
    pub path: String,
    pub code: Vec<Instruction>,
}
pub type Program = BTreeMap<String, Vec<Script>>;
#[derive(Default, Clone, Serialize, Deserialize)]
struct Frame {
    archive: String,
    entry: usize,
    pc: usize,
    calls: Vec<usize>,
    locals: Bank,
    // A suspended v2 caller without this field used the shared string bank.
    #[serde(skip_serializing_if = "Option::is_none")]
    local_strings: Option<BTreeMap<u16, String>>,
    repeat: bool,
    cards: Vec<u32>,
    cursor: usize,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Message {
    pub path: String,
    pub end: usize,
    pub speaker: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bindings: Vec<super::tokens::Binding>,
    pub voice: String,
    pub face: String,
}
impl Message {
    pub fn id(&self) -> String {
        format!("{}#{}", self.path, self.end)
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Choice {
    pub pc: usize,
    pub label: String,
    pub id: String,
}
#[derive(Clone, Serialize, Deserialize, Default)]
pub enum Boundary {
    #[default]
    End,
    Title,
    Custom(String),
    Line(Message),
    Wait(u32),
    Movie(String),
    Choices(Vec<Choice>),
    Popup {
        text: String,
        id: String,
    },
    PopSel {
        choices: Vec<Choice>,
        key: Option<Key>,
    },
}

fn default_z(pos: i32) -> i32 {
    const Z_TABLE: [i32; 9] = [1, 3, 5, 7, 8, 6, 4, 2, 0];
    Z_TABLE[pos.rem_euclid(10).min(8) as usize]
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Portrait {
    pub file: String,
    pub pos: i32,
    #[serde(default)]
    pub z: i32,
}

impl From<(String, i32)> for Portrait {
    fn from((file, pos): (String, i32)) -> Self {
        Self {
            file,
            pos,
            z: default_z(pos),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct PortraitSlots(BTreeMap<i32, Portrait>);

impl PortraitSlots {
    pub fn clear_position(&mut self, pos: i32) {
        if pos < 0 {
            self.0.clear();
        } else {
            self.0.remove(&pos.rem_euclid(10));
        }
    }

    pub fn insert(&mut self, slot: i32, portrait: impl Into<Portrait>) {
        self.0.insert(slot.rem_euclid(10), portrait.into());
    }
}

impl std::ops::Deref for PortraitSlots {
    type Target = BTreeMap<i32, Portrait>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Stage {
    pub bg: String,
    pub previous: String,
    pub pos: (i32, i32),
    pub portraits: PortraitSlots,
    pub effect: String,
}
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Vm {
    pub vars: Vars,
    pub rng: Random,
    frame: Frame,
    events: Vec<Frame>,
    pub boxes: BTreeMap<i32, String>,
    buffer: Message,
    pub stage: Stage,
    pending: Stage,
    pub bgm: Option<i32>,
}
impl Vars {
    pub fn key(&mut self, arg: &Operand) -> Result<Key> {
        let Value::Variable(mut i) = arg.value else {
            return Err(VmError::Invalid("expected destination".into()));
        };
        let mut offset = 0;
        for &(tag, index) in arg.indirect.iter().rev() {
            offset = self.get((tag & !1, index.wrapping_add(offset))) as u16;
        }
        i = i.wrapping_add(offset);
        Ok((arg.tag & !1, i))
    }
    pub fn number(&mut self, arg: &Operand) -> Result<i32> {
        Ok(match &arg.value {
            Value::Integer(v) => *v,
            Value::Flag(v) => i32::from(*v),
            Value::Variable(_) => {
                let k = self.key(arg)?;
                self.get(k)
            }
            Value::Expression(s) | Value::Text(s) => self
                .eval(s)
                .map_err(|e| VmError::Invalid(format!("{e}: {s}")))?,
            Value::Omitted => 0,
        })
    }
    pub fn string(&self, arg: &Operand) -> String {
        match &arg.value {
            Value::Text(s) | Value::Expression(s) => s.clone(),
            Value::Variable(i) => self
                .string_bank(arg.tag)
                .get(i)
                .cloned()
                .unwrap_or_default(),
            Value::Integer(n) => n.to_string(),
            _ => String::new(),
        }
    }
}
pub trait VmHost {
    fn execute_vm(
        &self,
        instruction: &Instruction,
        vm: &mut Vm,
        state: &mut serde_json::Value,
        _sound: &mut Vec<(String, String)>,
    ) -> Result<Option<Boundary>> {
        self.execute(
            instruction,
            &mut vm.vars,
            &mut vm.pending,
            state,
            &mut vm.rng,
        )
    }
    fn event_mark(
        &self,
        _state: &mut serde_json::Value,
        _archive: &str,
        _entry: usize,
        _finished: bool,
    ) {
    }
    fn present_on_line(&self) -> bool {
        false
    }
    /// Receives the resolved script string before stage filename normalization.
    fn on_bg_set(&self, _vars: &mut Vars, _entry: &str) {}

    fn stage_entry(&self, name: String) -> String {
        name
    }

    fn execute(
        &self,
        _instruction: &Instruction,
        _vars: &mut Vars,
        _pending: &mut Stage,
        _state: &mut serde_json::Value,
        _rng: &mut Random,
    ) -> Result<Option<Boundary>> {
        Err(VmError::Invalid("unsupported host instruction".into()))
    }
}
impl VmHost for () {}
impl Vm {
    pub fn pending_stage(&mut self) -> &mut Stage {
        &mut self.pending
    }
    pub fn present(&mut self) {
        self.stage = self.pending.clone();
    }
    pub fn valid(&self) -> bool {
        self.rng.valid()
            && self.events.len() <= 128
            && self
                .events
                .iter()
                .chain([&self.frame])
                .all(|f| f.cursor < f.cards.len().max(1) && f.calls.len() <= 1024)
    }
    pub fn valid_for(&self, p: &Program) -> bool {
        if !self.valid() {
            return false;
        }
        if self.frame.archive.is_empty() {
            return self.events.is_empty()
                && self.frame.entry == 0
                && self.frame.pc == 0
                && self.frame.calls.is_empty();
        }
        self.events.iter().chain([&self.frame]).all(|f| {
            !f.archive.is_empty()
                && p.get(&f.archive)
                    .and_then(|a| a.get(f.entry))
                    .is_some_and(|script| {
                        let valid_pc = |pc| {
                            script.code.last().is_some_and(|i| i.end_pc == pc)
                                || script.code.binary_search_by_key(&pc, |i| i.pc).is_ok()
                        };
                        valid_pc(f.pc) && f.calls.iter().copied().all(valid_pc)
                    })
        })
    }
    pub fn start(&mut self, archive: &str) {
        self.start_at(archive, 0)
    }
    pub fn start_at(&mut self, archive: &str, entry: usize) {
        self.frame = Frame {
            archive: archive.to_ascii_lowercase(),
            entry,
            ..Default::default()
        };
        self.vars.local.clear();
        self.vars.local_strings.clear();
        self.events.clear();
        self.buffer = Message::default()
    }
    pub fn call_event(&mut self, archive: &str, entry: usize) -> Result<()> {
        if self.events.len() >= 128 {
            return Err(VmError::Invalid("event depth".into()));
        }
        self.frame.local_strings = Some(std::mem::take(&mut self.vars.local_strings));
        self.frame.locals = std::mem::take(&mut self.vars.local);
        self.events.push(std::mem::replace(
            &mut self.frame,
            Frame {
                archive: archive.to_ascii_lowercase(),
                entry,
                ..Default::default()
            },
        ));
        Ok(())
    }
    pub fn location(&self, p: &Program) -> Option<super::Location> {
        Some(super::Location {
            script: p
                .get(&self.frame.archive)?
                .get(self.frame.entry)?
                .path
                .clone(),
            pc: self.frame.pc as u32,
        })
    }
    pub fn jump(&mut self, pc: usize) {
        self.frame.pc = pc
    }
    fn exit(&mut self) -> bool {
        if let Some(mut f) = self.events.pop() {
            self.vars.local_strings = f
                .local_strings
                .take()
                .unwrap_or_else(|| self.vars.strings.clone());
            self.vars.local = std::mem::take(&mut f.locals);
            self.frame = f;
            false
        } else {
            true
        }
    }
    pub fn run(
        &mut self,
        p: &Program,
        host: &impl VmHost,
        sound: &mut Vec<(String, String)>,
    ) -> Result<Boundary> {
        self.run_with_state(p, host, sound, &mut serde_json::Value::Null)
    }
    pub fn run_with_state(
        &mut self,
        p: &Program,
        host: &(impl VmHost + ?Sized),
        sound: &mut Vec<(String, String)>,
        state: &mut serde_json::Value,
    ) -> Result<Boundary> {
        use Opcode::*;
        let mut choices = vec![];
        for _ in 0..100000 {
            let f = &mut self.frame;
            let script = p
                .get(&f.archive)
                .and_then(|a| a.get(f.entry))
                .ok_or_else(|| VmError::Invalid(format!("missing {}[{}]", f.archive, f.entry)))?;
            if f.pc == 0 {
                host.event_mark(state, &f.archive, f.entry, false);
            }
            if script.code.last().is_some_and(|i| i.end_pc == f.pc) {
                if !choices.is_empty() {
                    return Ok(Boundary::Choices(choices));
                }
                host.event_mark(state, &f.archive, f.entry, true);
                if self.exit() {
                    return Ok(Boundary::End);
                }
                continue;
            }
            let index = script
                .code
                .binary_search_by_key(&f.pc, |i| i.pc)
                .map_err(|_| VmError::Invalid(format!("{} pc {}", script.path, f.pc)))?;
            let i = &script.code[index];
            let op = i.opcode;
            if !choices.is_empty() && op != Select {
                if op == Run {
                    self.stage = self.pending.clone();
                    f.pc = i.end_pc
                }
                return Ok(Boundary::Choices(choices));
            }
            let args = &i.operands;
            let v = &mut self.vars;
            macro_rules! n {
                ($x:expr) => {
                    v.number(&args[$x])?
                };
            }
            let s = |x: usize| v.string(&args[x]);
            let missing = |x: usize| matches!(args[x].value, Value::Omitted);
            f.pc = i.end_pc;
            match op {
                Non => (),
                Text => self.buffer.append_text(&s(0), v),
                Name => {
                    self.buffer.speaker = s(0);
                    self.buffer.voice = s(1);
                    self.buffer.face = s(2)
                }
                Cr => {
                    if host.present_on_line() {
                        self.stage = self.pending.clone();
                    }
                    let mut m = std::mem::take(&mut self.buffer);
                    m.path = script.path.clone();
                    m.end = i.end_pc;
                    return Ok(Boundary::Line(m));
                }
                Select => {
                    if missing(2) || n!(2) != 0 {
                        choices.push(Choice {
                            pc: n!(0) as usize,
                            label: v.string(&args[1]),
                            id: format!("{}#{}", script.path, i.pc),
                        })
                    }
                }
                Set if args[0].tag & 15 == 8 => {
                    let text = s(1);
                    let (tag, k) = v.key(&args[0])?;
                    match tag & 0x60 {
                        32 => &mut v.local_strings,
                        64 => &mut v.global_strings,
                        _ => &mut v.strings,
                    }
                    .insert(k, text);
                }
                Loop => {
                    let key = v.key(&args[0])?;
                    let value = if std::mem::take(&mut f.repeat) {
                        let step = if missing(3) { 1 } else { n!(3) };
                        v.get(key).wrapping_add(step)
                    } else {
                        n!(2)
                    };
                    v.set(key, value);
                    if value == n!(1) {
                        f.pc = n!(4) as usize
                    }
                }
                Number => {
                    let value = n!(0) as u32;
                    let count = if missing(1) {
                        1
                    } else {
                        n!(1).clamp(0, 10000) as usize
                    };
                    if f.cards.len() + count > 1_000_000 {
                        return Err(VmError::Invalid("number pool capacity".into()));
                    }
                    f.cards.extend(std::iter::repeat_n(value, count));
                }
                Numrand | Numorder => {
                    let key = v.key(&args[0])?;
                    let value = if op == Numrand {
                        self.rng.aoi_card_random_get(&f.cards)
                    } else if f.cards.is_empty() {
                        0
                    } else {
                        let value = f.cards[f.cursor];
                        f.cursor = (f.cursor + 1) % f.cards.len();
                        value
                    };
                    v.set(key, value as i32);
                }
                Limit => {
                    let key = v.key(&args[0])?;
                    let value = v.get(key);
                    let a = n!(1);
                    let b = n!(2);
                    let (lo, hi) = (a.min(b), a.max(b));
                    let value = if n!(3) == 0 {
                        value.clamp(lo, hi)
                    } else {
                        let lo = i64::from(lo);
                        (lo + (i64::from(value) - lo).rem_euclid(i64::from(hi) - lo + 1)) as i32
                    };
                    v.set(key, value);
                }
                Set | Add | Sub | Mul | Div | Mod | Random => {
                    let k = v.key(&args[0])?;
                    let a = n!(1);
                    let val = if op == Set {
                        a
                    } else {
                        let b = n!(2);
                        match op {
                            Random => self.rng.aoi_random_signed(a, b),
                            _ => binary(
                                match op {
                                    Add => "+",
                                    Sub => "-",
                                    Mul => "*",
                                    Div => "/",
                                    _ => "%",
                                },
                                a,
                                b,
                            ),
                        }
                    };
                    v.set(k, val);
                }
                Calc => {
                    v.eval(&s(0)).map_err(|e| VmError::Invalid(e.into()))?;
                }
                Goto | SilGoto | Gosub | Next | Break | Continue => {
                    f.repeat = op == Next;
                    if op == Gosub {
                        if f.calls.len() >= 1024 {
                            return Err(VmError::Invalid("call depth".into()));
                        }
                        f.calls.push(i.end_pc)
                    }
                    f.pc = n!(0) as usize
                }
                If | Elseif | While => {
                    if n!(0) == 0 {
                        f.pc = n!(1) as usize
                    }
                }
                Return if !f.calls.is_empty() => f.pc = f.calls.pop().unwrap(),
                Exit | Return => {
                    host.event_mark(state, &f.archive, f.entry, true);
                    if self.exit() {
                        return Ok(Boundary::End);
                    }
                }
                Evntset => {
                    let name = s(1).to_ascii_lowercase();
                    self.boxes.insert(n!(0), name);
                }
                Evnt => {
                    let archive = if missing(1) {
                        f.archive.clone()
                    } else {
                        s(1).to_ascii_lowercase()
                    };
                    let entry = n!(0) as usize;
                    self.call_event(&archive, entry)?;
                }
                Gotitle => return Ok(Boundary::Title),
                Wait => {
                    let t = n!(0);
                    if t > 0 {
                        return Ok(Boundary::Wait(t as u32));
                    }
                }
                Popup | Popsel => {
                    let text = s(0);
                    let id = format!("{}#{}", script.path, i.pc);
                    if op == Popup {
                        return Ok(Boundary::Popup { text, id });
                    }
                    let choices = text
                        .lines()
                        .map(|label| Choice {
                            pc: i.end_pc,
                            label: label.into(),
                            id: id.clone(),
                        })
                        .collect();
                    let key = if missing(1) {
                        None
                    } else {
                        Some(v.key(&args[1])?)
                    };
                    return Ok(Boundary::PopSel { choices, key });
                }
                Movie => return Ok(Boundary::Movie(s(0))),
                Bgmp => {
                    let id = n!(0);
                    self.bgm = Some(id);
                    sound.push(("bgm".into(), id.to_string()))
                }
                Bgms => {
                    self.bgm = None;
                    sound.push(("stop-bgm".into(), String::new()))
                }
                Se => sound.push(("se".into(), s(0))),
                Ses => sound.push(("stop-se".into(), String::new())),
                Run => self.stage = self.pending.clone(),
                Bgset | Bgseto => {
                    let entry = s(0);
                    if args[0].tag & 8 != 0 {
                        host.on_bg_set(v, &entry);
                    }
                    self.pending.previous =
                        std::mem::replace(&mut self.pending.bg, host.stage_entry(entry));
                    self.pending.pos = (0, 0)
                }
                Bgback => std::mem::swap(&mut self.pending.previous, &mut self.pending.bg),
                Bgpos | Bgposo => self.pending.pos = (n!(0), n!(1)),
                Chset | Chseto => {
                    let file = host.stage_entry(s(0));
                    let start = if missing(1) { 4 } else { n!(1) };
                    let z = match if missing(2) { 9 } else { n!(2) } {
                        ..0 => 8 - default_z(start),
                        9.. => default_z(start),
                        raw => raw,
                    };
                    let pos = if missing(4) { start } else { n!(4) };
                    let slots = &mut self.pending.portraits;
                    if pos < 0 {
                        slots.clear_position(pos);
                    } else {
                        if pos.rem_euclid(10) != start.rem_euclid(10) {
                            slots.clear_position(start.rem_euclid(10));
                        }
                        slots.insert(pos, Portrait { file, pos, z });
                    }
                }
                Chcls | Chclso => {
                    let pos = if missing(0) { -1 } else { n!(0) };
                    self.pending.portraits.clear_position(pos);
                }
                Screff => self.pending.effect = op.name().into(),
                Host(_) => {
                    if let Some(stop) = host.execute_vm(i, self, state, sound)? {
                        return Ok(stop);
                    }
                }
                _ => {
                    f.pc = i.pc;
                    return Err(VmError::UnimplementedOpcode {
                        script: script.path.clone(),
                        pc: i.pc,
                        opcode: op,
                    });
                }
            }
        }
        Err(VmError::Invalid("instruction budget exhausted".into()))
    }
}

#[test]
fn background_commands_report_each_raw_string_before_presentation() {
    struct Host(std::cell::RefCell<Vec<String>>);
    impl VmHost for Host {
        fn on_bg_set(&self, _: &mut Vars, entry: &str) {
            self.0.borrow_mut().push(entry.into());
        }
        fn stage_entry(&self, name: String) -> String {
            format!("stage/{name}")
        }
    }
    let code = [
        (Opcode::Bgset, 0x88, Value::Text("A".into())),
        (Opcode::Bgseto, 8, Value::Variable(1)),
        (Opcode::Bgback, 0, Value::Omitted),
        (Opcode::Run, 0, Value::Omitted),
        (Opcode::Cr, 0, Value::Omitted),
    ]
    .into_iter()
    .enumerate()
    .map(|(pc, (opcode, tag, value))| Instruction {
        pc,
        end_pc: pc + 1,
        opcode,
        target: None,
        operands: vec![Operand {
            tag,
            value,
            indirect: vec![],
        }],
    })
    .collect();
    let program = Program::from([(
        "demo".into(),
        vec![Script {
            path: "demo".into(),
            code,
        }],
    )]);
    let host = Host(Default::default());
    let mut vm = Vm::default();
    vm.start("demo");
    vm.vars.strings.insert(1, "B".into());
    assert!(matches!(
        vm.run(&program, &host, &mut vec![]).unwrap(),
        Boundary::Line(_)
    ));
    assert_eq!(host.0.into_inner(), ["A", "B"]);
    assert_eq!(vm.stage.bg, "stage/A");
    assert_eq!(vm.stage.previous, "stage/B");
}

#[test]
fn portrait_slots_move_and_clear_by_units_digit() {
    use Value::{Integer as N, Omitted as O, Text};
    let mut vm = Vm::default();
    let mut issue = |opcode, args: Vec<Value>| {
        let op = Instruction {
            opcode,
            pc: 0,
            end_pc: 1,
            target: None,
            operands: args
                .into_iter()
                .map(|value| Operand {
                    tag: 0,
                    value,
                    indirect: vec![],
                })
                .collect(),
        };
        let script = Script {
            path: "demo".into(),
            code: vec![op],
        };
        vm.start("demo");
        vm.run(
            &Program::from([("demo".into(), vec![script])]),
            &(),
            &mut vec![],
        )
        .unwrap();
        vm.pending.portraits.clone()
    };
    let file = || Text("actor.agf".into());
    let slots = issue(Opcode::Chset, vec![file(), O, O, O, O, O]);
    assert_eq!(
        slots[&4],
        Portrait {
            file: "actor.agf".into(),
            pos: 4,
            z: 8
        }
    );
    issue(Opcode::Chset, vec![file(), N(2), N(9), O, O, O]);
    let slots = issue(Opcode::Chseto, vec![file(), N(2), N(-1), O, N(536), O]);
    assert!(!slots.contains_key(&2));
    assert_eq!((slots[&6].pos, slots[&6].z), (536, 3));
    let slots = issue(Opcode::Chclso, vec![N(16), O, O, O]);
    assert_eq!(slots.len(), 1);
    assert!(slots.contains_key(&4));
    assert!(issue(Opcode::Chset, vec![file(), N(1), O, O, N(-1), O]).is_empty());
}

#[test]
fn frame_validation_checks_suspended_scripts_and_end_pc() {
    let mut vm = Vm::default();
    let p = Program::from([(
        "demo".into(),
        vec![Script {
            path: "test".into(),
            code: vec![Instruction {
                opcode: Opcode::Cr,
                pc: 0,
                end_pc: 4,
                operands: vec![],
                target: None,
            }],
        }],
    )]);
    assert!(vm.valid_for(&p));
    vm.start_at("DEMO", 1);
    assert!(!vm.valid_for(&p));
    vm.start("DEMO");
    vm.jump(4);
    assert!(vm.valid_for(&p));
    vm.events.push(vm.frame.clone());
    vm.events[0].pc = 2;
    assert!(!vm.valid_for(&p));
    vm.start("missing");
    assert!(!vm.valid_for(&p));
    vm.start("demo");
    assert!(vm.valid_for(&p));
}

#[test]
fn suspended_empty_string_bank_is_distinct_from_a_legacy_caller() {
    let mut vm = Vm::default();
    vm.vars.strings.insert(1, "shared".into());
    vm.call_event("child", 0).unwrap();
    let mut saved = serde_json::to_value(vm).unwrap();
    let mut fresh: Vm = serde_json::from_value(saved.clone()).unwrap();
    assert!(!fresh.exit());
    assert!(fresh.vars.local_strings.is_empty());

    for key in ["local_strings", "global_strings"] {
        saved["vars"].as_object_mut().unwrap().remove(key);
    }
    saved["events"][0]
        .as_object_mut()
        .unwrap()
        .remove("local_strings");
    let mut legacy: Vm = serde_json::from_value(saved).unwrap();
    legacy.vars.local_strings.insert(1, "child".into());
    assert!(!legacy.exit());
    assert_eq!(legacy.vars.local_strings[&1], "shared");
}
