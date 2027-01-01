use super::{scene::UiComponent, *};
pub struct SpriteBtn {
    id: String,
    media: MediaId,
    target: String,
    placement: PlacementRule,
    crop: CropMode,
    hit_only: bool,
    alpha_mask: bool,
    use_item_media: bool,
    visible_when: Option<String>,
    hover_target: Option<String>,
    z: i32,
}

impl SpriteBtn {
    pub fn new(id: impl Into<String>, media: MediaId, target: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            media,
            target: target.into(),
            placement: PlacementRule::AgfOrigin,
            crop: CropMode::Full,
            hit_only: false,
            alpha_mask: true,
            use_item_media: false,
            visible_when: None,
            hover_target: None,
            z: 0,
        }
    }
    pub fn pos(mut self, x: i32, y: i32) -> Self {
        self.placement = at(x, y);
        self
    }
    pub fn origin(mut self) -> Self {
        self.placement = PlacementRule::AgfOrigin;
        self
    }
    pub fn crop(mut self, crop: CropMode) -> Self {
        self.crop = crop;
        self
    }
    pub fn alpha_mask(mut self, mask: bool) -> Self {
        self.alpha_mask = mask;
        self
    }
    pub fn hit_only(mut self) -> Self {
        self.hit_only = true;
        self
    }
    pub fn use_item_media(mut self) -> Self {
        self.use_item_media = true;
        self
    }
    pub fn visible_when(mut self, key: &str) -> Self {
        self.visible_when = Some(key.into());
        self
    }
    pub fn hover_target(mut self, target: impl Into<String>) -> Self {
        self.hover_target = Some(target.into());
        self
    }
    pub fn z(mut self, z: i32) -> Self {
        self.z = z;
        self
    }
    pub fn node(self, z: i32) -> NodeKind {
        NodeKind::SpriteButton {
            id: self.id,
            media_id: self.media,
            placement: self.placement,
            crop: self.crop,
            hit_only: self.hit_only,
            alpha_mask: self.alpha_mask,
            use_item_media: self.use_item_media,
            action_target: self.target,
            visible_when: self.visible_when,
            hover_target: self.hover_target,
            z: z + self.z,
        }
    }
}

impl UiComponent for SpriteBtn {
    fn build(self, z: i32) -> Vec<NodeKind> {
        vec![self.node(z)]
    }
}

pub struct TabStrip {
    pub id_prefix: String,
    pub items: Vec<(MediaId, i32, i32, String)>,
}

impl UiComponent for TabStrip {
    fn build(self, z: i32) -> Vec<NodeKind> {
        self.items
            .into_iter()
            .enumerate()
            .map(|(i, (media, x, y, target))| {
                let cells = |idle| ButtonCells {
                    idle,
                    hover: idle + 2,
                    pressed: idle + 2,
                    disabled: idle,
                };
                SpriteBtn::new(format!("{}_{i}", self.id_prefix), media, &target)
                    .pos(x, y)
                    .crop(CropMode::ButtonStates {
                        cols: 2,
                        rows: 2,
                        cells: cells(0),
                        active: Some(ActiveCells {
                            value_key: target,
                            cells: cells(1),
                        }),
                    })
                    .node(z)
            })
            .collect()
    }
}

pub struct CounterStrip {
    pub id: String,
    pub media: MediaId,
    pub glyph_w: u32,
    pub glyph_h: u32,
    pub x: i32,
    pub y: i32,
    pub value_key: String,
    pub width: usize,
}

impl CounterStrip {
    pub fn format_value(value: i64, width: usize) -> String {
        format!("{value:0width$}")
    }
    pub fn project(&self, projection: &mut crate::session::TitleProjection, value: i64) {
        projection.values.insert(
            self.value_key.clone(),
            Self::format_value(value, self.width).into(),
        );
    }
}

impl UiComponent for CounterStrip {
    fn build(self, z: i32) -> Vec<NodeKind> {
        vec![NodeKind::DigitStrip {
            id: self.id,
            media_id: self.media,
            glyph_w: self.glyph_w,
            glyph_h: self.glyph_h,
            placement: at(self.x, self.y),
            value_key: self.value_key,
            z,
        }]
    }
}

pub struct ActionBar(pub Vec<SpriteBtn>);
impl UiComponent for ActionBar {
    fn build(self, z: i32) -> Vec<NodeKind> {
        self.0.into_iter().map(|b| b.node(z)).collect()
    }
}
