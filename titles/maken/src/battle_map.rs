use super::{media::Catalog, *};
use aoi_assets::battle_map::{COUNT, Map, SIDE};
use aoi_core::blueprint::MediaId;

pub(super) struct Board {
    pub map: Map,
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
