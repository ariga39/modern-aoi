/// Parse a complete PgsvTd dialogue tag. Unknown size slots use the measured cell height.
pub fn dialogue_tag(tag: &str) -> Option<Option<usize>> {
    let inner = tag.strip_prefix("[f")?.strip_suffix("u]")?;
    let (font, style) = inner.split_at_checked(1)?;
    let (size, edge) = style.split_once('e')?;
    if !font.as_bytes()[0].is_ascii_digit()
        || edge.len() != 1
        || !edge.as_bytes()[0].is_ascii_digit()
    {
        return None;
    }
    let (kind, n) = size.split_at_checked(1)?;
    if !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    match kind {
        "S" => Some(Some(n.parse::<usize>().ok()?.clamp(16, 64))),
        "s" if n.len() == 1 => Some((n == "6").then_some(28)),
        _ => None,
    }
}
pub mod agf;
pub mod agf_pack;
pub mod battle_map;
pub mod spani;
pub mod vf2;
use std::io::{Error, ErrorKind, Read, Result, Write};

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidData, "invalid or unsupported Aoi data")
}
fn check(ok: bool) -> Result<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}
fn word(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn size(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize
}

pub fn archive(b: &[u8]) -> Result<Vec<(String, &[u8])>> {
    check(b.len() >= 16 && &b[..4] == b"VF\x01\x01" && word(b, 6) == 32 && size(b, 12) == b.len())?;
    let len = word(b, 4) as usize * 32;
    check(size(b, 8) == len && b.len() >= 16 + len)?;
    b[16..16 + len]
        .as_chunks::<32>()
        .0
        .iter()
        .map(|e| {
            let end = e[..13].iter().position(|&x| x == 0).ok_or_else(invalid)?;
            let name = encoding_rs::SHIFT_JIS
                .decode_without_bom_handling_and_without_replacement(&e[..end])
                .ok_or_else(invalid)?
                .into_owned();
            let start = size(e, 19);
            let n = size(e, 23);
            check(start >= 16 + len && n == size(e, 27) && e[31] == 0)?;
            let data = b
                .get(start..)
                .and_then(|d| d.get(..n))
                .ok_or_else(invalid)?;
            Ok((name, data))
        })
        .collect()
}

#[derive(Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub origin: [u16; 2],
    pub tile: [u16; 2],
    pub key: Option<u16>,
    pub pixels: Vec<u16>,
}
impl Image {
    fn new(width: usize, height: usize) -> Result<Self> {
        // Limit allocations from untrusted headers.
        check(width > 0 && height > 0 && width <= 16_777_216 / height)?;
        Ok(Self {
            width,
            height,
            origin: [0; 2],
            tile: [0; 2],
            key: None,
            pixels: vec![0; width * height],
        })
    }
    pub fn write_png(&self, out: impl Write) -> Result<()> {
        let mut enc = png::Encoder::new(out, self.width as u32, self.height as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let rgba: Vec<_> = self
            .pixels
            .iter()
            .flat_map(|&p| {
                let c = |shift: u32| (((p >> shift) & 31) * 255 / 31) as u8;
                [
                    c(10),
                    c(5),
                    c(0),
                    if Some(p & 0x7fff) == self.key {
                        0
                    } else if p & 0x8000 != 0 {
                        128
                    } else {
                        255
                    },
                ]
            })
            .collect();
        let mut writer = enc.write_header()?;
        writer.write_image_data(&rgba)?;
        writer.finish()?;
        Ok(())
    }
}

pub fn decode(b: &[u8]) -> Result<Image> {
    if b.starts_with(b"BM") {
        return bmp(b);
    }
    check(
        b.len() >= 88
            && &b[..4] == b"RIFF"
            && matches!(&b[8..16], b"IPH\0fmt " | b"IPH fmt " | b"IPG\0fmt ")
            && size(b, 16) == 36
            && size(b, 20) == 0x30003
            && &b[56..60] == b"bmp "
            && size(b, 60) == b.len() - 56
            && word(b, 80) == 16,
    )?;
    let mut img = Image::new(word(b, 64).into(), word(b, 66).into())?;
    img.origin = [word(b, 72), word(b, 74)];
    img.tile = [word(b, 76), word(b, 78)];
    img.key = match word(b, 84) {
        0xffff => None,
        k => Some(k),
    };
    let mut data = &b[88..];
    let packed = word(b, 82);
    check(packed <= 1)?;
    for row in img.pixels.chunks_exact_mut(img.width) {
        if packed == 0 {
            raw(&mut data, row)?
        } else {
            scanline(&mut data, row)?
        }
    }
    Ok(img)
}

fn take<const N: usize>(data: &mut &[u8]) -> Result<[u8; N]> {
    let mut buf = [0; N];
    data.read_exact(&mut buf)?;
    Ok(buf)
}
fn raw(data: &mut &[u8], row: &mut [u16]) -> Result<()> {
    for p in row {
        *p = u16::from_le_bytes(take(data)?)
    }
    Ok(())
}
fn scanline(data: &mut &[u8], row: &mut [u16]) -> Result<()> {
    if take::<1>(data)? == [0] {
        raw(data, row)?;
        check(take::<1>(data)? == [255])?;
    } else {
        let mut rest = &mut *row;
        let mut prev = 0u16;
        loop {
            let [op] = take(data)?;
            let count = match op {
                255 => break,
                // Runs store a little-endian word. Literal words are big-endian.
                254 => {
                    let [n, lo, hi] = take(data)?;
                    prev = u16::from_le_bytes([lo, hi]);
                    n as usize + 1
                }
                128..=253 => {
                    // Base-five digits encode R, G, B deltas in -2..=2.
                    let d = i32::from(op & 127);
                    let component = |shift: u32, div: i32| {
                        (i32::from((prev >> shift) & 31) + d / div % 5 - 2) << shift
                    };
                    prev = (component(10, 1) | component(5, 5) | component(0, 25)) as u16;
                    1
                }
                _ => {
                    prev = u16::from_be_bytes([op, take::<1>(data)?[0]]);
                    1
                }
            };
            let (run, tail) = rest.split_at_mut_checked(count).ok_or_else(invalid)?;
            rest = tail;
            run.fill(prev);
        }
        check(rest.is_empty())?;
    }
    // A separate RLE stream restores bit 15, six pixels per mask byte.
    if take::<1>(data)? == [0] {
        return check(take::<1>(data)? == [255]);
    }
    let mut chunks = row.chunks_mut(6);
    loop {
        let [op] = take(data)?;
        if op == 255 {
            break;
        }
        let count = if op >= 128 {
            usize::from(take::<1>(data)?[0]) + 1
        } else {
            1
        };
        for _ in 0..count {
            for (i, p) in chunks.next().ok_or_else(invalid)?.iter_mut().enumerate() {
                if op & (32 >> i) != 0 {
                    *p |= 0x8000
                }
            }
        }
    }
    check(chunks.next().is_none())
}

fn bmp(b: &[u8]) -> Result<Image> {
    check(b.len() >= 54 && size(b, 14) == 40 && word(b, 26) == 1 && size(b, 30) == 0)?;
    let bits = usize::from(word(b, 28));
    check(matches!(bits, 1 | 4 | 8 | 24))?;
    let mut img = Image::new(size(b, 18), size(b, 22))?;
    let offset = size(b, 10);
    let stride = (img.width * bits).div_ceil(32) * 4;
    check(offset >= 54 && offset <= b.len() && b.len() - offset >= stride * img.height)?;
    let color =
        |v: &[u8]| u16::from(v[2] >> 3) << 10 | u16::from(v[1] >> 3) << 5 | u16::from(v[0] >> 3);
    let palette = &b[54..offset];
    for (row, src) in img
        .pixels
        .chunks_mut(img.width)
        .rev()
        .zip(b[offset..].chunks_exact(stride))
    {
        for (x, p) in row.iter_mut().enumerate() {
            *p = if bits == 24 {
                color(&src[x * 3..])
            } else {
                let idx = (usize::from(src[x * bits / 8]) >> (8 - bits - x * bits % 8))
                    & ((1 << bits) - 1);
                color(palette.get(idx * 4..idx * 4 + 4).ok_or_else(invalid)?)
            };
        }
    }
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_encodings() {
        let mut row = [0; 3];
        // Literal, red +1, then blue +1.
        scanline(&mut &[1, 0x04, 0x21, 191, 215, 255, 0, 255][..], &mut row).unwrap();
        assert_eq!(row, [0x421, 0x821, 0x822]);
        scanline(
            &mut &[0, 1, 0, 2, 0, 3, 0, 255, 1, 0x90, 0, 255][..],
            &mut row,
        )
        .unwrap();
        assert_eq!(row, [1, 0x8002, 3]);
        for bad in [
            &[1, 255][..],
            &[1, 254, 4, 0, 0],
            &[1, 254, 2, 0, 0, 255, 1, 255],
            &[0, 1],
        ] {
            assert!(scanline(&mut &bad[..], &mut row).is_err());
        }
    }
}
pub mod context;
pub mod hd;
pub mod profile;

pub mod aoimy01;
pub mod obj;
pub mod save_codec;
pub mod script;
pub mod spact;
pub mod vfs_mount;
