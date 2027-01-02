fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

// Static range model. The frequency table is stored in reverse symbol order.
pub fn range_decode(src: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut cumulative = [0u32; 258];
    for (i, &freq) in src.get(..256)?.iter().rev().enumerate() {
        cumulative[i + 1] = cumulative[i] + u32::from(freq);
    }
    cumulative[257] = cumulative[256] + 1;
    let mut code = u32::from_be_bytes(src.get(256..260)?.try_into().ok()?);
    let mut input = src[260..].iter();
    let (mut low, mut range) = (0u32, u32::MAX);
    let mut out = Vec::new();
    loop {
        let unit = range.checked_div(cumulative[257])?;
        let index = code.wrapping_sub(low).checked_div(unit)?;
        let symbol = cumulative.partition_point(|&c| c <= index) - 1;
        if symbol == 256 {
            return (input.len() <= 2).then_some(out);
        }
        if symbol > 256 || out.len() >= limit {
            return None;
        }
        out.push(symbol as u8);
        low = low.wrapping_add(unit * cumulative[symbol]);
        range = unit * (cumulative[symbol + 1] - cumulative[symbol]);
        for normalize in [false, true] {
            while if normalize {
                range < 65536
            } else {
                low ^ low.wrapping_add(range) < 1 << 24
            } {
                if normalize {
                    range = 65536 - (low & 65535)
                }
                code = (code << 8) | u32::from(*input.next()?);
                low <<= 8;
                range <<= 8;
            }
        }
    }
}

/// Decode a save block with a trusted, title-defined output size.
pub fn unpack(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut src = data.get(21..)?;
    if word(data, 0) != size
        || word(data, 4) != data.len()
        || word(data, 8) != size
        || word(data, 12) != 0
        || word(data, 16) != src.len()
    {
        return None;
    }
    let decoded;
    let method = data[20];
    if method & 128 != 0 {
        decoded = range_decode(src, size.checked_mul(2)?)?;
        src = &decoded;
    }
    if method & 127 == 0 {
        return (src.len() == size).then(|| src.to_vec());
    }
    let mut out = Vec::with_capacity(size);
    while !src.is_empty() {
        let tag = usize::from(src[0]);
        src = &src[1..];
        match method & 127 {
            1 if tag <= 4 => {
                let count = usize::from(*src.first()?);
                src = &src[1..];
                let (width, repeats) = if tag == 0 { (count, 1) } else { (tag, count) };
                let (pattern, rest) = src.split_at_checked(width)?;
                for _ in 0..repeats {
                    out.extend_from_slice(pattern)
                }
                src = rest;
            }
            2 if tag == 0 => {
                let (back, rest) = src.split_at_checked(3)?;
                let distance = usize::from(u16::from_le_bytes([back[0], back[1]]));
                if distance == 0 || distance > out.len() || back[2] == 0 {
                    return None;
                }
                for _ in 0..back[2] {
                    out.push(out[out.len() - distance])
                }
                src = rest;
            }
            2 => {
                let (literal, rest) = src.split_at_checked(tag)?;
                out.extend_from_slice(literal);
                src = rest;
            }
            _ => return None,
        }
        if out.len() > size {
            return None;
        }
    }
    (out.len() == size).then_some(out)
}
