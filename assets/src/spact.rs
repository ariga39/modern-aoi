//! Inventory of Shift-JIS SpAct timelines. Timeline slots may be sparse.
use crate::{check, invalid};
use std::{collections::BTreeSet, io::Result};
#[derive(Debug)]
pub struct Inventory {
    pub offset: [i32; 2],
    pub slots: u32,
    pub timelines: BTreeSet<u32>,
    pub sprites: usize,
    pub actions: usize,
}
#[derive(Debug)]
pub struct Script {
    pub inventory: Inventory,
    pub tracks: std::collections::BTreeMap<u32, Vec<String>>,
}
fn fields<const N: usize>(line: Option<&str>, key: &str) -> Result<[i32; N]> {
    let mut words = line.ok_or_else(invalid)?.split_ascii_whitespace();
    check(words.next() == Some(key))?;
    let mut values = [0; N];
    for v in &mut values {
        *v = words
            .next()
            .ok_or_else(invalid)?
            .parse()
            .map_err(|_| invalid())?
    }
    check(words.next().is_none())?;
    Ok(values)
}
pub fn parse(data: &[u8]) -> Result<Inventory> {
    Ok(script(data)?.inventory)
}
pub fn script(data: &[u8]) -> Result<Script> {
    let mut tracks = std::collections::BTreeMap::new();
    let mut current = 0;
    let text = encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(data)
        .ok_or_else(invalid)?;
    let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
    check(lines.next().is_some_and(|s| s.starts_with(";SpAct")))?;
    check(fields(lines.next(), "VER")? == [100])?;
    let offset = fields(lines.next(), "OFFSET")?;
    let [max] = fields(lines.next(), "TLMAX")?;
    check(max > 0)?;
    let mut out = Inventory {
        offset,
        slots: max as u32,
        timelines: BTreeSet::new(),
        sprites: 0,
        actions: 0,
    };
    for line in lines {
        let mut words = line.split_ascii_whitespace();
        match words.next() {
            Some("TL") => {
                let [id, _, _] = fields(Some(line), "TL")?;
                check((0..max).contains(&id) && out.timelines.insert(id as u32))?;
                current = id as u32;
                tracks.insert(current, Vec::new());
                continue;
            }
            Some("SP") => {
                check(
                    words.next().and_then(|n| n.parse::<i32>().ok()).is_some()
                        && words.next().is_some(),
                )?;
                out.sprites += 1;
            }
            Some("FREE" | "VOICE" | "WAVE" | "WAIT" | "NEXT" | "PLAY" | "TLPLAY") => {}
            _ => return Err(invalid()),
        }
        check(!out.timelines.is_empty())?;
        tracks
            .get_mut(&current)
            .ok_or_else(invalid)?
            .push(line.to_owned());
        out.actions += 1;
    }
    check(!out.timelines.is_empty())?;
    Ok(Script {
        inventory: out,
        tracks,
    })
}
#[cfg(test)]
mod tests {
    #[test]
    fn sparse() {
        let s = ";SpAct\nVER 100\nOFFSET -1 0\nTLMAX 3\nTL 2 1 1\nSP 0 POS 1 2";
        assert_eq!(super::parse(s.as_bytes()).unwrap().sprites, 1);
        assert!(super::parse(format!("{s}\nTL 3 0 0").as_bytes()).is_err());
    }
}
