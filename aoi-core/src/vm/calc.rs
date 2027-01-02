use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
pub type Bank = BTreeMap<u32, i32>;
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(from = "StoredVars")]
pub struct Vars {
    pub local: Bank,
    pub global: Bank,
    pub scenario: Bank,
    pub strings: BTreeMap<u16, String>,
    pub local_strings: BTreeMap<u16, String>,
    pub global_strings: BTreeMap<u16, String>,
}

// Before scoped strings, v2 stored all three banks in strings. New saves
// include even empty banks so a scenario-only value stays scenario-only.
#[derive(Deserialize)]
struct StoredVars {
    local: Bank,
    global: Bank,
    scenario: Bank,
    strings: BTreeMap<u16, String>,
    local_strings: Option<BTreeMap<u16, String>>,
    global_strings: Option<BTreeMap<u16, String>>,
}

impl From<StoredVars> for Vars {
    fn from(saved: StoredVars) -> Self {
        let (local_strings, global_strings) = match (saved.local_strings, saved.global_strings) {
            (None, None) => (saved.strings.clone(), saved.strings.clone()),
            (local, global) => (local.unwrap_or_default(), global.unwrap_or_default()),
        };
        Self {
            local: saved.local,
            global: saved.global,
            scenario: saved.scenario,
            strings: saved.strings,
            local_strings,
            global_strings,
        }
    }
}

pub type Key = (u8, u16);
impl Vars {
    fn bank(&mut self, tag: u8) -> &mut Bank {
        match tag & 0x60 {
            32 => &mut self.local,
            64 => &mut self.global,
            _ => &mut self.scenario,
        }
    }
    pub fn get(&mut self, (t, i): Key) -> i32 {
        self.bank(t)
            .get(&((u32::from(t) << 16) | u32::from(i)))
            .copied()
            .unwrap_or_default()
    }
    pub fn set(&mut self, (t, i): Key, v: i32) -> i32 {
        let v = if t & 15 == 4 { i32::from(v != 0) } else { v };
        self.bank(t).insert((u32::from(t) << 16) | u32::from(i), v);
        v
    }
    pub fn eval(&mut self, s: &str) -> Result<i32, &'static str> {
        let upper = s.trim().to_ascii_uppercase();
        let mut p = Parser {
            rest: &upper,
            vars: self,
        };
        let v = p.expr(1, 0)?;
        if !p.rest.trim().is_empty() {
            return Err("unexpected suffix");
        }
        Ok(v)
    }
}
struct Parser<'a> {
    rest: &'a str,
    vars: &'a mut Vars,
}
const OPS: &[(&str, u8)] = &[
    ("==", 7),
    ("!=", 7),
    ("<=", 8),
    (">=", 8),
    ("<<", 8),
    (">>", 8),
    ("&&", 3),
    ("||", 2),
    ("+=", 1),
    ("-=", 1),
    ("*=", 1),
    ("/=", 1),
    ("%=", 1),
    ("=", 1),
    ("|", 4),
    ("^", 5),
    ("&", 6),
    ("<", 8),
    (">", 8),
    ("+", 9),
    ("-", 9),
    ("*", 10),
    ("/", 10),
    ("%", 10),
];
impl Parser<'_> {
    fn eat(&mut self, c: char) -> bool {
        self.rest = self.rest.trim_start();
        if let Some(r) = self.rest.strip_prefix(c) {
            self.rest = r;
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Result<i32, &'static str> {
        if depth > 64 {
            return Err("expression too deep");
        }
        let mut key = None;
        let mut a = if self.eat('(') {
            let v = self.expr(1, depth + 1)?;
            if !self.eat(')') {
                return Err("missing )");
            }
            v
        } else if self.eat('-') {
            self.expr(11, depth + 1)?.wrapping_neg()
        } else if self.eat('+') {
            self.expr(11, depth + 1)?
        } else if self.eat('!') {
            i32::from(self.expr(11, depth + 1)? == 0)
        } else if self.eat('~') {
            !self.expr(11, depth + 1)?
        } else {
            let n = self
                .rest
                .bytes()
                .take_while(u8::is_ascii_alphabetic)
                .count();
            let (prefix, r) = self.rest.split_at(n);
            self.rest = r;
            match prefix {
                "ON" | "YES" => 1,
                "OFF" | "NO" => 0,
                _ => {
                    let n = r.bytes().take_while(u8::is_ascii_digit).count();
                    let mut i = r[..n].parse::<u32>().map_err(|_| "expected number")?;
                    self.rest = &r[n..];
                    if prefix.is_empty() {
                        i as i32
                    } else {
                        let t = match prefix {
                            "C" => 2,
                            "F" => 4,
                            "CS" | "CG" | "S" | "G" => 66,
                            "CL" | "CE" | "L" | "E" => 34,
                            "CP" | "P" => 18,
                            "FG" | "FS" => 68,
                            "FL" | "FE" => 36,
                            _ => return Err("unknown bank"),
                        };
                        while self.rest.starts_with('[') {
                            self.rest = &self.rest[1..];
                            i = i.wrapping_add_signed(self.expr(1, depth + 1)?);
                            if !self.eat(']') {
                                return Err("missing ]");
                            }
                        }
                        let k = (t, i as u16);
                        key = Some(k);
                        self.vars.get(k)
                    }
                }
            }
        };
        loop {
            let r = self.rest.trim_start();
            let (op, prec) = if let Some(&p) = OPS.iter().find(|(s, _)| r.starts_with(s)) {
                p
            } else if r.len() < self.rest.len()
                && r.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '(')
            {
                ("", 7)
            } else {
                break;
            };
            if prec < min {
                break;
            }
            self.rest = &r[op.len()..];
            let b = self.expr(if prec == 1 { 1 } else { prec + 1 }, depth + 1)?;
            a = if prec == 1 {
                self.vars.set(
                    key.ok_or("invalid assignment")?,
                    if op == "=" { b } else { binary(&op[..1], a, b) },
                )
            } else {
                binary(op, a, b)
            };
            key = None;
        }
        Ok(a)
    }
}
pub fn binary(op: &str, a: i32, b: i32) -> i32 {
    match op {
        "+" => a.wrapping_add(b),
        "-" => a.wrapping_sub(b),
        "*" => a.wrapping_mul(b),
        "/" | "%" if b == 0 => a,
        "/" => a.wrapping_div(b),
        "%" => a.wrapping_rem(b),
        "&" => a & b,
        "|" => a | b,
        "^" => a ^ b,
        _ => i32::from(match op {
            "" | "==" => a == b,
            "!=" => a != b,
            "<" | "<<" => a < b,
            ">" | ">>" => a > b,
            "<=" => a <= b,
            ">=" => a >= b,
            "&&" => a != 0 && b != 0,
            "||" => a != 0 || b != 0,
            _ => unreachable!(),
        }),
    }
}
