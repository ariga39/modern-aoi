use super::{controls::SpriteBtn, scene::UiComponent, *};
pub struct MessageBox {
    pub frame: MediaId,
    pub namebar: MediaId,
    pub speaker: Rect,
    pub dialogue: Rect,
    pub indicator: MediaId,
    pub font_size: u32,
}

pub struct StageLayer {
    pub frame_id: &'static str,
    pub dialogue_key: &'static str,
    pub choice_list: &'static str,
    pub portrait_count: usize,
    pub face: bool,
    pub message: MessageBox,
    pub choice_media: MediaId,
    pub choice_layout: RepeatedLayout,
    pub choice_label: Rect,
}

impl UiComponent for StageLayer {
    fn build(self, z: i32) -> Vec<NodeKind> {
        self.build_with_advance(z, None, PlacementRule::AgfOrigin, CropMode::Full)
    }
}

impl StageLayer {
    pub fn roles(&self) -> ScreenRoles {
        ScreenRoles {
            dialogue_box: Some(self.dialogue_key.into()),
            dialogue_value_key: Some(self.dialogue_key.into()),
            alpha_nodes: vec![self.frame_id.into()],
            choice_list: Some(self.choice_list.into()),
            ..Default::default()
        }
    }
    pub fn build_with_advance(
        self,
        z: i32,
        advance: Option<SpriteBtn>,
        indicator_placement: PlacementRule,
        indicator_crop: CropMode,
    ) -> Vec<NodeKind> {
        let mut nodes = stage_tracks(self.portrait_count, z);
        let m = self.message;
        let mut children = vec![sprite(self.frame_id, m.frame, PlacementRule::AgfOrigin, 0)];
        if let Some(button) = advance {
            children.push(button.node(0));
        }
        if self.face {
            children.push(track("face", PlacementRule::AgfOrigin, 2));
        }
        children.extend([
            NodeKind::Sprite {
                id: "namebar".into(),
                media_id: m.namebar,
                placement: PlacementRule::AgfOrigin,
                crop: CropMode::Full,
                z: 1,
                visible_when: Some("has_speaker".into()),
                use_item_media: false,
            },
            text("speaker", m.speaker, m.font_size, 3),
            text(self.dialogue_key, m.dialogue, m.font_size, 3),
            NodeKind::Sprite {
                id: "indicator".into(),
                media_id: m.indicator,
                placement: indicator_placement,
                crop: indicator_crop,
                z: 4,
                visible_when: None,
                use_item_media: false,
            },
        ]);
        nodes.push(NodeKind::Variant {
            id: "show_message_box".into(),
            state_key: "show_message_box".into(),
            variants: [("on".into(), children), ("off".into(), vec![])].into(),
            z: z + 3,
        });
        nodes.push(NodeKind::Repeated {
            id: self.choice_list.into(),
            list_key: self.choice_list.into(),
            layout: self.choice_layout,
            item_template: vec![
                SpriteBtn::new("choice", self.choice_media, "choose")
                    .pos(0, 0)
                    .crop(CropMode::VerticalStates(2))
                    .node(0),
                text("$item_label", self.choice_label, m.font_size, 1),
            ],
            z: z + 7,
        });
        nodes
    }
}

pub fn stage_tracks(portrait_count: usize, z: i32) -> Vec<NodeKind> {
    let mut nodes = vec![track("bg", PlacementRule::AgfOrigin, z)];
    for i in 0..portrait_count {
        let key = format!("portrait_{i}");
        nodes.push(track(
            &key,
            PlacementRule::TrackPos {
                key: format!("track_pos:{key}"),
                fallback_x: 0.,
                fallback_y: 0.,
            },
            z + 1,
        ));
    }
    nodes
}
