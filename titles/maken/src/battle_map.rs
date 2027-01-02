use super::{media::Catalog, *};
use aoi_assets::battle_map::{COUNT, Map, SIDE};
use aoi_core::blueprint::MediaId;
use aoi_maken_domain::{Snapshot, Terrain, Tile};
use campaign::int;

const _: () = assert!(SIDE == aoi_maken_domain::SIDE && COUNT == aoi_maken_domain::COUNT);

pub(super) struct RenderTile {
    pub height: i16,
    pub prop: i32,
    pub prop_height: i16,
    pub active: bool,
}

pub(super) struct Board {
    map: Map,
    pub background: Option<MediaId>,
    pub raster: MediaId,
    pub order: Vec<usize>,
}

pub(super) fn load(m: &Mount, media: &Catalog) -> io::Result<BTreeMap<i32, Board>> {
    let mut maps = BTreeMap::new();
    for (archive, file) in m
        .entries()
        .filter(|(a, f)| *a == "bmdata" && f.ends_with(".txt"))
    {
        let Some(stem) = file
            .strip_prefix("bm_")
            .and_then(|v| v.strip_suffix(".txt"))
        else {
            continue;
        };
        let map = Map::parse(&m.read(archive, file)?)
            .map_err(|e| Error::new(InvalidData, format!("{file}: {e}")))?;
        if stem == "def" {
            continue;
        }
        if stem.len() != 5 || !stem.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::new(InvalidData, "invalid battle map name"));
        }
        let id = stem.parse().map_err(|e| Error::new(InvalidData, e))?;
        let board = Board::new(map, media)?;
        maps.insert(id, board);
    }
    Ok(maps)
}

pub(super) fn map_id(layout: i32, room: i32) -> Option<i32> {
    match room {
        ..0 => None,
        0..1000 => layout.checked_mul(1000)?.checked_add(room),
        _ => Some(room),
    }
}

pub(super) fn project(index: usize, height: i16) -> [i32; 2] {
    let (col, row) = ((index % SIDE) as i32, (index / SIDE) as i32);
    [58 * (col - row), 29 * (col + row) - 14 * i32::from(height)]
}

impl Board {
    pub fn new(map: Map, media: &Catalog) -> io::Result<Self> {
        let background = media.sprite(&format!("bmbg{:04}", map.background));
        let raster = media
            .sprite(&format!("bmap{:04}", map.raster))
            .ok_or_else(|| {
                Error::new(InvalidData, format!("missing battle raster {}", map.raster))
            })?;
        let mut order: Vec<_> = (0..COUNT).collect();
        order.sort_unstable_by_key(|&i| (i % SIDE + i / SIDE, i % SIDE));
        Ok(Self {
            map,
            background,
            raster,
            order,
        })
    }

    pub fn snapshot(&self, data: &Data, p: &Progress) -> Snapshot {
        let mut flags = BTreeMap::new();
        let terrain = std::array::from_fn(|i| {
            let pt = self.map.points[i];
            let flag = pt.triggers.map_or(0, |t| t.movement_flag);
            Terrain {
                used: pt.used,
                permitted: *flags.entry(flag).or_insert_with(|| flow::enabled(p, flag)),
                height: pt.height,
                goal: pt.goal,
                movement_event: pt.triggers.is_some_and(|t| t.movement_event != 0),
                ally: pt.ally,
                enemy: pt.enemy,
            }
        });
        let mut snapshot = Snapshot::new(terrain, battle::position(p).and_then(Tile::new));
        for actor in p.title_state["actors"]
            .as_object()
            .into_iter()
            .flat_map(|v| v.values())
        {
            if actor["hp"].as_i64().is_none_or(|hp| hp <= 0) {
                continue;
            }
            let Some(tile) = actor["tile"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
                .and_then(Tile::new)
            else {
                continue;
            };
            let kind = actor["unit"]
                .as_i64()
                .and_then(|id| data.by_id("unit.obj", i32::try_from(id).ok()?))
                .map_or(0, |row| int(row, 6));
            snapshot.add_actor(tile, kind);
        }
        snapshot
    }

    pub fn move_events(&self, i: usize) -> (i32, i32) {
        let pt = self.map.points[i];
        (pt.goal, pt.triggers.map_or(0, |t| t.movement_event))
    }

    pub fn screen_position(&self, i: usize) -> Option<[i32; 2]> {
        Some(project(i, self.map.points.get(i)?.height))
    }

    pub fn render_tile(&self, i: usize, p: &Progress) -> Option<RenderTile> {
        let pt = self.map.points.get(i)?;
        (pt.used || pt.prop > 0).then(|| RenderTile {
            height: pt.height,
            prop: pt.prop,
            prop_height: pt.prop_height,
            active: pt
                .triggers
                .is_some_and(|t| t.prop_flag > 0 && flow::enabled(p, t.prop_flag)),
        })
    }

    pub fn hit(&self, [x, y]: [i32; 2]) -> Option<usize> {
        self.order.iter().rev().copied().find(|&i| {
            let p = self.map.points[i];
            let [cx, cy] = project(i, p.height);
            // Two center pixels per scanline in the tile button's diamond.
            let dx = i64::from(x) - i64::from(cx);
            p.used && dx.abs().min((dx - 1).abs()) + 2 * i64::from(y.abs_diff(cy)) <= 58
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aoi_assets::battle_map::Point;

    fn flat() -> Board {
        let mut media = Catalog::default();
        media.files.insert("bmap0007.agf".into(), "bmap".into());
        let map = Map {
            background: 3,
            raster: 7,
            plane: 0,
            colors: [None; 2],
            points: [Point {
                used: true,
                ..Default::default()
            }; COUNT],
        };
        Board::new(map, &media).unwrap()
    }

    #[test]
    fn missing_background_keeps_map() {
        let board = flat();
        assert!(board.background.is_none());
        assert_eq!(board.raster.entry, "bmap0007.agf");
        assert!(Board::new(board.map, &Catalog::default()).is_err());
        assert_eq!(map_id(3, 8), Some(3008));
        assert_eq!(map_id(3, 1000), Some(1000));
        assert_eq!(map_id(3, -1), None);
        assert_eq!(map_id(i32::MAX, 4), None);
    }

    #[test]
    fn depth_and_elevation() {
        let mut b = flat();
        assert_eq!(&b.order[..6], &[0, 15, 1, 30, 16, 2]);
        for h in [-2, 0, 1, 7] {
            for p in &mut b.map.points {
                p.height = h;
            }
            for i in 0..COUNT {
                assert_eq!(b.hit(project(i, h)), Some(i));
            }
        }
        b.map.points[16].height = 11;
        assert_eq!(b.hit(project(0, 7)), Some(16));
        b.map.points[16].used = false;
        assert_eq!(b.hit(project(0, 7)), Some(0));
        assert_eq!(b.hit([i32::MAX, i32::MIN]), None);
    }

    #[test]
    fn button_edges() {
        let mut b = flat();
        b.map.points[1..].fill(Point::default());
        for y in -29i32..=29 {
            let half = 58 - 2 * y.abs();
            for x in [-half, half + 1] {
                assert_eq!(b.hit([x, y]), Some(0));
            }
            for x in [-half - 1, half + 2] {
                assert_eq!(b.hit([x, y]), None);
            }
        }
    }
}
