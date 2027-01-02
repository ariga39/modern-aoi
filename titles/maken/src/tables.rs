use super::campaign::{int, name};
use aoi_assets::{
    obj::{Cell, Table},
    vfs_mount::Mount,
};
use aoi_core::adapter::NamedEvents;
use std::{
    collections::BTreeMap,
    io::{self, Error, ErrorKind::InvalidData},
};

pub fn events(m: &Mount) -> io::Result<NamedEvents> {
    event_index(&Table::parse(&m.read("obj", "evntbox.obj")?)?)
}
pub fn event_index(table: &Table) -> io::Result<NamedEvents> {
    let mut events = NamedEvents::new();
    for row in table.rows() {
        let [Cell::Text(id), Cell::Text(file), Cell::Int(index)] = row else {
            return Err(Error::new(InvalidData, "invalid event mapping"));
        };
        if id.is_empty()
            || *index < 0
            || events
                .insert(id.to_lowercase(), (file.to_lowercase(), *index as usize))
                .is_some()
        {
            return Err(Error::new(InvalidData, "invalid event key"));
        }
    }
    Ok(events)
}

pub fn load(m: &Mount) -> io::Result<BTreeMap<String, Table>> {
    let mut tables = BTreeMap::new();
    for (a, n) in m
        .entries()
        .filter(|(a, n)| *a == "obj" && n.ends_with(".obj"))
    {
        let table = Table::parse(&m.read(a, n)?)
            .map_err(|e| Error::new(InvalidData, format!("{n}: {e}")))?;
        tables.insert(n.to_owned(), table);
    }
    for (name, schema) in CAMPAIGN
        .iter()
        .copied()
        .filter(|(name, _)| tables.contains_key(*name))
        .chain(
            tables
                .keys()
                .filter(|n| n.starts_with("dn_"))
                .map(|n| (n.as_str(), "ISIIIIIIIIIIIIIIII")),
        )
        .chain([
            ("calendar.obj", "IIIIIIIIIIIIIIIIIIIIIIII"),
            ("dungeon.obj", "ISSIIIIIIISSIIIIIS"),
            ("evntbox.obj", "SSI"),
            ("excg.obj", "SIII"),
            ("exevnta.obj", "SIIISISISS"),
            ("exevntb.obj", "SIIISISISS"),
        ])
    {
        let row = tables
            .get(name)
            .and_then(|t| t.rows().next())
            .ok_or_else(|| Error::new(InvalidData, format!("missing or empty {name}")))?;
        if row.len() != schema.len()
            || !row
                .iter()
                .zip(schema.bytes())
                .all(|(v, t)| matches!((v, t), (Cell::Int(_), b'I') | (Cell::Text(_), b'S')))
        {
            return Err(Error::new(InvalidData, format!("invalid schema {name}")));
        }
    }
    Ok(tables)
}

// OBJ columns use engine vocabulary, not display strings from strdata.
// Attribute order also indexes the two eight-column blocks in unit.obj.
const ATTRIBUTES: [&str; 8] = ["斬撃", "打撃", "突刺", "無", "火炎", "冷気", "電撃", "闇"];
const ATTACKS: [&str; 5] = ["攻撃", "２回攻撃", "３回攻撃", "４回攻撃", "５回攻撃"];
const SINGLE: &str = "単体";
const SELF: &str = "本人";
const HEAL: &str = "回復";
const MANUAL_HEALS: [&str; 2] = [HEAL, "異常回復"];

pub(super) fn attack_attribute(skill: &[Cell], unit: &[Cell]) -> Option<usize> {
    let tag = name(skill, 55);
    let tag = if tag == "*" { name(unit, 61) } else { tag };
    attribute(tag)
}

pub(super) fn attribute(tag: &str) -> Option<usize> {
    let base = tag.split('|').next()?;
    ATTRIBUTES.iter().position(|&attr| attr == base)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Shape {
    Single,
    Diamond,
    Square,
    Cross,
    Diagonal,
    Eight,
    Fan,
    Five,
    Line(i32),
}

pub(super) fn shape(s: &[Cell]) -> Option<Shape> {
    use Shape::*;
    const SHAPES: &[(&str, Shape)] = &[
        (SINGLE, Single),
        ("範囲", Diamond),
        ("斜め範囲", Square),
        ("十字", Cross),
        ("バツ", Diagonal),
        ("八方", Eight),
        ("三方斜め", Fan),
        ("五方", Five),
        ("直線", Line(0)),
        ("直３", Line(1)),
        ("直５", Line(2)),
    ];
    SHAPES
        .iter()
        .find(|(tag, _)| *tag == name(s, 69))
        .map(|x| x.1)
}

pub(super) fn attack_hits(s: &[Cell]) -> Option<usize> {
    if jump(s) || additive(s) {
        return Some(1);
    }
    let effect = name(s, 37);
    ATTACKS
        .iter()
        .position(|&tag| tag == effect)
        .map(|i| i + 1)
        .or_else(|| (!statuses(s).is_empty() && name(s, 4) == ATTACKS[0]).then_some(1))
}

pub(super) fn statuses(s: &[Cell]) -> &'static [usize] {
    const TAGS: &[(&str, &[usize])] = &[
        ("毒", &[0]),
        ("攻撃減少", &[1]),
        ("耐性減少", &[2]),
        ("速度減少", &[3]),
        ("炎傷", &[4]),
        ("凍傷", &[5]),
        ("雷傷", &[6]),
        ("ノックバック", &[7]),
        ("各種減少", &[1, 2, 3]),
        (SHOVE, &[1, 7]),
        (ADDITIVE[1], &[1, 2, 3]),
    ];
    TAGS.iter()
        .find(|(tag, _)| *tag == name(s, 37))
        .map_or(&[], |r| r.1)
}

pub(super) fn cures(s: &[Cell]) -> bool {
    name(s, 37) == MANUAL_HEALS[1]
}

pub(super) fn manual_self_heal(skill: &[Cell]) -> bool {
    name(skill, 4) == HEAL && name(skill, 5) == SELF && MANUAL_HEALS.contains(&name(skill, 37))
}

pub(super) const CAMPAIGN: &[(&str, &str)] = &[
    ("aidata.obj", "IIIIIIIIIIIIIIII"),
    ("numdata.obj", "ISIIIIIIIIIIIIIIII"),
    ("strdata.obj", "ISS"),
    ("succeed.obj", "S"),
    (
        "unit.obj",
        "ISSISIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIISSSIISIISIISIIIISISISIISISISIS",
    ),
    (
        "weapon.obj",
        "ISISIIIIIIISSISIISIISIISIISISISSIIIIIISIIIISSIISIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIIISSIIIIIIIISIIIIIISS",
    ),
    (
        "item.obj",
        "ISIIIISIIISIIIIISIIIISISIIIISSIISSIIIIIIIISIIIIIISS",
    ),
    ("material.obj", "ISSIIIIIS"),
    (
        "skill.obj",
        "ISSISSISIISIIIIIISIIIIIIIIISIIIIIIIISSIIIIIIIIIIIIIIIISSSSIIIISIIIISISSIIIISIIIIIISISIIIIIIIISS",
    ),
    ("smith.obj", "SISISISISIS"),
    (
        "training.obj",
        "ISIIIIIISISIIIIIIIIIIISISIIIIIIIIIIIIIISISIIIIIIIIIIIIIISISIIIS",
    ),
    ("quest.obj", "SIIIIIIISSSSIIISISISII"),
    ("evntlist.obj", "SIISSSSIISSSIISSSIIIS"),
];

const SHOVE: &str = "ノックバック攻撃減少";
const ADDITIVE: [&str; 2] = ["加算攻撃", "加算各種減少"];
pub(super) fn additive(s: &[Cell]) -> bool {
    ADDITIVE.contains(&name(s, 37))
}
pub(super) fn status_column(s: &[Cell], index: usize) -> usize {
    if name(s, 37) == SHOVE && index == 1 {
        44
    } else {
        42
    }
}

const JUMP: &str = "飛び込み攻撃";
const PARRY: &str = "パリィ";

pub(super) fn jump(s: &[Cell]) -> bool {
    name(s, 37) == JUMP
}
pub(super) fn parry(s: &[Cell]) -> bool {
    name(s, 37) == PARRY
}

const COUNTER: &str = "反撃";
pub(super) fn is_counter(s: &[Cell]) -> bool {
    name(s, 37) == COUNTER
}

pub(super) fn weapon_rate(s: &[Cell], w: &[Cell]) -> Option<i32> {
    const WEAPONS: [&str; 8] = ["魔剣", "長剣", "大剣", "鎚鉾", "斧", "槍", "槍斧", "弓"];
    let idx = WEAPONS.iter().position(|&tag| tag == name(w, 3))?;
    Some(int(s, 18 + idx)).filter(|&rate| rate > 0)
}

pub(super) fn counter_rate(
    s: &[Cell],
    incoming: &[Cell],
    weapon: Option<&[Cell]>,
    mask: i32,
) -> Option<i32> {
    if !is_counter(s) {
        return None;
    }
    reaction_rate(
        incoming,
        mask,
        weapon.map(|w| weapon_rate(s, w)).unwrap_or(Some(100)),
    )
}

pub(super) fn reaction_rate(incoming: &[Cell], mask: i32, rate: Option<i32>) -> Option<i32> {
    const TYPES: [&str; 2] = ["近接", "遠隔"];
    let bit = TYPES.iter().position(|&t| t == name(incoming, 5))?;
    if mask != 0 && mask & (1 << bit) == 0 {
        return None;
    }
    rate
}

pub(super) fn buff(s: &[Cell]) -> Option<usize> {
    const BUFFS: [&str; 6] = [
        "攻撃増加",
        "耐性増加",
        "速度増加",
        "次攻撃増加",
        "闇の解放",
        "闇の結界",
    ];
    const OWN: &str = "自";
    if name(s, 56) != OWN {
        return None;
    }
    BUFFS
        .iter()
        .position(|&tag| tag == name(s, 37))
        .map(|i| 11 + i)
}

pub(super) fn item_buff(s: &[Cell]) -> Option<usize> {
    const ITEMS: [&str; 2] = ["攻撃増加道具", "テンポアップ"];
    if name(s, 5) != SELF {
        return None;
    }
    ITEMS
        .iter()
        .position(|&tag| tag == name(s, 37))
        .map(|i| i + 18)
}

pub(super) fn area_height(s: &[Cell]) -> bool {
    const FLAGS: [char; 2] = ['高', '全'];
    name(s, 70).contains(FLAGS)
}
