//! Wide-character AOIMY01 directories.
use crate::{check, invalid};
use std::io::Result;
mod bytecode;
pub use bytecode::*;

fn transform(data: &mut [u8], offset: u32) {
    for (i, byte) in data.iter_mut().enumerate() {
        let address = offset.wrapping_add(i as u32);
        let base = address.wrapping_sub(0x5cc8_e9d7);
        let mut state = 0xa337_1629u32;
        for shift in (0..32).step_by(4) {
            let nibble = (address >> shift) & 15;
            state = state.rotate_right(nibble + 1).wrapping_add(base);
        }
        *byte ^= (state >> (address & 15)) as u8;
    }
}
impl Entry<'_> {
    pub fn instructions(&self) -> Result<Vec<Instruction>> {
        self.instructions_with(|_| None)
    }
    pub fn instructions_with(&self, table: OpcodeTable) -> Result<Vec<Instruction>> {
        let mut body = self.data.to_vec();
        transform(&mut body, self.offset as u32);
        decode_with(&body, table)
    }
}
pub struct Entry<'a> {
    pub name: String,
    pub offset: usize,
    pub data: &'a [u8],
}
fn number(b: &[u8]) -> usize {
    u32::from_be_bytes(b[..4].try_into().unwrap()) as usize
}
pub fn directory(data: &[u8]) -> Result<Vec<Entry<'_>>> {
    check(data.len() >= 24 && &data[..16] == b"A\0O\0I\0M\0Y\x000\x001\0\0\0")?;
    let count = number(&data[16..]);
    check(count <= (data.len() - 24) / 40)?;
    let end = 24 + count * 40;
    let mut entries = Vec::with_capacity(count);
    for r in data[24..end].as_chunks::<40>().0 {
        let units: Vec<_> = r[..32]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|x| u16::from_le_bytes(*x))
            .take_while(|&x| x != 0)
            .collect();
        let name = String::from_utf16(&units).map_err(|_| invalid())?;
        let offset = number(&r[32..]);
        let len = number(&r[36..]);
        check(!name.is_empty() && offset >= end)?;
        let data = data
            .get(offset..)
            .and_then(|tail| tail.get(..len))
            .ok_or_else(invalid)?;
        entries.push(Entry { name, offset, data });
    }
    Ok(entries)
}
#[cfg(test)]
mod tests {
    #[test]
    fn stream_round_trip() {
        let mut sample = [0; 8];
        super::transform(&mut sample, 0);
        assert_eq!(sample, [0x3b, 0xd9, 0xfb, 0xa1, 0x19, 0xbf, 0x2c, 0x09]);
        let mut data = [0; 32];
        super::transform(&mut data, 0xffff_fff0);
        assert_ne!(data, [0; 32]);
        super::transform(&mut data, 0xffff_fff0);
        assert_eq!(data, [0; 32]);
    }
    #[test]
    fn bounds() {
        let mut b: Vec<_> = "AOIMY01\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        b.resize(65, 0);
        b[19] = 1;
        b[24] = 65;
        b[59] = 64;
        b[63] = 1;
        assert_eq!(super::directory(&b).unwrap()[0].name, "A");
        for i in 0..b.len() {
            assert!(super::directory(&b[..i]).is_err())
        }
        b[59] = 63;
        assert!(super::directory(&b).is_err());
    }
}
