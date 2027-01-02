//! System Aoi AGF. Pixels are packed top-down BGRA, including invisible RGB.
use crate::{check, invalid, size, vf2};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File},
    io::{self, Read, Result, Seek, SeekFrom},
    path::Path,
};

pub struct Raster {
    pub cell: [f32; 2],
    pub version: usize,
    pub width: usize,
    pub height: usize,
    pub frame: [usize; 2],
    pub origin: [f32; 2],
    pub reference: Option<String>,
    pub bgra: Vec<u8>,
}

fn take<'a>(src: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (head, tail) = src.split_at_checked(n).ok_or_else(invalid)?;
    *src = tail;
    Ok(head)
}

fn expand(mut src: &[u8], out: &mut [u8]) -> Result<()> {
    let mut used = 0;
    while !src.is_empty() {
        let cmd = size(take(&mut src, 4)?, 0);
        let (count, repeats) = match cmd & 255 {
            1 | 2 => (cmd >> 8, 1),
            3 => (cmd >> 16, (cmd >> 8) & 255),
            4 => (cmd >> 20, 1),
            _ => return Err(invalid()),
        };
        let bytes = count * 4;
        let len = bytes.checked_mul(repeats).ok_or_else(invalid)?;
        check(len > 0 && len <= out.len() - used)?;
        let end = used + len;
        match cmd & 255 {
            1 | 3 => {
                let pattern = take(&mut src, bytes)?;
                for chunk in out[used..end].chunks_exact_mut(bytes) {
                    chunk.copy_from_slice(pattern)
                }
            }
            2 => {
                let pixel = take(&mut src, 4)?;
                for dst in out[used..end].as_chunks_mut::<4>().0 {
                    dst.copy_from_slice(pixel)
                }
            }
            4 => {
                let back = ((cmd >> 8) & 4095) * 4;
                // AoiMemoryCopy uses memmove semantics on the zero-filled cell.
                check(back > 0 && back <= used)?;
                out.copy_within(used - back..used - back + len, used);
            }
            _ => unreachable!(),
        }
        used = end;
    }
    check(used == out.len())
}

fn pixel_bytes(w: usize, h: usize) -> Result<usize> {
    let n = w
        .checked_mul(h)
        .and_then(|x| x.checked_mul(4))
        .ok_or_else(invalid)?;
    check(n > 0 && n <= 256 << 20)?;
    Ok(n)
}

fn buffer(w: usize, h: usize) -> Result<Vec<u8>> {
    Ok(vec![0; pixel_bytes(w, h)?])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Header {
    pub cell: [f32; 2],
    pub version: usize,
    pub width: usize,
    pub height: usize,
    pub frame: [usize; 2],
    pub origin: [f32; 2],
    pub start: usize,
}

pub fn header_prefix(b: &[u8], total_len: usize) -> Result<Header> {
    check(b.len() >= 116 && &b[..4] == b"AGF\0" && size(b, 8) == total_len)?;
    let version = size(b, 4);
    let (w, h) = (size(b, 28), size(b, 32));
    pixel_bytes(w, h)?;
    let start = match version {
        1 if size(b, 24) == 92 => size(b, 12),
        2 if size(b, 24) == 100 && b.len() >= 124 => size(b, 16),
        _ => return Err(invalid()),
    };
    check(start >= 24 + size(b, 24) && start <= total_len)?;
    Ok(Header {
        cell: [56, 60].map(|offset| f32::from_bits(size(b, offset) as u32)),
        version,
        width: w,
        height: h,
        start,
        frame: [size(b, 36), size(b, 40)],
        origin: [
            f32::from_bits(size(b, 44) as u32),
            f32::from_bits(size(b, 48) as u32),
        ],
    })
}

pub fn header(b: &[u8]) -> Result<Header> {
    header_prefix(b, b.len())
}

/// Decode the stored plane. Use visit to resolve external reference images.
pub fn decode(b: &[u8]) -> Result<Raster> {
    let Header {
        cell,
        version,
        width: w,
        height: h,
        frame,
        origin,
        start,
    } = header(b)?;
    let mut bgra = vec![0; w * h * 4];
    let mut data = &b[start..];
    let reference = if version == 2 && size(b, 84) & 16 != 0 {
        let payload = take(&mut data, size(b, 108))?;
        let (units, tail) = data.as_chunks::<2>();
        check(tail.is_empty() && units.last() == Some(&[0, 0]))?;
        let text = String::from_utf16(
            &units[..units.len() - 1]
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>(),
        )
        .map_err(|_| invalid())?;
        let name = text.to_lowercase().replace('\\', "/");
        check(name.ends_with(".agf") && !name.contains(['\0', '\t', '\r', '\n']))?;
        data = payload;
        Some(name)
    } else {
        None
    };
    if version == 2 && size(b, 84) & 1 != 0 {
        let count = size(b, 88);
        check(count > 0 && count <= (start - 124) / 4)?;
        for i in 0..count {
            let record = data.get(size(b, 124 + 4 * i)..).ok_or_else(invalid)?;
            check(record.len() >= 40 && &record[4..8] == b"GRA\0")?;
            let x = size(record, 16);
            let y = size(record, 20);
            let right = size(record, 24);
            let bottom = size(record, 28);
            check(x < right && y < bottom && right <= w && bottom <= h)?;
            let pitch = (right - x).next_multiple_of(4);
            let mut tile = buffer(pitch, bottom - y)?;
            let mut src = data.get(size(record, 32)..).ok_or_else(invalid)?;
            expand(take(&mut src, size(record, 36))?, &mut tile)?;
            for (line, row) in tile.chunks_exact(pitch * 4).enumerate() {
                let row = &row[..(right - x) * 4];
                let pos = ((line + y) * w + x) * 4;
                bgra[pos..pos + row.len()].copy_from_slice(row);
            }
        }
    } else {
        expand(data, &mut bgra)?
    }
    Ok(Raster {
        cell,
        reference,
        version,
        width: w,
        height: h,
        frame,
        origin,
        bgra,
    })
}

impl Raster {
    /// Reference synthesis replaces only an all-zero DWORD, never every alpha-zero pixel.
    pub fn synthesize(&mut self, base: &Raster) -> Result<()> {
        check((self.width, self.height) == (base.width, base.height))?;
        for (dst, src) in self
            .bgra
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(base.bgra.as_chunks::<4>().0)
        {
            if *dst == [0; 4] {
                dst.copy_from_slice(src)
            }
        }
        Ok(())
    }
}

struct Location {
    file: std::rc::Rc<File>,
    offset: u64,
    len: usize,
}
impl Location {
    fn load(&self) -> Result<Vec<u8>> {
        let mut bytes = vec![0; self.len];
        let mut f = &*self.file;
        f.seek(SeekFrom::Start(self.offset))?;
        f.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}

/// Read only AGF extents. Keep update and language archives distinct.
pub fn visit(
    game: &Path,
    mut f: impl FnMut(&str, &str, &[u8], Raster, Option<&Raster>) -> Result<()>,
) -> Result<()> {
    vf2::verify(game)?;
    let paths = fs::read_dir(game)?
        .map(|e| e.map(|x| x.path()))
        .collect::<Result<Vec<_>>>()?;
    let mut resources = BTreeMap::new();
    for path in paths {
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("vfs"))
        {
            continue;
        }
        let file = File::open(&path)?;
        let index = vf2::Index::read(&file, file.metadata()?.len())?;
        let file = std::rc::Rc::new(file);
        let stem = path
            .file_stem()
            .and_then(|x| x.to_str())
            .ok_or_else(invalid)?;
        for entry in index.entries {
            let name = entry.name.replace('\\', "/").to_lowercase();
            if !name.ends_with(".agf") {
                continue;
            }
            let group = if entry.volume == 0 {
                stem
            } else {
                let stem = stem
                    .strip_suffix(char::from(entry.volume))
                    .ok_or_else(invalid)?;
                check(game.join(format!("{stem}.vfl")).is_file())?;
                stem
            }
            .to_lowercase();
            check(
                !name
                    .split('/')
                    .any(|s| s.is_empty() || matches!(s, "." | ".."))
                    && !name.contains(['\t', '\r', '\n']),
            )?;
            check(!group.contains(['\t', '\r', '\n']))?;
            check(
                resources
                    .insert(
                        (group, name),
                        Location {
                            file: file.clone(),
                            offset: entry.offset as u64,
                            len: entry.len,
                        },
                    )
                    .is_none(),
            )?;
        }
    }
    let mut cached: Option<((String, String), Raster)> = None;
    for ((group, name), loc) in &resources {
        let data = loc.load()?;
        let image =
            decode(&data).map_err(|e| io::Error::new(e.kind(), format!("{group}/{name}: {e}")))?;
        let base = if let Some(reference) = &image.reference {
            let key = (group.clone(), reference.clone());
            if cached.as_ref().is_none_or(|(k, _)| *k != key) {
                let mut seen = HashSet::from([name.clone()]);
                let mut next = Some(reference.clone());
                let mut result: Option<Raster> = None;
                while let Some(item) = next {
                    check(seen.insert(item.clone()))?;
                    let location =
                        resources
                            .get(&(group.clone(), item.clone()))
                            .ok_or_else(|| {
                                io::Error::other(format!("{group}/{name}: missing {item}"))
                            })?;
                    let layer = decode(&location.load()?)?;
                    next = layer.reference.clone();
                    if let Some(base) = &mut result {
                        base.synthesize(&layer)?
                    } else {
                        result = Some(layer)
                    }
                }
                let base = result.unwrap();
                cached = Some((key, base));
            }
            cached.as_ref().map(|(_, b)| b)
        } else {
            None
        };
        f(group, name, &data, image, base)?;
    }
    Ok(())
}
