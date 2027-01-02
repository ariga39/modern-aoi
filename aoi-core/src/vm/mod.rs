#[derive(Debug, Clone, serde::Serialize)]
pub struct Location {
    pub script: String,
    pub pc: u32,
}
pub use aoi_assets::aoimy01::{Instruction, Opcode, Operand, Target, Value};
pub mod calc;
pub mod prng;
pub mod runtime;
mod tokens;
