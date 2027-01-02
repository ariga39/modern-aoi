use super::bp_office::{
    A, button, digits_at, grid, item_button, items, sheet, show, sprite, text, variant, vertical,
};
use aoi_core::blueprint::{NodeKind as Node, PlacementRule};
use aoi_core::ui::{grid::ScrollPanel, scene::UiComponent};

pub(super) const CG_PAGE: usize = 25;
pub(super) const EVENT_PAGE: usize = 10;

fn thumbnail(mut node: Node, x: i32, w: u32, h: u32) -> Node {
    // The gallery can receive full-size artwork when no small preview exists.
    let placement = match &mut node {
        Node::SpriteButton {
            placement,
            alpha_mask,
            ..
        } => {
            *alpha_mask = false;
            placement
        }
        Node::Sprite { placement, .. } => placement,
        _ => unreachable!(),
    };
    *placement = PlacementRule::NineSliceMargins {
        x,
        y: 0,
        w,
        h,
        margin_l: 0,
        margin_t: 0,
        margin_r: 0,
        margin_b: 0,
    };
    node
}

pub(super) fn track(key: &str, x: i32, y: i32, z: i32) -> Node {
    Node::TimelineTrack {
        id: key.into(),
        track_key: key.into(),
        placement: PlacementRule::ExplicitPos {
            x: x as f32,
            y: y as f32,
        },
        z,
    }
}

pub(super) fn screen(id: &str) -> Option<Vec<Node>> {
    let mut nodes = match id {
        "ExtraMain" => {
            let mut n = vec![
                sprite(A, "exm_a00", 0, 0, 0),
                button(A, "exm_a01", 1061, 640, "extra:back"),
            ];
            for (i, (x, y, action)) in [
                (164, 117, "cg"),
                (673, 116, "evnt_a"),
                (427, 202, "sound"),
                (340, 406, "evnt_b"),
                (576, 486, "combos"),
                (846, 315, "treasures"),
                (92, 507, "hint"),
            ]
            .into_iter()
            .enumerate()
            {
                n.push(button(
                    A,
                    &format!("exm_b0{i}"),
                    x,
                    y,
                    &format!("extra:{action}"),
                ));
            }
            n
        }
        "ExtraCg" => vec![
            sprite(A, "exc_a00", 0, 0, 0),
            items(
                "cg_page",
                85,
                71,
                5,
                207,
                119,
                vec![
                    sprite(A, "exc_a01", 0, 0, 0),
                    thumbnail(item_button(A, "exc_a01", "extra:cg_view"), 0, 202, 116),
                ],
            ),
            button(A, "exc_a03", 1118, 70, "extra:prev"),
            sprite(A, "exc_a05", 1118, 103, 1),
            sprite(A, "exc_a06", 1118, 103, 2),
            button(A, "exc_a04", 1118, 623, "extra:next"),
            button(A, "exc_a02", 1160, 635, "extra:back"),
            show(
                "viewing",
                vec![items(
                    "cg_full",
                    0,
                    0,
                    1,
                    0,
                    0,
                    vec![item_button(A, "exc_a01", "extra:cg_view")],
                )],
            ),
        ],
        "ExtraEvnt" => vec![variant(
            "event_mode",
            ["a", "b"].map(|m| (m.into(), events(m))),
            0,
        )],
        "ExtraSound" => sound(),
        "ExtraHint" => vec![
            sprite(A, "exm_a00", 0, 0, 0),
            button(A, "exm_a01", 1061, 640, "extra:back"),
            ScrollPanel {
                rect: [64, 88, 1120, 520],
                row_height: 54,
                list_key: "extra_hints".into(),
                item_template: vec![],
            }
            .build(5)
            .remove(0),
        ],
        _ => return None,
    };
    if matches!(id, "ExtraCg" | "ExtraEvnt") {
        for (x, key) in [
            (811, "unlocked_str"),
            (906, "total_str"),
            (1002, "completion_str"),
        ] {
            nodes.push(digits_at(A, "exc_2530", (25, 30), x, 14, key, 6));
        }
    }
    Some(nodes)
}

fn events(mode: &str) -> Vec<Node> {
    let name = |id| format!("ext_{mode}{id:02}");
    let mut n = vec![
        sprite(A, &name(0), 0, 0, 0),
        sheet(A, &name(2), 1040, 262, "extra:mode", (1, 3)),
        button(A, &name(4), 933, 88, "extra:prev"),
        sprite(A, &name(6), 933, 121, 1),
        sprite(A, &name(7), 933, 121, 2),
        button(A, &name(5), 933, 641, "extra:next"),
        button(A, &name(3), 1160, 635, "extra:back"),
    ];
    let mut thumb = sprite(A, &name(1), 6, 0, 7);
    if let Node::Sprite { use_item_media, .. } = &mut thumb {
        *use_item_media = true;
    }
    n.push(items(
        "event_page",
        85,
        83,
        1,
        0,
        59,
        vec![
            vertical(A, &name(1), 0, 0, "extra:evnt_play", 3, 6),
            thumbnail(thumb, 6, 106, 60),
            text("$item_label", [220, 16, 615, 36]),
        ],
    ));
    n
}

fn sound() -> Vec<Node> {
    let mut n = vec![
        sprite(A, "exs_a00", 0, 0, 0),
        button(A, "exs_a05", 1160, 635, "extra:back"),
        grid(A, "exs_c02", "sound_vol_bar", 777, 661, 16, 1),
    ];
    for i in 0..37 {
        let (x, y) = if i < 33 {
            (97 + i % 3 * 360, 87 + i / 3 * 40)
        } else {
            (97, 527 + (i - 33) * 40)
        };
        n.push(sheet(
            A,
            &format!("exs_b{:02}", i + 1),
            x,
            y,
            &format!("extra:bgm:{}", i + 1),
            (1, 3),
        ));
    }
    for (name, x, y, action) in [
        ("exs_a01", 646, 543, "prev"),
        ("exs_a04", 766, 543, "stop"),
        ("exs_a02", 886, 543, "play"),
        ("exs_a03", 1046, 543, "next"),
        ("exs_c01", 720, 655, "down"),
        ("exs_c00", 872, 655, "up"),
    ] {
        n.push(sheet(A, name, x, y, &format!("extra:bgm:{action}"), (1, 3)));
    }
    n
}

#[cfg(test)]
mod tests {
    use super::super::{
        Data, blueprints, flow,
        state::{KaitouState, Screen},
        tables::{ExCgDef, ExEvntDef},
    };
    use super::*;
    use aoi_core::{
        blueprint::CropMode,
        profile::{Profile, Progress},
        session::{SemanticAction, TitleProjection},
    };

    struct Run {
        data: Data,
        p: Progress,
        profile: Profile,
        _tmp: tempfile::TempDir,
    }

    impl Run {
        fn new(screen: Screen) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            Self {
                profile: Profile::open(tmp.path()).unwrap(),
                _tmp: tmp,
                data: Data::default(),
                p: Progress {
                    title_state: KaitouState {
                        screen,
                        ..Default::default()
                    }
                    .to_value()
                    .unwrap(),
                    ..Default::default()
                },
            }
        }
        fn view(&self) -> TitleProjection {
            flow::project_session(
                &self.data,
                &self.p,
                &self.profile,
                &Default::default(),
                &Default::default(),
            )
        }
        fn send(&mut self, target: &str, value: serde_json::Value) -> TitleProjection {
            assert!(self.view().available_actions.contains(target), "{target}");
            flow::apply_inspected(
                &self.data,
                &mut self.p,
                &mut self.profile,
                &Default::default(),
                &SemanticAction {
                    target: target.into(),
                    value,
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
            self.view()
        }
    }

    #[test]
    fn gallery_pages_modes_and_controls() {
        let mut run = Run::new(Screen::ExtraMain);
        run.data.tables.ex_cgs = (0..26)
            .map(|i| ExCgDef {
                file: format!("test{i}.agf"),
                flag: 1,
            })
            .collect();
        run.profile.global.unlocked.insert("test0.agf".into());
        run.profile.global.unlocked.insert("demo.box".into());
        let event = |name: &str| ExEvntDef {
            title: name.into(),
            flag: 2,
            archive: "demo.box".into(),
            entry: 0,
            thumb: format!("{name}.agf"),
        };
        run.data.tables.ex_evnts_a.push(event("first"));
        run.data.tables.ex_evnts_b.push(event("second"));
        run.data
            .tables
            .ex_evnts_b
            .extend((0..10).map(|_| event("more")));
        for node in screen("ExtraMain").unwrap() {
            if let Node::SpriteButton { action_target, .. } = node {
                assert!(run.view().available_actions.contains(&action_target));
            }
        }
        let p = run.send("extra:cg", Default::default());
        assert_eq!(p.lists["cg_page"].len(), 25);
        assert_eq!(p.values["unlocked_str"], "  1");
        assert_eq!(p.values["total_str"], " 26");
        assert_eq!(p.values["completion_str"], "  3");
        assert_eq!(
            p.lists["cg_page"][0].thumbnail.as_ref().unwrap().archive,
            "sam"
        );
        assert!(p.lists["cg_page"][1].thumbnail.is_none());
        assert_eq!(
            run.send("extra:next", Default::default()).lists["cg_page"][0].instance_id,
            "cg_25"
        );
        assert!(
            screen("ExtraCg")
                .unwrap()
                .iter()
                .any(|n| matches!(n,Node::Repeated{list_key,..} if list_key=="cg_page"))
        );
        run.send("extra:back", Default::default());
        let p = run.send("extra:evnt_b", Default::default());
        assert_eq!(p.variants["event_mode"], "b");
        assert_eq!(p.lists["event_page"][0].instance_id, "evnt_1");
        assert_eq!(
            p.lists["event_page"][0].thumbnail.as_ref().unwrap().entry,
            "second.agf"
        );
        assert_eq!(p.lists["event_page"][9].instance_id, "evnt_10");
        assert_eq!(
            run.send("extra:next", Default::default()).lists["event_page"][0].instance_id,
            "evnt_11"
        );
        assert_eq!(
            run.send("extra:mode", Default::default()).lists["event_page"][0]
                .thumbnail
                .as_ref()
                .unwrap()
                .entry,
            "first.agf"
        );
        assert!(
            matches!(&screen("ExtraEvnt").unwrap()[0],Node::Variant{variants,..} if variants.len()==2)
        );
        run.send("extra:back", Default::default());
        run.send("extra:sound", Default::default());
        assert_eq!(screen("ExtraSound").unwrap().iter().filter(|n|matches!(n,Node::SpriteButton{media_id,crop:CropMode::ButtonStates{cols:1,rows:3,..},..} if media_id.entry.starts_with("exs_b"))).count(),37);
        run.send("extra:bgm:37", Default::default());
        run.send("extra:bgm:next", Default::default());
        assert_eq!(
            KaitouState::from_value(&run.p.title_state)
                .unwrap()
                .sound_track,
            1
        );
        assert_eq!(
            run.send("extra:bgm:up", Default::default()).values["sound_vol_bar"],
            9
        );
        run.send("extra:back", Default::default());
        assert_eq!(
            run.send("extra:hint", Default::default()).screen_id,
            "ExtraHint"
        );
    }

    #[test]
    fn logo_steps_and_key_config_returns_to_options() {
        let mut run = Run::new(Screen::Logo);
        assert!(
            matches!(&blueprints::screen("Logo").unwrap().nodes[1],Node::SpriteButton{crop:CropMode::Cell{cols:4,rows:6,index_key},..} if index_key=="logo_frame")
        );
        for i in 0..24 {
            assert_eq!(run.view().values["logo_frame"], i);
            assert_eq!(run.send("tick", 2.into()).values["logo_frame"], i);
            run.send("tick", 1.into());
        }
        assert_eq!(run.send("tick", 17.into()).values["logo_frame"], 23);
        run.send("tick", 1.into());
        assert_eq!(run.view().screen_id, "Title");
        run.send("open:option", Default::default());
        let p = run.send("option:keyconfig", Default::default());
        assert_eq!(p.screen_id, "KeyConfig");
        let bp = blueprints::screen("KeyConfig").unwrap();
        assert_eq!(
            bp.nodes
                .iter()
                .filter(|n| matches!(
                    n,
                    Node::SpriteButton {
                        crop: CropMode::ButtonStates {
                            cols: 2,
                            rows: 2,
                            active: Some(_),
                            ..
                        },
                        ..
                    }
                ))
                .count(),
            3
        );
        assert_eq!(
            run.send("keyconfig:tab:2", Default::default()).values["keyconfig:tab:2"],
            true
        );
        run.send("keyconfig:binding:3", "Demo".into());
        assert_eq!(
            run.send("keyconfig:apply", Default::default()).screen_id,
            "OptionWnd"
        );
        assert_eq!(
            run.send("option:keyconfig", Default::default()).values["binding_3"],
            "Demo"
        );
        let reset = run.send("keyconfig:reset", Default::default());
        assert_eq!(reset.values["binding_0"], "Num<8>");
        assert_eq!(reset.values["binding_3"], "Num<6>");
        assert_eq!(
            run.send("keyconfig:back", Default::default()).screen_id,
            "OptionWnd"
        );
    }
}
