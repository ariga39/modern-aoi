use super::*;
#[derive(Clone, Copy, Debug)]
pub enum Layer {
    Background,
    Stage,
    Map,
    Hud,
    Panel,
    Overlay,
    Modal,
}

impl Layer {
    pub const fn base_z(self) -> i32 {
        match self {
            Self::Background => 0,
            Self::Stage | Self::Map => 10,
            Self::Hud => 30,
            Self::Panel => 50,
            Self::Overlay => 80,
            Self::Modal => 100,
        }
    }
}

pub trait UiComponent {
    fn build(self, layer_z: i32) -> Vec<BlueprintNode>;
}

pub struct SceneBuilder {
    screen_id: String,
    canvas: (u32, u32),
    nodes: Vec<BlueprintNode>,
    roles: ScreenRoles,
}

impl SceneBuilder {
    pub fn new(screen_id: impl Into<String>, canvas: (u32, u32)) -> Self {
        Self {
            screen_id: screen_id.into(),
            canvas,
            nodes: vec![],
            roles: ScreenRoles::default(),
        }
    }
    pub fn roles(&mut self, roles: ScreenRoles) -> &mut Self {
        self.roles = roles;
        self
    }
    pub fn tick_track(&mut self, key: impl Into<String>) -> &mut Self {
        self.roles.tick_tracks.push(key.into());
        self
    }
    pub fn layer(&mut self, layer: Layer, mut nodes: Vec<BlueprintNode>) -> &mut Self {
        shift_z(&mut nodes, layer.base_z());
        self.nodes.extend(nodes);
        self
    }
    pub fn component(&mut self, layer: Layer, c: impl UiComponent) -> &mut Self {
        self.nodes.extend(c.build(layer.base_z()));
        self
    }
    pub fn build(self) -> ScreenBlueprint {
        ScreenBlueprint {
            screen_id: self.screen_id,
            canvas: self.canvas,
            nodes: self.nodes,
            roles: self.roles,
        }
    }
}

pub(super) fn shift_z(nodes: &mut [NodeKind], offset: i32) {
    for node in nodes {
        match node {
            NodeKind::Sprite { z, .. }
            | NodeKind::SpriteButton { z, .. }
            | NodeKind::Repeated { z, .. }
            | NodeKind::Variant { z, .. }
            | NodeKind::RangeSlider { z, .. }
            | NodeKind::TimelineTrack { z, .. }
            | NodeKind::NineSlicePopup { z, .. }
            | NodeKind::ScrollList { z, .. }
            | NodeKind::DigitStrip { z, .. }
            | NodeKind::TextBox { z, .. }
            | NodeKind::ModalDim { z, .. }
            | NodeKind::StreamerPlaceholder { z, .. } => *z += offset,
        }
    }
}
