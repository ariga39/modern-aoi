//! CP932 battle map records. Point numbers address cells independently of file order.
use crate::{check, invalid};
use std::io::Result;

pub const SIDE: usize = 15;
pub const COUNT: usize = SIDE * SIDE;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub used: bool,
    pub ally: i32,
    pub enemy: i32,
    pub object: i32,
    pub goal: i32,
    pub terrain: i32,
    pub height: i16,
    pub prop: i32,
    pub prop_height: i16,
    pub triggers: Option<Triggers>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Triggers {
    pub movement_flag: i32,
    pub prop_flag: i32,
    pub movement_event: i32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Map {
    pub background: u32,
    pub raster: u32,
    pub plane: i32,
    pub colors: [Option<u32>; 2],
    pub points: [Point; COUNT],
}

fn color(bytes: &[i32]) -> Result<Option<u32>> {
    let mut packed = 0;
    let mut present = false;
    for &n in bytes {
        packed <<= 8;
        if n >= 0 {
            packed |= u32::from(u8::try_from(n).map_err(|_| invalid())?);
            present = true;
        }
    }
    Ok(present.then_some(packed))
}

impl Map {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let text = encoding_rs::SHIFT_JIS
            .decode_without_bom_handling_and_without_replacement(bytes)
            .ok_or_else(invalid)?;
        let mut rows = text
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with(';'));
        let mut record = |tag: &str| -> Result<Vec<i32>> {
            let mut fields = rows.next().ok_or_else(invalid)?.split_ascii_whitespace();
            check(fields.next() == Some(tag))?;
            fields
                .take(14)
                .map(|v| v.parse().map_err(|_| invalid()))
                .collect()
        };
        check(record("VER")? == [100])?;
        let [background, raster]: [i32; 2] = record("PIC")?.try_into().map_err(|_| invalid())?;
        let plane = record("PLA")?;
        check(plane.len() == 9)?;
        let mut points = [Point::default(); COUNT];
        let mut seen = [false; COUNT];
        for _ in 0..COUNT {
            let fields = record("PT")?;
            let &[
                index,
                used,
                ally,
                enemy,
                object,
                goal,
                terrain,
                height,
                prop,
                prop_height,
                ref tail @ ..,
            ] = fields.as_slice()
            else {
                return Err(invalid());
            };
            let i = usize::try_from(index).map_err(|_| invalid())?;
            check(i < COUNT && !seen[i])?;
            seen[i] = true;
            let triggers = match *tail {
                [] => None,
                [movement_flag, prop_flag, movement_event] => Some(Triggers {
                    movement_flag,
                    prop_flag,
                    movement_event,
                }),
                _ => return Err(invalid()),
            };
            points[i] = Point {
                used: used != 0,
                ally,
                enemy,
                object,
                goal,
                terrain,
                height: height.try_into().map_err(|_| invalid())?,
                prop,
                prop_height: prop_height.try_into().map_err(|_| invalid())?,
                triggers,
            };
        }
        check(rows.next().is_none())?;
        Ok(Self {
            background: background.try_into().map_err(|_| invalid())?,
            raster: raster.try_into().map_err(|_| invalid())?,
            plane: plane[0],
            colors: [color(&plane[1..5])?, color(&plane[5..9])?],
            points,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write;

    fn fixture(tail: &str) -> String {
        let mut text = String::from("; test\r\nVER 100\nPIC 2 7\nPLA 2 1 2 3 4 -1 -1 -1 -1\n");
        for i in (0..COUNT).rev() {
            writeln!(text, "PT {i} 1 2 3 4 5 6 7 {i} 9{tail}").unwrap();
        }
        text
    }

    #[test]
    fn widths_and_bindings() {
        for tail in ["", " 10 11 12"] {
            let map = Map::parse(fixture(tail).as_bytes()).unwrap();
            assert_eq!((map.background, map.raster, map.plane), (2, 7, 2));
            assert_eq!(map.colors, [Some(0x01020304), None]);
            assert_eq!(
                map.points[13],
                Point {
                    used: true,
                    ally: 2,
                    enemy: 3,
                    object: 4,
                    goal: 5,
                    terrain: 6,
                    height: 7,
                    prop: 13,
                    prop_height: 9,
                    triggers: (!tail.is_empty()).then_some(Triggers {
                        movement_flag: 10,
                        prop_flag: 11,
                        movement_event: 12,
                    }),
                }
            );
        }
    }

    #[test]
    fn rejects_malformed_records() {
        for tail in [" 1", " 1 2", " 1 2 3 4", " x"] {
            assert!(Map::parse(fixture(tail).as_bytes()).is_err());
        }
        let text = fixture("");
        for replacement in ["PT 225", "PT 1", "PT -1", ""] {
            assert!(Map::parse(text.replace("PT 224", replacement).as_bytes()).is_err());
        }
        assert!(Map::parse(text.replace("VER 100", "VER 101").as_bytes()).is_err());
        assert!(Map::parse(&text.as_bytes()[..text.len() - 3]).is_err());
        assert!(Map::parse(format!("{text}PIC 1 2").as_bytes()).is_err());
    }
}
