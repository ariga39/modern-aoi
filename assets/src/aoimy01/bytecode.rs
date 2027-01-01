use crate::{check, invalid, take};
use std::io::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostOpcode {
    pub byte: u8,
    pub arity: usize,
    pub name: &'static str,
}
pub type OpcodeTable = fn(u8) -> Option<HostOpcode>;

macro_rules! commands {
    ($($variant:ident = $value:literal, $arity:literal, $name:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]

        pub enum Opcode { $($variant,)+ Host(HostOpcode), }

        impl Opcode {
            fn parse(byte: u8, table:OpcodeTable) -> Result<Self> {
                match byte {
                    $($value => Ok(Self::$variant),)+
                    _ => table(byte).map(Self::Host).ok_or_else(||Error::other(format!("unknown opcode {byte:#x}"))),
                }
            }

            fn arity(self) -> usize {
                match self { $(Self::$variant => $arity,)+ Self::Host(h)=>h.arity }
            }

            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ Self::Host(h)=>h.name }
            }
        }
    }
}

commands! {
    Non = 0x00, 0, "@NON";
    Text = 0x02, 1, "@TEXT";
    Name = 0x03, 3, "@NAME";
    Cr = 0x05, 0, "@CR";
    Select = 0x07, 4, "@SELECT";
    Set = 0x0a, 2, "@SET";
    Add = 0x0b, 3, "@ADD";
    Sub = 0x0c, 3, "@SUB";
    Mul = 0x0d, 3, "@MUL";
    Div = 0x0e, 3, "@DIV";
    Mod = 0x0f, 3, "@MOD";
    Calc = 0x11, 1, "@CALC";
    Goto = 0x15, 1, "@GOTO";
    Gosub = 0x16, 1, "@GOSUB";
    Return = 0x17, 0, "@RETURN";
    SilGoto = 0x18, 1, "@SIL_GOTO";
    If = 0x1a, 2, "@IF";
    Elseif = 0x1c, 2, "@ELSEIF";
    Sprselect = 0x1e, 5, "@SPRSELECT";
    Loop = 0x20, 5, "@LOOP";
    While = 0x22, 2, "@WHILE";
    Next = 0x24, 1, "@NEXT";
    Break = 0x25, 1, "@BREAK";
    Continue = 0x26, 1, "@CONTINUE";
    Wait = 0x2a, 1, "@WAIT";
    Run = 0x2b, 0, "@RUN";
    Random = 0x2e, 3, "@RANDOM";
    Limit = 0x30, 4, "@LIMIT";
    Number = 0x32, 2, "@NUMBER";
    Numrand = 0x33, 1, "@NUMRAND";
    Numorder = 0x34, 1, "@NUMORDER";
    Popup = 0x3c, 1, "@POPUP";
    Popsel = 0x3d, 2, "@POPSEL";
    Bgmp = 0x41, 1, "@BGMP";
    Bgms = 0x42, 0, "@BGMS";
    Se = 0x45, 1, "@SE";
    Ses = 0x46, 0, "@SES";
    Movie = 0x49, 1, "@MOVIE";
    Bgset = 0x4c, 2, "@BGSET";
    Bgseto = 0x4d, 2, "@BGSETO";
    Bgback = 0x4f, 1, "@BGBACK";
    Bgpos = 0x50, 3, "@BGPOS";
    Bgposo = 0x51, 3, "@BGPOSO";
    Chset = 0x52, 6, "@CHSET";
    Chseto = 0x53, 6, "@CHSETO";
    Chcls = 0x56, 4, "@CHCLS";
    Chclso = 0x57, 4, "@CHCLSO";
    Spset = 0x5a, 6, "@SPSET";
    Spseto = 0x5b, 6, "@SPSETO";
    Spcls = 0x5e, 2, "@SPCLS";
    Spclso = 0x5f, 2, "@SPCLSO";
    Sppos = 0x62, 4, "@SPPOS";
    Spposo = 0x63, 4, "@SPPOSO";
    Spmove = 0x66, 4, "@SPMOVE";
    Spmoveo = 0x67, 4, "@SPMOVEO";
    Screff = 0x6b, 1, "@SCREFF";
    Spautodel = 0x6c, 1, "@SPAUTODEL";
    Evnt = 0x6e, 2, "@EVNT";
    Evntrnd = 0x70, 1, "@EVNTRND";
    Evntset = 0x72, 2, "@EVNTSET";
    Exit = 0x78, 0, "@EXIT";
    Gotitle = 0x7a, 0, "@GOTITLE";

}

#[derive(Debug, PartialEq, Eq)]
pub enum Value {
    Omitted,
    Integer(i32),
    Flag(bool),
    Text(String),
    Expression(String),
    Variable(u16),
}
#[derive(Debug)]
pub struct Operand {
    pub tag: u8,
    pub value: Value,
    pub indirect: Vec<(u8, u16)>,
}
fn string(input: &mut &[u8]) -> Result<String> {
    let len = usize::from(take::<1>(input)?[0]);
    let mut units = Vec::with_capacity(len);
    for _ in 0..len {
        units.push(u16::from_le_bytes(take(input)?))
    }
    String::from_utf16(&units).map_err(|_| invalid())
}
impl Operand {
    fn read(input: &mut &[u8]) -> Result<Self> {
        let [tag] = take(input)?;
        let mut indirect = Vec::new();
        let immediate = tag & 128 != 0;
        let value = match tag & 15 {
            0 => Value::Omitted,
            1 => Value::Expression(string(input)?),
            2 | 3 => {
                let base = if immediate {
                    Value::Integer(i32::from_be_bytes(take(input)?))
                } else {
                    Value::Variable(u16::from_be_bytes(take(input)?))
                };
                let mut current = tag;
                while current & 1 != 0 {
                    [current] = take(input)?;
                    indirect.push((current, u16::from_be_bytes(take(input)?)));
                }
                base
            }
            4 if immediate => Value::Flag(take::<1>(input)?[0] != 0),
            8 if immediate => Value::Text(string(input)?),
            4 | 8 => Value::Variable(u16::from_be_bytes(take(input)?)),
            _ => return Err(invalid()),
        };
        Ok(Self {
            tag,
            value,
            indirect,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Literal(usize),
    Computed,
}
#[derive(Debug)]
pub struct Instruction {
    pub pc: usize,
    pub end_pc: usize,
    pub opcode: Opcode,
    pub operands: Vec<Operand>,
    pub target: Option<Target>,
}
impl Instruction {
    pub fn message_end_pc(&self) -> Option<usize> {
        (self.opcode == Opcode::Cr).then_some(self.end_pc)
    }
    fn read(input: &mut &[u8], size: usize, table: OpcodeTable) -> Result<Self> {
        let pc = size - input.len();
        let opcode = Opcode::parse(take::<1>(input)?[0], table)?;
        let operands = (0..opcode.arity())
            .map(|_| Operand::read(input))
            .collect::<Result<Vec<_>>>()?;
        use Opcode::*;
        let slot = match opcode {
            Goto | Gosub | SilGoto | Next | Break | Continue | Select => Some(0),
            If | Elseif | While => Some(1),
            Loop => Some(4),
            _ => None,
        };
        let target = if let Some(i) = slot {
            let arg = &operands[i];
            Some(match arg.value {
                Value::Integer(n) if arg.indirect.is_empty() => Target::Literal(n as u32 as usize),
                Value::Omitted => return Err(invalid()),
                _ => Target::Computed,
            })
        } else {
            None
        };
        Ok(Self {
            pc,
            end_pc: size - input.len(),
            opcode,
            operands,
            target,
        })
    }
}
pub fn decode(input: &[u8]) -> Result<Vec<Instruction>> {
    decode_with(input, |_| None)
}
pub fn decode_with(mut input: &[u8], table: OpcodeTable) -> Result<Vec<Instruction>> {
    let size = input.len();
    let mut code = vec![];
    while !input.is_empty() {
        let pc = size - input.len();
        code.push(
            Instruction::read(&mut input, size, table)
                .map_err(|e| Error::other(format!("PC {pc}: {e}")))?,
        );
    }
    for i in &code {
        if let Some(Target::Literal(dest)) = i.target {
            check(dest == size || code.binary_search_by_key(&dest, |op| op.pc).is_ok())
                .map_err(|_| Error::other(format!("invalid target {dest} at PC {}", i.pc)))?;
        }
    }
    Ok(code)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn messages_and_branches() {
        let code = decode(&[2, 136, 1, 65, 0, 5, 21, 130, 0, 0, 0, 5]).unwrap();
        assert_eq!(code[0].operands[0].value, Value::Text("A".into()));
        assert_eq!(code[1].message_end_pc(), Some(6));
        assert_eq!(code[2].target, Some(Target::Literal(5)));
        assert!(decode(&[21, 130, 0, 0, 0, 2]).is_err());
    }
    #[test]
    fn malformed() {
        for b in [
            &[255][..],
            &[2, 136, 1, 65],
            &[2, 1, 1],
            &[21, 3, 0, 0, 2, 0],
            &[21, 0],
            &[2, 136, 1, 0, 216],
        ] {
            assert!(decode(b).is_err())
        }
    }
}
