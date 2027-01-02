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

pub(super) const CAMPAIGN: &[(&str, &str)] = &[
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
