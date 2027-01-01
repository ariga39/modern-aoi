//! SystemAoi object tables. String offsets are bytes relative to the pool.
use crate::{check, invalid, size};
use std::io::Result;

#[derive(Debug, PartialEq, Eq)]
pub enum Cell {
    Int(i32),
    Text(String),
}
pub struct Table {
    columns: usize,
    cells: Vec<Cell>,
}
impl Table {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let end = bytes.len().checked_sub(8).ok_or_else(invalid)?;
        let columns = size(bytes, end);
        let count = size(bytes, end + 4);
        check(
            columns > 0
                && count.is_multiple_of(columns)
                && columns <= end
                && count <= (end - columns) / 4,
        )?;
        let (body, types) = bytes[..end].split_at(end - columns);
        check(body.len().is_multiple_of(4) && types.iter().all(|t| matches!(t, 1 | 255)))?;
        let (matrix, pool) = body.split_at(count * 4);
        let pool: Vec<_> = pool
            .as_chunks::<2>()
            .0
            .iter()
            .map(|v| !u16::from_le_bytes(*v))
            .collect();
        let mut cells = Vec::with_capacity(count);
        for (i, v) in matrix.as_chunks::<4>().0.iter().enumerate() {
            let value = !u32::from_le_bytes(*v);
            cells.push(if types[i % columns] == 255 {
                check(value % 2 == 0)?;
                let tail = pool.get(value as usize / 2..).ok_or_else(invalid)?;
                let len = tail.iter().position(|&x| x == 0).ok_or_else(invalid)?;
                Cell::Text(String::from_utf16(&tail[..len]).map_err(|_| invalid())?)
            } else {
                Cell::Int(value as i32)
            });
        }
        Ok(Self { cells, columns })
    }
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[Cell]> {
        self.cells.chunks_exact(self.columns)
    }
    pub fn get(&self, row: usize, column: usize) -> Option<&Cell> {
        self.rows().nth(row)?.get(column)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_table() {
        let mut data = vec![];
        for n in [(-2i32) as u32, 0, 65, 0] {
            data.extend((!n).to_le_bytes())
        }
        data.extend([1, 255, 2, 0, 0, 0, 2, 0, 0, 0]);
        let t = Table::parse(&data).unwrap();
        assert_eq!(t.get(0, 0), Some(&Cell::Int(-2)));
        assert_eq!(t.get(0, 1), Some(&Cell::Text("A".into())));
        assert_eq!(t.get(1, 0), None);
        assert_eq!(t.get(0, 2), None);
        for i in 0..data.len() {
            assert!(Table::parse(&data[..i]).is_err())
        }
        for off in [1u32, 8, 100] {
            data[4..8].copy_from_slice(&(!off).to_le_bytes());
            assert!(Table::parse(&data).is_err())
        }
    }
}
