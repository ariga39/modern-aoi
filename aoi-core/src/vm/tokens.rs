use super::{calc::Vars, runtime::Message};
use crate::text::Translations;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

#[derive(Clone, Serialize, Deserialize)]
pub struct Binding {
    start: usize,
    value: String,
}

// Each Text operand is scanned independently. A token cannot span fragments.
fn tokens(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut open = None;
    text.match_indices(['&', '\n'])
        .filter_map(move |(pos, mark)| {
            if mark == "\n" {
                open = None;
            } else if let Some(start) = open.take() {
                return Some((start, &text[start..=pos]));
            } else {
                open = Some(pos);
            }
            None
        })
}

impl Message {
    pub(crate) fn append_text(&mut self, text: &str, vars: &mut Vars) {
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        let base = self.text.len();
        self.text.push_str(text);
        for (start, token) in tokens(text) {
            if let Some(value) = vars.resolve_token(&token[1..token.len() - 1]) {
                self.bindings.push(Binding {
                    start: base + start,
                    value,
                });
            }
        }
    }

    /// Translate the entire source first. Consume exact spellings in capture order
    /// per token. Unknown or excess occurrences stay literal, including old saves
    /// with no captures. Inserted strings are never interpreted as templates.
    pub fn render(&self, translations: &Translations) -> String {
        let template = translations.dialogue(&self.path, self.end, &self.text);
        if self.bindings.is_empty() {
            return template.into();
        }
        // Match by source byte position so a missing first value cannot consume
        // a later capture of the same spelling.
        let mut captured = self.bindings.iter().peekable();
        let mut values = BTreeMap::<&str, VecDeque<&str>>::new();
        for (start, token) in tokens(&self.text) {
            let value = captured
                .next_if(|b| b.start == start)
                .map_or(token, |b| b.value.as_str());
            values.entry(token).or_default().push_back(value);
        }
        let mut out = String::with_capacity(template.len());
        let mut cursor = 0;
        for (start, token) in tokens(template) {
            out.push_str(&template[cursor..start]);
            out.push_str(
                values
                    .get_mut(token)
                    .and_then(VecDeque::pop_front)
                    .unwrap_or(token),
            );
            cursor = start + token.len();
        }
        out.push_str(&template[cursor..]);
        out
    }
}

fn scope(body: &str) -> (u8, &str) {
    match body.as_bytes().first() {
        Some(b'L' | b'E') => (32, &body[1..]),
        Some(b'G' | b'S') => (64, &body[1..]),
        _ => (0, body),
    }
}

impl Vars {
    pub(super) fn string_bank(&self, tag: u8) -> &BTreeMap<u16, String> {
        match tag & 0x60 {
            32 => &self.local_strings,
            64 => &self.global_strings,
            _ => &self.strings,
        }
    }

    fn resolve_token(&mut self, body: &str) -> Option<String> {
        let body = body.to_ascii_uppercase();
        if let Some(suffix) = body.strip_prefix('S') {
            let (bank, expr) = scope(suffix);
            let index = u16::try_from(self.number_token(expr, 0)?).ok()?;
            if bank == 32 && index >= 10 {
                return None;
            }
            self.string_bank(bank).get(&index).cloned()
        } else if body.starts_with('C') {
            Some(self.number_token(&body, 0)?.to_string())
        } else {
            None
        }
    }

    // Restricted numeric operands only. The Calc evaluator also permits writes.
    fn number_token(&mut self, expr: &str, depth: u8) -> Option<i32> {
        if depth > 32 {
            return None;
        }
        let counter = expr.strip_prefix('C').map(scope);
        let digits = counter.map_or(expr, |(_, rest)| rest);
        let (base, offset) = match digits.split_once('[') {
            // Only ASCII digits are skipped by the native offset scanner.
            Some((base, rest)) if base.bytes().all(|b| b.is_ascii_digit()) => (
                base.parse::<i32>().ok()?,
                self.number_token(rest.strip_suffix(']')?, depth + 1)?,
            ),
            Some(_) => return None,
            None if digits.is_ascii() => (digits.parse::<i32>().ok()?, 0),
            None => {
                let normalized: String = digits
                    .chars()
                    .map(|c| match c {
                        '０'..='９' => char::from(b'0' + (c as u32 - '０' as u32) as u8),
                        '＋' => '+',
                        '－' => '-',
                        _ => c,
                    })
                    .collect();
                (normalized.parse::<i32>().ok()?, 0)
            }
        };
        let index = base.checked_add(offset)?;
        let Some((bank, _)) = counter else {
            return Some(index);
        };
        let limit = match bank {
            32 => 20,
            64 => 100,
            _ => 1000,
        };
        if !(0..limit).contains(&base) || !(0..limit).contains(&index) {
            return None;
        }
        Some(self.get((bank | 2, index as u16)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vm::{
        Instruction, Opcode, Operand, Value,
        runtime::{Boundary, Program, Script, Vm},
    };

    #[test]
    fn fragments_capture_before_mutation_and_frame_return() {
        use Opcode::*;
        let script = |ops: Vec<(Opcode, &str)>| Script {
            path: "test".into(),
            code: ops
                .into_iter()
                .enumerate()
                .map(|(pc, (opcode, arg))| Instruction {
                    opcode,
                    pc,
                    end_pc: pc + 1,
                    target: None,
                    operands: if arg.is_empty() {
                        vec![]
                    } else {
                        vec![Operand {
                            tag: 0,
                            value: Value::Text(arg.into()),
                            indirect: vec![],
                        }]
                    },
                })
                .collect(),
        };
        let program = Program::from([
            (
                "outer".into(),
                vec![script(vec![(Text, "&C007& &CL007&"), (Cr, "")])],
            ),
            (
                "inner".into(),
                vec![script(vec![
                    (Calc, "CL007=8"),
                    (Text, "&C007& &CL007&"),
                    (Calc, "C007=0"),
                    (Exit, ""),
                ])],
            ),
        ]);
        let mut vm = Vm::default();
        vm.start("outer");
        vm.vars.set((2, 7), -3);
        vm.vars.set((34, 7), 1);
        vm.call_event("inner", 0).unwrap();
        let Boundary::Line(line) = vm.run(&program, &(), &mut vec![]).unwrap() else {
            panic!()
        };
        assert_eq!(line.text, "&C007& &CL007&\n&C007& &CL007&");
        let mut saved = serde_json::to_value(&line).unwrap();
        let restored: Message = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(restored.render(&Translations::default()), "-3 8\n0 1");
        let tr = Translations::parse("context\tsource\ttarget\ntest#2\t&C007& &CL007&\\n&C007& &CL007&\t&CL007&=&C007&,&CL007&=&C007& &C007& &CG007&").unwrap();
        assert_eq!(restored.render(&tr), "8=-3,1=0 &C007& &CG007&");
        saved.as_object_mut().unwrap().remove("bindings");
        let old: Message = serde_json::from_value(saved.clone()).unwrap();
        assert_eq!(old.render(&Translations::default()), old.text);
        assert_eq!(serde_json::to_value(old).unwrap(), saved);
    }

    #[test]
    fn legacy_v2_strings_resume_in_each_scope() {
        let mut saved = serde_json::to_value(Vm::default()).unwrap();
        saved["vars"] = serde_json::json!({
            "local": {}, "global": {}, "scenario": {}, "strings": {"1":"old"}
        });
        let mut vm: Vm = serde_json::from_value(saved).unwrap();
        let read = |vars: &Vars, tag| {
            vars.string(&Operand {
                tag,
                value: Value::Variable(1),
                indirect: vec![],
            })
        };
        let render = |vars: &mut Vars| {
            let mut line = Message::default();
            line.append_text("&S1&/&SL1&/&SG1&", vars);
            line.render(&Translations::default())
        };
        assert_eq!(read(&vm.vars, 40), "old");
        assert_eq!(read(&vm.vars, 72), "old");
        assert_eq!(render(&mut vm.vars), "old/old/old");
        vm.vars.strings.insert(1, "scene".into());
        assert_eq!(render(&mut vm.vars), "scene/old/old");
        vm.vars.local_strings.insert(1, "outer".into());
        vm.vars.global_strings.insert(1, "global".into());
        vm.call_event("inner", 0).unwrap();
        let mut resumed: Vm = serde_json::from_value(serde_json::to_value(vm).unwrap()).unwrap();
        assert_eq!(read(&resumed.vars, 40), "");
        assert_eq!(render(&mut resumed.vars), "scene/&SL1&/global");

        let mut fresh = Vars::default();
        fresh.strings.insert(1, "scene".into());
        let mut fresh: Vars = serde_json::from_value(serde_json::to_value(fresh).unwrap()).unwrap();
        assert_eq!(read(&fresh, 40), "");
        assert_eq!(read(&fresh, 72), "");
        assert_eq!(render(&mut fresh), "scene/&SL1&/&SG1&");
    }

    #[test]
    fn string_writes_respect_scope_and_event_return() {
        let mut vm = Vm::default();
        vm.start("root");
        vm.vars.local_strings.insert(1, "outer".into());
        vm.call_event("event", 0).unwrap();
        assert!(vm.vars.local_strings.is_empty());
        let code = [(8, "scene"), (40, "inner"), (72, "global")]
            .into_iter()
            .enumerate()
            .map(|(pc, (tag, text))| Instruction {
                pc,
                end_pc: pc + 1,
                opcode: Opcode::Set,
                target: None,
                operands: vec![
                    Operand {
                        tag,
                        value: Value::Variable(1),
                        indirect: vec![],
                    },
                    Operand {
                        tag: 0,
                        value: Value::Text(text.into()),
                        indirect: vec![],
                    },
                ],
            })
            .collect();
        let program = Program::from([
            (
                "event".into(),
                vec![Script {
                    path: "event".into(),
                    code,
                }],
            ),
            (
                "root".into(),
                vec![Script {
                    path: "root".into(),
                    code: vec![Instruction {
                        pc: 0,
                        end_pc: 1,
                        opcode: Opcode::Cr,
                        target: None,
                        operands: vec![],
                    }],
                }],
            ),
        ]);
        vm.run(&program, &(), &mut vec![]).unwrap();
        let mut line = Message::default();
        line.append_text("&S1& &SL1& &SG1&", &mut vm.vars);
        assert_eq!(line.render(&Translations::default()), "scene outer global");
    }

    #[test]
    fn missing_string_does_not_shift_later_captures() {
        let mut line = Message::default();
        let mut vars = Vars::default();
        line.append_text("&S2&", &mut vars);
        vars.strings.insert(2, "later".into());
        line.append_text("&S2&", &mut vars);
        assert_eq!(line.render(&Translations::default()), "&S2&\nlater");
    }

    #[test]
    fn scoped_operands_are_bounded_and_strings_are_verbatim() {
        let mut v = Vars::default();
        v.set((2, 7), -3);
        v.set((34, 7), 2);
        v.set((66, 7), 5);
        v.strings.insert(7, "&C007&".into());
        v.local_strings.insert(7, "local".into());
        v.global_strings.insert(7, "global".into());
        let mut line = Message::default();
        line.append_text(
            "&C007&/&cl7&/&CE7&/&CG7&/&cs7&/&C10[C005[CL7]]& &S7&&SL7& &SE7& &SG7& &SS7& &S2[CG7]&",
            &mut v,
        );
        assert_eq!(
            line.render(&Translations::default()),
            "-3/2/2/5/5/-3 &C007&local local global global &C007&"
        );
        let mut signed = Message::default();
        signed.append_text("&C００７& &C8[－1]& &C8[-1]&", &mut v);
        assert_eq!(signed.render(&Translations::default()), "-3 -3 -3");
        let mut bad = Message::default();
        bad.append_text("&F090& &C7=1& &C7:03& &C1[C7]& &C1[2& &C1000& &CL20& &CG100& &C999[1]& &C65536& &S8& && &C7", &mut v);
        assert!(bad.bindings.is_empty());
        assert_eq!(v.get((2, 7)), -3);
    }
}
