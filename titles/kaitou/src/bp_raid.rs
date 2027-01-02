use super::bp_office::media;
use super::{
    Data,
    bp_extra::track,
    bp_office::{
        A, B, BUILD, button, cell, digits, digits_at, grid, item_button, items, sheet, show,
        sprite, text, variant,
    },
};
use aoi_core::blueprint::NodeKind as Node;
use aoi_core::ui::{
    controls::SpriteBtn,
    iso_map::{CorridorTile, FloorLayout, IsoGridMap, RoomTile},
    scene::{Layer, SceneBuilder},
};
use std::collections::BTreeMap;

pub(super) const UNIT_LAYERS: usize = 8;
pub(super) const HAND: usize = 7;
pub(super) const TURNS: usize = 5;
pub(super) const RESULTS: usize = 3;

pub(super) fn screen(id: &str) -> Option<Vec<Node>> {
    match id {
        "BuildResult" => Some(result()),
        _ => None,
    }
}

pub(super) fn map(data: &Data, interactive: bool) -> IsoGridMap {
    let mut floors = BTreeMap::<_, Vec<_>>::new();
    for room in &data.tables.rooms {
        for (gx, gy) in
            std::iter::once((room.gx, room.gy)).chain(room.other_positions.iter().copied())
        {
            floors
                .entry((room.build_id, room.floor))
                .or_default()
                .push(RoomTile {
                    id: room.id,
                    gx,
                    gy,
                    sprite_entry: if interactive && room.sprite_id == 507 {
                        "rmap000.agf".into()
                    } else {
                        format!("rmap{:03}.agf", room.sprite_id)
                    },
                    obstacle_entry: None,
                });
        }
    }
    let floors = floors
        .into_iter()
        .map(|(key @ (building, floor), rooms)| {
            let mut corridors = data
                .tables
                .floor_corridors
                .get(&key)
                .cloned()
                .unwrap_or_default();
            if data.tables.floor_corridors.is_empty() {
                for route in data
                    .tables
                    .routes
                    .iter()
                    .filter(|r| (r.build_id, r.floor) == key)
                {
                    let Some(room) = rooms.get(route.room_idx as usize) else {
                        continue;
                    };
                    for (to, label) in &route.edges {
                        let Some(other) = rooms.get(*to) else {
                            continue;
                        };
                        let line_id = if label.is_empty() {
                            u8::from(room.gx == other.gx)
                        } else if let Ok(id @ 0..=11) = label.parse::<u8>() {
                            id
                        } else {
                            continue;
                        };
                        let tile = CorridorTile {
                            gx: room.gx,
                            gy: room.gy,
                            line_id,
                        };
                        if (data.line_sizes.contains_key(&line_id)
                            || data.line_origins.contains_key(&line_id))
                            && !corridors.contains(&tile)
                        {
                            corridors.push(tile);
                        }
                    }
                }
            }
            FloorLayout {
                key: format!("{building}_{floor}"),
                rooms,
                corridors,
            }
        })
        .collect();
    IsoGridMap {
        state_key: if interactive { "raid_floor" } else { "floor" }.into(),
        move_action: "raid:move".into(),
        corridor_entry: |id| format!("line{id:02}.agf"),
        interactive,
        archive: BUILD.into(),
        line_sizes: data.line_sizes.clone(),
        floors,
        backdrop: None,
        origin: (839, -98),
        axis_x: (-60, 30),
        axis_y: (82, 41),
        room_anchor: (87, 44),
        marker_anchor: (14, 28),
    }
}

pub(super) fn floor_nodes(data: &Data, interactive: bool) -> Vec<Node> {
    map(data, interactive).build_decorated(0, &data.line_origins, |id, x, y| {
        let mut nodes = Vec::new();
        if interactive {
            nodes.push(
                SpriteBtn::new(
                    format!("enter_{id}"),
                    media(BUILD, "rmap000"),
                    "raid:toggle_map",
                )
                .pos(x - 87, y - 44)
                .hit_only()
                .visible_when(&format!("current_{id}"))
                .node(3),
            );
            nodes.push(track(&format!("marker_{id}"), x - 35, y + 23, 4));
            nodes.push(track(&format!("unit_{id}"), x - 52, y - 61, 5));
            nodes.push(track(&format!("partner_{id}"), x - 22, y - 48, 5));
        } else if !data
            .tables
            .rooms
            .iter()
            .any(|r| r.id == id && r.sprite_id == 507)
        {
            let mut bar = sprite(B, "act_g00", x - 35, y + 23, 4);
            if let Node::Sprite { id: key, .. } = &mut bar {
                *key = format!("bar_{id}");
            }
            nodes.push(bar);
        }
        Some(nodes)
    })
}

pub(super) fn building_hud() -> Vec<Node> {
    vec![
        sprite(B, "act_b04", 0, 0, 1),
        track("landmark", 3, 20, 2),
        sprite(B, "act_b00", 25, 198, 3),
        grid(A, "ofc_g01", "raid_name", 40, 198, 1, 25),
        grid(A, "ofc_g02", "raid_vigil", 42, 197, 1, 7),
        grid(B, "act_b01", "info_max_cell", 112, 233, 1, 12),
        cell(
            B,
            "act_b02",
            (112, 233),
            (1, 12),
            "info_cell",
            5,
            Some("has_info".into()),
        ),
        digits(B, "act_b03", (20, 23), 143, 252, "building_loot"),
        text("vigilance", [122, 275, 104, 26]),
        text("rival", [106, 296, 115, 26]),
    ]
}

fn motion_track(key: String, x: f32, y: f32, z: i32) -> Node {
    Node::TimelineTrack {
        id: key.clone(),
        placement: aoi_core::blueprint::PlacementRule::TrackPos {
            key: format!("track_pos:{key}"),
            fallback_x: x,
            fallback_y: y,
        },
        track_key: key,
        z,
    }
}

pub(super) fn raid(scene: &mut SceneBuilder, data: &Data) {
    scene.layer(Layer::Background, vec![track("raid_background", 0, 0, 0)]);
    scene.layer(
        Layer::Map,
        vec![variant(
            "raid_view",
            [
                ("map".into(), floor_nodes(data, true)),
                ("room".into(), {
                    let mut nodes =
                        vec![track("interior", 291, 0, 1), track("obstacle", 291, 0, 2)];
                    for i in 0..UNIT_LAYERS {
                        nodes.push(motion_track(format!("actor_{i}"), 0., 0., 3 + i as i32));
                    }
                    nodes
                }),
            ],
            0,
        )],
    );
    let mut map_hud = vec![
        sprite(B, "act_a00", 0, 11, 5),
        button(B, "act_i00", 1112, 480, "raid:retreat"),
        sprite(B, "act_h00", 205, 477, 4),
        digits(B, "act_h01", (29, 31), 344, 471, "power"),
    ];
    for (x, key) in [(47, "raid_year"), (86, "raid_month"), (160, "raid_week")] {
        map_hud.push(digits(B, "act_a01", (18, 22), x, 11, key));
    }
    let mut room_hud = vec![
        sheet(B, "act_e00", 355, 14, "raid:toggle_map", (1, 1)),
        text("room_name", [444, 24, 160, 29]),
        text("held_adjustment", [685, 194, 70, 24]),
        sprite(B, "act_e01", 539, 66, 3),
        sprite(B, "act_j00", 549, 316, 4),
        digits(B, "act_h01", (29, 31), 719, 317, "difficulty"),
        sprite(B, "act_h00", 580, 373, 4),
        digits(B, "act_h01", (29, 31), 719, 367, "power"),
        digits(B, "act_b03", (20, 23), 702, 413, "margin"),
        button(B, "act_j02", 590, 430, "raid:execute"),
    ];
    for i in 0..4 {
        room_hud.push(show(
            &format!("obstacle_row_{i}"),
            vec![
                track(&format!("obstacle_bar_{i}"), 611, 90 + i * 26, 4),
                digits(
                    B,
                    "act_g06",
                    (17, 18),
                    702,
                    91 + i * 26,
                    &format!("obstacle_{i}"),
                ),
            ],
        ));
    }
    let mut hud = variant(
        "raid_view",
        [("map".into(), map_hud), ("room".into(), room_hud)],
        6,
    );
    if let Node::Variant { id, .. } = &mut hud {
        *id = "raid_hud".into();
    }
    let mut n = building_hud();
    n.extend([
        hud,
        button(A, "ofc_b00", 1215, 543, "open:backlog"),
        button(A, "ofc_b01", 1215, 588, "open:load"),
        button(A, "ofc_b03", 1215, 678, "open:option"),
        sprite(B, "act_d00", 205, 549, 3),
        sheet(B, "act_d01", 1118, 553, "raid:sort", (2, 2)),
        sheet(B, "act_d02", 1118, 596, "raid:sort_type", (2, 2)),
        digits(B, "act_b03", (20, 23), 249, 662, "discard"),
        digits(B, "act_b03", (20, 23), 1167, 662, "deck"),
        button(B, "act_i01", 20, 610, "office:treasures"),
        button(B, "act_i02", 20, 654, "office:combos"),
        show(
            "hand_overflow",
            vec![button(B, "acr_b03", 1210, 553, "raid:hand_page")],
        ),
    ]);
    for i in 0..9 {
        let target = format!("raid:prep:{i}");
        n.push(
            SpriteBtn::new(format!("prep_{i}"), media(B, "act_c00"), &target)
                .pos(18, 336 + i * 26)
                .visible_when(&format!("prep_visible_{i}"))
                .crop(aoi_core::blueprint::CropMode::Cell {
                    cols: 2,
                    rows: 9,
                    index_key: format!("raid_prep_cell_{i}"),
                })
                .alpha_mask(false)
                .node(6),
        );
        n.push(digits(
            B,
            "act_c02",
            (17, 18),
            160,
            339 + i * 26,
            &format!("raid_stock_{i}"),
        ));
    }
    for i in 0..12 {
        n.push(track(&format!("combo_{i}"), 285, 420 + 22 * i, 9));
    }
    for i in 0..HAND {
        let key = format!("hand_{i}");
        n.push(variant(
            &key,
            [("selected", 535), ("idle", 559)].map(|(state, y)| {
                (
                    state.into(),
                    vec![items(
                        &key,
                        287 + i as i32 * 115,
                        y,
                        1,
                        0,
                        0,
                        vec![
                            item_button(B, "crd_a50", "raid:select_card"),
                            digits(B, "crd_z00", (18, 21), 89, 124, &key),
                            grid(B, "crd_z00", &format!("hand_top_{i}"), 94, 4, 14, 4),
                        ],
                    )],
                )
            }),
            4,
        ));
    }
    scene.layer(Layer::Hud, n).layer(
        Layer::Overlay,
        (0..=UNIT_LAYERS)
            .map(|i| {
                motion_track(
                    if i == 0 {
                        "cutin".into()
                    } else {
                        format!("cutin_{i}")
                    },
                    1.,
                    314.,
                    0,
                )
            })
            .collect(),
    );
}

fn result() -> Vec<Node> {
    let mut n = vec![
        sprite(B, "acr_a00", 134, 24, 0),
        variant(
            "outcome",
            ["acr_a01", "acr_a04", "acr_a03", "acr_a04"]
                .into_iter()
                .enumerate()
                .map(|(i, name)| ((i + 1).to_string(), vec![sprite(B, name, 551, 29, 1)])),
            1,
        ),
        button(B, "acr_b02", 146, 89, "raid:prev"),
        sprite(B, "acr_b00", 146, 122, 1),
        sprite(B, "acr_b01", 146, 122, 2),
        button(B, "acr_b03", 146, 469, "raid:next"),
        button(B, "acr_c01", 1096, 630, "raid:finish"),
    ];
    for i in 0..TURNS {
        let y = 89 + i as i32 * 84;
        let key = format!("result_turn_{i}");
        let mut row = vec![Node::Sprite {
            id: format!("turn_row_{i}"),
            media_id: super::bp_office::media(B, "acr_c00"),
            placement: aoi_core::blueprint::PlacementRule::ExplicitPos {
                x: 180.,
                y: y as f32,
            },
            crop: aoi_core::blueprint::CropMode::Cell {
                cols: 1,
                rows: 2,
                index_key: format!("result_success_{i}"),
            },
            z: 4,
            visible_when: None,
            use_item_media: false,
        }];
        row.push(track(&format!("result_category_{i}"), 193, y + 13, 5));
        for (x, dy, field) in [
            (266, 14, "target"),
            (572, 7, "combo"),
            (253, 48, "power"),
            (570, 48, "score"),
        ] {
            row.push(digits_at(
                B,
                "act_g06",
                (17, 18),
                x,
                y + dy,
                &format!("result_{field}_{i}"),
                6,
            ));
        }
        n.push(show(&key, row));
    }
    n.push(Node::TextBox {
        id: "result_changes".into(),
        rect: [672, 594, 392, 86],
        padding: 0,
        font_size: 16,
        text_key: "result_changes".into(),
        scrollable: false,
        z: 6,
    });
    for (i, y) in [370, 393, 416, 474, 497, 525].into_iter().enumerate() {
        n.push(text(&format!("label_{i}"), [735, y, 205, 23]));
        n.push(digits(
            B,
            "act_c02",
            (17, 18),
            945,
            y,
            &format!("points_str_{i}"),
        ));
    }
    for i in 0..RESULTS {
        let k = format!("result_{i}");
        n.push(show(
            &k,
            vec![
                track(&k, 668 + i as i32 * 128, 125, 5),
                sprite(BUILD, "tre_waku", 668 + i as i32 * 128, 125, 6),
            ],
        ));
    }
    n
}

#[cfg(test)]
mod tests {
    use super::super::{
        blueprints,
        campaign::{DeckCard, RaidState},
        flow,
        state::{KaitouState, Screen},
        tables::{RoomDef, RouteDef, TreasureDef},
    };
    use super::*;
    use aoi_assets::vfs_mount::Mount;
    use aoi_core::{
        blueprint::{PlacementRule, RepeatedLayout},
        profile::{Profile, Progress},
        session::{SemanticAction, TitleProjection},
    };

    fn motion_file(name: &str, first: &str, next: &str) -> Vec<u8> {
        let script = format!(
            ";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 1 1 1\nSP 0 {first}\nWAIT 2\nSP 0 {next}.agf\nWAIT 3\nFREE 0"
        );
        let mut data = vec![0; 47];
        data[..4].copy_from_slice(b"VF\0\x02");
        data[4] = 1;
        data[6] = 23;
        data[8] = 23;
        data[39] = (name.len() + 1) as u8;
        data.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        data[26] = data.len() as u8;
        data[30] = script.len() as u8;
        data[34] = data[30];
        data.extend(script.as_bytes());
        data[12] = data.len() as u8;
        data
    }

    fn fixture() -> (Data, KaitouState) {
        let mut data = Data::default();
        for (id, gx) in [(41, 2), (42, 3)] {
            data.tables.rooms.push(RoomDef {
                id,
                gx,
                gy: 4,
                build_id: 1,
                floor: 1,
                sprite_id: id,
                interior_id: id,
                obstacle_id: 2,
                ..Default::default()
            });
        }
        data.tables.routes.push(RouteDef {
            build_id: 1,
            floor: 1,
            room_idx: 0,
            edges: vec![(1, "02".into())],
        });
        data.line_sizes.insert(2, (20, 11));
        let mut st = KaitouState {
            screen: Screen::InfiltrationWnd,
            ..Default::default()
        };
        st.campaign.raid = Some(RaidState {
            build_id: 1,
            floor: 1,
            current_room_id: 41,
            pending_retreat_or_move: true,
            hand: vec![DeckCard {
                instance_id: "card".into(),
                card_id: 1,
                power: 8,
                enabled: true,
            }],
            ..Default::default()
        });
        (data, st)
    }

    fn view(d: &Data, st: &KaitouState) -> TitleProjection {
        let mut p = TitleProjection::default();
        super::super::flow_raid::populate_projection(d, st, false, &Default::default(), &mut p);
        p
    }

    fn raid_action(
        data: &Data,
        st: &mut KaitouState,
        profile: &mut Profile,
        target: &str,
        item: Option<String>,
    ) {
        assert!(view(data, st).available_actions.contains(target));
        super::super::flow_raid::apply_action(
            data,
            st,
            &mut Progress::default(),
            profile,
            &SemanticAction {
                target: target.into(),
                item_id: item,
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
    }

    #[test]
    fn launch_shows_calendar_map_and_obstacles_then_projects_localized_clear() {
        use super::super::tables::{CardDef, WeekDef};
        use aoi_core::text::Translations;
        let (mut data, mut st) = fixture();
        data.tables.rooms.truncate(1);
        data.tables.routes.clear();
        data.tables.cards.push(CardDef {
            id: 1,
            attr: 3,
            ..Default::default()
        });
        data.tables.stats.push(crate::tables::StatDef {
            name: "Strength".into(),
            cost: [0; 6],
            powers: Default::default(),
        });
        for month in [1, 8] {
            data.tables.weeks.push(WeekDef {
                calendar_week: data.tables.weeks.len() as i32,
                banner_idx: None,
                year: 2,
                month,
                week_of_month: 4,
                season: 1,
                actionable: true,
                label: String::new(),
            });
        }
        data.tables.buildings.push(crate::tables::BuildingDef {
            id: 1,
            name: "Site".into(),
            short_name: String::new(),
            sprite_id: 0,
            rank: 1,
            flag: 0,
            start: 0,
            end: -1,
            floors: 1,
            info_max: 1,
        });
        st.campaign.buildings = crate::campaign::CampaignState::new(&data.tables).buildings;
        st.screen = Screen::OfficeMapView;
        st.campaign.week = 1;
        st.campaign.deck = st.campaign.raid.take().unwrap().hand;
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        super::super::flow_raid::apply_action(
            &data,
            &mut st,
            &mut Progress::default(),
            &mut profile,
            &SemanticAction {
                target: "raid:launch".into(),
                item_id: Some("bld_1".into()),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        assert!(st.campaign.route_view_visible);
        let p = view(&data, &st);
        assert!(
            p.values["raid_info"]
                .as_str()
                .unwrap()
                .starts_with("Site\n")
        );
        let mut localized = TitleProjection::default();
        let tr = Translations::parse("context\tsource\ttarget\nbuild.obj\tSite\t目标建筑").unwrap();
        crate::flow_raid::populate_projection(&data, &st, false, &tr, &mut localized);
        assert!(
            localized.values["raid_info"]
                .as_str()
                .unwrap()
                .starts_with("目标建筑\n")
        );
        assert_eq!(p.variants["raid_view"], "map");
        assert_eq!(p.tracks["unit_41"].entry, "mu00a0.agf");
        assert_eq!(p.values["raid_year"], 2);
        assert_eq!(p.values["raid_month"], " 8");
        assert_eq!(p.values["raid_week"], 4);
        let bp = blueprints::screen_with_data("InfiltrationWnd", &data).unwrap();
        let hud = bp
            .nodes
            .iter()
            .find_map(|n| match n {
                Node::Variant { id, variants, .. } if id == "raid_hud" => Some(variants),
                _ => None,
            })
            .unwrap();
        let check_strip = |nodes: &[Node], key: &str, entry: &str, x: i32, y: i32| {
            assert!(nodes.iter().any(|node|matches!(node,
                Node::DigitStrip { value_key, media_id, placement: PlacementRule::ExplicitPos { x: px, y: py }, .. }
                if value_key == key && media_id.entry == entry && (*px, *py) == (x as f32, y as f32)
            )), "{key}");
        };
        for (key, x) in [("raid_year", 47), ("raid_month", 86), ("raid_week", 160)] {
            check_strip(&hud["map"], key, "act_a01.agf", x, 11);
        }
        check_strip(&hud["map"], "power", "act_h01.agf", 344, 471);
        check_strip(&hud["room"], "power", "act_h01.agf", 719, 367);
        check_strip(&hud["room"], "difficulty", "act_h01.agf", 719, 317);
        for i in 0..4 {
            let row = hud["room"]
                .iter()
                .find_map(|n| match n {
                    Node::Variant {
                        state_key,
                        variants,
                        ..
                    } if state_key == &format!("obstacle_row_{i}") => Some(&variants["on"]),
                    _ => None,
                })
                .unwrap();
            check_strip(
                row,
                &format!("obstacle_{i}"),
                "act_g06.agf",
                702,
                91 + i * 26,
            );
        }
        for expected in ["room", "map"] {
            raid_action(&data, &mut st, &mut profile, "raid:toggle_map", None);
            assert_eq!(view(&data, &st).variants["raid_view"], expected);
        }
        st.campaign.raid.as_mut().unwrap().difficulty_override = Some(1);
        raid_action(
            &data,
            &mut st,
            &mut profile,
            "raid:select_card",
            Some("card".into()),
        );
        raid_action(&data, &mut st, &mut profile, "raid:execute", None);
        assert_eq!(st.ui.result_turns.len(), 1);
        let progress = Progress {
            title_state: st.to_value().unwrap(),
            ..Default::default()
        };
        for (translations, status, labels) in [
            (
                Translations::default(),
                "脱出成功",
                [
                    "活動中獲得Ｐ",
                    "アクションコンボ",
                    "結果コンボ",
                    "財宝Ｐ合計",
                    "財宝コンボ",
                    "合計",
                ],
            ),
            (
                Translations::parse("context\tsource\ttarget\nstatus.obj\tStrength\tPower")
                    .unwrap(),
                "成功脱出",
                [
                    "活动获得P",
                    "动作连击",
                    "结果连击",
                    "财宝P合计",
                    "财宝连击",
                    "合计",
                ],
            ),
        ] {
            let p = flow::project_session(
                &data,
                &progress,
                &profile,
                &Default::default(),
                &translations,
            );
            assert!(
                p.values["result_changes"]
                    .as_str()
                    .unwrap()
                    .contains(status)
            );
            assert!(
                p.values["result_changes"]
                    .as_str()
                    .unwrap()
                    .contains("突破成功 (")
            );
            assert_eq!(p.values["result_target_0"], " 1");
            assert_eq!(p.variants["result_turn_1"], "off");
            for (i, label) in labels.iter().enumerate() {
                assert_eq!(p.values[&format!("label_{i}")], *label);
            }
        }
    }

    #[test]
    fn blocked_judgment_and_table_labels_follow_the_active_language() {
        use crate::campaign::RaidOutcome;
        use aoi_core::text::Translations;
        let (mut data, mut st) = fixture();
        data.tables.rooms[0].name_unknown = "Hall".into();
        data.tables.rooms[1].name_unknown = "Annex".into();
        let result = RaidOutcome::Blocked {
            power: 1,
            target: 3,
            penalty: Some("Alert".into()),
        };
        st.campaign.raid.as_mut().unwrap().last_outcome = result.clone();
        st.ui.result_last_outcome = result;
        st.ui.outcome = 1;
        let zh = Translations::parse("context\tsource\ttarget\nroom.obj\tHall\t大厅\nroom.obj\tAnnex\t附楼\nroomtype.obj\tAlert\t警戒").unwrap();
        for (tr, room, adjacent, detail) in [
            (
                Translations::default(),
                "Hall",
                "Annex",
                "突破失敗 (1 < 3)：Alert",
            ),
            (zh, "大厅", "附楼", "突破失败 (1 < 3)：警戒"),
        ] {
            let mut p = TitleProjection::default();
            st.screen = Screen::InfiltrationWnd;
            crate::flow_raid::populate_projection(&data, &st, false, &tr, &mut p);
            assert_eq!(p.values["room_name"], room);
            assert_eq!(p.lists["move_42"][0].label, adjacent);
            assert!(p.values["raid_info"].as_str().unwrap().contains(detail));
            st.screen = Screen::BuildResult;
            crate::flow_raid::populate_projection(&data, &st, false, &tr, &mut p);
            assert!(
                p.values["result_changes"]
                    .as_str()
                    .unwrap()
                    .contains(detail)
            );
            assert_eq!(p.variants["result_turn_0"], "off");
        }
    }

    #[test]
    fn room_labels_follow_building_intel() {
        let (mut data, mut st) = fixture();
        st.campaign.buildings.push(super::super::rules::BuildSlot {
            id: 1,
            info_max: 4,
            ..Default::default()
        });
        for room in &mut data.tables.rooms {
            room.name_unknown = "Unknown".into();
            room.name_mid = "Storage".into();
            room.name_known = "Vault".into();
        }
        data.tables.rooms[0].sprite_id = 507;
        let initial = view(&data, &st);
        assert_eq!(initial.values["room_name"], "Vault");
        assert_eq!(initial.lists["move_42"][0].label, "Unknown");
        let raid = st.campaign.raid.as_mut().unwrap();
        raid.pending_retreat_or_move = false;
        raid.room_index = 1;
        raid.current_room_id = 42;
        for (info, expected) in [(0, "Unknown"), (1, "Storage"), (3, "Storage"), (4, "Vault")] {
            st.campaign.buildings[0].info = info;
            let v = view(&data, &st);
            assert_eq!(v.values["room_name"], expected);
            assert!(
                v.values["raid_info"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("2/2: {expected}\n"))
            );
        }
    }

    #[test]
    fn preparation_buttons_consume_only_available_stock() {
        let (data, mut st) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        let bp = blueprints::screen_with_data("InfiltrationWnd", &data).unwrap();
        st.campaign.prepara_stock[..9].fill(1);
        let available = view(&data, &st).available_actions;
        for i in 0..9 {
            assert_eq!(available.contains(&format!("raid:prep:{i}")), i == 4);
        }
        let card = st.campaign.raid.as_ref().unwrap().hand[0].clone();
        st.campaign.levels[0] = 1;
        st.campaign.deck = vec![
            card.clone(),
            DeckCard {
                instance_id: "skill".into(),
                card_id: 24,
                enabled: false,
                ..card
            },
        ];
        for i in 0..5 {
            let action = format!("raid:prep:{i}");
            let button = bp.nodes.iter().find(|node| {
                matches!(node, Node::SpriteButton { action_target, .. } if action_target == &action)
            }).unwrap();
            let Node::SpriteButton {
                id, media_id, crop, ..
            } = button
            else {
                unreachable!()
            };
            assert_eq!(id, &format!("prep_{i}"));
            assert_eq!(media_id.archive, B);
            assert_eq!(media_id.entry, "act_c00.agf");
            assert!(matches!(crop, aoi_core::blueprint::CropMode::Cell {
                cols: 2, rows: 9, index_key
            } if index_key == &format!("raid_prep_cell_{i}")));
            st.campaign.prepara_stock[i] = 1;
            assert_eq!(
                view(&data, &st).values[&format!("raid_prep_cell_{i}")],
                i * 2
            );
            raid_action(&data, &mut st, &mut profile, &action, None);
            assert_eq!(st.campaign.prepara_stock[i], 0);
            assert!(!view(&data, &st).available_actions.contains(&action));
        }
    }

    #[test]
    fn shrinking_hand_exposes_remaining_cards_on_first_page() {
        let (data, mut st) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        let r = st.campaign.raid.as_mut().unwrap();
        r.pending_retreat_or_move = false;
        r.hand = (0..=HAND)
            .map(|i| DeckCard {
                instance_id: format!("c{i}"),
                ..r.hand[0].clone()
            })
            .collect();
        raid_action(&data, &mut st, &mut profile, "raid:hand_page", None);
        assert_eq!(st.ui.hand_page, 1);
        assert_eq!(
            view(&data, &st).lists["hand_0"][0].instance_id,
            format!("slot_c{HAND}")
        );
        st.campaign.raid.as_mut().unwrap().hand.truncate(HAND);
        let v = view(&data, &st);
        assert!(!v.available_actions.contains("raid:hand_page"));
        for i in 0..HAND {
            let item = &v.lists[&format!("hand_{i}")][0];
            assert!(item.enabled);
            raid_action(
                &data,
                &mut st,
                &mut profile,
                "raid:select_card",
                Some(item.instance_id.clone()),
            );
        }
        assert_eq!(st.ui.hand_page, 0);
        assert_eq!(st.campaign.raid.unwrap().selected_cards.len(), HAND);
    }

    #[test]
    fn floor_routes_hud_and_hand() {
        let (mut data, mut st) = fixture();
        let p = view(&data, &st);
        assert_eq!(p.variants["raid_floor"], "1_1");
        assert_eq!(p.variants["tile_41"], "static");
        assert_eq!(p.lists["move_42"][0].instance_id, "room_42");
        assert!(!p.tracks.contains_key("marker_41"));
        assert_eq!(p.tracks["marker_42"].entry, "act_g00.agf");
        assert_eq!(p.tracks["partner_41"].entry, "mu01a0.agf");
        assert_eq!(p.values["hand_0"], 8);
        let Node::Variant { variants, .. } = floor_nodes(&data, true).remove(0) else {
            panic!()
        };
        let floor = &variants["1_1"];
        assert!(floor.iter().any(|n|matches!(n,Node::Sprite{media_id,placement:PlacementRule::ExplicitPos{x:1037.,y:121.},..} if media_id.entry=="line02.agf")));
        assert!(floor.iter().any(|n|matches!(n,Node::TimelineTrack{track_key,placement:PlacementRule::ExplicitPos{x:995.,y:65.},..} if track_key=="unit_41")));
        let tile = floor
            .iter()
            .find_map(|n| match n {
                Node::Variant {
                    state_key,
                    variants,
                    ..
                } if state_key == "tile_42" => Some(&variants["move"][0]),
                _ => None,
            })
            .unwrap();
        assert!(
            matches!(tile,Node::Repeated{layout:RepeatedLayout::ExplicitItems(pos),item_template,..} if pos==&[[900.,112.]] && matches!(&item_template[0],Node::SpriteButton{action_target,..} if action_target=="raid:move"))
        );
        let r = st.campaign.raid.as_mut().unwrap();
        r.pending_retreat_or_move = false;
        r.selected_cards.push("card".into());
        data.assets
            .extend(["m041.agf", "m041s02.agf"].map(|n| (BUILD.into(), n.into())));
        let p = view(&data, &st);
        assert_eq!(p.tracks["obstacle"].entry, "m041s02.agf");
        assert_eq!(p.tracks["interior"].entry, "m041.agf");
        assert_eq!(p.variants["hand_0"], "selected");
        assert_eq!(
            p.lists["hand_0"][0].thumbnail.as_ref().unwrap().entry,
            "crd_a50.agf"
        );
        let bp = blueprints::screen_with_data("InfiltrationWnd", &data).unwrap();
        assert!(bp.nodes.iter().any(|n|matches!(n,Node::Variant{state_key,variants,..} if state_key=="hand_0"&&matches!(&variants["selected"][0],Node::Repeated{layout:RepeatedLayout::Grid{origin_x:287,origin_y:535,..},..}))));
        assert!(bp.nodes.iter().any(|n|matches!(n,Node::Sprite{media_id,placement:PlacementRule::ExplicitPos{x:205.,y:549.},..} if media_id.entry=="act_d00.agf")));
        assert!(p.available_actions.contains("raid:execute"));
    }

    #[test]
    fn floor_grid_overrides_routes_and_uses_individual_anchors() {
        let (mut data, _) = fixture();
        data.tables.floor_corridors.insert(
            (1, 1),
            vec![
                CorridorTile {
                    gx: 2,
                    gy: 4,
                    line_id: 8,
                },
                CorridorTile {
                    gx: 3,
                    gy: 4,
                    line_id: 10,
                },
            ],
        );
        data.line_origins = [(8, (33, 3)), (10, (5, 16))].into();
        for interactive in [false, true] {
            let nodes = map(&data, interactive).build_with_anchors(0, &data.line_origins);
            let Node::Variant { variants, .. } = &nodes[0] else {
                panic!()
            };
            let lines: Vec<_> = variants["1_1"]
                .iter()
                .filter_map(|n| match n {
                    Node::Sprite {
                        media_id,
                        placement: PlacementRule::ExplicitPos { x, y },
                        ..
                    } if media_id.entry.starts_with("line") => {
                        Some((media_id.entry.as_str(), *x, *y))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                lines,
                [("line08.agf", 1014., 123.), ("line10.agf", 982., 140.)]
            );
        }
    }

    #[test]
    fn synthetic_corridor_uses_room_center() {
        let (mut data, _) = fixture();
        data.tables.routes[0].edges[0].1.clear();
        data.line_sizes.insert(0, (68, 33));
        let Node::Variant { variants, .. } = floor_nodes(&data, true).remove(0) else {
            panic!()
        };
        assert!(variants["1_1"].iter().any(|n|matches!(n,Node::Sprite{media_id,placement:PlacementRule::ExplicitPos{x:1013.,y:110.},..} if media_id.entry=="line00.agf")));
    }

    #[test]
    fn keyboard_focus_and_confirm_follow_rooms_and_hand_pages() {
        let (data, mut st) = fixture();
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        raid_action(&data, &mut st, &mut profile, "nav:right", None);
        assert_eq!(view(&data, &st).values["selected_item"], "room_42");
        raid_action(&data, &mut st, &mut profile, "raid:confirm_room", None);
        let raid = st.campaign.raid.as_mut().unwrap();
        for i in 1..=HAND * 2 {
            raid.hand.push(DeckCard {
                instance_id: format!("test_{i}"),
                ..raid.hand[0].clone()
            });
        }
        for (target, page) in [("nav:l", 2), ("nav:r", 0)] {
            raid_action(&data, &mut st, &mut profile, target, None);
            assert_eq!(st.ui.hand_page, page);
        }
        raid_action(&data, &mut st, &mut profile, "nav:left", None);
        assert_eq!(st.ui.hand_focus, Some(HAND - 1));
        raid_action(&data, &mut st, &mut profile, "nav:right", None);
        raid_action(&data, &mut st, &mut profile, "raid:confirm_card", None);
        assert_eq!(st.campaign.raid.unwrap().selected_cards, ["card"]);
    }

    #[test]
    fn combo_expires_and_arrest_preserves_penalty_with_zero_total() {
        let (mut data, mut st) = fixture();
        data.tables.card_combos.push(crate::tables::CardComboDef {
            id: 3,
            kind: crate::rules::CardComboKind::AllHand,
            min_cards: 2,
            ..Default::default()
        });
        let raid = st.campaign.raid.as_mut().unwrap();
        raid.pending_retreat_or_move = false;
        raid.hand.push(DeckCard {
            instance_id: "other".into(),
            ..raid.hand[0].clone()
        });
        raid.selected_cards.push("card".into());
        assert_eq!(view(&data, &st).tracks["interior"].entry, "landbg00.agf");
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        let mut send = |st: &mut KaitouState, target: &str, item: Option<&str>| {
            super::super::flow_raid::apply_action(
                &data,
                st,
                &mut Progress::default(),
                &mut profile,
                &SemanticAction {
                    target: target.into(),
                    item_id: item.map(str::to_owned),
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
        };
        let (_, mut moving) = fixture();
        moving.ui.cutin = Some("acc_c01".into());
        send(&mut moving, "raid:move", Some("room_42"));
        assert!(moving.ui.cutin.is_none());
        assert_eq!(view(&data, &moving).variants["raid_view"], "room");

        send(&mut st, "raid:select_card", Some("other"));
        assert!(
            view(&data, &st).tracks["cutin"]
                .entry
                .starts_with("acc_c03")
        );
        super::super::flow_raid::tick(&data, &mut st, 1).unwrap();
        assert!(!view(&data, &st).tracks.contains_key("cutin"));
        st.ui.cutin = Some("acc_a03".into());
        send(&mut st, "raid:select_card", Some("other"));
        assert!(st.ui.cutin.is_none());
        let r = st.campaign.raid.as_mut().unwrap();
        r.difficulty_override = Some(999);
        r.hand.truncate(1);
        st.ui.cutin = Some("acc_d03".into());
        send(&mut st, "raid:execute", None);
        assert_eq!(st.screen, Screen::BuildResult);
        assert!(st.ui.cutin.is_none());
        assert_eq!(st.ui.result_points, [-991, 0, 0, 0, 0, 0]);
        let p = view(&data, &st);
        assert!(!p.tracks.contains_key("cutin"));
        assert_eq!(p.variants["outcome"], "1");
        assert!(
            p.values["result_changes"]
                .as_str()
                .unwrap()
                .starts_with("手札と山札が尽きて逮捕。潜入失敗。")
        );
    }
    #[test]
    fn concurrent_map_and_overlay_sprites_keep_separate_transforms() {
        let (mut data, mut st) = fixture();
        let script=b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 4 1\nFREE TLPLAY 1\nSP 0 LOAD upper.agf 0\nNEXT SP 0 POS 20 40 4 4\nPLAY SP 0 ALPHA 55 4\nTL 1 2 1\nSP 0 LOAD lower.agf 0\nPLAY SP 0 ZOOM 2 3 4";
        for (a, name) in [("unit", "mu00"), (B, "upper")] {
            data.motions.insert(
                (a.into(), name.into()),
                aoi_assets::spact::script(script).unwrap(),
            );
        }
        st.ui.cutin = Some("upper".into());
        crate::flow_raid::tick(&data, &mut st, 2).unwrap();
        let p = view(&data, &st);
        assert_eq!(p.tracks["unit_41"].entry, "lower.agf");
        assert_eq!(p.tracks["partner_41"].entry, "upper.agf");
        assert_eq!(
            p.values["track_offset:partner_41"],
            serde_json::json!([10, 20])
        );
        assert_eq!(p.tracks["cutin_1"].entry, "lower.agf");
        assert_eq!(
            p.values["track_scale:cutin_1"],
            serde_json::json!([1.5, 2.])
        );
        assert_eq!(p.values["track_color:cutin"][3], 155. / 255.);
        assert_eq!(p.values["track_order:cutin"], 1);
    }

    #[test]
    fn cutin_follows_the_matched_track_and_slot_across_reload() {
        use crate::flow_raid::tick;
        for (key, launch) in [("spark", "WAIT 1\nFREE TLPLAY 2\n"), ("other", "")] {
            let (mut data, mut st) = fixture();
            let script = format!(
                ";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 3\nTL 0 1 1\nSP 0 LOAD unrelated.agf 0\n{launch}TL 2 1 1\nPLAY SP 3 LOAD SPARK.agf 0\nSP 0 LOAD separate.agf 0\nWAIT 2\nNEXT SP 3 LOAD glow.agf 0\nWAIT 1\nSP 3 DEL 0"
            );
            data.motions.insert(
                (B.into(), key.into()),
                aoi_assets::spact::script(script.as_bytes()).unwrap(),
            );
            st.ui.cutin = Some("spark".into());
            tick(&data, &mut st, 0).unwrap();
            if !launch.is_empty() {
                assert!(!view(&data, &st).tracks.contains_key("cutin"));
                tick(&data, &mut st, 1).unwrap();
            }
            assert_eq!(view(&data, &st).tracks["cutin"].entry, "spark.agf");
            let mut restored = KaitouState::from_value(&st.to_value().unwrap()).unwrap();
            tick(&data, &mut restored, 2).unwrap();
            assert_eq!(view(&data, &restored).tracks["cutin"].entry, "glow.agf");
            tick(&data, &mut restored, 1).unwrap();
            assert!(!view(&data, &restored).tracks.contains_key("cutin"));
        }
    }

    #[test]
    fn mounted_motion_survives_serialized_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        profile.settings.title_settings = serde_json::json!({"act_fast":false});
        let (fixture, mut st) = fixture();
        let mut p = Progress {
            title_state: st.to_value().unwrap(),
            ..Default::default()
        };
        let tick = |data: &Data, p: &mut Progress, profile: &mut Profile, n: u32| {
            flow::apply_inspected(
                data,
                p,
                profile,
                &Default::default(),
                &SemanticAction {
                    target: "tick".into(),
                    value: n.into(),
                    ..Default::default()
                },
            )
            .unwrap()
            .unwrap();
            view(data, &KaitouState::from_value(&p.title_state).unwrap())
        };
        assert_eq!(
            tick(&fixture, &mut p, &mut profile, 1).tracks["unit_41"].entry,
            "mu00a0.agf"
        );
        std::fs::write(
            dir.path().join("unit.vfs"),
            motion_file("mu00.txt", "mu0010", "mu0011"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("chipB.vfs"),
            motion_file("effect.txt", "acc_a01", "acc_a02"),
        )
        .unwrap();
        let mut data = Data::load(&Mount::open(dir.path()).unwrap()).unwrap();
        data.tables = fixture.tables;
        st.ui.cutin = Some("acc_a01".into());
        p.title_state = st.to_value().unwrap();
        let first = tick(&data, &mut p, &mut profile, 1);
        assert_eq!(first.tracks["unit_41"].entry, "mu0010.agf");
        assert_eq!(first.tracks["cutin"].entry, "acc_a01.agf");
        let next = tick(&data, &mut p, &mut profile, 1);
        assert_eq!(next.tracks["unit_41"].entry, "mu0011.agf");
        assert_eq!(next.tracks["cutin"].entry, "acc_a02.agf");
        let end = tick(&data, &mut p, &mut profile, 3);
        assert!(!end.tracks.contains_key("unit_41"));
        assert!(!end.tracks.contains_key("cutin"));
    }

    #[test]
    fn settlement_keeps_treasure_rows_after_raid_is_consumed() {
        let (mut data, mut st) = fixture();
        st.ui.cutin = Some("acc_d03".into());
        data.tables.treasures.push(TreasureDef {
            desc: String::new(),
            growth_points: 1,
            id: 7,
            name: "Token".into(),
            rank: 1,
            category: String::new(),
            points: 45,
            seasons: [1; 6],
            placement_tags: "*".into(),
            placement_rank: 1,
            redistribute: true,
        });
        st.campaign
            .raid
            .as_mut()
            .unwrap()
            .collected_treasures
            .push(7);
        let dir = tempfile::tempdir().unwrap();
        let mut profile = Profile::open(dir.path()).unwrap();
        super::super::flow_raid::apply_action(
            &data,
            &mut st,
            &mut Progress::default(),
            &mut profile,
            &SemanticAction {
                target: "raid:retreat".into(),
                ..Default::default()
            },
        )
        .unwrap()
        .unwrap();
        assert!(st.campaign.raid.is_none());
        let p = view(&data, &st);
        assert!(st.ui.cutin.is_none());
        assert!(!p.tracks.contains_key("cutin"));

        assert_eq!(p.values["points_3"], 45);
        assert_eq!(p.values["points_str_3"], "    45");
        assert_eq!(p.variants["result_turn_4"], "off");
        assert_eq!(
            p.values["points_5"].as_i64().unwrap(),
            (0..5)
                .map(|i| p.values[&format!("points_{i}")].as_i64().unwrap())
                .sum::<i64>()
        );
        assert_eq!(p.variants["outcome"], "2");
        assert!(
            p.values["result_changes"]
                .as_str()
                .unwrap()
                .contains("撤退")
        );
        assert_eq!(p.values["treasure_0"], "Token");
        let tr = aoi_core::text::Translations::parse(
            "context\tsource\ttarget\ntreasure.obj\tToken\t信物",
        )
        .unwrap();
        let mut translated = TitleProjection::default();
        crate::flow_raid::populate_projection(&data, &st, false, &tr, &mut translated);
        assert_eq!(translated.values["treasure_0"], "信物");
        assert_eq!(p.values["result_0"], 45);
        assert_eq!(p.tracks["result_0"].entry, "tre_a007.agf");
        assert!(blueprints::screen(st.screen_id()).unwrap().nodes.iter().any(|n|matches!(n,Node::SpriteButton{action_target,placement:PlacementRule::ExplicitPos{x:1096.,y:630.},..} if action_target=="raid:finish")));
    }
}
