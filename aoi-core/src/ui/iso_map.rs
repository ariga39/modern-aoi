use super::{controls::SpriteBtn, scene::UiComponent, *};
use std::collections::BTreeMap;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CorridorTile {
    pub gx: i32,
    pub gy: i32,
    /// Explicit atlas entry from the floor table.
    pub line_id: u8,
}

pub struct RoomTile {
    pub id: i32,
    pub gx: i32,
    pub gy: i32,
    pub sprite_entry: String,
    pub obstacle_entry: Option<String>,
}

pub struct FloorLayout {
    pub key: String,
    pub corridors: Vec<CorridorTile>,
    pub rooms: Vec<RoomTile>,
}

pub struct IsoGridMap {
    pub state_key: String,
    pub move_action: String,
    pub corridor_entry: fn(u8) -> String,
    pub interactive: bool,
    pub backdrop: Option<MediaId>,
    pub line_sizes: BTreeMap<u8, (i32, i32)>,
    pub archive: String,
    pub floors: Vec<FloorLayout>,
    pub origin: (i32, i32),
    pub axis_x: (i32, i32),
    pub axis_y: (i32, i32),
    pub room_anchor: (i32, i32),
    pub marker_anchor: (i32, i32),
}

impl UiComponent for IsoGridMap {
    fn build(self, z: i32) -> Vec<NodeKind> {
        self.build_with_anchors(z, &BTreeMap::new())
    }
}

impl IsoGridMap {
    pub fn build_with_anchors(
        self,
        z: i32,
        line_anchors: &BTreeMap<u8, (i32, i32)>,
    ) -> Vec<NodeKind> {
        self.build_decorated(z, line_anchors, |_, _, _| None)
    }

    pub fn build_decorated(
        self,
        z: i32,
        line_anchors: &BTreeMap<u8, (i32, i32)>,
        decorate: impl Fn(i32, i32, i32) -> Option<Vec<NodeKind>>,
    ) -> Vec<NodeKind> {
        let center = |gx: i32, gy: i32| {
            (
                self.origin.0 + gx * self.axis_x.0 + gy * self.axis_y.0,
                self.origin.1 + gx * self.axis_x.1 + gy * self.axis_y.1,
            )
        };
        let media = |entry| MediaId {
            archive: self.archive.clone(),
            entry,
        };
        let mut variants = BTreeMap::new();
        for floor in self.floors {
            let mut nodes = vec![];
            if let Some(bg) = &self.backdrop {
                nodes.push(sprite("backdrop", bg.clone(), PlacementRule::AgfOrigin, 0))
            }
            for (i, tile) in floor.corridors.into_iter().enumerate() {
                let id = tile.line_id;
                assert!(
                    line_anchors.contains_key(&id) || self.line_sizes.contains_key(&id),
                    "invalid corridor line {id}"
                );
                let (ax, ay) = line_anchors.get(&id).copied().unwrap_or_else(|| {
                    let (w, h) = self.line_sizes[&id];
                    (w / 2, h / 2)
                });
                let (x, y) = center(tile.gx, tile.gy);
                nodes.push(sprite(
                    &format!("line_{i}"),
                    media((self.corridor_entry)(id)),
                    at(x - ax, y - ay),
                    1,
                ));
            }
            let mut seen = std::collections::BTreeSet::new();
            for room in floor.rooms {
                let start = nodes.len();
                let id = room.id;
                let (x, y) = center(room.gx, room.gy);
                let (left, top) = (x - self.room_anchor.0, y - self.room_anchor.1);
                let marker = at(x - self.marker_anchor.0, y - self.marker_anchor.1);
                let art = media(room.sprite_entry);
                let tile = sprite(&format!("room_{id}"), art.clone(), at(left, top), 2);
                if self.interactive {
                    let state = format!("tile_{id}");
                    let list = format!("move_{id}");
                    let movement = NodeKind::Repeated {
                        id: list.clone(),
                        list_key: list,
                        layout: RepeatedLayout::ExplicitItems(vec![[left as f32, top as f32]]),
                        item_template: vec![
                            SpriteBtn::new("room", art, &self.move_action)
                                .pos(0, 0)
                                .node(2),
                        ],
                        z: 0,
                    };
                    nodes.push(NodeKind::Variant {
                        id: state.clone(),
                        state_key: state,
                        variants: [
                            ("static".into(), vec![tile]),
                            ("move".into(), vec![movement]),
                        ]
                        .into(),
                        z: 0,
                    });
                } else {
                    nodes.push(tile);
                }
                if let Some(extra) = decorate(id, x, y) {
                    nodes.extend(extra);
                } else if self.interactive {
                    nodes.push(track(&format!("marker_{id}"), marker, 4));
                    nodes.push(track(&format!("unit_{id}"), at(x, y), 5));
                } else if let Some(entry) = room.obstacle_entry {
                    nodes.push(sprite(&format!("obstacle_{id}"), media(entry), marker, 3))
                }
                if !seen.insert(id) {
                    for node in &mut nodes[start..] {
                        match node {
                            NodeKind::Sprite { id, .. }
                            | NodeKind::SpriteButton { id, .. }
                            | NodeKind::Variant { id, .. }
                            | NodeKind::TimelineTrack { id, .. } => {
                                id.push_str(&format!("_{x}_{y}"))
                            }
                            _ => {}
                        }
                    }
                }
            }
            variants.insert(floor.key, nodes);
        }
        vec![NodeKind::Variant {
            id: self.state_key.clone(),
            state_key: self.state_key,
            variants,
            z,
        }]
    }
}
