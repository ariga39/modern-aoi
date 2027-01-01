use super::bp_office::{A, cell, digits, sprite};
use aoi_core::blueprint::{
    ActiveCells, BlueprintNode, ButtonCells, CropMode, MediaId, NodeKind, PlacementRule,
    RepeatedLayout, ScreenBlueprint,
};
use aoi_core::ui::{
    controls::{ActionBar, SpriteBtn, TabStrip},
    grid::ScrollPanel,
    overlay::ModalOverlay,
    scene::{Layer, SceneBuilder, UiComponent},
    stage::{MessageBox, StageLayer},
};
use std::collections::BTreeMap;

#[rustfmt::skip]
const OPTION_BUTTONS: &[(char, u8, &[&str])] = &[
    ('a', 0, &["opt:window", "opt:fullscreen"]),
    ('b', 0, &["opt:alpha:0", "opt:alpha:1", "opt:alpha:2", "opt:alpha:3", "opt:alpha:4"]),
    ('c', 0, &["opt:eff:on", "opt:eff:off"]),
    ('d', 0, &["opt:frame:off", "opt:frame:on"]),
    ('e', 0, &["opt:click:all", "opt:click:page"]),
    ('f', 0, &["opt:text_speed:0", "opt:text_speed:1", "opt:text_speed:2", "opt:text_speed:3", "opt:text_speed:4"]),
    ('g', 0, &["opt:auto_speed:0", "opt:auto_speed:1", "opt:auto_speed:2", "opt:auto_speed:3", "opt:auto_speed:4"]),
    ('h', 0, &["opt:auto_voice:wait", "opt:auto_voice:nowait"]),
    ('i', 0, &["opt:skip:all", "opt:skip:read"]),
    ('j', 0, &["opt:rclick:hide", "opt:rclick:skip"]),
    ('k', 0, &["opt:cursor:0", "opt:cursor:1", "opt:cursor:2", "opt:cursor:3", "opt:cursor:4"]),
    ('l', 0, &["opt:automouse:off", "opt:automouse:on"]),
    ('m', 0, &["opt:confirm:all", "opt:confirm:imp", "opt:confirm:min"]),
    ('n', 0, &["opt:popspd:0", "opt:popspd:1", "opt:popspd:2", "opt:popspd:3"]),
    ('o', 1, &["opt:vol:0:down", "opt:vol:0:up", "opt:mute:0:off", "opt:mute:0:on"]),
    ('p', 1, &["opt:vol:1:down", "opt:vol:1:up", "opt:mute:1:off", "opt:mute:1:on"]),
    ('q', 1, &["opt:vol:2:down", "opt:vol:2:up", "opt:mute:2:off", "opt:mute:2:on"]),
    ('r', 1, &["opt:vol:3:down", "opt:vol:3:up", "opt:mute:3:off", "opt:mute:3:on"]),
    ('s', 0, &["opt:inactive:same", "opt:inactive:low", "opt:inactive:mute"]),
    ('t', 0, &["opt:pagevoice:stop", "opt:pagevoice:keep"]),
    ('u', 0, &["opt:gamespd:0", "opt:gamespd:1", "opt:gamespd:2"]),
    ('v', 0, &["opt:act:simple", "opt:act:fast"]),
    ('w', 0, &["opt:autosave:on", "opt:autosave:off"]),
];

pub(super) fn option_buttons() -> impl Iterator<Item = (char, usize, &'static str)> {
    OPTION_BUTTONS.iter().flat_map(|&(group, start, actions)| {
        actions
            .iter()
            .enumerate()
            .map(move |(i, &action)| (group, usize::from(start) + i, action))
    })
}

fn media(archive: &str, entry: &str) -> MediaId {
    MediaId {
        archive: archive.into(),
        entry: entry.into(),
    }
}

fn chip_sprite(id: &str, entry: &str, crop: CropMode, z: i32) -> BlueprintNode {
    NodeKind::Sprite {
        id: id.into(),
        media_id: media("chipa", entry),
        placement: PlacementRule::AgfOrigin,
        crop,
        z,
        visible_when: None,
        use_item_media: false,
    }
}

fn option_crop(target: &str, rows: u8) -> CropMode {
    let selected = u16::from(rows - 1);
    CropMode::ButtonStates {
        cols: 1,
        rows,
        cells: ButtonCells {
            idle: 0,
            hover: 1,
            pressed: selected,
            disabled: 0,
        },
        active: Some(ActiveCells {
            value_key: target.into(),
            cells: ButtonCells {
                idle: selected,
                hover: selected,
                pressed: selected,
                disabled: selected,
            },
        }),
    }
}

fn chip_btn(id: &str, entry: &str, crop: CropMode, target: &str, z: i32) -> BlueprintNode {
    SpriteBtn::new(id, media(A, entry), target)
        .crop(crop)
        .node(z)
}

pub(super) fn modal() -> ModalOverlay {
    let pieces = [
        media("chipa", "pop_a04.agf"),
        media("chipa", "pop_a00.agf"),
        media("chipa", "pop_a01.agf"),
        media("chipa", "pop_a02.agf"),
        media("chipa", "pop_a03.agf"),
    ];
    let frame = PlacementRule::NineSliceMargins {
        x: 468,
        y: 296,
        w: 344,
        h: 128,
        margin_l: 16,
        margin_t: 16,
        margin_r: 16,
        margin_b: 16,
    };

    ModalOverlay {
        edge_strips: true,
        font_size: 16,
        pieces,
        frame,
        yes: (media(A, "pop_b00.agf"), 38, 128),
        no: (media(A, "pop_b01.agf"), 172, 128),
        text_rect: [16, 16, 312, 96],
        input_rect: [16, 66, 312, 44],
    }
}

fn message(scene: &mut SceneBuilder) {
    let stage = StageLayer {
        frame_id: "frame",
        dialogue_key: "dialogue",
        choice_list: "choices",

        portrait_count: 5,
        face: true,
        message: MessageBox {
            frame: media(A, "msg_a00.agf"),
            namebar: media(A, "msg_a01.agf"),
            speaker: [302, 515, 690, 36],
            dialogue: [365, 564, 824, 150],
            indicator: media(A, "msg_a03.agf"),
            font_size: 22,
        },
        choice_media: media(A, "msg_c01.agf"),
        choice_layout: RepeatedLayout::ExplicitItems(
            (0..9).map(|i| [240., (200 + 60 * i) as f32]).collect(),
        ),
        choice_label: [20, 8, 760, 34],
    };
    let advance = SpriteBtn::new("msg_advance", media(A, "msg_a00.agf"), "advance").hit_only();
    scene.roles(stage.roles());
    let nodes = stage.build_with_advance(
        0,
        Some(advance),
        PlacementRule::ExplicitPos { x: 1153., y: 655. },
        CropMode::HorizontalStates(20),
    );
    scene.layer(Layer::Stage, nodes);
    let buttons = [
        ("btn_hide", 0, "ui:hide_box"),
        ("btn_auto", 6, "ui:auto"),
        ("btn_skip", 2, "ui:skip"),
        ("btn_log", 3, "open:backlog"),
        ("btn_repeat", 4, "ui:repeat_voice"),
        ("btn_option", 5, "open:option"),
    ]
    .map(|(id, i, target)| {
        SpriteBtn::new(id, media(A, &format!("msg_b{i:02}.agf")), target).crop(
            if matches!(i, 2 | 6) {
                CropMode::Grid { cols: 2, rows: 2 }
            } else {
                CropMode::VerticalStates(2)
            },
        )
    });
    scene.layer(
        Layer::Hud,
        vec![chip_sprite(
            "read_lamp",
            "msg_b01.agf",
            CropMode::Cell {
                cols: 1,
                rows: 2,
                index_key: "read_lamp_frame".into(),
            },
            0,
        )],
    );
    scene.component(Layer::Hud, ActionBar(buttons.into()));
}

pub fn screen(id: &str) -> Option<ScreenBlueprint> {
    screen_with_data(id, &super::Data::default())
}

pub(super) fn screen_with_data(id: &str, data: &super::Data) -> Option<ScreenBlueprint> {
    let mut scene = SceneBuilder::new(id, (1280, 720));
    match id {
        "Logo" => {
            scene.layer(Layer::Background, vec![sprite("ev", "bg017a0", 0, 0, 0)]);
            scene.component(
                Layer::Stage,
                SpriteBtn::new("logo_anim", media("logo", "logoani.agf"), "logo:skip")
                    .pos(430, 240)
                    .alpha_mask(false)
                    .crop(CropMode::Cell {
                        cols: 4,
                        rows: 6,
                        index_key: "logo_frame".into(),
                    }),
            );
        }
        "Title" => {
            let regions: Vec<_> = (0i32..143)
                .map(|i| {
                    let x = 73 * (i % 13) - 17;
                    let y = 73 * (i / 13) - 34;
                    [
                        x.max(0),
                        y.max(0),
                        (x + 73) - x.max(0),
                        (y + 73).min(720) - y.max(0),
                    ]
                })
                .collect();
            scene
                .layer(
                    Layer::Background,
                    vec![chip_sprite("tit_bg", "tit_a00.agf", CropMode::Full, 0)],
                )
                .layer(
                    Layer::Stage,
                    vec![
                        NodeKind::Repeated {
                            id: "title_tiles".into(),
                            list_key: "title_tiles".into(),
                            layout: RepeatedLayout::ExplicitItems(
                                regions.iter().map(|r| [r[0] as f32, r[1] as f32]).collect(),
                            ),
                            item_template: vec![NodeKind::Sprite {
                                id: "tile".into(),
                                media_id: media(A, "tit_b11.agf"),
                                placement: PlacementRule::ExplicitPos { x: 0.0, y: 0.0 },
                                crop: CropMode::ItemRegions(regions),
                                z: 0,
                                visible_when: None,
                                use_item_media: false,
                            }],
                            z: 1,
                        },
                        chip_sprite("tit_logo", "tit_b00.agf", CropMode::Full, 2),
                    ],
                );
            let buttons = [
                ("btn_prologue", "route:prologue"),
                ("btn_start", "route:new_game"),
                ("btn_load", "open:load"),
                ("btn_option", "open:option"),
                ("btn_extra", "open:extra"),
                ("btn_end", "quit"),
                ("btn_manual", "open:manual"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (id, target))| {
                let button = SpriteBtn::new(id, media(A, &format!("tit_a1{i}.agf")), target)
                    .hover_target(format!("title:hover:{i}"))
                    .crop(CropMode::VerticalStates(2));
                if i == 4 {
                    button.visible_when("extra_unlocked")
                } else {
                    button
                }
            })
            .collect();
            scene.component(Layer::Hud, ActionBar(buttons));
        }
        "MessageWnd" => message(&mut scene),
        "OfficeWnd" | "OfficeGatherMap" | "OfficeMapView" => {
            super::bp_office::map_scene(&mut scene, id, data)
        }
        "InfiltrationWnd" => super::bp_raid::raid(scene.tick_track("cutin"), data),
        _ => {
            if super::bp_office::has_backdrop(id) {
                super::bp_office::map_scene(&mut scene, id, data);
                scene.layer(Layer::Panel, vec![super::bp_office::dim()]);
            }
            let nodes = panels(id)
                .or_else(|| super::bp_office::screen(id))
                .or_else(|| super::bp_records::screen(id))
                .or_else(|| super::bp_extra::screen(id))
                .or_else(|| super::bp_raid::screen(id))?;
            let layer = match id {
                "ExtraMain" => Layer::Hud,
                "CalendarTransition" => Layer::Overlay,
                _ => Layer::Panel,
            };
            if matches!(id, "BackLogWnd" | "CalendarTransition") {
                scene.layer(
                    Layer::Stage,
                    aoi_core::ui::stage::stage_tracks(if id == "BackLogWnd" { 5 } else { 0 }, 0),
                );
            }
            scene.layer(layer, nodes);
            if id == "BackLogWnd" {
                scene.component(
                    Layer::Panel,
                    ScrollPanel {
                        rect: [40, 24, 1040, 672],
                        row_height: 76,
                        list_key: "backlog".into(),
                        item_template: vec![],
                    },
                );
            }
        }
    }
    if matches!(
        id,
        "Title"
            | "MessageWnd"
            | "SaveLoadWnd"
            | "OptionWnd"
            | "OfficeWnd"
            | "OfficeGatherMap"
            | "PreparaWnd"
    ) {
        let mut overlay = modal().build(0);
        for node in &mut overlay {
            if let NodeKind::Variant { variants, .. } = node
                && let Some(children) = variants.get_mut("text_input")
            {
                for child in children {
                    if let NodeKind::NineSlicePopup { id, text_box, .. } = child {
                        if let Some(NodeKind::TextBox { rect, .. }) = text_box.as_deref_mut() {
                            rect[3] = 46;
                        }
                        *id = "popup_input".into();
                    }
                }
            }
        }
        scene.layer(Layer::Modal, overlay);
    }
    Some(scene.build())
}

fn panels(id: &str) -> Option<Vec<BlueprintNode>> {
    Some(match id {
        "BackLogWnd" => vec![
            chip_sprite("log_bg", "log_a00.agf", CropMode::Full, 0),
            sprite(A, "log_b01", 1101, 35, 4),
            chip_sprite("log_track", "log_b00.agf", CropMode::Full, 2),
            chip_btn(
                "log_up",
                "log_b02.agf",
                CropMode::VerticalStates(2),
                "backlog:up",
                3,
            ),
            chip_btn(
                "log_down",
                "log_b03.agf",
                CropMode::VerticalStates(2),
                "backlog:down",
                3,
            ),
            chip_btn(
                "log_return",
                "log_a01.agf",
                CropMode::VerticalStates(2),
                "back",
                4,
            ),
            chip_btn(
                "log_auto",
                "log_c01.agf",
                CropMode::Grid { cols: 2, rows: 2 },
                "ui:auto",
                4,
            ),
            chip_btn(
                "log_skip",
                "log_c00.agf",
                CropMode::Grid { cols: 2, rows: 2 },
                "ui:skip",
                4,
            ),
        ],
        "SaveLoadWnd" => {
            let mut bg_variants = BTreeMap::new();
            bg_variants.insert(
                "load".into(),
                vec![
                    SpriteBtn::new("sav_commit", media(A, "sav_a02.agf"), "slot:commit")
                        .crop(CropMode::VerticalStates(2))
                        .visible_when("filled_slot")
                        .node(1),
                ],
            );
            bg_variants.insert(
                "save".into(),
                vec![
                    chip_sprite("sav_bg_save", "sav_a01.agf", CropMode::Full, 1),
                    chip_btn(
                        "sav_commit",
                        "sav_a03.agf",
                        CropMode::VerticalStates(2),
                        "slot:commit",
                        5,
                    ),
                ],
            );
            let mut nodes = vec![
                chip_sprite("sav_bg", "sav_a00.agf", CropMode::Full, 0),
                NodeKind::Variant {
                    id: "saveload_bg".into(),
                    state_key: "saveload_mode".into(),
                    variants: bg_variants,
                    z: 0,
                },
                chip_sprite(
                    "sav_auto_panel",
                    "sav_a06.agf",
                    CropMode::VerticalStates(2),
                    2,
                ),
                SpriteBtn::new("sav_del", media(A, "sav_a04.agf"), "slot:delete")
                    .crop(CropMode::VerticalStates(2))
                    .visible_when("deletable_slot")
                    .node(5),
                chip_btn(
                    "sav_return",
                    "sav_a05.agf",
                    CropMode::VerticalStates(2),
                    "back",
                    5,
                ),
                chip_btn(
                    "sav_datalog",
                    "sav_a07.agf",
                    CropMode::VerticalStates(2),
                    "saveload:toggle_auto",
                    5,
                ),
            ];
            for i in 0..10 {
                nodes.push(chip_btn(
                    &format!("sav_page_{i}"),
                    &format!("sav_b{i:02}.agf"),
                    CropMode::VerticalStates(3),
                    &format!("page:{i}"),
                    4,
                ));
                nodes.push(chip_btn(
                    &format!("sav_slot_{i}"),
                    &format!("sav_c{i:02}.agf"),
                    CropMode::VerticalStates(3),
                    &format!("slot:select:{i}"),
                    4,
                ));
                let col_x = if i < 5 { 96 } else { 706 };
                let row_y = 442 + (i % 5) * 54;
                nodes.push(NodeKind::TextBox {
                    id: format!("sav_slot_label_{i}"),
                    rect: [col_x, row_y, 500, 38],
                    padding: 2,
                    font_size: 20,
                    text_key: format!("slot_label_{i}"),
                    scrollable: false,
                    z: 6,
                });
            }
            let mut details = vec![
                sprite(A, "ofc_e10", 386, 61, 5),
                sprite(A, "ofc_e20", 697, 61, 5),
                sprite(A, "ofc_f00", 960, 52, 5),
                sprite(A, "ofc_f01a", 960, 118, 5),
            ];
            for i in 0..10 {
                let y = 60 + i * 23;
                details.push(cell(
                    A,
                    "ofc_e03",
                    (824, y),
                    (1, 10),
                    &format!("skill_label_{i}"),
                    6,
                    None,
                ));
                details.push(digits(
                    A,
                    "ofc_e_2023",
                    (20, 23),
                    914,
                    y,
                    &format!("skill_lv_{i}"),
                ));
            }
            for i in 0..5 {
                for (x, who) in [(538, "actor_1"), (647, "actor_2")] {
                    details.push(digits(
                        A,
                        "ofc_e_2931",
                        (29, 31),
                        x,
                        78 + i * 36,
                        &format!("{who}_lv_{i}"),
                    ));
                }
            }
            for (x, y, key) in [
                (635, 262, "carryover_p_str"),
                (1060, 62, "total_p_str"),
                (1160, 86, "total_loot_str"),
                (1075, 134, "season_num_str"),
                (1174, 177, "rank_str"),
                (1054, 201, "season_p_str"),
                (1154, 225, "season_loot_str"),
                (1064, 270, "year"),
                (1123, 270, "month"),
                (1178, 270, "week"),
            ] {
                details.push(digits(A, "ofc_f_2023", (20, 23), x, y, key));
            }
            nodes.push(super::bp_office::show("campaign_details", details));
            nodes.push(super::bp_office::text("auto_summary", [25, 85, 244, 236]));
            nodes.push(NodeKind::TextBox {
                id: "sav_preview_note".into(),
                rect: [510, 13, 748, 33],
                padding: 0,
                font_size: 20,
                text_key: "selected_slot_info".into(),
                scrollable: false,
                z: 6,
            });
            nodes
        }
        "KeyConfig" => {
            use super::bp_office::{A, button, sprite};
            let mut nodes = vec![
                sprite(A, "kyc_a00", 0, 0, 0),
                sprite(A, "kyc_b00", 0, 651, 1),
                chip_btn(
                    "kyc_b01",
                    "kyc_b01.agf",
                    option_crop("opt:automouse:on", 3),
                    "opt:automouse:on",
                    6,
                ),
                chip_btn(
                    "kyc_b02",
                    "kyc_b02.agf",
                    option_crop("opt:automouse:off", 3),
                    "opt:automouse:off",
                    6,
                ),
                button(A, "kyc_a05", 1061, 630, "keyconfig:back"),
            ];
            nodes.extend(
                TabStrip {
                    id_prefix: "key_tab".into(),
                    items: (0..3)
                        .map(|i| {
                            (
                                media(A, &format!("kyc_a0{}.agf", i + 1)),
                                100 + i * 150,
                                90,
                                format!("keyconfig:tab:{i}"),
                            )
                        })
                        .collect(),
                }
                .build(6),
            );
            for i in 0..10 {
                let target = format!("keyconfig:binding:{i}");
                nodes.push(button(A, &format!("kyc_a1{i}"), 55, 145 + i * 46, &target));
                nodes.push(NodeKind::TextBox {
                    id: format!("binding_{i}"),
                    text_key: format!("binding_{i}"),
                    rect: [398, 155 + i * 46, 164, 34],
                    padding: 0,
                    font_size: 20,
                    scrollable: false,
                    z: 8,
                });
            }
            nodes
        }
        "OptionWnd" => {
            let mut nodes = vec![
                chip_sprite("opt_bg", "opt_000.agf", CropMode::Full, 0),
                chip_btn(
                    "opt_tab_sys",
                    "opt_001.agf",
                    CropMode::VerticalStates(2),
                    "opt:tab_sys",
                    3,
                ),
                SpriteBtn::new("opt_tab_other", media(A, "opt_002.agf"), "opt:tab_other")
                    .crop(option_crop("opt:tab_other", 2))
                    .visible_when("in_game")
                    .node(3),
                chip_btn(
                    "opt_tab_key",
                    "opt_003.agf",
                    CropMode::VerticalStates(2),
                    "option:keyconfig",
                    3,
                ),
                SpriteBtn::new("opt_return_game", media(A, "opt_004.agf"), "back")
                    .crop(CropMode::VerticalStates(2))
                    .visible_when("in_game")
                    .node(3),
                chip_btn(
                    "opt_return_title",
                    "opt_005.agf",
                    CropMode::VerticalStates(2),
                    "open:title",
                    3,
                ),
                chip_btn(
                    "opt_quit",
                    "opt_006.agf",
                    CropMode::VerticalStates(2),
                    "quit",
                    3,
                ),
                chip_btn(
                    "opt_manual",
                    "opt_007.agf",
                    CropMode::VerticalStates(2),
                    "open:manual",
                    3,
                ),
            ];
            for (i, name) in ["opt_o00", "opt_p00", "opt_q00", "opt_r00"]
                .into_iter()
                .enumerate()
            {
                nodes.push(cell(
                    A,
                    name,
                    (893, 71 + i as i32 * 46),
                    (16, 1),
                    &format!("opt_vol_{i}"),
                    6,
                    None,
                ));
            }
            for (idx, (group, slot, target)) in option_buttons().enumerate() {
                nodes.push(chip_btn(
                    &format!("opt_btn_{idx}"),
                    &format!("opt_{group}{slot:02}.agf"),
                    if target.starts_with("opt:vol:") {
                        CropMode::VerticalStates(3)
                    } else {
                        option_crop(target, 3)
                    },
                    target,
                    3,
                ));
            }
            nodes
        }
        _ => return None,
    })
}

#[test]
fn save_return_uses_asset_origin() {
    let bp = screen("SaveLoadWnd").unwrap();
    assert!(bp.nodes.iter().any(|node|matches!(node,NodeKind::SpriteButton{media_id,action_target,placement:PlacementRule::AgfOrigin,crop:CropMode::VerticalStates(2),..} if action_target=="back" && media_id.entry=="sav_a05.agf")));
}

#[test]
fn two_state_sheets() {
    for i in 10..=15 {
        assert!(screen("Title").unwrap().nodes.iter().any(|n| matches!(n, NodeKind::SpriteButton{media_id,crop: CropMode::VerticalStates(2),..} if media_id.entry==format!("tit_a{i}.agf"))));
    }
    assert!(screen("MessageWnd").unwrap().nodes.iter().any(|n| matches!(n, NodeKind::Repeated{item_template,..} if matches!(&item_template[0],NodeKind::SpriteButton{media_id,crop: CropMode::VerticalStates(2),..} if media_id.entry=="msg_c01.agf"))));
}
