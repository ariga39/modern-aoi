//! VF 2.0 volume indexes and VL 2.0 split-volume directories.
use super::{check, invalid, size, word};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Result},
    path::Path,
};

#[derive(Debug, PartialEq, Eq, Hash, Clone)]
pub struct Entry {
    pub name: String,
    pub volume: u8,
    pub(crate) offset: usize,
    pub(crate) len: usize,
}

impl Entry {
    /// Absolute byte offset and length in the physical VF volume.
    pub fn extent(&self) -> (u32, u32) {
        (self.offset as u32, self.len as u32)
    }
}

pub struct Index {
    pub list: bool,
    pub entries: Vec<Entry>,
}

impl Index {
    pub fn read(mut input: impl Read, file_len: u64) -> Result<Self> {
        let mut header = [0; 16];
        input.read_exact(&mut header)?;
        let list = match &header[..4] {
            b"VL\0\x02" => true,
            b"VF\0\x02" => false,
            _ => return Err(invalid()),
        };
        let total = size(&header, 12);
        let bytes = word(&header, 4) as usize * 23;
        check(
            total as u64 == file_len
                && word(&header, 6) == 23
                && size(&header, 8) == bytes
                && total >= 24 + bytes,
        )?;
        let mut records = vec![0; bytes + 8];
        input.read_exact(&mut records)?;
        let count = size(&records, bytes);
        check(count <= (total - 24 - bytes) / 2)?;
        let end = 24 + bytes + count * 2;
        check(!list || end == total)?;
        let mut raw = Vec::new();
        input.take((count * 2) as u64).read_to_end(&mut raw)?;
        check(raw.len() == count * 2)?;
        let names: Vec<_> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(u16::from_le_bytes)
            .collect();
        let mut entries = Vec::new();
        for r in records[..bytes].as_chunks::<23>().0 {
            let tail = names.get(size(r, 0)..).ok_or_else(invalid)?;
            let n = tail.iter().position(|&x| x == 0).ok_or_else(invalid)?;
            let name = String::from_utf16(&tail[..n]).map_err(|_| invalid())?;
            let offset = size(r, 10);
            let len = size(r, 14);
            let volume = r[22];
            check(
                n > 0
                    && len == size(r, 18)
                    && (volume.is_ascii_uppercase() || (!list && volume == 0)),
            )?;
            let stop = offset.checked_add(len).ok_or_else(invalid)?;
            check(stop <= u32::MAX as usize && (list || (offset >= end && stop <= total)))?;
            entries.push(Entry {
                name,
                volume,
                offset,
                len,
            });
        }
        Ok(Self { list, entries })
    }
    fn open(path: &Path) -> Result<Self> {
        let f = File::open(path)?;
        Self::read(&f, f.metadata()?.len())
    }
}

/// A VL entry must match the local volume directory before slicing.
pub struct Volume<'a> {
    data: &'a [u8],
    entries: HashSet<Entry>,
}
impl<'a> Volume<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        let index = Index::read(data, data.len() as u64)?;
        check(!index.list)?;
        Ok(Self {
            data,
            entries: index.entries.into_iter().collect(),
        })
    }
    pub fn extract(&self, entry: &Entry) -> Result<&'a [u8]> {
        let e = self.entries.get(entry).ok_or_else(invalid)?;
        Ok(&self.data[e.offset..e.offset + e.len])
    }
}

pub fn detected(dir: &Path) -> Result<bool> {
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("vfs"))
        {
            let mut magic = [0; 4];
            if File::open(path)?.read_exact(&mut magic).is_ok() && magic == *b"VF\0\x02" {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn verify(dir: &Path) -> Result<(usize, usize)> {
    let (mut volumes, mut lists) = (0, 0);
    for item in std::fs::read_dir(dir)? {
        let path = item?.path();
        let ext = path.extension().unwrap_or_default();
        let list = ext.eq_ignore_ascii_case("vfl");
        if !list && !ext.eq_ignore_ascii_case("vfs") {
            continue;
        }
        let index = Index::open(&path)?;
        check(index.list == list)?;
        if !list {
            volumes += 1;
            continue;
        }
        lists += 1;
        let mut tables = std::collections::HashMap::new();
        for entry in index.entries {
            if let std::collections::hash_map::Entry::Vacant(slot) = tables.entry(entry.volume) {
                let mut stem = path.file_stem().ok_or_else(invalid)?.to_owned();
                stem.push(format!("{}.vfs", char::from(entry.volume)));
                let volume = Index::open(&path.with_file_name(stem))?;
                check(!volume.list)?;
                slot.insert(volume.entries.into_iter().collect::<HashSet<_>>());
            }
            check(tables[&entry.volume].contains(&entry))?;
        }
    }
    Ok((volumes, lists))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(list: bool) -> Vec<u8> {
        let mut b = vec![0; 53];
        b[..4].copy_from_slice(if list { b"VL\0\x02" } else { b"VF\0\x02" });
        b[4] = 1;
        b[6] = 23;
        b[8] = 23;
        b[26] = 53;
        b[30] = 2;
        b[34] = 2;
        b[38] = b'A';
        b[39] = 3;
        b[47..51].copy_from_slice(&[0x3d, 0xd8, 0, 0xde]);
        if !list {
            b.extend([7, 8])
        }
        b[12] = b.len() as u8;
        b
    }
    #[test]
    fn split() {
        let list = fixture(true);
        let mut index = Index::read(&list[..], 53).unwrap();
        let bytes = fixture(false);
        let v = Volume::parse(&bytes).unwrap();
        let e = &mut index.entries[0];
        assert_eq!(e.name, "😀");
        assert_eq!(v.extract(e).unwrap(), [7, 8]);
        e.volume = b'B';
        assert!(v.extract(e).is_err());
        assert!(Volume::parse(&list).is_err());
    }
    #[test]
    fn corrupt() {
        for i in [0, 4, 6, 8, 12, 16, 26, 30, 34, 38, 39, 50, 51] {
            let mut b = fixture(false);
            b[i] = 255;
            assert!(Volume::parse(&b).is_err(), "{i}");
        }
        let b = fixture(false);
        for i in 0..b.len() {
            assert!(Volume::parse(&b[..i]).is_err())
        }
    }
}
