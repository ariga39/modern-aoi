//! Decimal, zero-based frame lists. Each entry occupies one playback interval.
use crate::{check, invalid};
use std::io::Result;

#[derive(Debug, PartialEq, Eq)]
pub struct FrameList(Vec<u32>);

impl FrameList {
    /// Sheets without an explicit frame list play in row-major order.
    pub fn grid(columns: u16, rows: u16) -> Result<Self> {
        let count = columns.checked_mul(rows).ok_or_else(invalid)?;
        check(count > 0)?;
        Ok(Self((0..u32::from(count)).collect()))
    }

    pub fn frames(&self) -> &[u32] {
        &self.0
    }

    pub fn parse(bytes: &[u8], cells: u32) -> Result<Self> {
        let mut frames = Vec::new();
        for token in bytes
            .split(u8::is_ascii_whitespace)
            .filter(|s| !s.is_empty())
        {
            check(token.iter().all(u8::is_ascii_digit))?;
            let index = std::str::from_utf8(token)
                .map_err(|_| invalid())?
                .parse()
                .map_err(|_| invalid())?;
            check(index < cells)?;
            frames.push(index);
        }
        check(!frames.is_empty())?;
        Ok(Self(frames))
    }

    pub fn frame(&self, elapsed: u64, interval: u32, looping: bool) -> u32 {
        let step = elapsed / u64::from(interval.max(1));
        let count = self.0.len() as u64;
        self.0[if looping {
            step % count
        } else {
            step.min(count - 1)
        } as usize]
    }
}

#[test]
fn frame_order_and_timing() {
    let list = FrameList::parse(b" 2 0\t0\r\n1 ", 3).unwrap();
    assert_eq!(
        (0..9).map(|t| list.frame(t, 2, true)).collect::<Vec<_>>(),
        [2, 2, 0, 0, 0, 0, 1, 1, 2]
    );
    assert_eq!(list.frame(u64::MAX, 0, false), 1);
    for bad in ["", " ", "3", "-1", "+1", "0,1", "4294967296", ";SpAct/VER"] {
        assert!(FrameList::parse(bad.as_bytes(), 3).is_err());
    }
}
