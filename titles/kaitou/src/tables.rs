use super::rules::{
    CardComboKind, CardComboScale, CardCond, CardEffectId, CardGroup, ResComboCond, ResComboScale,
    TargetCard, TargetRoom,
};
use aoi_assets::{
    obj::{Cell, Table},
    vfs_mount::Mount,
};
use aoi_core::ui::iso_map::CorridorTile;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Result};

#[derive(Default)]
pub struct Tables {
    pub calendar_commands: Vec<CalendarCommands>,
    pub weeks: Vec<WeekDef>,
    pub buildings: Vec<BuildingDef>,
    pub build_pos: Vec<(i32, i32)>,
    pub alarm_difficulty: (i32, i32),
    pub statuses: Vec<String>,
    pub status_rates: BTreeMap<i32, [i32; 2]>,
    pub stats: Vec<StatDef>,
    pub preparations: Vec<PreparaDef>,
    pub cards: Vec<CardDef>,
    pub card_combos: Vec<CardComboDef>,
    pub res_combos: Vec<ResComboDef>,
    pub rivals: Vec<RivalDef>,
    pub anonymous_rivals: Vec<i16>,
    pub protected_treasures: BTreeSet<i32>,
    pub rooms: Vec<RoomDef>,
    pub treasure_sites: Vec<TreasureSite>,
    pub room_types: Vec<RoomTypeDef>,
    pub floor_corridors: BTreeMap<(i32, i32), Vec<CorridorTile>>,
    pub routes: Vec<RouteDef>,
    pub treasures: Vec<TreasureDef>,
    pub trea_combos: Vec<TreaComboDef>,
    pub ex_cgs: Vec<ExCgDef>,
    pub ex_evnts_a: Vec<ExEvntDef>,
    pub ex_evnts_b: Vec<ExEvntDef>,
    pub hints: Vec<String>,
}

#[derive(Default, Clone)]
pub struct CalendarCommands {
    pub banks: [Vec<(aoi_core::vm::calc::Key, i32)>; 3],
}

impl CalendarCommands {
    fn parse(header: &[[i32; 8]; 3], row: &Row<'_>) -> Result<Self> {
        let mut commands = Self::default();
        for (bank, columns) in header.iter().enumerate() {
            let cells = row.ints::<8>(7 + 9 * bank)?;
            for i in 0..8 {
                let (tag, index, value, limit) = if i < 4 {
                    (4, cells[i], i32::from(columns[i] != 0), 5000)
                } else {
                    (2, columns[i], cells[i], 1000)
                };
                if index == -1 {
                    continue;
                }
                if !(0..limit).contains(&index) {
                    return Err(invalid());
                }
                commands.banks[bank].push(((tag, index as u16), value));
            }
        }
        Ok(commands)
    }
}

pub struct WeekDef {
    pub calendar_week: i32,
    pub year: i32,
    pub month: i32,
    pub week_of_month: i32,
    pub season: i32,
    pub actionable: bool,
    pub label: String,
    pub banner_idx: Option<i32>,
}

impl WeekDef {
    pub(crate) fn counters(&self, week: usize) -> [i32; 6] {
        [
            week as i32,
            self.calendar_week,
            self.year,
            self.month,
            self.week_of_month,
            self.season,
        ]
    }
}

pub struct BuildingDef {
    pub id: i32,
    pub name: String,
    pub short_name: String,
    pub sprite_id: i32,
    pub rank: i32,
    pub flag: u16,
    pub start: i32,
    pub end: i32,
    pub floors: i32,
    pub info_max: i32,
}

pub(crate) const STAT_CARDS: [i32; 18] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 24, 25, 26, 27, 28, 29, 30,
];

pub(crate) fn skill_index(id: i32) -> Option<usize> {
    STAT_CARDS[10..].iter().position(|&card| card == id)
}

impl Tables {
    pub(crate) fn fixed_power(&self, id: i32) -> Option<i32> {
        self.cards
            .iter()
            .find(|card| card.id == id)
            .map(|card| card.fixed_power)
            .filter(|&value| value != -100)
    }

    pub(crate) fn card_entry(&self, prefix: &str, id: i32) -> String {
        let sprite = self
            .cards
            .iter()
            .find(|card| card.id == id)
            .map_or(50, |card| card.sprite_idx);
        format!("{prefix}{sprite:02}.agf")
    }
}

pub struct StatDef {
    pub name: String,
    pub cost: [i32; 6],
    pub powers: [Vec<i32>; 6],
}

pub struct PreparaDef {
    pub id: i32,
    pub name: String,
    pub desc: String,
    pub gains: [i32; 6],
    pub capacity: i32,
}

#[derive(Default)]
pub struct CardDef {
    pub id: i32,
    pub name: String,
    pub sprite_idx: i32,
    pub skill_flag: i32,
    pub owner: i32,
    pub attr: i32,
    pub fixed_power: i32,
    pub effect: CardEffectId,
    pub target_card: TargetCard,
    pub target_room: TargetRoom,
    pub effect_param: i32,
    pub cond: CardCond,
    pub desc: String,
}

#[derive(Default)]
pub struct CardComboDef {
    pub id: i32,
    pub name: String,
    pub kind: CardComboKind,
    pub min_cards: i32,
    pub val_mode: CardComboScale,
    pub val_bonus: i32,
    pub pt_mode: CardComboScale,
    pub pt_bonus: i32,
    pub desc: String,
}

#[derive(Default)]
pub struct ResComboDef {
    pub id: i32,
    pub name: String,
    pub cond: ResComboCond,
    pub threshold: i32,
    pub param2: i32,
    pub eff_mode: ResComboScale,
    pub points: i32,
    pub desc: String,
}

pub struct RivalDef {
    pub schedule_count: i32,
    pub difficulty: i32,
    pub id: i16,
    pub name: String,
    pub targets: [i32; 5],
    pub var_min: i32,
    pub var_max: i32,
    pub cap: i32,
    pub base_gain: i32,
}

#[derive(Default)]
pub struct RoomDef {
    pub motion_sizes: [u8; 2],
    pub id: i32,
    pub build_id: i32,
    pub floor: i32,
    pub name_known: String,
    pub name_mid: String,
    pub name_unknown: String,
    pub other_positions: Vec<(i32, i32)>,
    pub gx: i32,
    pub gy: i32,
    pub sprite_id: i32,
    pub interior_id: i32,
    pub obstacle_id: i32,
    pub obstacle_name: String,
    pub guard_name: String,
    pub base_diff: i32,
    pub enc_rate: i32,
    pub special: String,
    pub treasure_rank: [i32; 2],
    pub treasure_capacity: i32,
}

#[derive(Default)]
pub struct RoomTypeDef {
    pub motion_id: i32,
    pub id: i32,
    pub name: String,
    pub category_id: i32,
    pub diff_base: i32,
    pub stat_affinity: i32,
    pub success_percent: i32,
    pub failure_percent: i32,
    pub penalty: String,
}

pub struct RouteDef {
    pub build_id: i32,
    pub floor: i32,
    pub room_idx: i32,
    pub edges: Vec<(usize, String)>,
}

pub struct TreasureSite {
    pub room: usize,
    pub gx: i32,
    pub gy: i32,
}

#[cfg_attr(test, derive(Default))]
pub struct TreasureDef {
    pub desc: String,
    pub growth_points: i32,
    pub id: i32,
    pub name: String,
    pub rank: i32,
    pub category: String,
    pub points: i32,
    pub placement_tags: String,
    pub placement_rank: i32,
    pub seasons: [i32; 6],
    pub redistribute: bool,
}

pub struct TreaComboDef {
    pub id: i32,
    pub name: String,
    pub points: i32,
    pub items: Vec<String>,
    pub desc: String,
}

pub struct ExCgDef {
    pub file: String,
    pub flag: u16,
}

pub struct ExEvntDef {
    pub title: String,
    pub flag: u16,
    pub archive: String,
    pub entry: usize,
    pub thumb: String,
}

fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid table data")
}

struct Row<'a>(&'a [Cell]);
impl Row<'_> {
    fn int(&self, i: usize) -> Result<i32> {
        match self.0.get(i) {
            Some(Cell::Int(v)) => Ok(*v),
            _ => Err(invalid()),
        }
    }
    fn text(&self, i: usize) -> Result<String> {
        match self.0.get(i) {
            Some(Cell::Text(v)) => Ok(v.clone()),
            _ => Err(invalid()),
        }
    }
    fn ints<const N: usize>(&self, offset: usize) -> Result<[i32; N]> {
        let mut out = [0; N];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.int(offset + i)?;
        }
        Ok(out)
    }
}

fn parse_route(r: Row<'_>) -> Result<Option<RouteDef>> {
    let build_id = r.int(0)?;
    if build_id < 0 {
        return Ok(None);
    }
    let mut edges = Vec::new();
    for col in 3..17 {
        let label = r.text(col)?;
        if !matches!(label.trim(), "" | "*" | "***" | "*****") {
            edges.push((col - 3, label));
        }
    }
    Ok(Some(RouteDef {
        build_id,
        floor: r.int(1)?,
        room_idx: r.int(2)?,
        edges,
    }))
}

#[test]
fn route_columns_are_floor_local() {
    assert!(parse_route(Row(&[Cell::Int(-1)])).unwrap().is_none());
    let mut cells = vec![Cell::Int(9), Cell::Int(2), Cell::Int(1)];
    cells.extend(
        [
            "*", "", "***", "*****", "link", "*", "*", "*", "*", "*", "*", "*", "*", "end",
        ]
        .map(|s| Cell::Text(s.into())),
    );
    let route = parse_route(Row(&cells)).unwrap().unwrap();
    assert_eq!((route.build_id, route.floor, route.room_idx), (9, 2, 1));
    assert_eq!(route.edges, [(4, "link".into()), (13, "end".into())]);
}

// A route row is a grid scanline. Walk corridors up to the next named
// room, keeping the floor-local indices used by movement and both maps.
fn room_routes(
    rooms: &mut [RoomDef],
    rows: Vec<RouteDef>,
    corridors: &mut BTreeMap<(i32, i32), Vec<CorridorTile>>,
) -> Vec<RouteDef> {
    use std::collections::{BTreeMap, BTreeSet};
    let mut floors = BTreeMap::<_, BTreeMap<_, _>>::new();
    for row in rows {
        let grid = floors.entry((row.build_id, row.floor)).or_default();
        for (x, label) in row.edges {
            grid.insert((x as i32, row.room_idx), label);
        }
    }
    let mut routes = Vec::new();
    for ((build_id, floor), grid) in floors {
        let mut stops = BTreeMap::new();
        for (i, room) in rooms
            .iter_mut()
            .filter(|r| r.build_id == build_id && r.floor == floor)
            .enumerate()
        {
            let positions = grid
                .iter()
                .filter_map(|(&pos, name)| (*name == room.name_known).then_some(pos));
            if let Some(pos) = positions.clone().min_by_key(|&(x, y)| (y, x)) {
                (room.gx, room.gy) = pos;
                room.other_positions = positions.clone().filter(|&p| p != pos).collect();
            }
            stops.extend(positions.map(|pos| (pos, i)));
        }
        let tiles = corridors.entry((build_id, floor)).or_default();
        for &(x, y) in grid.keys() {
            if stops.contains_key(&(x, y)) {
                continue;
            }
            let occupied = |pos| grid.contains_key(&pos);
            let line_id = match (
                occupied((x + 1, y)),
                occupied((x - 1, y)),
                occupied((x, y + 1)),
                occupied((x, y - 1)),
            ) {
                (true, true, true, true) => 2,
                (true, true, false, true) => 3,
                (true, true, true, false) => 4,
                (true, false, true, true) => 5,
                (false, true, true, true) => 6,
                (true, false, false, true) => 7,
                (true, false, true, false) => 8,
                (false, true, false, true) => 9,
                (false, true, true, false) => 10,
                (_, _, false, false) => 0,
                (false, false, _, _) => 1,
            };
            tiles.push(CorridorTile {
                gx: x,
                gy: y,
                line_id,
            });
        }
        for &room_idx in stops.values().collect::<BTreeSet<_>>() {
            let mut pending: Vec<_> = stops
                .iter()
                .filter_map(|(&pos, &id)| (id == room_idx).then_some(pos))
                .collect();
            let mut seen = BTreeSet::new();
            let mut links = BTreeSet::new();
            while let Some((x, y)) = pending.pop() {
                if !seen.insert((x, y)) {
                    continue;
                }
                for pos in [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)] {
                    if let Some(&other) = stops.get(&pos) {
                        if other != room_idx {
                            links.insert(other);
                        }
                    } else if grid.contains_key(&pos) {
                        pending.push(pos);
                    }
                }
            }
            routes.push(RouteDef {
                build_id,
                floor,
                room_idx: room_idx as i32,
                edges: links.into_iter().map(|id| (id, String::new())).collect(),
            });
        }
    }
    routes
}

#[test]
fn corridor_stops_at_room_and_branches() {
    let mut rooms = ["A", "B", "C", "D"].map(|name| RoomDef {
        name_known: name.into(),
        ..Default::default()
    });
    let row = |room_idx, cells: &[(usize, &str)]| RouteDef {
        build_id: 0,
        floor: 0,
        room_idx,
        edges: cells.iter().map(|&(x, s)| (x, s.into())).collect(),
    };
    let routes = room_routes(
        &mut rooms,
        vec![
            row(2, &[(1, "A"), (2, "path"), (3, "B"), (4, "D")]),
            row(3, &[(2, "C")]),
        ],
        &mut BTreeMap::new(),
    );
    assert_eq!((rooms[0].gx, rooms[0].gy), (1, 2));
    assert_eq!(routes[0].edges, [(1, String::new()), (2, String::new())]);
    assert_eq!(routes[1].edges.len(), 3);
}

#[test]
fn route_tile_connectivity() {
    // Bits run in +X, -X, +Y, -Y order.
    for (mask, expected) in [0, 0, 0, 0, 1, 8, 10, 4, 1, 7, 9, 3, 1, 5, 6, 2]
        .into_iter()
        .enumerate()
    {
        let mut rooms = [RoomDef {
            build_id: 1,
            floor: 2,
            name_known: "A".into(),
            ..Default::default()
        }];
        let rows = (0..3)
            .map(|y| {
                let mut cells = vec![Cell::Int(1), Cell::Int(2), Cell::Int(y)];
                for x in 0..14 {
                    let bit = match (x, y) {
                        (2, 1) => 1,
                        (0, 1) => 2,
                        (1, 2) => 4,
                        (1, 0) => 8,
                        _ => 0,
                    };
                    let label = if (x, y) == (1, 1) {
                        "path"
                    } else if mask & bit != 0 {
                        "A"
                    } else {
                        "*"
                    };
                    cells.push(Cell::Text(label.into()));
                }
                parse_route(Row(&cells)).unwrap().unwrap()
            })
            .collect();
        let mut tiles = BTreeMap::new();
        room_routes(&mut rooms, rows, &mut tiles);
        assert_eq!(
            tiles[&(1, 2)],
            [CorridorTile {
                gx: 1,
                gy: 1,
                line_id: expected
            }]
        );
        if mask == 15 {
            assert_eq!((rooms[0].gx, rooms[0].gy), (1, 0));
        }
    }
}

fn parse_table<T>(
    m: &Mount,
    arch: &str,
    file: &str,
    mut decode: impl FnMut(usize, Row<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let raw = m.read(arch, file)?;
    let t = Table::parse(&raw)?;
    t.rows()
        .enumerate()
        .map(|(i, r)| decode(i, Row(r)))
        .collect()
}

fn parse_powers(spec: &str, stat: usize, level: usize) -> Result<Vec<i32>> {
    match spec {
        "*" => Ok(vec![]),
        "sk" if (10..18).contains(&stat) && level > 0 => Ok(vec![0]),
        _ if stat < 10 && !spec.is_empty() => spec
            .as_bytes()
            .chunks(2)
            .map(|pair| match pair {
                [b'p', p @ b'1'..=b'9'] => Ok(i32::from(*p - b'0')),
                _ => Err(invalid()),
            })
            .collect(),
        _ => Err(invalid()),
    }
}

fn banner(month: i32, start: i32, end: i32, period: i32, event: i32) -> i32 {
    match (end, start, period, event) {
        (123, ..) => 2,
        (124, ..) => 19,
        (_, 120, ..) => 1,
        (_, _, 1, _) => 3,
        (_, _, 2, 14) => 5,
        (_, _, 2, 15) => 6,
        (_, _, 2, _) => 4,
        (_, _, 3, _) => 7,
        (_, _, 10, _) => 17,
        (_, _, _, 16) => 8,
        (_, _, _, 17) => 9,
        (_, _, _, 12) => 10,
        (_, _, _, 13) => 14,
        (_, _, _, 18) => 16,
        (_, _, _, 10) => match month {
            5 => 15,
            3 | 7 | 12 => 12,
            _ => 11,
        },
        (_, _, 0, _) if month == 3 => 18,
        _ => 13,
    }
}

#[test]
fn exam_banners_follow_month_and_event_priority() {
    for (month, index) in [(3, 12), (5, 15), (7, 12), (10, 11), (12, 12)] {
        assert_eq!(banner(month, -1, -1, 0, 10), index);
    }
    assert_eq!(banner(3, -1, -1, 0, 0), 18);
    assert_eq!(banner(3, 120, 124, 0, 10), 19);
}

#[test]
fn numeric_rules_cover_the_supported_table_domains() {
    for attr in 1..=5 {
        assert!(card_rule(-1, attr).is_ok());
    }
    for skill in 0..=7 {
        assert!(card_rule(skill, 0).is_ok());
    }
    assert_eq!(card_rule(-2, 0).unwrap().0, CardEffectId::None);
    assert_eq!(
        card_rule(6, 0).unwrap(),
        (
            CardEffectId::SetCountVal,
            TargetCard::This,
            TargetRoom::All,
            CardCond::HasOther
        )
    );
    assert_eq!(card_rule(3, 0).unwrap().2, TargetRoom::Cat(2));
    assert!(card_rule(-1, 0).is_err());
    for id in 1..=12 {
        assert!(card_combo_rule(id).is_ok());
    }
    for id in 1..=30 {
        assert!(result_rule(id).is_ok());
    }
    assert_eq!(result_rule(19).unwrap().0, ResComboCond::ComboCount(12));
    assert_eq!(result_rule(1).unwrap().1, ResComboScale::Times);
    assert!(card_combo_rule(13).is_err());
    assert!(result_rule(31).is_err());
}

fn card_rule(skill: i32, attr: i32) -> Result<(CardEffectId, TargetCard, TargetRoom, CardCond)> {
    use CardEffectId::*;
    use TargetCard::{Other, This};
    use TargetRoom::{All, Cat};
    let (effect, card, room) = match skill {
        -2 => (None, TargetCard::None, All),
        -1 => (
            match attr {
                1 => Use3Draw,
                2 => Hold3AddDiff,
                3 => Use3Return,
                4 => Use3Power,
                5 => Hold3DivEnc,
                _ => return Err(invalid()),
            },
            TargetCard::None,
            All,
        ),
        0 => (SetVal, Other, All),
        1 => (ValUseCount, This, All),
        2 => (HoldAddNoExtra, TargetCard::None, All),
        3 => (SetVal, This, Cat(2)),
        4 => (SetDiff, TargetCard::None, Cat(3)),
        5 => (Use2SetVal, This, All),
        6 => (SetCountVal, This, All),
        7 => (DivDiscardSetVal, This, All),
        _ => return Err(invalid()),
    };
    Ok((
        effect,
        card,
        room,
        if skill == 6 {
            CardCond::HasOther
        } else {
            CardCond::None
        },
    ))
}

fn card_combo_rule(id: i32) -> Result<(CardComboKind, CardComboScale, CardComboScale)> {
    use CardComboKind::*;
    use CardComboScale::*;
    Ok(match id {
        1 => (AllSameKind, Count, Count),
        2 => (AllSamePower, Count, Count),
        3 => (AllHand, Fixed, Fixed),
        4 => (AllActor1, Fixed, Count),
        5 => (AllActor2, Fixed, Count),
        6 => (EqualActorPairs, Fixed, Count),
        7 => (Powers1Or5, Fixed, Fixed),
        8 => (Sum10, Fixed, Fixed),
        9 => (AnyCards, Fixed, Count),
        10 => (AllDistinct, Fixed, Count),
        11 => (Step1To5, Fixed, Fixed),
        12 => (SkillCount, Fixed, Fixed),
        _ => return Err(invalid()),
    })
}

fn result_rule(id: i32) -> Result<(ResComboCond, ResComboScale)> {
    use CardGroup::*;
    use ResComboCond::*;
    let cond = match id {
        1 => EveryTurnClear,
        2 => EveryTurnCombo,
        3 => OnlyCards(&[Actor1, Skill]),
        4 => OnlyCards(&[Actor2, Skill]),
        5 => EqualCards(&[Actor1, Actor2]),
        6..=10 => MajorityCard(Attr(id - 5)),
        11 => EqualCards(&[Attr(1), Attr(2), Attr(3), Attr(4), Attr(5)]),
        12 => EqualCards(&[Attr(1), Attr(2), Attr(3), Attr(4), Attr(5), Skill]),
        13 | 14 => ComboCount(4),
        15 | 16 => ComboCount(5),
        17 | 18 => ComboCount(6),
        19 => ComboCount(12),
        20 => TreasureCount,
        21 => ObstacleCategoryCount(5),
        22 => TotalTurnPoints,
        23 => FullFloorClear,
        24 => BuildingVigilance,
        25 => RivalActive,
        26 => InfoMaxed,
        27 | 28 => PreparaUsed,
        29 => CardCount(Skill),
        30 => ConsecutiveCards(Skill),
        _ => return Err(invalid()),
    };
    Ok((
        cond,
        if id == 1 {
            ResComboScale::Times
        } else {
            ResComboScale::Fixed
        },
    ))
}

impl Tables {
    pub fn stat_label(&self, index: usize) -> Option<&str> {
        let name = self.stats.get(index)?.name.as_str();
        let mut chars = name.chars();
        let prefix = chars.next()?;
        // Paired actor rows share the stat label after their actor marker.
        if !chars.as_str().is_empty()
            && self.stats.get(index + 5).is_some_and(|other| {
                let mut paired = other.name.chars();
                paired.next() != Some(prefix) && paired.as_str() == chars.as_str()
            })
        {
            Some(chars.as_str())
        } else {
            Some(name)
        }
    }

    pub fn load(m: &Mount) -> Result<Self> {
        let mut calendar_commands = Vec::new();
        let mut header = [[0; 8]; 3];
        let mut weeks = parse_table(m, "obj", "calend.obj", |i, r| {
            if r.int(0)? != i as i32 - 1 {
                return Err(invalid());
            }
            if i == 0 {
                for (bank, cols) in header.iter_mut().enumerate() {
                    *cols = r.ints(7 + 9 * bank)?;
                }
            } else {
                calendar_commands.push(CalendarCommands::parse(&header, &r)?);
            }
            let label = r.text(15)?;
            Ok(WeekDef {
                calendar_week: r.int(1)?,
                banner_idx: if label.is_empty() || label == "*" {
                    None
                } else {
                    Some(banner(
                        r.int(3)?,
                        r.int(7)?,
                        r.int(9)?,
                        r.int(11)?,
                        r.int(12)?,
                    ))
                },
                year: r.int(2)?,
                month: r.int(3)?,
                week_of_month: r.int(4)?,
                season: r.int(5)?,
                actionable: r.int(6)? == 1,
                label: if label == "*" { String::new() } else { label },
            })
        })?;
        if !weeks.is_empty() {
            weeks.remove(0);
        }

        let buildings = parse_table(m, "obj", "build.obj", |_, r| {
            Ok(BuildingDef {
                id: r.int(0)?,
                name: r.text(1)?,
                short_name: r.text(2)?,
                sprite_id: r.int(3)?,
                rank: r.int(10)?,
                flag: r.int(5)?.try_into().unwrap_or(0),
                start: r.int(6)?,
                end: r.int(7)?,
                floors: r.int(8)?,
                info_max: r.int(9)?,
            })
        })?;

        let build_pos = parse_table(m, "chipa", "bupos.obj", |_, r| Ok((r.int(1)?, r.int(2)?)))?;
        let statuses = parse_table(m, "obj", "buildsta.obj", |_, r| {
            Ok((r.text(0)?, r.int(1)?, r.int(4)?, r.int(5)?, r.ints(6)?))
        })?;
        let &(_, _, base, step, _) = statuses
            .iter()
            .find(|row| row.1 == 1)
            .ok_or_else(|| io::Error::other("missing alarm status"))?;
        let alarm_difficulty = (base, step);
        let status_rates = statuses.iter().map(|row| (row.1, row.4)).collect();
        let statuses = statuses.into_iter().map(|row| row.0).collect();

        let stats = parse_table(m, "obj", "status.obj", |i, r| {
            let mut cost = [0; 6];
            let mut powers: [Vec<i32>; 6] = Default::default();
            for lv in 0..6 {
                cost[lv] = r.int(1 + 2 * lv)?;
                powers[lv] = parse_powers(&r.text(2 + 2 * lv)?, i, lv)?;
            }
            Ok(StatDef {
                name: r.text(0)?,
                cost,
                powers,
            })
        })?;

        let preparations = parse_table(m, "obj", "prepara.obj", |_, r| {
            Ok(PreparaDef {
                id: r.int(0)?,
                name: r.text(1)?,
                gains: r.ints(2)?,
                capacity: r.int(8)?,
                desc: r.text(10)?,
            })
        })?;

        let cards = parse_table(m, "obj", "card.obj", |_, r| {
            let skill_flag = r.int(3)?;
            let attr = r.int(5)?;
            let (effect, target_card, target_room, cond) = card_rule(skill_flag, attr)?;
            Ok(CardDef {
                id: r.int(0)?,
                name: r.text(1)?,
                sprite_idx: r.int(2)?,
                skill_flag,
                owner: r.int(4)?,
                attr,
                fixed_power: r.int(6)?,
                effect,
                target_card,
                target_room,
                effect_param: r.int(10)?,
                cond,
                desc: r.text(12)?,
            })
        })?;

        let card_combos = parse_table(m, "obj", "cardcmbo.obj", |_, r| {
            let id = r.int(0)?;
            let (kind, val_mode, pt_mode) = card_combo_rule(id)?;
            Ok(CardComboDef {
                id,
                kind,
                val_mode,
                pt_mode,
                name: r.text(1)?,
                min_cards: r.int(3)?,
                val_bonus: r.int(5)?,
                pt_bonus: r.int(7)?,
                desc: r.text(8)?,
            })
        })?;

        let res_combos = parse_table(m, "obj", "rescmbo.obj", |_, r| {
            let id = r.int(0)?;
            let (cond, eff_mode) = result_rule(id)?;
            Ok(ResComboDef {
                id,
                cond,
                eff_mode,
                name: r.text(1)?,
                threshold: r.int(4)?,
                param2: r.int(5)?,
                points: r.int(7)?,
                desc: r.text(8)?,
            })
        })?;

        let mut anonymous_rivals = Vec::new();
        let rivals = parse_table(m, "obj", "ranking.obj", |_, r| {
            if r.text(1)? == "\u{7121}\u{540d}" {
                anonymous_rivals.push(r.int(0)? as i16);
            }
            Ok(RivalDef {
                schedule_count: r.int(14)?,
                difficulty: r.int(15)?,
                id: r.int(0)? as i16,
                name: r.text(2)?,
                targets: r.ints(3)?,
                var_min: r.int(9)?,
                var_max: r.int(10)?,
                cap: r.int(11)?,
                base_gain: r.int(12)?,
            })
        })?;

        let mut rooms = parse_table(m, "obj", "room.obj", |_, r| {
            let size = |col| -> Result<u8> {
                let key = r.text(col)?;
                Ok(["小", "中", "大", "細", "低細", "車上小", "車上大"]
                    .iter()
                    .position(|&name| name == key)
                    .unwrap_or(1) as u8)
            };
            Ok(RoomDef {
                motion_sizes: [
                    size(10)?,
                    if r.int(25)? > 0 { size(26)? } else { size(10)? },
                ],
                id: r.int(0)?,
                build_id: r.int(1)?,
                floor: r.int(2)?,
                name_known: r.text(3)?,
                name_mid: r.text(4)?,
                name_unknown: r.text(5)?,
                other_positions: vec![],
                gx: 0,
                gy: 0,
                sprite_id: r.int(8)?,
                interior_id: r.int(9)?,
                obstacle_id: r.int(11).unwrap_or(0),
                obstacle_name: r.text(23)?,
                guard_name: r.text(24)?,
                base_diff: r.int(27).or_else(|_| r.int(15))?,
                enc_rate: r.int(28)?,
                special: r.text(29)?,
                treasure_rank: r.ints(30)?,
                treasure_capacity: r.int(32)?,
            })
        })?;

        let room_types = parse_table(m, "obj", "roomtype.obj", |_, r| {
            Ok(RoomTypeDef {
                id: r.int(0)?,
                name: r.text(1)?,
                category_id: r.int(4)?,
                stat_affinity: r.int(3)?,
                motion_id: r.int(5)?,
                diff_base: r.int(7)?,
                success_percent: r.int(13)?,
                failure_percent: r.int(14)?,
                penalty: r.text(15)?,
            })
        })?;

        let rows: Vec<_> = parse_table(m, "obj", "route.obj", |_, r| parse_route(r))?
            .into_iter()
            .flatten()
            .map(|mut row| {
                for (x, _) in &mut row.edges {
                    *x = 13 - *x;
                }
                row
            })
            .collect();

        let mut treasure_sites = Vec::new();
        for row in &rows {
            for (gy, label) in row.edges.iter().rev() {
                let name = label.split('|').next().unwrap_or_default();
                if let Some((room, def)) = rooms.iter().enumerate().find(|(_, r)| {
                    r.build_id == row.build_id && r.floor == row.floor && r.name_known == name
                }) && def.treasure_capacity > 0
                    && def.special != "なし"
                {
                    treasure_sites.push(TreasureSite {
                        room,
                        gx: row.room_idx,
                        gy: *gy as i32,
                    });
                }
            }
        }
        treasure_sites.truncate(200);
        let mut floor_corridors = BTreeMap::new();
        let routes = room_routes(&mut rooms, rows, &mut floor_corridors);
        let mut protected_treasures = BTreeSet::new();
        let treasures = parse_table(m, "obj", "treasure.obj", |_, r| {
            if r.int(7)? == 0 {
                protected_treasures.insert(r.int(0)?);
            }
            Ok(TreasureDef {
                desc: r.text(20)?,
                growth_points: r.int(6)?,
                id: r.int(0)?,
                name: r.text(1)?,
                rank: r.int(2)?,
                category: r.text(3)?,
                points: r.int(5)?,
                placement_tags: r.text(11)?,
                placement_rank: r.int(12)?,
                seasons: r.ints(13)?,
                redistribute: r.int(19)? != 0,
            })
        })?;

        let trea_combos = parse_table(m, "obj", "treacmbo.obj", |_, r| {
            let mut items = Vec::new();
            for col in 3..11 {
                let s = r.text(col)?;
                if s != "*" && !s.is_empty() {
                    items.push(s);
                }
            }
            Ok(TreaComboDef {
                id: r.int(0)?,
                name: r.text(1)?,
                points: r.int(2)?,
                items,
                desc: r.text(11)?,
            })
        })?;

        let ex_cgs = parse_table(m, "obj", "excg.obj", |_, r| {
            Ok(ExCgDef {
                file: r.text(0)?.to_ascii_lowercase(),
                flag: r.int(1)?.try_into().unwrap_or(0),
            })
        })?;

        let ex_evnts_a = parse_table(m, "obj", "exevnta.obj", |_, r| {
            Ok(ExEvntDef {
                title: r.text(0)?,
                flag: r.int(1)?.try_into().unwrap_or(0),
                archive: r.text(2)?.to_ascii_lowercase(),
                entry: r.int(3)?.max(0) as usize,
                thumb: r.text(4)?.to_ascii_lowercase(),
            })
        })?;

        let ex_evnts_b = parse_table(m, "obj", "exevntb.obj", |_, r| {
            Ok(ExEvntDef {
                title: r.text(0)?,
                flag: r.int(1)?.try_into().unwrap_or(0),
                archive: r.text(2)?.to_ascii_lowercase(),
                entry: r.int(3)?.max(0) as usize,
                thumb: r.text(4)?.to_ascii_lowercase(),
            })
        })?;

        let hints = parse_table(m, "obj", "exhint.obj", |_, r| r.text(2))?;

        Ok(Self {
            weeks,
            calendar_commands,
            buildings,
            build_pos,
            statuses,
            status_rates,
            alarm_difficulty,
            stats,
            preparations,
            cards,
            card_combos,
            res_combos,
            rivals,
            anonymous_rivals,
            protected_treasures,
            rooms,
            treasure_sites,
            room_types,
            routes,
            floor_corridors,
            treasures,
            trea_combos,
            ex_cgs,
            ex_evnts_a,
            ex_evnts_b,
            hints,
        })
    }
}

#[test]
fn calendar_columns_select_destinations_and_values() {
    let header = [[-1, 0, -1, 0, 900, 901, -1, 903]; 3];
    let mut cells = [const { Cell::Int(-1) }; 34];
    for bank in 0..3 {
        for (i, value) in [120, 121, 123, -1, 4, -8, 17, 0].into_iter().enumerate() {
            cells[7 + bank * 9 + i] = Cell::Int(value);
        }
    }
    let parsed = CalendarCommands::parse(&header, &Row(&cells)).unwrap();
    for bank in parsed.banks {
        assert_eq!(
            bank,
            [
                ((4, 120), 1),
                ((4, 121), 0),
                ((4, 123), 1),
                ((2, 900), 4),
                ((2, 901), -8),
                ((2, 903), 0)
            ]
        );
    }
    cells[10] = Cell::Int(5000);
    assert!(CalendarCommands::parse(&header, &Row(&cells)).is_err());
}
