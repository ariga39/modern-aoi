// A 3x2 bottom-up RGB bitmap with a full palette for indexed formats.
pub fn bitmap(bits: u16) -> Vec<u8> {
    let colors = if bits == 24 { 0 } else { 1usize << bits };
    let start = 54 + 4 * colors;
    let stride = if bits == 24 { 12 } else { 4 };
    let len = start + 2 * stride;
    let mut b = vec![0; len];
    b[..2].copy_from_slice(b"BM");
    for (pos, value) in [
        (2, len),
        (10, start),
        (14, 40),
        (18, 3),
        (22, 2),
        (34, stride * 2),
    ] {
        b[pos..pos + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    b[26] = 1;
    b[28] = bits as u8;
    if bits == 24 {
        b[start..start + 9].copy_from_slice(&[0, 0, 255, 255, 0, 0, 0, 0, 255]);
        b[start + stride..start + stride + 9].copy_from_slice(&[255, 0, 0, 0, 0, 255, 255, 0, 0]);
    } else {
        b[54] = 255;
        b[60] = 255;
        b[start] = 1 << (8 - bits);
        if bits == 1 {
            b[start] |= 0x20
        } else {
            b[start + bits as usize / 4] = 1 << (8 - bits)
        }
        let bit = bits as usize;
        b[start + stride + bit / 8] = 1 << (8 - bit - bit % 8);
    }
    b
}

pub fn iph() -> Vec<u8> {
    let mut b = vec![0; 88];
    b[..24].copy_from_slice(b"RIFF8\0\0\0IPH fmt $\0\0\0\x03\0\x03\0");
    b[56..60].copy_from_slice(b"bmp ");
    b[64] = 3;
    b[66] = 1;
    b[72] = 169;
    b[76] = 3;
    b[78] = 1;
    b[80] = 16;
    b[82] = 1;
    b[84] = 31;
    b.extend([1, 0, 31, 254, 1, 0, 124, 255, 1, 0b110000, 255]);
    b[60] = (b.len() - 56) as u8;
    b
}
