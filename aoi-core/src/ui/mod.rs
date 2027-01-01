pub mod contract;
pub mod controls;
pub mod grid;
pub mod iso_map;
pub mod map;
pub mod overlay;
pub mod scene;
pub mod stage;
use crate::blueprint::*;
fn at(x: i32, y: i32) -> PlacementRule {
    PlacementRule::ExplicitPos {
        x: x as f32,
        y: y as f32,
    }
}

fn sprite(id: &str, media_id: MediaId, placement: PlacementRule, z: i32) -> NodeKind {
    NodeKind::Sprite {
        id: id.into(),
        media_id,
        placement,
        z,
        crop: CropMode::Full,
        visible_when: None,
        use_item_media: false,
    }
}

fn track(key: &str, placement: PlacementRule, z: i32) -> NodeKind {
    NodeKind::TimelineTrack {
        id: key.into(),
        track_key: key.into(),
        placement,
        z,
    }
}

fn text(key: &str, rect: Rect, font_size: u32, z: i32) -> NodeKind {
    NodeKind::TextBox {
        id: key.trim_start_matches('$').into(),
        text_key: key.into(),
        rect,
        padding: 0,
        font_size,
        scrollable: false,
        z,
    }
}

fn variant(key: &str, state: &str, children: Vec<NodeKind>, z: i32) -> NodeKind {
    NodeKind::Variant {
        id: key.into(),
        state_key: key.into(),
        variants: [(state.into(), children)].into(),
        z,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        contract::{ContractViolation::*, *},
        controls::*,
        grid::*,
        iso_map::*,
        map::*,
        overlay::*,
        scene::*,
        stage::*,
        *,
    };
    use crate::session::TitleProjection;
    fn art() -> MediaId {
        MediaId {
            archive: "art".into(),
            entry: "tile".into(),
        }
    }
    fn button(id: &str) -> SpriteBtn {
        SpriteBtn::new(id, art(), "select")
    }
    fn bp(nodes: Vec<NodeKind>) -> ScreenBlueprint {
        ScreenBlueprint {
            roles: Default::default(),
            screen_id: "test".into(),
            canvas: (640, 480),
            nodes,
        }
    }
    #[test]
    fn hit_only_defaults_to_false() {
        let plain = serde_json::to_value(button("plain").node(0)).unwrap();
        assert!(plain.get("hit_only").is_none());
        assert!(matches!(
            serde_json::from_value(plain).unwrap(),
            NodeKind::SpriteButton {
                hit_only: false,
                ..
            }
        ));
        let hit = serde_json::to_value(button("hit").hit_only().node(0)).unwrap();
        assert_eq!(hit["hit_only"], true);
        assert_eq!(hit["alpha_mask"], true);
    }
    #[test]
    fn layers_shift_roots_only() {
        let mut scene = SceneBuilder::new("test", (640, 480));
        scene
            .layer(
                Layer::Panel,
                vec![variant("state", "on", button("same").build(3), 2)],
            )
            .component(
                Layer::Hud,
                ActionBar(vec![button("same"), button("same").z(3)]),
            );
        let bp = scene.build();
        assert!(
            matches!(&bp.nodes[0],NodeKind::Variant{z:52,variants,..} if matches!(variants["on"][0],NodeKind::SpriteButton{z:3,..}))
        );
        assert!(matches!(
            bp.nodes[1..],
            [
                NodeKind::SpriteButton { z: 30, .. },
                NodeKind::SpriteButton { z: 33, .. }
            ]
        ));
        let mut p = TitleProjection::default();
        p.variants.insert("state".into(), "on".into());
        assert_eq!(
            validate_blueprint_contract(&bp, &p),
            [DuplicateId("same".into())]
        );
    }
    #[test]
    fn tabs_and_counter_share_projection_keys() {
        let tabs = TabStrip {
            id_prefix: "tab".into(),
            items: vec![
                (art(), 1, 2, "first".into()),
                (art(), 4, 5, "second".into()),
            ],
        };
        for node in tabs.build(1) {
            assert!(
                matches!(node,NodeKind::SpriteButton{action_target,crop:CropMode::ButtonStates{cols:2,rows:2,active:Some(a),..},..} if a.value_key==action_target&&a.cells.idle==1)
            );
        }
        let counter = CounterStrip {
            id: "count".into(),
            media: art(),
            glyph_w: 8,
            glyph_h: 9,
            x: 1,
            y: 2,
            value_key: "value".into(),
            width: 4,
        };
        let mut p = TitleProjection::default();
        counter.project(&mut p, 42);
        assert!(
            matches!(&counter.build(0)[0],NodeKind::DigitStrip{value_key,..} if p.values[value_key]=="0042")
        );
        assert_eq!(CounterStrip::format_value(123, 2), "123");
    }
    #[test]
    fn modal_modes() {
        let modal = ModalOverlay {
            edge_strips: false,
            font_size: 20,
            pieces: std::array::from_fn(|_| art()),
            frame: PlacementRule::NineSliceMargins {
                x: 0,
                y: 0,
                w: 200,
                h: 100,
                margin_l: 5,
                margin_r: 5,
                margin_t: 5,
                margin_b: 5,
            },
            yes: (art(), 10, 20),
            no: (art(), 60, 20),
            text_rect: [1, 2, 50, 20],
            input_rect: [3, 4, 50, 20],
        };
        let NodeKind::Variant { variants, .. } = &modal.build(100)[0] else {
            panic!()
        };
        assert!(variants["none"].is_empty());
        for key in ["confirm", "text_input"] {
            assert!(
                matches!(&variants[key][..],[NodeKind::ModalDim{..},NodeKind::NineSlicePopup{input_box,buttons,text_box:Some(_),..}] if input_box.is_some()==(key=="text_input")&&buttons.len()==2)
            );
        }
    }
    #[test]
    fn portraits_and_choice_labels() {
        let rect = [0, 0, 200, 30];
        let nodes = StageLayer {
            frame_id: "panel",
            dialogue_key: "caption",
            choice_list: "answers",

            portrait_count: 2,
            face: true,
            message: MessageBox {
                frame: art(),
                namebar: art(),
                speaker: rect,
                dialogue: rect,
                indicator: art(),
                font_size: 16,
            },
            choice_media: art(),
            choice_layout: RepeatedLayout::ExplicitItems(vec![[0., 0.]]),
            choice_label: rect,
        }
        .build(10);
        assert!(
            matches!(&nodes[2],NodeKind::TimelineTrack{placement:PlacementRule::TrackPos{key,..},..} if key=="track_pos:portrait_1")
        );
        assert!(
            matches!(&nodes[3],NodeKind::Variant{variants,z:13,..} if variants["off"].is_empty() && matches!(&variants["on"][..], [
                NodeKind::Sprite{z:0,..},
                NodeKind::TimelineTrack{track_key,placement:PlacementRule::AgfOrigin,z:2,..},
                NodeKind::Sprite{z:1,visible_when:Some(key),..},NodeKind::TextBox{z:3,..},NodeKind::TextBox{z:3,..},NodeKind::Sprite{z:4,..}
            ] if track_key=="face" && key=="has_speaker"))
        );
        assert!(
            matches!(&nodes[4],NodeKind::Repeated{item_template,..} if matches!(&item_template[..],[NodeKind::SpriteButton{..},NodeKind::TextBox{text_key,..}] if text_key=="$item_label"))
        );
    }
    fn map_pin() -> MapPin {
        MapPin {
            art_cols: 1,
            id: "gate".into(),
            x: 10,
            y: 20,
            outline: art(),
            hit_media: art(),
            action: "select".into(),
            hover: "preview".into(),
            attachments: vec![text("badge", [1, 2, 10, 10], 8, 3)],
        }
    }

    #[test]
    fn map_pin_crops_art_and_hit_to_one_frame() {
        let mut pin = map_pin();
        pin.art_cols = 2;
        let nodes = pin.build(0);
        let NodeKind::Repeated { item_template, .. } = &nodes[0] else {
            panic!()
        };
        assert!(matches!(
            &item_template[..],
            [
                NodeKind::Sprite {
                    crop: CropMode::Grid { cols: 2, rows: 1 },
                    ..
                },
                NodeKind::SpriteButton {
                    crop: CropMode::Grid { cols: 2, rows: 1 },
                    ..
                },
                NodeKind::Sprite {
                    crop: CropMode::Full,
                    ..
                },
                ..
            ]
        ));
    }

    #[test]
    fn map_pin_uses_local_coordinates() {
        let map = bp(WorldMap {
            backdrop: art(),
            pins: vec![map_pin()],
            preview: Some(DetailOverlay {
                state_key: "preview".into(),
                dim: true,
                panel: art(),
                children: vec![],
            }),
        }
        .build(10));
        let NodeKind::Repeated {
            id,
            layout: RepeatedLayout::ExplicitItems(points),
            item_template,
            ..
        } = &map.nodes[1]
        else {
            panic!()
        };
        assert_eq!(id, "pin_gate");
        assert_eq!(points, &[[10., 20.]]);
        assert!(
            matches!(&item_template[..],[NodeKind::Sprite{use_item_media:true,..},NodeKind::SpriteButton{alpha_mask:false,hover_target:Some(h),..},NodeKind::Sprite{visible_when:Some(_),..},NodeKind::TextBox{..}] if h=="preview")
        );
        assert!(
            matches!(&map.nodes[2],NodeKind::Variant{variants,..} if matches!(&variants["on"][1],NodeKind::SpriteButton{action_target,..} if action_target=="detail:close"))
        );
        assert!(find_coord_baked_keys(&map).is_empty());
    }
    #[test]
    fn explicit_corridor_centers() {
        for interactive in [false, true] {
            let map = IsoGridMap {
                state_key: "level".into(),
                move_action: "walk".into(),
                corridor_entry: |id| format!("path{id}.agf"),
                interactive,
                archive: "tiles".into(),
                backdrop: None,
                line_sizes: [(42, (10, 6))].into(),
                origin: (100, 0),
                axis_x: (-8, 4),
                axis_y: (8, 4),
                room_anchor: (8, 4),
                marker_anchor: (1, 1),
                floors: vec![FloorLayout {
                    key: "a".into(),
                    corridors: vec![CorridorTile {
                        gx: 1,
                        gy: 3,
                        line_id: 42,
                    }],
                    rooms: vec![RoomTile {
                        id: 7,
                        gx: 0,
                        gy: 1,
                        sprite_entry: "room".into(),
                        obstacle_entry: Some("icon".into()),
                    }],
                }],
            };
            let NodeKind::Variant {
                state_key,
                variants,
                ..
            } = &map.build(10)[0]
            else {
                panic!()
            };
            assert_eq!(state_key, "level");
            let nodes = &variants["a"];
            assert!(
                matches!(&nodes[0],NodeKind::Sprite{placement:PlacementRule::ExplicitPos{x:111.,y:13.},media_id,..} if media_id.entry=="path42.agf")
            );
            assert_eq!(nodes.len(), if interactive { 4 } else { 3 });
        }
    }
    #[test]
    fn active_contract_and_static_key_scan() {
        let grid = PagedGrid {
            origin_x: 1,
            origin_y: 2,
            cols: 3,
            cell_w: 4,
            cell_h: 5,
            list_key: "items".into(),
            item_template: button("item")
                .crop(CropMode::Cell {
                    cols: 2,
                    rows: 1,
                    index_key: "foo_12_34".into(),
                })
                .build(0),
            navigation: Some(Navigation::Buttons(Box::new([
                button("prev"),
                button("next"),
            ]))),
        };
        let mut nodes = grid.build(0);
        assert!(matches!(
            nodes[0],
            NodeKind::Repeated {
                layout: RepeatedLayout::Grid { cols: 3, .. },
                ..
            }
        ));
        nodes.push(NodeKind::RangeSlider {
            id: "slider".into(),
            track_media: art(),
            thumb_media: art(),
            placement: at(0, 0),
            value_key: "level".into(),
            min: 0.,
            max: 1.,
            step: 1.,
            commit_target: "set".into(),
            z: 1,
        });
        nodes.push(SpriteBtn::new("invalid", art(), "").node(1));
        let bp = bp(vec![variant("view", "on", nodes, 0)]);
        let mut p = TitleProjection::default();
        assert_eq!(find_coord_baked_keys(&bp), ["foo_12_34"]);
        assert_eq!(
            validate_blueprint_contract(&bp, &p),
            [MissingVariant("view".into())]
        );
        p.variants.insert("view".into(), "off".into());
        assert!(validate_blueprint_contract(&bp, &p).is_empty());
        p.variants.insert("view".into(), "on".into());
        assert_eq!(
            validate_blueprint_contract(&bp, &p),
            [
                MissingList("items".into()),
                MissingValue("foo_12_34".into()),
                MissingVariant("pages".into()),
                MissingValue("level".into()),
                EmptyAction("invalid".into())
            ]
        );
    }
}
