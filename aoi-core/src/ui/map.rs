use super::{controls::SpriteBtn, scene::UiComponent, *};
/// Project a single item with a thumbnail into the pin_{id} list.
/// Attachments use local coordinates relative to the pin.
pub struct MapPin {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub outline: MediaId,
    pub art_cols: u8,
    /// Transparent hit area matching the artwork bounds.
    pub hit_media: MediaId,
    pub action: String,
    pub hover: String,
    pub attachments: Vec<NodeKind>,
}

impl UiComponent for MapPin {
    fn build(self, z: i32) -> Vec<NodeKind> {
        let key = format!("pin_{}", self.id);
        let crop = match self.art_cols {
            0 | 1 => CropMode::Full,
            cols => CropMode::Grid { cols, rows: 1 },
        };
        let mut children = vec![
            NodeKind::Sprite {
                id: "art".into(),
                media_id: self.outline.clone(),
                placement: at(0, 0),
                crop: crop.clone(),
                z: 0,
                visible_when: None,
                use_item_media: true,
            },
            SpriteBtn::new("hit", self.hit_media, self.action)
                .pos(0, 0)
                .crop(crop)
                .alpha_mask(false)
                .hover_target(self.hover)
                .node(1),
            NodeKind::Sprite {
                id: "outline".into(),
                media_id: self.outline,
                placement: at(0, 0),
                crop: CropMode::Full,
                z: 2,
                visible_when: Some(format!("highlight:{key}")),
                use_item_media: false,
            },
        ];
        let mut attachments = self.attachments;
        scene::shift_z(&mut attachments, 3);
        children.extend(attachments);
        vec![NodeKind::Repeated {
            id: key.clone(),
            list_key: key,
            layout: RepeatedLayout::ExplicitItems(vec![[self.x as f32, self.y as f32]]),
            item_template: children,
            z,
        }]
    }
}

pub struct WorldMap {
    pub backdrop: MediaId,
    pub pins: Vec<MapPin>,
    pub preview: Option<super::overlay::DetailOverlay>,
}

impl UiComponent for WorldMap {
    fn build(self, z: i32) -> Vec<NodeKind> {
        let mut nodes = vec![sprite(
            "backdrop",
            self.backdrop,
            PlacementRule::AgfOrigin,
            z,
        )];
        for pin in self.pins {
            nodes.extend(pin.build(z + 1))
        }
        if let Some(preview) = self.preview {
            nodes.extend(preview.build(z + 10))
        }
        nodes
    }
}
