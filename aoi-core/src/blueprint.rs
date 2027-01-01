use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct MediaId {
    pub archive: String,
    pub entry: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScreenRoles {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_box: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialogue_value_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alpha_nodes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tick_tracks: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice_list: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streamer_text_keys: Vec<String>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ScreenBlueprint {
    #[serde(default)]
    pub roles: ScreenRoles,
    pub screen_id: String,
    pub canvas: (u32, u32),
    pub nodes: Vec<BlueprintNode>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "rule")]
pub enum PlacementRule {
    AgfOrigin,
    TrackPos {
        key: String,
        fallback_x: f32,
        fallback_y: f32,
    },
    ExplicitPos {
        x: f32,
        y: f32,
    },
    AnchorOffset {
        anchor_x: f32,
        anchor_y: f32,
        dx: f32,
        dy: f32,
    },
    NineSliceMargins {
        x: i32,
        y: i32,
        w: u32,
        h: u32,
        margin_l: u32,
        margin_t: u32,
        margin_r: u32,
        margin_b: u32,
    },
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum CropMode {
    Full,
    /// Logical source rectangles indexed by the repeated item template.
    ItemRegions(Vec<Rect>),
    VerticalStates(u8),
    HorizontalStates(u8),
    Grid {
        cols: u8,
        rows: u8,
    },
    /// The projection supplies a zero-based row-major cell index.
    Cell {
        cols: u8,
        rows: u8,
        index_key: String,
    },
    ButtonStates {
        cols: u8,
        rows: u8,
        cells: ButtonCells,
        active: Option<ActiveCells>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ButtonCells {
    pub idle: u16,
    pub hover: u16,
    pub pressed: u16,
    pub disabled: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActiveCells {
    pub value_key: String,
    pub cells: ButtonCells,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RepeatedLayout {
    Grid {
        origin_x: i32,
        origin_y: i32,
        cols: u32,
        cell_w: i32,
        cell_h: i32,
    },
    ExplicitItems(Vec<[f32; 2]>),
}
pub type Rect = [i32; 4];
pub type BlueprintNode = NodeKind;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InputBox {
    pub rect: Rect,
    pub value_key: String,
    pub commit_target: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum NodeKind {
    Sprite {
        id: String,
        media_id: MediaId,
        placement: PlacementRule,
        crop: CropMode,
        z: i32,
        visible_when: Option<String>,
        #[serde(default)]
        use_item_media: bool,
    },
    SpriteButton {
        id: String,
        media_id: MediaId,
        placement: PlacementRule,
        crop: CropMode,
        action_target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        visible_when: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hover_target: Option<String>,
        z: i32,
        alpha_mask: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hit_only: bool,
        #[serde(default)]
        use_item_media: bool,
    },
    Repeated {
        id: String,
        list_key: String,
        layout: RepeatedLayout,
        item_template: Vec<BlueprintNode>,
        z: i32,
    },
    Variant {
        id: String,
        state_key: String,
        variants: BTreeMap<String, Vec<BlueprintNode>>,
        z: i32,
    },
    RangeSlider {
        id: String,
        track_media: MediaId,
        thumb_media: MediaId,
        placement: PlacementRule,
        value_key: String,
        min: f64,
        max: f64,
        step: f64,
        commit_target: String,
        z: i32,
    },
    TimelineTrack {
        id: String,
        track_key: String,
        placement: PlacementRule,
        z: i32,
    },
    NineSlicePopup {
        id: String,
        pieces: [MediaId; 5],
        /// Crop a full panel and four clockwise edge strips instead of stretching corners.
        #[serde(default)]
        edge_strips: bool,
        placement: PlacementRule,
        z: i32,
        text_box: Option<Box<BlueprintNode>>,
        input_box: Option<InputBox>,
        buttons: Vec<BlueprintNode>,
    },
    ScrollList {
        id: String,
        rect: Rect,
        row_height: u32,
        list_key: String,
        #[serde(default)]
        item_template: Vec<BlueprintNode>,
        z: i32,
    },
    DigitStrip {
        id: String,
        media_id: MediaId,
        glyph_w: u32,
        glyph_h: u32,
        placement: PlacementRule,
        value_key: String,
        z: i32,
    },
    TextBox {
        id: String,
        rect: Rect,
        padding: u32,
        font_size: u32,
        text_key: String,
        scrollable: bool,
        z: i32,
    },
    ModalDim {
        id: String,
        color_rgba: [f32; 4],
        z: i32,
    },
    StreamerPlaceholder {
        id: String,
        rect: Rect,
        label: String,
        z: i32,
    },
}
