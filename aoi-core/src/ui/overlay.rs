use super::{controls::SpriteBtn, scene::UiComponent, *};
fn dim() -> NodeKind {
    NodeKind::ModalDim {
        id: "dim".into(),
        color_rgba: [0., 0., 0., 0.55],
        z: 0,
    }
}

pub struct ModalOverlay {
    pub pieces: [MediaId; 5],
    pub edge_strips: bool,
    pub font_size: u32,
    pub frame: PlacementRule,
    pub yes: (MediaId, i32, i32),
    pub no: (MediaId, i32, i32),
    pub text_rect: Rect,
    pub input_rect: Rect,
}

impl UiComponent for ModalOverlay {
    fn build(self, z: i32) -> Vec<NodeKind> {
        let button = |id: &str, (media, x, y): &(MediaId, i32, i32)| {
            SpriteBtn::new(id, media.clone(), format!("modal:{id}"))
                .pos(*x, *y)
                .crop(CropMode::VerticalStates(2))
                .node(2)
        };
        let popup = |id: &str, input: bool| {
            vec![
                dim(),
                NodeKind::NineSlicePopup {
                    id: id.into(),
                    pieces: self.pieces.clone(),
                    edge_strips: self.edge_strips,
                    placement: self.frame.clone(),
                    z: 1,
                    text_box: Some(Box::new(text(
                        "popup_message",
                        self.text_rect,
                        self.font_size,
                        1,
                    ))),
                    input_box: input.then(|| InputBox {
                        rect: self.input_rect,
                        value_key: "popup_input_default".into(),
                        commit_target: "modal:confirm".into(),
                    }),
                    buttons: vec![button("confirm", &self.yes), button("cancel", &self.no)],
                },
            ]
        };
        vec![NodeKind::Variant {
            id: "modal_overlay".into(),
            state_key: "modal_kind".into(),
            variants: [
                ("none".into(), vec![]),
                ("confirm".into(), popup("confirm_popup", false)),
                ("text_input".into(), popup("input_popup", true)),
            ]
            .into(),
            z,
        }]
    }
}

pub struct DetailOverlay {
    pub state_key: String,
    pub dim: bool,
    pub panel: MediaId,
    pub children: Vec<NodeKind>,
}

impl UiComponent for DetailOverlay {
    fn build(self, z: i32) -> Vec<NodeKind> {
        let mut nodes = vec![];
        if self.dim {
            nodes.push(dim())
        }
        nodes.push(
            SpriteBtn::new("panel", self.panel, "detail:close")
                .alpha_mask(false)
                .node(1),
        );
        let mut children = self.children;
        scene::shift_z(&mut children, 2);
        nodes.extend(children);
        vec![variant(&self.state_key, "on", nodes, z)]
    }
}
