use super::Data;
use aoi_core::blueprint::{
    ActiveCells, ButtonCells, CropMode, MediaId, NodeKind as Node, PlacementRule,
};
use aoi_core::ui::{
    controls::{CounterStrip, SpriteBtn},
    grid::PagedGrid,
    map::{MapPin, WorldMap},
    scene::{Layer, SceneBuilder, UiComponent},
};

pub(super) const A: &str = "chipa";
pub(super) const B: &str = "chipb";
pub(super) const BUILD: &str = "build";

pub(super) fn media(archive: &str, name: &str) -> MediaId {
    MediaId {
        archive: archive.into(),
        entry: format!("{name}.agf"),
    }
}
fn at(x: i32, y: i32) -> PlacementRule {
    PlacementRule::ExplicitPos {
        x: x as f32,
        y: y as f32,
    }
}

pub(super) fn sprite(arch: &str, name: &str, x: i32, y: i32, z: i32) -> Node {
    Node::Sprite {
        id: name.into(),
        media_id: media(arch, name),
        placement: at(x, y),
        crop: CropMode::Full,
        z,
        visible_when: None,
        use_item_media: false,
    }
}

pub(super) fn origin(arch: &str, name: &str, z: i32) -> Node {
    Node::Sprite {
        id: name.into(),
        media_id: media(arch, name),
        placement: PlacementRule::AgfOrigin,
        crop: CropMode::Full,
        z,
        visible_when: None,
        use_item_media: false,
    }
}

pub(super) fn vertical(
    arch: &str,
    name: &str,
    x: i32,
    y: i32,
    target: &str,
    states: u8,
    z: i32,
) -> Node {
    SpriteBtn::new(
        format!("{name}_{}", target.replace(':', "_")),
        media(arch, name),
        target,
    )
    .pos(x, y)
    .crop(CropMode::VerticalStates(states))
    .node(z)
}

pub(super) fn cell(
    arch: &str,
    name: &str,
    (x, y): (i32, i32),
    (cols, rows): (u8, u8),
    key: &str,
    z: i32,
    visible_when: Option<String>,
) -> Node {
    Node::Sprite {
        id: key.into(),
        media_id: media(arch, name),
        placement: at(x, y),
        crop: CropMode::Cell {
            cols,
            rows,
            index_key: key.into(),
        },
        z,
        visible_when,
        use_item_media: false,
    }
}

pub(super) fn grid(arch: &str, name: &str, key: &str, x: i32, y: i32, cols: u8, rows: u8) -> Node {
    cell(arch, name, (x, y), (cols, rows), key, 4, None)
}
pub(super) fn button(arch: &str, name: &str, x: i32, y: i32, target: &str) -> Node {
    sheet(arch, name, x, y, target, (1, 2))
}
pub(super) fn sheet(
    arch: &str,
    name: &str,
    x: i32,
    y: i32,
    target: &str,
    (cols, rows): (u8, u8),
) -> Node {
    sheet_button(arch, name, x, y, target, (cols, rows)).node(6)
}
fn sheet_button(
    arch: &str,
    name: &str,
    x: i32,
    y: i32,
    target: &str,
    (cols, rows): (u8, u8),
) -> SpriteBtn {
    let crop = match (cols, rows) {
        (1, 1) => CropMode::Full,
        (1, 2 | 3) => CropMode::ButtonStates {
            cols,
            rows,
            cells: ButtonCells {
                idle: 0,
                hover: 1,
                pressed: u16::from(rows - 1),
                disabled: 0,
            },
            active: None,
        },
        (2, 2) => CropMode::ButtonStates {
            cols,
            rows,
            cells: ButtonCells {
                idle: 0,
                hover: 2,
                pressed: 2,
                disabled: 0,
            },
            active: Some(ActiveCells {
                value_key: target.into(),
                cells: ButtonCells {
                    idle: 1,
                    hover: 3,
                    pressed: 3,
                    disabled: 1,
                },
            }),
        },
        _ => unreachable!("unsupported button sheet"),
    };
    SpriteBtn::new(
        format!("{name}_{}", target.replace(':', "_")),
        media(arch, name),
        target,
    )
    .pos(x, y)
    .crop(crop)
}
pub(super) fn digits(
    arch: &str,
    name: &str,
    (glyph_w, glyph_h): (u32, u32),
    x: i32,
    y: i32,
    key: &str,
) -> Node {
    digits_at(arch, name, (glyph_w, glyph_h), x, y, key, 7)
}
pub(super) fn digits_at(
    arch: &str,
    name: &str,
    (glyph_w, glyph_h): (u32, u32),
    x: i32,
    y: i32,
    key: &str,
    z: i32,
) -> Node {
    CounterStrip {
        id: format!("num_{name}_{key}"),
        media: media(arch, name),
        glyph_w,
        glyph_h,
        x,
        y,
        value_key: key.into(),
        width: 0,
    }
    .build(z)
    .remove(0)
}
pub(super) fn text(key: &str, rect: [i32; 4]) -> Node {
    Node::TextBox {
        id: key.into(),
        rect,
        padding: 0,
        font_size: 16,
        text_key: key.into(),
        scrollable: false,
        z: 8,
    }
}
pub(super) fn variant(
    key: &str,
    choices: impl IntoIterator<Item = (String, Vec<Node>)>,
    z: i32,
) -> Node {
    Node::Variant {
        id: key.into(),
        state_key: key.into(),
        variants: choices.into_iter().collect(),
        z,
    }
}
pub(super) fn show(key: &str, nodes: Vec<Node>) -> Node {
    variant(key, [("on".into(), nodes)], 2)
}
pub(super) fn detail(key: &str, panel: MediaId, x: i32, y: i32, children: Vec<Node>) -> Node {
    let mut overlay = aoi_core::ui::overlay::DetailOverlay {
        state_key: key.into(),
        dim: true,
        panel,
        children,
    }
    .build(20)
    .remove(0);
    // These panels use screen coordinates instead of the asset origin.
    if let Node::Variant { variants, .. } = &mut overlay
        && let Some(nodes) = variants.get_mut("on")
    {
        for node in nodes {
            if let Node::SpriteButton {
                placement,
                action_target,
                ..
            } = node
                && action_target == "detail:close"
            {
                *placement = at(x, y);
            }
        }
    }
    overlay
}

pub(super) fn dim() -> Node {
    Node::ModalDim {
        id: "dim".into(),
        color_rgba: [0., 0., 0., 136. / 255.],
        z: 0,
    }
}
pub(super) fn items(
    key: &str,
    x: i32,
    y: i32,
    cols: u32,
    cell_w: i32,
    cell_h: i32,
    template: Vec<Node>,
) -> Node {
    PagedGrid {
        origin_x: x,
        origin_y: y,
        cols,
        cell_w,
        cell_h,
        list_key: key.into(),
        item_template: template,
        navigation: None,
    }
    .build(5)
    .remove(0)
}
pub(super) fn item_button(arch: &str, name: &str, target: &str) -> Node {
    SpriteBtn::new("item", media(arch, name), target)
        .pos(0, 0)
        .use_item_media()
        .node(1)
}

pub(super) fn screen(id: &str) -> Option<Vec<Node>> {
    Some(match id {
        "PreparaWnd" => prepara(),
        "CardCtrl" => cards(),
        "StatusGrowth" => growth(),
        _ => return None,
    })
}

pub(super) fn has_backdrop(id: &str) -> bool {
    matches!(
        id,
        "PreparaWnd"
            | "CardCtrl"
            | "TreasureList"
            | "ComboList"
            | "RankingWnd"
            | "StatusGrowth"
            | "BuildResult"
    )
}

pub(super) fn map_scene(scene: &mut SceneBuilder, id: &str, data: &Data) {
    if id == "OfficeMapView" {
        scene
            .layer(Layer::Background, vec![origin(BUILD, "rmap_bg", 0)])
            .layer(Layer::Map, super::bp_raid::floor_nodes(data, false))
            .layer(Layer::Hud, super::bp_raid::building_hud())
            .layer(Layer::Hud, map_controls());
        return;
    }
    let gather = id == "OfficeGatherMap";
    scene
        .layer(
            Layer::Background,
            vec![variant(
                "phase",
                ["", "b"].map(|suffix| {
                    (
                        suffix.into(),
                        vec![
                            sprite(A, &format!("ofc_a00{suffix}"), 0, 0, 0),
                            sprite(
                                A,
                                if suffix.is_empty() {
                                    "ofc_f01"
                                } else {
                                    "ofc_f01a"
                                },
                                782,
                                71,
                                1,
                            ),
                        ],
                    )
                }),
                0,
            )],
        )
        .component(Layer::Map, world(data));
    let mut n = vec![
        sprite(A, "ofc_e00", 202, 5, 1),
        sprite(A, "ofc_e10", 208, 14, 2),
        sprite(A, "ofc_e20", 519, 14, 2),
        digits(A, "ofc_f_2023", (20, 23), 457, 215, "carryover_p_str"),
        sprite(A, "ofc_f00", 782, 5, 1),
        sprite(A, "ofc_d00", 1087, 5, 1),
    ];
    let mut modes = vec![
        (
            "gather".into(),
            vec![
                sprite(A, "ofc_c12", 12, 5, 1),
                cell(
                    A,
                    "ofc_c14",
                    (37, 156),
                    (1, 5),
                    "office_gather_dots",
                    4,
                    Some("office_dots_vis".into()),
                ),
                vertical(A, "ofc_c16", 74, 200, "back", 2, 6),
            ],
        ),
        (
            "raid".into(),
            vec![
                sprite(A, "ofc_c13", 12, 5, 1),
                cell(
                    A,
                    "ofc_c15",
                    (37, 156),
                    (1, 5),
                    "office_raid_dots",
                    4,
                    Some("office_dots_vis".into()),
                ),
                vertical(A, "ofc_c16", 74, 200, "back", 2, 6),
            ],
        ),
        (
            "break".into(),
            vec![
                sprite(A, "ofc_c10", 12, 5, 1),
                vertical(A, "ofc_c17", 70, 200, "office:next_week", 2, 6),
            ],
        ),
    ];
    if !gather {
        modes.push((
            "active".into(),
            vec![
                sprite(A, "ofc_c00", 12, 5, 1),
                button(A, "ofc_c01", 54, 13, "office:tab_gather"),
                button(A, "ofc_c02", 54, 92, "office:prepara"),
                button(A, "ofc_c03", 54, 171, "office:tab_raid"),
            ],
        ));
    }
    n.push(variant("mode", modes, 1));
    for i in 0..5 {
        for (x, who) in [(360, "actor_1"), (469, "actor_2")] {
            n.push(digits(
                A,
                "ofc_e_2931",
                (29, 31),
                x,
                31 + i * 36,
                &format!("{who}_lv_{i}"),
            ));
        }
    }
    for i in 0..10 {
        let y = 13 + i * 23;
        n.push(show(
            &format!("skill_{i}"),
            vec![
                grid(A, "ofc_e03", &format!("skill_label_{i}"), 646, y, 1, 10),
                digits(A, "ofc_e_2023", (20, 23), 736, y, &format!("skill_lv_{i}")),
            ],
        ));
    }
    let counter = |x, y, key: &str| digits(A, "ofc_f_2023", (20, 23), x, y, key);
    n.extend([
        counter(882, 15, "total_p_str"),
        counter(982, 39, "total_loot_str"),
        variant(
            "season_panel",
            [
                (
                    "normal".into(),
                    vec![
                        counter(897, 87, "season_num_str"),
                        counter(996, 130, "rank_str"),
                        counter(876, 154, "season_p_str"),
                        counter(976, 178, "season_loot_str"),
                    ],
                ),
                (
                    "break".into(),
                    vec![
                        counter(820, 152, "season_loot_str"),
                        counter(905, 152, "total_loot_str"),
                        counter(990, 152, "stock"),
                    ],
                ),
            ],
            2,
        ),
    ]);
    for (x, y, key) in [
        (1096, 13, "year"),
        (1154, 13, "month"),
        (1227, 13, "week"),
        (1122, 43, "season"),
        (1117, 65, "deadline_month"),
        (1192, 65, "deadline_week"),
    ] {
        n.push(digits(A, "ofc_d_1822", (18, 22), x, y, key));
    }
    for (name, x, y, target) in [
        ("f02", 789, 203, "office:ranking"),
        ("f03", 884, 203, "office:treasures"),
        ("f04", 979, 203, "office:combos"),
        ("d08", 1091, 9, "office:sidebar"),
        ("d09", 1091, 43, "office:sort"),
        ("d05", 1095, 90, "office:up"),
        ("d06", 1095, 510, "office:down"),
        ("b10", 1090, 554, "office:cards"),
        ("b11", 1090, 614, "office:growth"),
        ("b00", 1215, 543, "open:backlog"),
        ("b01", 1215, 588, "office:load"),
        ("b02", 1215, 633, "office:save"),
        ("b03", 1215, 678, "office:option"),
    ] {
        let mut control = sheet_button(A, &format!("ofc_{name}"), x, y, target, (1, 2));
        if matches!(name, "b11" | "d05" | "d06") {
            control = control.visible_when(target);
        }
        n.push(control.node(6));
    }
    for i in 0..9 {
        let y = 118 + i * 42;
        n.push(show(
            &format!("side_{i}"),
            vec![
                cell(
                    A,
                    "ofc_d01",
                    (1095, y),
                    (1, 5),
                    &format!("side_bg_{i}"),
                    4,
                    Some(format!("side_{i}")),
                ),
                sidebar_label(i, y + 19),
                grid(
                    A,
                    "ofc_d02",
                    &format!("side_action_{i}"),
                    1110,
                    y + 19,
                    1,
                    24,
                ),
                digits(
                    A,
                    "ofc_d_1517",
                    (15, 17),
                    1134,
                    y + 4,
                    &format!("side_month_{i}"),
                ),
                digits(
                    A,
                    "ofc_d_1517",
                    (15, 17),
                    1195,
                    y + 4,
                    &format!("side_week_{i}"),
                ),
            ],
        ));
    }
    scene.layer(Layer::Hud, n);
    if has_backdrop(id) {
        return;
    }
    scene.layer(
        Layer::Overlay,
        vec![variant(
            "preview",
            [(
                "on".into(),
                vec![
                    SpriteBtn::new("preview_panel", media(A, "ofc_g06"), "office:view")
                        .pos(880, 488)
                        .alpha_mask(false)
                        .node(1),
                    text("preview_text", [892, 507, 166, 142]),
                    digits(A, "num1013", (10, 13), 900, 662, "preview_info"),
                ],
            )],
            0,
        )],
    );
}

fn sidebar_label(i: i32, y: i32) -> Node {
    let key = format!("side_label_{i}");
    let label = grid(A, "ofc_d02", &key, 1110, y, 1, 24);
    let button = SpriteBtn::new(&key, media(A, "ofc_d02"), format!("office:side:{i}"))
        .pos(1110, y)
        .alpha_mask(false)
        .crop(CropMode::Cell {
            cols: 1,
            rows: 24,
            index_key: key,
        })
        .node(4);
    variant(
        "sidebar_mode",
        [
            ("weeks".into(), vec![label]),
            ("rivals".into(), vec![button]),
        ],
        0,
    )
}

fn world(data: &Data) -> WorldMap {
    let pins = data
        .tables
        .buildings
        .iter()
        .filter(|d| d.id > 0)
        .map(|d| {
            let id = d.id;
            let (dx, dy) = data
                .tables
                .build_pos
                .get((d.sprite_id - 1) as usize)
                .copied()
                .unwrap_or_default();
            let (ox, oy) = data
                .landmark_origins
                .get(&d.sprite_id)
                .copied()
                .unwrap_or((dx - 30, dy - 110));
            let (x, y) = (dx - ox, dy - oy);
            let badge = |name: &str, key: String, x, y, cols, rows| {
                SpriteBtn::new(&key, media(A, name), format!("office:select:{id}"))
                    .pos(x, y)
                    .alpha_mask(false)
                    .hover_target(format!("office:hover:{id}"))
                    .crop(CropMode::Cell {
                        cols,
                        rows,
                        index_key: key,
                    })
                    .node(4)
            };
            MapPin {
                id: id.to_string(),
                x: 12 + ox,
                y: 263 + oy,
                outline: media(A, &format!("landm{:02}c", d.sprite_id)),
                art_cols: data.landmark_cols.get(&d.sprite_id).copied().unwrap_or(1),
                hit_media: super::flow_office::landmark_media(d.sprite_id),
                action: format!("office:select:{id}"),
                hover: format!("office:hover:{id}"),
                attachments: vec![
                    badge("ofc_g01", format!("pin_name_{id}"), x, y, 1, 25),
                    badge("ofc_g02", format!("pin_vigil_{id}"), x + 2, y - 1, 1, 7),
                    show(
                        &format!("rival_{id}"),
                        vec![sprite(A, "ofc_g03", x + 16, y - 17, 4)],
                    ),
                    show(
                        &format!("alert_{id}"),
                        vec![sprite(A, "ofc_g04", x + 33, y - 17, 4)],
                    ),
                    badge("ofc_g05", format!("pin_info_{id}"), x + 50, y - 15, 2, 12),
                    cell(
                        A,
                        "ofc_g05",
                        (x + 50, y - 15),
                        (2, 12),
                        &format!("pin_progress_{id}"),
                        5,
                        Some(format!("has_info_{id}")),
                    ),
                    sprite(A, "ofc_g08", x + 79, y - 16, 4),
                    digits(
                        A,
                        "ofc_g07",
                        (14, 15),
                        x + 102,
                        y - 14,
                        &format!("pin_loot_{id}"),
                    ),
                ],
            }
        })
        .collect();
    WorldMap {
        backdrop: media(A, "ofc_g00"),
        pins,
        preview: None,
    }
}

fn map_controls() -> Vec<Node> {
    vec![
        sheet(A, "omv_c00", 1132, 549, "map:up", (1, 3)),
        sheet(A, "omv_c01", 1072, 579, "map:down", (1, 3)),
        variant(
            "map_mode",
            [
                (
                    "view".into(),
                    vec![vertical(A, "omv_b02", 600, 600, "back", 2, 10)],
                ),
                (
                    "browse".into(),
                    vec![
                        button(A, "omv_b03", 390, 530, "map:mode_gather"),
                        button(A, "omv_b04", 700, 530, "map:mode_raid"),
                        button(A, "omv_b05", 550, 600, "back"),
                    ],
                ),
                ("gather".into(), confirm("omv_a00")),
                ("raid".into(), confirm("omv_a01")),
            ],
            5,
        ),
    ]
}
fn confirm(name: &str) -> Vec<Node> {
    vec![
        sheet(A, name, 395, 530, "map:toggle", (1, 1)),
        button(A, "omv_b00", 490, 600, "map:confirm"),
        button(A, "omv_b01", 650, 600, "back"),
    ]
}

fn prepara() -> Vec<Node> {
    let mut n = vec![
        sprite(A, "pre_a00", 297, 112, 1),
        button(A, "pre_a01", 835, 609, "prepara:close"),
        show(
            "pre_control",
            vec![button(A, "pre_a19", 312, 524, "office:cardctrl")],
        ),
        text("pre_desc", [643, 144, 326, 360]),
    ];
    for i in 0..9 {
        let y = 135 + i * 40;
        n.push(show(
            &format!("prep_{i}"),
            vec![
                sheet_button(
                    A,
                    &format!("pre_a1{i}"),
                    317,
                    y,
                    &format!("prepara:pick:{i}"),
                    (1, 2),
                )
                .hover_target(format!("prepara:select:{i}"))
                .node(1),
                digits(
                    A,
                    "pre_a_2427",
                    (24, 27),
                    517,
                    y + 6,
                    &format!("pre_cur_{i}"),
                ),
                show(
                    &format!("gain_{i}"),
                    vec![
                        grid(A, "pre_a_2427", &format!("pre_plus_{i}"), 567, y + 6, 14, 3),
                        grid(A, "pre_a_2427", &format!("pre_gain_{i}"), 591, y + 6, 14, 3),
                    ],
                ),
            ],
        ));
    }
    n
}

pub(super) const FILTERS: [&str; 6] = ["all", "actor_1", "actor_2", "skill", "enabled", "disabled"];
pub(super) const CARDS: usize = 25;
pub(super) fn card_origin(i: usize) -> (i32, i32) {
    let i = i as i32;
    (48 + i % 5 * 170, 89 + i / 5 * 119)
}
fn cards() -> Vec<Node> {
    let mut n = vec![
        sprite(A, "ccb_a00", 20, 70, 1),
        sprite(A, "ccb_a07", 21, 1, 2),
        sprite(A, "ccb_a08", 358, 1, 2),
        button(A, "ccb_a02", 1056, 483, "deck:select_all"),
        button(A, "ccb_a03", 1056, 553, "deck:reset"),
        sheet(A, "ccb_a04", 1103, 635, "cards:apply", (1, 3)),
        digits(A, "ccb__2427", (24, 27), 1088, 48, "deck_all_on"),
        digits(A, "ccb__2427", (24, 27), 1183, 48, "deck_all_tot"),
        sheet(A, "ccb_a01", 936, 12, "cards:inspect", (1, 1)),
        text("card_text", [948, 224, 296, 228]),
        items(
            "card_page",
            48,
            89,
            5,
            170,
            119,
            vec![item_button(A, "ccb_c00", "deck:toggle")],
        ),
        show(
            "pages",
            vec![
                button(B, "cml_b02", 952, 490, "list:prev"),
                button(B, "cml_b03", 952, 560, "list:next"),
            ],
        ),
        detail(
            "card_popup",
            media(B, "pcd_a00"),
            455,
            140,
            vec![text("card_text", [480, 186, 320, 330])],
        ),
    ];
    let tabs = [
        (35, "deck:page:0"),
        (140, "deck:page:1"),
        (245, "deck:page:2"),
        (365, "deck:filter:actor_1"),
        (475, "deck:filter:actor_2"),
        (585, "deck:filter:skill"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (x, target))| {
        SpriteBtn::new(
            format!("deck_tab_{i}"),
            media(A, &format!("ccb_b{i:02}")),
            target,
        )
        .pos(x, 24)
        .crop(CropMode::ButtonStates {
            cols: 2,
            rows: 2,
            cells: ButtonCells {
                idle: 0,
                hover: 2,
                pressed: 2,
                disabled: 0,
            },
            active: Some(ActiveCells {
                value_key: target.into(),
                cells: ButtonCells {
                    idle: 3,
                    hover: 3,
                    pressed: 3,
                    disabled: 3,
                },
            }),
        })
        .node(6)
    });
    n.extend(tabs);
    for (y, category) in [(97, "actor_1"), (120, "actor_2"), (143, "skill")] {
        for (x, suffix) in [(1102, "on"), (1171, "tot")] {
            n.push(digits(
                A,
                "ccb__1820",
                (18, 20),
                x,
                y,
                &format!("deck_{category}_{suffix}"),
            ));
        }
    }
    for i in 0..CARDS {
        let (x, y) = card_origin(i);
        let mut overlay = vec![digits(
            A,
            "ccb__1820",
            (18, 20),
            x + 62,
            y,
            &format!("power_{i}"),
        )];
        for copy in 0..6 {
            overlay.push(show(
                &format!("card_copy_{i}_slot_{copy}"),
                vec![
                    SpriteBtn::new(
                        format!("card_copy_{i}_slot_{copy}"),
                        media(A, "ccb_a06"),
                        format!("deck:copy:{}", i * 6 + copy as usize),
                    )
                    .pos(x + 91 + copy * 12, y + 17)
                    .alpha_mask(false)
                    .crop(CropMode::Cell {
                        cols: 4,
                        rows: 3,
                        index_key: format!("card_copy_{i}_slot_{copy}"),
                    })
                    .node(4),
                ],
            ));
        }
        n.push(variant(&format!("card_{i}"), [("on".into(), overlay)], 6));
    }
    n
}

pub(super) const ROWS: [i32; 22] = [
    96, 120, 144, 168, 192, 226, 250, 274, 298, 322, 355, 379, 403, 427, 451, 475, 499, 523, 556,
    589, 622, 656,
];
fn growth() -> Vec<Node> {
    let mut n = vec![
        sprite(B, "acg_a00", 134, 24, 1),
        super::bp_extra::track("growth_preview", 660, 380, 4),
        digits(B, "acg_d00", (17, 18), 680, 142, "remaining"),
        button(B, "acg_c00", 910, 615, "growth:close"),
        button(B, "acg_c01", 658, 615, "growth:reset"),
    ];
    for (i, y) in [90, 220, 350, 550, 583, 616, 650].into_iter().enumerate() {
        n.push(sprite(B, &format!("acg_e{i:02}"), 171, y, 2));
    }
    for (i, y) in ROWS.into_iter().enumerate() {
        let mut capsule = button(
            B,
            &format!("acg_a{:02}", i + 1),
            321,
            y,
            &format!("growth:up:{i}"),
        );
        if let Node::SpriteButton { z, .. } = &mut capsule {
            *z = 3;
        }
        n.extend([
            capsule,
            digits(B, "acg_d00", (17, 18), 421, y + 1, &format!("level_{i}")),
            grid(
                B,
                &format!("acg_b{:02}", i % 10),
                &format!("stat_bar_{i}"),
                475,
                y + 2,
                1,
                5,
            ),
            variant(
                &format!("cost_{i}"),
                [
                    ("max".into(), vec![sprite(B, "acg_f00", 441, y + 3, 3)]),
                    (
                        "next".into(),
                        vec![digits(
                            B,
                            "acg_d00",
                            (17, 18),
                            608,
                            y + 2,
                            &format!("price_{i}"),
                        )],
                    ),
                ],
                5,
            ),
        ]);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::super::{
        blueprints, flow, host,
        state::{KaitouState, Screen},
        tables::*,
    };
    use super::*;
    use aoi_core::blueprint::RepeatedLayout;
    use aoi_core::{
        profile::{Profile, Progress},
        session::{SemanticAction, TitleProjection},
        vm::{
            Instruction, Opcode, Operand, Value,
            runtime::{Boundary, Script},
        },
    };
    use std::collections::BTreeSet;

    fn fixture() -> Data {
        let mut data = Data::default();
        let t = &mut data.tables;
        for week in 1..=3 {
            t.weeks.push(WeekDef {
                calendar_week: week - 1,
                banner_idx: None,
                year: 2,
                month: 5,
                week_of_month: week,
                season: 1,
                actionable: true,
                label: String::new(),
            });
        }
        for id in 1..=2 {
            t.buildings.push(BuildingDef {
                id,
                name: format!("Site {id}"),
                short_name: String::new(),
                sprite_id: id,
                rank: 0,
                flag: 0,
                start: 0,
                end: -1,
                floors: 2,
                info_max: 4,
            });
            t.build_pos.push((180 * id, 70));
            for floor in 1..=2 {
                t.rooms.push(RoomDef {
                    id: id * 10 + floor,
                    build_id: id,
                    floor,
                    gx: 3,
                    gy: 4,
                    sprite_id: floor,
                    obstacle_id: 4,
                    ..Default::default()
                });
            }
        }
        t.rooms.push(RoomDef {
            id: 13,
            build_id: 1,
            floor: 1,
            gx: 2,
            gy: 4,
            sprite_id: 3,
            ..Default::default()
        });
        data.line_sizes.insert(2, (20, 11));
        t.routes.push(RouteDef {
            build_id: 1,
            floor: 1,
            room_idx: 0,
            edges: vec![(1, "02".into())],
        });
        for i in 0..22 {
            t.stats.push(StatDef {
                name: format!("Stat {i}"),
                cost: [1; 6],
                powers: std::array::from_fn(|_| vec![1, 2]),
            });
        }
        for id in 0..10 {
            t.preparations.push(PreparaDef {
                id,
                name: format!("Prep {id}"),
                desc: "Sample".into(),
                gains: [1; 6],
                capacity: 2,
            });
        }
        t.cards.push(CardDef {
            id: 1,
            name: "Example".into(),
            ..Default::default()
        });
        for id in 1..=101 {
            t.treasures.push(TreasureDef {
                desc: String::new(),
                growth_points: 1,
                id,
                name: format!("Item {id}"),
                rank: 2,
                category: "Test".into(),
                points: 17,
                seasons: [1; 6],
                placement_tags: "*".into(),
                placement_rank: 1,
                redistribute: true,
            });
        }
        for id in 1..=40 {
            t.card_combos.push(CardComboDef {
                id,
                name: format!("Pair {id}"),
                ..Default::default()
            });
        }
        t.res_combos.push(ResComboDef {
            id: 1,
            ..Default::default()
        });
        for id in 1..=26 {
            t.trea_combos.push(TreaComboDef {
                id,
                name: "Set".into(),
                desc: String::new(),
                points: 12,
                items: vec![],
            });
        }
        data.scripts.insert(
            "bo0100.box".into(),
            vec![Script {
                path: "test".into(),
                code: vec![Instruction {
                    pc: 0,
                    end_pc: 1,
                    opcode: Opcode::Host(host::opcode(0x82).unwrap()),
                    operands: vec![Operand {
                        tag: 0,
                        value: Value::Integer(1),
                        indirect: vec![],
                    }],
                    target: None,
                }],
            }],
        );
        data
    }

    fn check_media(m: &MediaId) {
        assert!(
            !m.archive.is_empty() && m.entry.len() > 4 && m.entry.ends_with(".agf"),
            "{m:?}"
        );
    }
    fn check_nodes(nodes: &[Node]) {
        let mut ids = BTreeSet::new();
        let mut origins = BTreeSet::new();
        for n in nodes {
            let id = match n {
                Node::Sprite {
                    media_id, id, crop, ..
                }
                | Node::SpriteButton {
                    media_id, id, crop, ..
                } => {
                    check_media(media_id);
                    match crop {
                        CropMode::Cell {
                            cols,
                            rows,
                            index_key,
                        } => {
                            assert!(*cols > 0 && *rows > 0);
                            assert_eq!(index_key, id);
                        }
                        CropMode::ButtonStates {
                            cols,
                            rows,
                            cells,
                            active,
                        } => {
                            let indices =
                                |c: &ButtonCells| [c.idle, c.hover, c.pressed, c.disabled];
                            match (cols, rows) {
                                (1, 2) => assert_eq!(indices(cells), [0, 1, 1, 0]),
                                (1, 3) => assert_eq!(indices(cells), [0, 1, 2, 0]),
                                (2, 2) => {
                                    assert_eq!(indices(cells), [0, 2, 2, 0]);
                                    assert_eq!(
                                        indices(&active.as_ref().unwrap().cells),
                                        if id.starts_with("deck_tab_") {
                                            [3, 3, 3, 3]
                                        } else {
                                            [1, 3, 3, 1]
                                        }
                                    );
                                }
                                _ => panic!("unexpected button grid"),
                            }
                        }
                        CropMode::Grid { cols, rows } => assert!(*cols > 0 && *rows > 0),
                        _ => {}
                    }
                    if let Node::SpriteButton {
                        action_target,
                        placement: PlacementRule::ExplicitPos { x, y },
                        ..
                    } = n
                    {
                        assert!(!action_target.is_empty());
                        assert!(
                            origins.insert((*x as i32, *y as i32)),
                            "duplicate button at {x},{y}"
                        );
                    }
                    id
                }
                Node::DigitStrip {
                    id,
                    media_id,
                    glyph_w,
                    glyph_h,
                    ..
                } => {
                    check_media(media_id);
                    assert!(*glyph_w > 0 && *glyph_h > 0);
                    id
                }
                Node::Variant { id, variants, .. } => {
                    for children in variants.values() {
                        check_nodes(children);
                    }
                    id
                }
                Node::Repeated {
                    id,
                    layout,
                    item_template,
                    ..
                } => {
                    if let RepeatedLayout::Grid {
                        cols,
                        cell_w,
                        cell_h,
                        ..
                    } = layout
                    {
                        let (w, h) = match id.as_str() {
                            "card_page" => (96, 107),
                            "treasure_page" => (120, 120),
                            _ => panic!("unknown grid"),
                        };
                        assert!(*cols > 0 && *cell_w >= w && *cell_h >= h);
                    }
                    check_nodes(item_template);
                    id
                }
                Node::ModalDim { id, color_rgba, .. } => {
                    assert!(
                        color_rgba[3] > 0.
                            && color_rgba[3] < 1.
                            && color_rgba[..3].iter().all(|c| *c < 0.2)
                    );
                    id
                }
                Node::TextBox { id, .. } | Node::TimelineTrack { id, .. } => id,
                Node::NineSlicePopup {
                    id,
                    pieces,
                    buttons,
                    ..
                } => {
                    for m in pieces {
                        check_media(m);
                    }
                    check_nodes(buttons);
                    id
                }
                _ => panic!("unexpected node {n:?}"),
            };
            assert!(ids.insert(id), "duplicate id {id}");
        }
    }
    fn check_bindings(nodes: &[Node], p: &TitleProjection) {
        for n in nodes {
            match n {
                Node::Sprite { crop, .. } | Node::SpriteButton { crop, .. } => match crop {
                    CropMode::Cell {
                        index_key,
                        cols,
                        rows,
                    } => {
                        let cell = p.values[index_key].as_u64().unwrap();
                        assert!(
                            cell < u64::from(*cols) * u64::from(*rows),
                            "{index_key} = {cell}"
                        );
                    }
                    CropMode::ButtonStates {
                        active: Some(toggle),
                        ..
                    } => assert!(p.values[&toggle.value_key].is_boolean()),
                    _ => {}
                },
                Node::Variant {
                    variants,
                    state_key,
                    ..
                } => {
                    if let Some(children) = variants.get(&p.variants[state_key]) {
                        check_bindings(children, p);
                    }
                }
                Node::Repeated {
                    list_key,
                    item_template,
                    ..
                } => {
                    for item in &p.lists[list_key] {
                        if let Some(m) = &item.thumbnail {
                            check_media(m);
                        }
                        check_bindings(item_template, p);
                    }
                }
                Node::DigitStrip { value_key, .. } => {
                    assert!(p.values.contains_key(value_key), "{value_key}")
                }
                _ => {}
            }
        }
    }
    #[test]
    fn control_targets() {
        fn bound(nodes: &[Node], entry: &str, action: &str) -> bool {
            nodes.iter().any(|n| match n {
                Node::SpriteButton {
                    media_id,
                    action_target,
                    ..
                } => media_id.entry == entry && action_target == action,
                Node::Variant { variants, .. } => {
                    variants.values().any(|v| bound(v, entry, action))
                }
                _ => false,
            })
        }
        for (id, bindings) in [
            (
                "OfficeWnd",
                &[
                    ("ofc_b00", "open:backlog"),
                    ("ofc_b01", "office:load"),
                    ("ofc_b02", "office:save"),
                    ("ofc_b03", "office:option"),
                    ("ofc_b10", "office:cards"),
                    ("ofc_b11", "office:growth"),
                    ("ofc_f02", "office:ranking"),
                    ("ofc_f03", "office:treasures"),
                    ("ofc_f04", "office:combos"),
                    ("ofc_c17", "office:next_week"),
                    ("ofc_g06", "office:view"),
                ][..],
            ),
            (
                "PreparaWnd",
                &[
                    ("pre_a10", "prepara:pick:0"),
                    ("pre_a18", "prepara:pick:8"),
                    ("pre_a19", "office:cardctrl"),
                ],
            ),
            (
                "OfficeMapView",
                &[
                    ("omv_b03", "map:mode_gather"),
                    ("omv_b04", "map:mode_raid"),
                    ("omv_b05", "back"),
                ],
            ),
            (
                "CardCtrl",
                &[
                    ("ccb_a02", "deck:select_all"),
                    ("ccb_a03", "deck:reset"),
                    ("ccb_b00", "deck:page:0"),
                    ("ccb_b01", "deck:page:1"),
                    ("ccb_b02", "deck:page:2"),
                    ("ccb_b03", "deck:filter:actor_1"),
                    ("ccb_b04", "deck:filter:actor_2"),
                    ("ccb_b05", "deck:filter:skill"),
                ],
            ),
            (
                "ComboList",
                &[
                    ("cml_a01", "combo:tab:trea"),
                    ("cml_a02", "combo:tab:card"),
                    ("cml_a03", "combo:tab:res"),
                ],
            ),
            (
                "TreasureList",
                &[
                    ("trl_a02", "treasures:page:0"),
                    ("trl_a03", "treasures:page:1"),
                    ("trl_a04", "treasures:page:2"),
                ],
            ),
            (
                "ExtraMain",
                &[
                    ("exm_b02", "extra:sound"),
                    ("exm_b03", "extra:evnt_b"),
                    ("exm_b04", "extra:combos"),
                    ("exm_b05", "extra:treasures"),
                ],
            ),
            (
                "ExtraSound",
                &[
                    ("exs_a01", "extra:bgm:prev"),
                    ("exs_a02", "extra:bgm:play"),
                    ("exs_a03", "extra:bgm:next"),
                    ("exs_a04", "extra:bgm:stop"),
                ],
            ),
            (
                "InfiltrationWnd",
                &[
                    ("act_i00", "raid:retreat"),
                    ("act_j02", "raid:execute"),
                    ("act_i01", "office:treasures"),
                    ("act_i02", "office:combos"),
                    ("act_d01", "raid:sort"),
                    ("act_d02", "raid:sort_type"),
                    ("act_e00", "raid:toggle_map"),
                ],
            ),
            (
                "BackLogWnd",
                &[("log_c00", "ui:skip"), ("log_c01", "ui:auto")],
            ),
            ("OptionWnd", &[("opt_007", "open:manual")]),
        ] {
            let bp = blueprints::screen(id).unwrap();
            for (name, target) in bindings {
                assert!(
                    bound(&bp.nodes, &format!("{name}.agf"), target),
                    "{id} {name} {target}"
                );
            }
        }
    }
    #[test]
    fn panel_coordinates() {
        for (id, points) in [
            (
                "OfficeWnd",
                &[
                    (360, 31),
                    (469, 175),
                    (736, 220),
                    (457, 215),
                    (882, 15),
                    (982, 39),
                    (897, 87),
                    (996, 130),
                    (876, 154),
                    (976, 178),
                    (1096, 13),
                    (1154, 13),
                    (1227, 13),
                    (1122, 43),
                    (1117, 65),
                    (1192, 65),
                    (1134, 122),
                    (1134, 458),
                    (1195, 122),
                ][..],
            ),
            ("PreparaWnd", &[(517, 141), (517, 461)]),
            (
                "CardCtrl",
                &[
                    (1088, 48),
                    (1183, 48),
                    (1102, 97),
                    (1171, 143),
                    (110, 89),
                    (790, 565),
                ],
            ),
            ("StatusGrowth", &[(421, 97), (421, 657), (680, 142)]),
            ("CalendarTransition", &[(375, 195), (450, 195), (765, 195)]),
            ("RankingWnd", &[(739, 87), (484, 150), (714, 588)]),
            (
                "InfiltrationWnd",
                &[
                    (143, 252),
                    (702, 91),
                    (702, 169),
                    (719, 317),
                    (719, 367),
                    (344, 471),
                    (249, 662),
                    (1167, 662),
                ],
            ),
            (
                "BuildResult",
                &[
                    (945, 370),
                    (945, 393),
                    (945, 416),
                    (945, 497),
                    (945, 474),
                    (945, 525),
                ],
            ),
        ] {
            fn collect(nodes: &[Node], out: &mut BTreeSet<(i32, i32)>) {
                for node in nodes {
                    match node {
                        Node::DigitStrip {
                            placement: PlacementRule::ExplicitPos { x, y },
                            ..
                        } => {
                            out.insert((*x as i32, *y as i32));
                        }
                        Node::Variant { variants, .. } => {
                            for children in variants.values() {
                                collect(children, out)
                            }
                        }
                        _ => {}
                    }
                }
            }
            let mut actual = BTreeSet::new();
            collect(&blueprints::screen(id).unwrap().nodes, &mut actual);
            for point in points {
                assert!(actual.contains(point), "{id} {point:?}");
            }
        }
    }
    #[test]
    fn office_geometry() {
        let data = fixture();
        for id in [
            "OfficeWnd",
            "OfficeGatherMap",
            "OfficeMapView",
            "PreparaWnd",
            "CardCtrl",
            "StatusGrowth",
            "RankingWnd",
            "TreasureList",
            "ComboList",
            "CalendarTransition",
        ] {
            let bp = blueprints::screen_with_data(id, &data).unwrap();
            assert_eq!(bp.canvas, (1280, 720));
            assert!(!bp.nodes.is_empty());
            check_nodes(&bp.nodes);
        }
        let rooms = blueprints::screen_with_data("OfficeMapView", &data)
            .unwrap()
            .nodes;
        let Node::Variant { variants, .. } = &rooms[1] else {
            panic!()
        };
        let tiles = &variants["1_1"];
        for (name, x, y) in [
            ("rmap001.agf", 900, 112),
            ("line02.agf", 977, 151),
            ("act_g00.agf", 952, 179),
        ] {
            assert!(tiles.iter().any(|n|matches!(n,Node::Sprite{media_id,placement:PlacementRule::ExplicitPos{x:px,y:py},..} if media_id.entry==name && (*px,*py)==(x as f32,y as f32))));
        }
        assert!(
            matches!(&rooms[0],Node::Sprite{media_id,placement:PlacementRule::AgfOrigin,z:0,..} if media_id.entry=="rmap_bg.agf")
        );
        assert_eq!(tiles.len(), 5);
        assert!(
            variants["1_2"]
                .iter()
                .any(|n| matches!(n,Node::Sprite{media_id,..} if media_id.entry=="rmap002.agf"))
        );
        for (nodes, prefix, w, h, count) in [
            (
                (0..9)
                    .flat_map(|i| branch(&prepara(), &format!("prep_{i}"), "on").to_vec())
                    .collect(),
                "pre_a1",
                305,
                38,
                9,
            ),
            (growth(), "acg_a", 282, 22, 22),
            (cards(), "ccb_b", 100, 56, 6),
        ] {
            let mut rects = Vec::new();
            for node in nodes {
                if let Node::SpriteButton {
                    media_id,
                    placement: PlacementRule::ExplicitPos { x, y },
                    ..
                } = node
                    && media_id.entry.starts_with(prefix)
                    && media_id.entry != "pre_a19.agf"
                {
                    let (x, y) = (x as i32, y as i32);
                    for &(px, py) in &rects {
                        assert!(x + w <= px || px + w <= x || y + h <= py || py + h <= y);
                    }
                    rects.push((x, y));
                }
            }
            assert_eq!(rects.len(), count);
        }
    }

    struct Run {
        data: Data,
        p: Progress,
        profile: Profile,
        _dir: tempfile::TempDir,
    }
    impl Run {
        fn new() -> Self {
            let data = fixture();
            let mut st = KaitouState::with_tables(&data.tables);
            st.reset_nav(Screen::OfficeWnd);
            let c = &mut st.campaign;
            c.carryover_points = 10;
            for id in 30..40 {
                c.deck.push(super::super::campaign::DeckCard {
                    card_id: id,
                    instance_id: format!("extra_{id}"),
                    power: 1,
                    enabled: true,
                });
            }
            c.loot_ever.insert(1);
            c.card_combo_counts.insert(1, 1);
            c.res_combo_counts.insert(1, 1);
            c.trea_combo_counts.insert(1, 1);
            c.sorted_ranking = (1..=40).map(|i| (i, 50 - i)).collect();
            c.sorted_ranking.insert(1, (-1, 49));
            c.ranking_published = true;
            let dir = tempfile::tempdir().unwrap();
            Self {
                data,
                p: Progress {
                    title_state: st.to_value().unwrap(),
                    route: "new_game".into(),
                    checkpoint: Some("OfficeWnd".into()),
                    boundary: Boundary::Custom("OfficeWnd".into()),
                    ..Default::default()
                },
                profile: Profile::open(dir.path()).unwrap(),
                _dir: dir,
            }
        }
        fn view(&self) -> TitleProjection {
            let p = flow::project_session(
                &self.data,
                &self.p,
                &self.profile,
                &Default::default(),
                &Default::default(),
            );
            let mut ids = BTreeSet::new();
            for row in p.lists.values().flatten() {
                assert!(ids.insert(&row.instance_id));
            }
            let bp = blueprints::screen_with_data(&p.screen_id, &self.data).unwrap();
            if matches!(
                p.screen_id.as_str(),
                "OfficeWnd" | "OfficeGatherMap" | "OfficeMapView"
            ) || screen(&p.screen_id).is_some()
                || super::super::bp_records::screen(&p.screen_id).is_some()
            {
                check_bindings(&bp.nodes, &p);
            }
            p
        }
        fn send(&mut self, target: &str, item: Option<&str>) {
            let v = self.view();
            assert!(
                v.available_actions.contains(target),
                "{} {target}",
                v.screen_id
            );
            if let Some(id) = item {
                assert!(
                    v.lists.values().flatten().any(|r| r.instance_id == id),
                    "{id}"
                );
            }
            let action = SemanticAction {
                target: target.into(),
                item_id: item.map(String::from),
                ..Default::default()
            };
            assert!(
                flow::apply_inspected(
                    &self.data,
                    &mut self.p,
                    &mut self.profile,
                    &Default::default(),
                    &action
                )
                .unwrap_or_else(|err| panic!("{target}: {err}"))
                .is_some()
            );
        }
        fn actions(&mut self, targets: &[&str]) {
            for target in targets {
                self.send(target, None);
            }
        }
    }

    #[test]
    fn every_screen_has_semantic_keys_and_a_matching_projection() {
        use Screen::*;
        use aoi_core::ui::contract::{find_coord_baked_keys, validate_blueprint_contract};
        let mut r = Run::new();
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        for screen in [
            Logo,
            Title,
            MessageWnd,
            BackLogWnd,
            SaveLoadWnd,
            OptionWnd,
            KeyConfig,
            CalendarTransition,
            OfficeWnd,
            OfficeGatherMap,
            OfficeMapView,
            PreparaWnd,
            CardCtrl,
            StatusGrowth,
            RankingWnd,
            TreasureList,
            ComboList,
            InfiltrationWnd,
            BuildResult,
            ExtraMain,
            ExtraCg,
            ExtraEvnt,
            ExtraSound,
            ExtraHint,
        ] {
            st.screen = screen;
            st.campaign.raid =
                (st.screen == InfiltrationWnd).then(|| super::super::campaign::RaidState {
                    build_id: 1,
                    floor: 1,
                    current_room_id: 11,
                    pending_retreat_or_move: true,
                    ..Default::default()
                });
            r.p.title_state = st.to_value().unwrap();
            let id = st.screen_id();
            let bp = blueprints::screen_with_data(id, &r.data).unwrap();
            let proj = r.view();
            assert_eq!(proj.screen_id, id);
            assert_eq!(find_coord_baked_keys(&bp), Vec::<String>::new(), "{id}");
            let violations = validate_blueprint_contract(&bp, &proj);
            assert!(violations.is_empty(), "{id}: {violations:?}");
        }
    }

    #[test]
    fn portraits_and_message_visibility_follow_the_stage() {
        let mut r = Run::new();
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.screen = Screen::MessageWnd;
        r.p.vm.stage.portraits.insert(2, ("LEFT.agf".into(), 2));
        r.p.vm.stage.portraits.insert(6, ("right.agf".into(), 6));
        r.data
            .portrait_meta
            .insert("left.agf".into(), (220, 650, 480, 700));
        r.data
            .portrait_meta
            .insert("right.agf".into(), (0, 0, 520, 720));
        r.p.title_state = st.to_value().unwrap();
        let p = r.view();
        assert_eq!(
            p.values["track_pos:portrait_0"],
            serde_json::json!([681, 0])
        );
        assert_eq!(
            p.values["track_pos:portrait_1"],
            serde_json::json!([119, 70])
        );
        assert_eq!(p.variants["show_message_box"], "on");
        st.hide_box = true;
        r.p.title_state = st.to_value().unwrap();
        assert_eq!(r.view().variants["show_message_box"], "off");
        let bp = blueprints::screen("MessageWnd").unwrap();
        assert!(bp.nodes.iter().any(|n|matches!(n,Node::Repeated{list_key,item_template,layout:RepeatedLayout::ExplicitItems(pos),..} if list_key=="choices" && pos[..2]==[[240.,200.],[240.,260.]] && matches!(&item_template[1],Node::TextBox{text_key,font_size:22,..} if text_key=="$item_label"))));
        assert!(bp.nodes.iter().any(|n|matches!(n,Node::Variant{variants,state_key,z:13,..} if state_key=="show_message_box" && variants["off"].is_empty() && variants["on"].iter().any(|c|matches!(c,Node::SpriteButton{id,..} if id=="msg_advance")))));
        assert!(branch(&bp.nodes,"show_message_box","on").iter().any(|n|matches!(n,Node::TimelineTrack{track_key,z:2,placement:PlacementRule::AgfOrigin,..} if track_key=="face")));
    }

    fn branch<'a>(nodes: &'a [Node], key: &str, value: &str) -> &'a [Node] {
        nodes
            .iter()
            .find_map(|n| match n {
                Node::Variant {
                    state_key,
                    variants,
                    ..
                } if state_key == key => Some(variants[value].as_slice()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn hover_is_session_only_and_never_selects_on_load() {
        let mut r = Run::new();
        for screen in ["OfficeWnd", "OfficeGatherMap"] {
            if screen == "OfficeGatherMap" {
                r.send("office:gather", None);
            }
            r.send("office:hover:1", Some("pin_1"));
            assert_eq!(r.view().variants["preview"], "on");
            assert!(!r.view().lists["pin_1"][0].selected);
            assert_eq!(
                KaitouState::from_progress(&r.p).unwrap().transient.hovered,
                Some(1)
            );
            assert!(r.p.title_state["office"].get("hovered").is_none());
        }
        r.profile.save(0, "sample".into(), &r.p).unwrap();
        r.p = r.profile.load(0).unwrap().unwrap().progress;
        assert_eq!(r.view().screen_id, "OfficeGatherMap");
        let restored = KaitouState::from_progress(&r.p).unwrap();
        assert_eq!(
            (restored.transient.hovered, restored.office.selected),
            (None, None)
        );
        assert_eq!(r.view().variants["preview"], "");
        assert!(!r.view().available_actions.contains("office:view"));
    }

    #[test]
    fn keyboard_map_and_list_navigation() {
        let mut r = Run::new();
        r.actions(&["nav:right", "nav:right"]);
        assert!(r.view().lists["pin_2"][0].selected);
        r.actions(&["nav:l", "nav:right", "office:confirm", "nav:right"]);
        assert!(
            r.view().values["map_name"]
                .as_str()
                .unwrap()
                .ends_with("#11")
        );
        r.send("nav:left", None);
        assert!(
            r.view().values["map_name"]
                .as_str()
                .unwrap()
                .ends_with("#13")
        );
        r.send("nav:r", None);
        assert_eq!(r.view().variants["floor"], "1_2");
        r.actions(&["nav:l", "back", "nav:r"]);
        assert_eq!(r.view().variants["mode"], "raid");
        r.send("back", None);
        for target in [
            "office:ranking",
            "office:treasures",
            "office:combos",
            "office:cards",
        ] {
            r.actions(&[target, "nav:r"]);
            assert_eq!(r.p.title_state["office"]["page"], 1);
            r.actions(&["nav:left", "nav:right", "nav:l"]);
            assert_eq!(r.p.title_state["office"]["page"], 0);
            r.send("back", None);
        }
    }

    #[test]
    fn action_map_selection_dots_and_prompts() {
        for (mode, dots, count, prompt) in [
            ("gather", "ofc_c14.agf", 2, "omv_a00.agf"),
            ("raid", "ofc_c15.agf", 4, "omv_a01.agf"),
        ] {
            let mut r = Run::new();
            let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
            st.campaign.buildings[0].info = 2;
            st.campaign.buildings[0].vigilance = 6;
            st.campaign.trea_slots.push(crate::rules::TreaSlot {
                tid: 1,
                state: 1,
                build_id: 1,
                ..Default::default()
            });
            r.p.title_state = st.to_value().unwrap();
            r.send(&format!("office:tab_{mode}"), None);
            let v = r.view();
            assert_eq!(v.values["office_dots_vis"], false);
            assert!(v.available_actions.contains("office:hover:1"));
            r.send("office:hover:1", Some("pin_1"));
            let preview = r.view();
            assert_eq!(preview.screen_id, "OfficeGatherMap");
            assert_eq!(preview.variants["preview"], "on");
            assert_eq!(preview.values["office_dots_vis"], false);
            assert!(!preview.lists["pin_1"][0].selected);
            r.send("office:select:1", Some("pin_1"));
            let v = r.view();
            assert_eq!(v.screen_id, "OfficeGatherMap");
            assert_eq!(v.variants["mode"], mode);
            assert_eq!(v.values["office_dots_vis"], true);
            assert_eq!(v.values[&format!("office_{mode}_dots")], count);
            assert_eq!(v.values["preview_text"], "Site 1\n警戒 6\n財宝 1\n情報");
            let zh = aoi_core::text::Translations::parse(
                "context\tsource\ttarget\nprepara.obj\tSample\t示例",
            )
            .unwrap();
            let translated =
                flow::project_session(&r.data, &r.p, &r.profile, &Default::default(), &zh);
            assert_eq!(
                translated.values["preview_text"],
                "Site 1\n警戒 6\n财宝 1\n情报"
            );
            let bp = blueprints::screen_with_data(&v.screen_id, &r.data).unwrap();
            assert!(branch(&bp.nodes,"mode",mode).iter().any(|n|matches!(n,Node::Sprite{
                media_id,placement:PlacementRule::ExplicitPos{x:37.,y:156.},visible_when:Some(key),
                crop:CropMode::Cell{index_key,rows:5,..},..
            } if media_id.entry==dots && key=="office_dots_vis" && index_key==&format!("office_{mode}_dots"))));
            assert!(branch(&bp.nodes,"preview","on").iter().any(|n|matches!(n,Node::SpriteButton{media_id,alpha_mask:false,action_target,..} if media_id.entry=="ofc_g06.agf" && action_target=="office:view")));
            r.send("office:select:1", Some("pin_1"));
            let v = r.view();
            assert_eq!(v.screen_id, "OfficeMapView");
            assert_eq!(v.variants["map_mode"], mode);
            let bp = blueprints::screen_with_data(&v.screen_id, &r.data).unwrap();
            assert!(branch(&bp.nodes,"map_mode",mode).iter().any(|n| matches!(n,Node::SpriteButton{media_id,action_target,..} if action_target=="map:toggle" && media_id.entry==prompt)));
        }
    }

    #[test]
    fn season_schedule_consumes_the_initial_roll_and_action_week_shuffle() {
        let mut r = Run::new();
        let t = &mut r.data.tables;
        t.weeks[0].season = 0;
        t.weeks[0].actionable = false;
        t.treasures.clear();
        t.rivals = vec![RivalDef {
            id: 1,
            name: "Team".into(),
            schedule_count: 2,
            targets: [0; 5],
            var_min: 0,
            var_max: 0,
            cap: 50,
            base_gain: 1,
            difficulty: 0,
        }];
        let mut st = KaitouState::with_tables(t);
        let mut rng = aoi_core::vm::prng::Random::new(1);
        st.campaign.advance_week(t, &mut r.p.vm.vars, &mut rng);
        assert_eq!(st.campaign.rivals[0].scheduled_weeks, [2, 1]);
        assert_eq!(rng.mt_next(), 0x0d36_39c7);
    }

    #[test]
    fn season_opener_places_anonymous_rival_before_first_action() {
        let mut r = Run::new();
        let t = &mut r.data.tables;
        t.weeks[0].actionable = false;
        t.weeks[0].season = 0;
        t.buildings[0].start = 1;
        t.buildings[0].end = 2;
        t.treasures.truncate(1);
        t.rooms[0].treasure_capacity = 1;
        t.rooms[0].treasure_rank = [1, 1];
        t.treasure_sites.push(TreasureSite {
            room: 0,
            gx: 4,
            gy: 3,
        });
        let mut st = KaitouState::with_tables(t);
        st.reset_nav(Screen::OfficeWnd);
        let mut rng = aoi_core::vm::prng::Random::new(1);
        st.campaign.advance_week(t, &mut r.p.vm.vars, &mut rng);
        assert_eq!(st.campaign.buildings[0].rival_id, -1);
        assert_eq!(st.campaign.buildings[0].rival_start_week, 1);
        assert_eq!(rng.mt_next(), aoi_core::vm::prng::Random::new(1).mt_next());
        r.p.title_state = st.to_value().unwrap();
        let view = r.view();
        assert_eq!(view.variants["rival_1"], "on");
        assert_eq!(view.variants["rival_2"], "");
        r.actions(&["office:gather"]);
        let gather = r.view();
        assert_eq!(gather.screen_id, "OfficeGatherMap");
        assert_eq!(gather.variants["rival_1"], "on");
        st.campaign
            .advance_week(&r.data.tables, &mut r.p.vm.vars, &mut rng);
        assert!(!st.campaign.buildings[0].is_open());
    }

    #[test]
    fn sidebar_only_binds_rival_rows_to_rankings() {
        let mut r = Run::new();
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.campaign.rivals = vec![super::super::rules::RivalRankingSlot {
            id: 18,
            points: 1,
            scheduled_weeks: vec![1],
            override_flag: 0,
        }];
        r.p.title_state = st.to_value().unwrap();
        let bp = blueprints::screen_with_data("OfficeWnd", &r.data).unwrap();
        let row = branch(&bp.nodes, "side_0", "on");
        let v = r.view();
        assert!(!v.available_actions.contains("office:side:0"));
        let normal = branch(row, "sidebar_mode", &v.variants["sidebar_mode"]);
        assert!(
            matches!(normal, [Node::Sprite {media_id, crop: CropMode::Cell {cols:1, rows:24,index_key}, ..}] if media_id.entry=="ofc_d02.agf" && index_key=="side_label_0")
        );
        r.actions(&["office:sidebar"]);
        let v = r.view();
        let rival = branch(row, "sidebar_mode", &v.variants["sidebar_mode"]);
        assert!(
            matches!(rival, [Node::SpriteButton {action_target, alpha_mask:false, crop: CropMode::Cell {cols:1, rows:24,index_key}, ..}] if action_target=="office:side:0" && index_key=="side_label_0")
        );
        assert!(!v.available_actions.contains("office:side:1"));
        r.actions(&["office:side:0"]);
        assert_eq!(r.view().screen_id, "RankingWnd");
    }

    #[test]
    fn schedule_labels_follow_the_week_and_action() {
        let mut r = Run::new();
        r.data.tables.buildings[0].end = 1;
        r.data.tables.buildings[1].end = 2;
        r.data.tables.weeks[1].actionable = false;
        r.data.tables.weeks[1].label = "Unknown".into();
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.campaign
            .rivals
            .push(super::super::rules::RivalRankingSlot {
                id: 18,
                points: 1,
                scheduled_weeks: vec![1, 2],
                override_flag: 0,
            });
        r.p.title_state = st.to_value().unwrap();
        assert_eq!(r.view().values["side_action_1"], 3);
        assert_eq!(r.view().values["side_bg_1"], 2);
        assert_eq!(r.view().values["side_label_0"], 4);
        r.actions(&["office:tab_gather"]);
        assert_eq!(r.view().values["side_action_0"], 4);
        r.data.tables.weeks[2].banner_idx = Some(19);
        assert_eq!(r.view().values["side_label_2"], 23);
        r.actions(&["office:sidebar"]);
        assert_eq!(r.view().values["side_action_1"], 2);
        assert_eq!(r.view().values["side_label_1"], 23);
        r.data.tables.weeks[1].banner_idx = Some(1);
        assert_eq!(r.view().values["side_label_0"], 5);
        r.actions(&["office:sidebar"]);
        assert_eq!(r.view().values["side_label_1"], 5);
    }

    #[test]
    fn preparation_gain_is_capped_and_control_follows_the_script_flag() {
        let mut r = Run::new();
        r.data.tables.preparations[0].gains = [3; 6];
        r.p.vm.vars.set((4, 38), 1);
        r.actions(&["office:prepara"]);
        let p = r.view();
        assert_eq!(p.variants["pre_control"], "");
        assert_eq!(p.values["pre_gain_0"], 30);
        assert!(!p.available_actions.contains("office:cardctrl"));
        r.actions(&["prepara:pick:0", "modal:confirm"]);
        assert_eq!(r.p.title_state["campaign"]["prepara_stock"][0], 2);
    }

    #[test]
    fn grouped_tiles_keep_individual_copy_actions_and_back_rolls_back() {
        let mut r = Run::new();
        r.actions(&["office:cards"]);
        let p = r.view();
        assert_eq!(p.lists["card_page"].len(), CARDS);
        assert_eq!(p.lists["card_page"][1].instance_id, "page_c_1_0");
        assert_eq!(p.values["card_copy_0_slot_1"], 4);
        r.actions(&["deck:copy:1"]);
        assert_eq!(r.view().values["card_copy_0_slot_1"], 6);
        assert_eq!(r.view().values["card_copy_0_slot_0"], 4);
        r.actions(&["back", "office:cards"]);
        assert_eq!(r.view().values["card_copy_0_slot_1"], 4);
    }

    #[test]
    fn copy_selection_tracks_the_second_group() {
        let mut r = Run::new();
        r.data.tables.cards.push(CardDef {
            id: 2,
            name: "Second".into(),
            desc: "Sample".into(),
            ..Default::default()
        });
        r.actions(&["office:cards", "deck:copy:7"]);
        let p = r.view();
        assert_eq!(p.values["card_copy_1_slot_1"], 6);
        assert_eq!(p.values["card_copy_1_slot_0"], 4);
        assert_eq!(p.values["selected_item"], "page_c_1_0");
        assert_eq!(p.values["card_text"], "Second\nSample");
        r.actions(&["cards:inspect"]);
        assert_eq!(r.view().values["card_text"], "Second\nSample");
        assert!(matches!(
            KaitouState::from_value(&r.p.title_state)
                .unwrap()
                .office
                .detail,
            Some(super::super::state::Detail::Card(2))
        ));
    }

    #[test]
    fn preparation_and_treasure_details_use_complete_table_cells() {
        let mut r = Run::new();
        r.data.tables.preparations[1].desc = "One|Two".into();
        r.data.tables.treasures[0].desc = "One|Two".into();
        let zh = aoi_core::text::Translations::parse(concat!(
            "context\tsource\ttarget\n",
            "prepara.obj\tPrep 1\t准备甲\nprepara.obj\tOne|Two\t增加|卡片\n",
            "treasure.obj\tItem 1\t物品甲\ntreasure.obj\tTest\t类别\n",
            "treasure.obj\tOne|Two\t物品说明\nui\tPrep 1\tWrong"
        ))
        .unwrap();
        let translated =
            |r: &Run| flow::project_session(&r.data, &r.p, &r.profile, &Default::default(), &zh);
        r.actions(&["office:prepara", "prepara:select:1"]);
        assert_eq!(r.view().values["pre_desc"], "One\nTwo");
        assert_eq!(translated(&r).values["pre_desc"], "增加\n卡片");
        r.actions(&["prepara:exec"]);
        assert_eq!(
            r.view().values["popup_message"],
            "「Prep 1」でよろしいですか？"
        );
        assert_eq!(
            translated(&r).values["popup_message"],
            "确定执行「准备甲」吗？"
        );
        r.actions(&["modal:cancel", "prepara:close", "office:treasures"]);
        r.send("treasures:inspect", Some("icon_1"));
        assert_eq!(
            r.view().values["treasure_text"],
            "Item 1\nTest　ランク 2\nOne\nTwo"
        );
        let v = translated(&r);
        assert_eq!(v.values["treasure_text"], "物品甲\n类别　等级 2\n物品说明");
        assert_eq!(v.lists["treasure_page"][0].label, "物品甲");
        assert!(v.lists["treasure_rows"][0].label.contains("物品甲"));
    }

    #[test]
    fn preparation_confirmation_respects_level() {
        for level in [0, 1, 2] {
            let mut r = Run::new();
            r.profile.settings.title_settings = serde_json::json!({"confirm_level":level});
            r.actions(&["office:prepara", "prepara:pick:1"]);
            assert_eq!(r.view().modal.is_some(), level == 0);
            if level == 0 {
                r.actions(&["modal:confirm"]);
            }
            let st = KaitouState::from_value(&r.p.title_state).unwrap();
            assert_eq!(st.campaign.prepara_stock[1], 1);
        }
    }

    #[test]
    fn preparation_preview_is_independent_of_stock() {
        let mut r = Run::new();
        r.data.tables.preparations[0].gains = [1; 6];
        r.data.tables.preparations[1].gains = [0; 6];
        r.data.tables.preparations[2].desc = "例文".into();
        r.actions(&["office:prepara"]);
        let v = r.view();
        assert!(v.available_actions.contains("prepara:pick:0"));
        assert!(!v.available_actions.contains("prepara:pick:1"));
        for i in 0..9 {
            let select = format!("prepara:select:{i}");
            assert_eq!(v.available_actions.contains(&select), i != 1);
            assert_eq!(
                v.variants[&format!("prep_{i}")],
                if i == 1 { "" } else { "on" }
            );
            assert!(branch(&prepara(),&format!("prep_{i}"),"on").iter().any(|n|matches!(n,Node::SpriteButton{action_target,hover_target:Some(h),media_id,..} if action_target==&format!("prepara:pick:{i}") && h==&select && media_id.entry==format!("pre_a1{i}.agf"))));
        }
        r.actions(&["prepara:select:2"]);
        assert!(r.view().available_actions.contains("prepara:exec"));
        assert_eq!(r.view().values["pre_desc"], "例文");
        let zh =
            aoi_core::text::Translations::parse("context\tsource\ttarget\nprepara.obj\t例文\t示例")
                .unwrap();
        let v = flow::project_session(&r.data, &r.p, &r.profile, &Default::default(), &zh);
        assert_eq!(v.values["pre_desc"], "示例");
    }

    #[test]
    fn painted_pin_and_outline_share_an_origin() {
        let mut r = Run::new();
        r.data.landmark_origins.insert(1, (-17, 165));
        let bp = blueprints::screen_with_data("OfficeWnd", &r.data).unwrap();
        let pin = bp
            .nodes
            .iter()
            .find(|n| matches!(n,Node::Repeated{list_key,..} if list_key=="pin_1"))
            .unwrap();
        let Node::Repeated {
            layout: RepeatedLayout::ExplicitItems(pos),
            item_template,
            ..
        } = pin
        else {
            panic!()
        };
        assert_eq!(pos, &[[-5., 428.]]);
        assert!(matches!(
            &item_template[0],
            Node::Sprite {
                use_item_media: true,
                ..
            }
        ));
        assert!(
            matches!(&item_template[1],Node::SpriteButton{alpha_mask:false,action_target,..} if action_target=="office:select:1")
        );
        assert!(
            matches!(&item_template[2],Node::Sprite{visible_when:Some(key),placement:PlacementRule::ExplicitPos{x:0.,y:0.},media_id,..} if key=="highlight:pin_1" && media_id.entry=="landm01c.agf")
        );
        for name in ["ofc_g01.agf", "ofc_g02.agf", "ofc_g05.agf"] {
            assert!(item_template.iter().any(|n| matches!(n,Node::SpriteButton{media_id,alpha_mask:false,action_target,..} if media_id.entry==name && action_target=="office:select:1")));
        }
        let view = r.view();
        assert_eq!(view.lists["pin_1"][0].thumbnail, Some(media(B, "landm01")));
        assert_eq!(view.values["highlight:pin_1"], false);
        r.send("office:hover:1", Some("pin_1"));
        assert_eq!(r.view().values["highlight:pin_1"], true);
        r.send("office:select:2", Some("pin_2"));
        assert_eq!(r.view().values["highlight:pin_1"], false);
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.screen = Screen::OfficeGatherMap;
        st.campaign.buildings[0].info = st.campaign.buildings[0].info_max;
        r.p.title_state = st.to_value().unwrap();
        assert!(r.view().lists["pin_1"][0].enabled);
        r.actions(&["office:select:1", "office:view"]);
        assert_eq!(r.view().variants["map_mode"], "view");
        assert!(!r.view().available_actions.contains("map:confirm"));
        st.campaign.buildings[0].force_open = -1;
        r.p.title_state = st.to_value().unwrap();
        assert!(r.view().lists["pin_1"].is_empty());
    }

    #[test]
    fn slot_preview_hides_details_on_empty_load_and_shows_current_on_save() {
        let mut r = Run::new();
        let mut saved = r.p.clone();
        let mut st = KaitouState::from_value(&saved.title_state).unwrap();
        st.campaign.total_points = 123;
        st.campaign.levels[19] = 4;
        st.campaign.week = 2;
        saved.title_state = st.to_value().unwrap();
        r.profile.save(2, "Example".into(), &saved).unwrap();
        r.actions(&["open:load", "slot:select:2"]);
        let v = r.view();
        assert_eq!(v.values["total_p_str"], "     123");
        assert_eq!(v.values["skill_lv_9"], 4);
        assert_eq!(v.values["week"], " 3");
        assert_eq!(v.values["skill_label_9"], 9);
        assert_eq!(v.variants["campaign_details"], "on");
        r.actions(&["slot:select:3"]);
        let empty = r.view();
        assert_eq!(empty.variants["campaign_details"], "off");
        assert_eq!(empty.values["filled_slot"], false);
        assert!(!empty.values.contains_key("week"));
        r.actions(&["back", "open:save"]);
        assert_eq!(r.view().variants["campaign_details"], "on");
        assert_eq!(r.view().values["total_p_str"], "       0");
        assert_eq!(r.view().values["week"], " 1");
    }

    #[test]
    fn option_indicators_round_and_follow_their_controls() {
        let mut r = Run::new();
        r.profile.settings.volumes = [0, 50, 100, 100];
        r.actions(&["open:option", "open:manual", "modal:cancel"]);
        let v = r.view();
        for (i, n) in [0, 5, 10, 10].into_iter().enumerate() {
            assert_eq!(v.values[&format!("opt_vol_{i}")], n);
        }
        r.actions(&["opt:vol:2:down"]);
        assert_eq!(r.view().values["opt_vol_2"], 9);
        assert_eq!(r.view().values["opt_vol_3"], 10);
        r.actions(&["opt:vol:3:down", "opt:mute:3:on"]);
        assert_eq!(r.view().values["opt_vol_3"], 9);
        assert_eq!(r.profile.settings.muted, [false, false, false, true]);
    }

    #[test]
    fn date_and_panel_bindings() {
        let mut r = Run::new();
        let v = r.view();
        assert_eq!(v.variants["season_panel"], "normal");
        assert_eq!(v.values["month_tens"], "");
        assert_eq!(v.values["month_ones"], 5);
        assert_eq!(v.values["deadline_week"], 3);
        assert_eq!(v.values["total_p_str"], "       0");
        r.data.tables.weeks[0].month = 12;
        r.data.tables.weeks[0].actionable = false;
        r.data.tables.buildings[0].end = 2;
        let v = r.view();
        assert_eq!(v.variants["season_panel"], "break");
        assert_eq!(v.values["month_tens"], "1");
        assert_eq!(v.values["month_ones"], 2);
        assert_eq!(v.values["side_week_0"], 1);
        assert_eq!(v.values["side_month_0"], "12");
        assert_eq!(v.values["side_0"], true);
        assert_eq!(v.values["side_1"], true);
        assert!(!v.available_actions.contains("office:side:0"));
        assert_eq!(r.view().variants["mode"], "break");
        r.actions(&["office:next_week"]);
        assert_eq!(r.view().screen_id, "CalendarTransition");
        assert_eq!(v.values["side_action_0"], 3);
        assert!(prepara().iter().any(|n| matches!(
            n,
            Node::TextBox {
                rect: [643, 144, 326, 360],
                ..
            }
        )));
        assert!(cards().iter().any(|n| matches!(
            n,
            Node::TextBox {
                rect: [948, 224, 296, 228],
                ..
            }
        )));
        assert!(growth().iter().any(|n| matches!(
            n,
            Node::TimelineTrack {
                placement: PlacementRule::ExplicitPos { x: 660., y: 380. },
                ..
            }
        )));
    }

    #[test]
    fn treasure_pages_and_filters() {
        let mut r = Run::new();
        r.actions(&["office:treasures"]);
        for (i, len) in [(0, 50), (1, 50), (2, 1)] {
            let target = format!("treasures:page:{i}");
            r.actions(&[&target]);
            let v = r.view();
            assert_eq!(v.values["owned_str"], "  1");
            assert_eq!(v.values["total_treasures_str"], "101");
            assert_eq!(v.values[&target], true);
            assert_eq!(v.lists["treasure_page"].len(), len);
            assert_eq!(
                v.lists["treasure_page"][0].instance_id,
                format!("icon_{}", i * 50 + 1)
            );
        }
        r.actions(&["back", "office:cards", "deck:page:2"]);
        assert_eq!(r.view().values["deck:page:2"], true);
        r.actions(&["deck:filter:skill", "deck:filter:skill"]);
        assert_eq!(r.view().values["deck:filter:all"], true);
        assert_eq!(r.view().values["deck:page:0"], true);
    }
    #[test]
    fn skill_growth_and_art() {
        let mut r = Run::new();
        let ids = [
            1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 21, 24, 25, 26, 27, 28, 29, 30,
        ];
        r.data.tables.cards = ids
            .iter()
            .enumerate()
            .rev()
            .map(|(i, &id)| CardDef {
                id,
                sprite_idx: 40 - i as i32,
                fixed_power: id,
                ..Default::default()
            })
            .collect();
        for stat in &mut r.data.tables.stats[10..18] {
            stat.powers[0].clear();
            stat.powers[1] = vec![0];
        }
        r.actions(&["office:growth"]);
        for (i, &id) in ids.iter().enumerate().skip(10) {
            r.actions(&[&format!("growth:up:{i}")]);
            let c = KaitouState::from_value(&r.p.title_state).unwrap().campaign;
            assert_eq!(
                c.deck
                    .iter()
                    .filter(|x| x.card_id > 10)
                    .map(|x| x.card_id)
                    .collect::<Vec<_>>(),
                ids[10..=i]
            );
            assert_eq!(c.deck.last().unwrap().power, id);
            assert_eq!(
                r.view().tracks["growth_preview"].entry,
                format!("crd_a{:02}.agf", 40 - i)
            );
        }
        r.actions(&["growth:close", "office:cards"]);
        let v = r.view();
        for (i, id) in ids.into_iter().enumerate() {
            let row = v.lists["deck_cards"]
                .iter()
                .find(|x| x.instance_id == format!("c_{i}_0"))
                .unwrap();
            let raid = crate::flow_raid::card(&r.data, "crd_a", id);
            assert_eq!(raid.entry, format!("crd_a{:02}.agf", 40 - i));
            assert_eq!(
                row.thumbnail.as_ref().unwrap().entry,
                format!("ccb_c{:02}.agf", 40 - i)
            );
        }
    }

    #[test]
    fn raid_records_and_sorting() {
        let mut r = Run::new();
        r.actions(&["office:raid"]);
        r.send("raid:launch", Some("bld_1"));
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        r.data.tables.cards = [(1, 2, -1, 2), (2, 1, 1, 1), (3, 2, -1, 1)]
            .map(|(id, owner, skill_flag, attr)| CardDef {
                id,
                owner,
                skill_flag,
                attr,
                ..Default::default()
            })
            .into();
        let raid = st.campaign.raid.as_mut().unwrap();
        raid.hand = [(1, "b"), (3, "d"), (2, "c"), (1, "a")]
            .map(|(card_id, id)| super::super::campaign::DeckCard {
                card_id,
                instance_id: id.into(),
                enabled: true,
                power: 1,
            })
            .into();
        r.p.title_state = st.to_value().unwrap();
        for (open, screen, close) in [
            ("office:treasures", "TreasureList", "treasures:close"),
            ("office:combos", "ComboList", "combos:close"),
        ] {
            r.actions(&[open]);
            assert_eq!(r.view().screen_id, screen);
            r.actions(&[close]);
            assert_eq!(r.view().screen_id, "InfiltrationWnd");
            assert_eq!(
                r.p.title_state["campaign"]["raid"],
                st.to_value().unwrap()["campaign"]["raid"]
            );
        }
        for (action, expected) in [
            ("raid:sort", ["c", "a", "b", "d"]),
            ("raid:sort_type", ["d", "a", "b", "c"]),
        ] {
            r.actions(&[action]);
            let c = KaitouState::from_value(&r.p.title_state).unwrap().campaign;
            assert_eq!(c.route_view_visible, st.campaign.route_view_visible);
            let hand = c.raid.unwrap().hand;
            assert_eq!(
                hand.iter()
                    .map(|d| d.instance_id.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
    #[test]
    fn deck_page_stays_highlighted_over_a_single_dim_layer() {
        let mut r = Run::new();
        r.actions(&["office:cards"]);
        let bp = blueprints::screen_with_data("CardCtrl", &r.data).unwrap();
        let dims: Vec<_> = bp
            .nodes
            .iter()
            .filter_map(|n| match n {
                Node::ModalDim { color_rgba, .. } => Some(color_rgba[3]),
                _ => None,
            })
            .collect();
        assert_eq!(dims, [136. / 255.]);
        assert_eq!(r.view().values["deck:page:0"], true);
        assert!(bp.nodes.iter().any(|n| matches!(n, Node::SpriteButton {
            crop: CropMode::ButtonStates {active: Some(active), ..}, ..
        } if active.value_key == "deck:page:0" && active.cells.idle == 3)));
    }

    #[test]
    fn dynamic_cells_and_tab_selection() {
        let mut r = Run::new();
        assert_eq!(r.view().values["skill_label_9"], 9);
        assert_eq!(r.view().values["pin_name_2"], 1);
        r.actions(&["office:cards", "deck:filter:actor_2"]);
        assert_eq!(r.view().values["deck:filter:actor_2"], true);
        assert_eq!(r.view().values["deck:filter:all"], false);
        r.actions(&["cards:cancel", "office:treasures", "treasures:tab:2"]);
        assert_eq!(r.view().values["treasures:tab:2"], true);
        r.actions(&["treasures:close", "office:combos", "combo:tab:trea"]);
        assert_eq!(r.view().values["combo:tab:trea"], true);
        r.actions(&["combos:close", "office:ranking"]);
        assert_eq!(r.view().values["rank_name_idx_0"], 1);
        assert_eq!(r.view().values["rank_name_idx_1"], 0);
        assert_eq!(r.view().lists["ranking_rows"].len(), 41);
        assert_eq!(r.view().values["score_0"], "      49");
    }

    #[test]
    fn office_actions_and_popups() {
        let mut r = Run::new();
        for a in [
            "office:option",
            "office:save",
            "office:load",
            "open:backlog",
            "office:status",
            "office:cardctrl",
            "office:gather",
            "office:raid",
        ] {
            r.actions(&[a, "back"]);
            assert_eq!(r.view().screen_id, "OfficeWnd");
        }
        r.actions(&[
            "office:title",
            "modal:cancel",
            "office:sidebar",
            "office:sort",
            "office:select:1",
            "office:view",
            "back",
            "office:tab_raid",
            "office:select:1",
            "office:view",
            "map:up",
        ]);
        assert_eq!(r.view().variants["floor"], "1_2");
        r.actions(&["map:down", "map:toggle", "map:mode_gather"]);
        assert_eq!(r.view().variants["map_mode"], "gather");
        r.actions(&["map:toggle", "map:mode_raid"]);
        assert_eq!(r.view().variants["map_mode"], "raid");
        r.actions(&["map:toggle", "map:next"]);
        assert_eq!(r.view().variants["floor"], "2_1");
        r.actions(&[
            "map:prev",
            "map:toggle",
            "back",
            "back",
            "office:prepara",
            "prepara:pick:1",
            "modal:cancel",
            "prepara:select:2",
            "prepara:exec",
            "modal:cancel",
            "prepara:close",
            "office:growth",
            "growth:up:21",
        ]);
        assert_eq!(r.view().values["remaining"], 9);
        r.actions(&[
            "growth:reset",
            "growth:close",
            "office:cards",
            "list:next",
            "list:prev",
        ]);
        r.send("deck:toggle", Some("page_c_0_0"));
        r.actions(&["cards:inspect"]);
        assert_eq!(r.view().variants["card_popup"], "on");
        r.actions(&["detail:close", "cards:cancel", "office:cards"]);
        assert!(r.view().lists["deck_cards"][0].enabled);
        for f in FILTERS {
            r.actions(&[&format!("deck:filter:{f}")]);
        }
        r.actions(&[
            "deck:filter:all",
            "deck:reset",
            "deck:select_all",
            "cards:apply",
            "office:ranking",
        ]);
        assert_eq!(r.view().values["position_1"], " 1");
        r.actions(&[
            "list:next",
            "list:prev",
            "ranking:close",
            "office:treasures",
            "list:next",
            "list:prev",
            "treasures:tab:2",
            "treasures:tab:1",
        ]);
        r.send("treasures:inspect", Some("icon_1"));
        assert_eq!(r.view().values["treasure_points"], 17);
        r.actions(&[
            "detail:close",
            "treasures:tab:0",
            "treasures:close",
            "office:combos",
            "list:next",
            "list:prev",
        ]);
        for tab in super::super::bp_records::TABS {
            r.actions(&[&format!("combo:tab:{tab}"), "combo:inspect:0"]);
            assert_eq!(r.view().variants["combo_popup"], tab);
            r.actions(&["detail:close"]);
        }
        r.actions(&["combos:close"]);
        assert_eq!(r.view().screen_id, "OfficeWnd");
    }

    #[test]
    fn launch_selected_target_and_preserve_legacy_actions() {
        let mut r = Run::new();
        r.p.vm.vars.set((4, 38), 0);
        r.actions(&["office:prepara", "office:cardctrl"]);
        r.send("deck:toggle", Some("c_0_0"));
        r.actions(&[
            "deck:confirm",
            "prepara:close",
            "office:tab_raid",
            "office:select:2",
            "office:view",
            "map:confirm",
        ]);
        let st = KaitouState::from_value(&r.p.title_state).unwrap();
        assert_eq!(st.screen, Screen::InfiltrationWnd);
        assert_eq!(st.campaign.raid.unwrap().build_id, 2);
        let mut r = Run::new();
        r.actions(&["office:gather"]);
        r.send("gather:pick", Some("bld_1"));
        r.actions(&["advance", "office:raid"]);
        r.send("raid:launch", Some("bld_1"));
        assert_eq!(r.view().screen_id, "InfiltrationWnd");
    }

    #[test]
    fn calendar_from_effect_and_week_actions() {
        let mut r = Run::new();
        // This fixture enters the office directly, after calendar initialization.
        r.p.vm.vars.set((2, 37), 2);
        let mut st = KaitouState::from_value(&r.p.title_state).unwrap();
        st.reset_nav(Screen::MessageWnd);
        st.script_owner = crate::state::ScriptOwner::CampaignWeek;
        r.p.title_state = st.to_value().unwrap();
        r.p.vm.start("bo0100.box");
        r.actions(&["advance"]);
        assert_eq!(r.view().screen_id, "CalendarTransition");
        r.actions(&[
            "advance",
            "office:tab_gather",
            "office:select:1",
            "office:view",
            "map:confirm",
        ]);
        assert_eq!(r.view().screen_id, "CalendarTransition");
        let v = r.view();
        assert_eq!(v.values["cal_banner_1_vis"], false);
        assert_eq!(v.values["cal_banner_2_vis"], false);
        r.data.tables.weeks[1].banner_idx = Some(1);
        let v = r.view();
        assert_eq!(v.values["cal_banner_1_vis"], true);
        assert_eq!(v.values["cal_banner_1_idx"], 1);
        assert_eq!(v.values["cal_banner_2_vis"], false);
        r.data.tables.weeks[1].banner_idx = Some(6);
        r.data.tables.weeks[1].actionable = false;
        let v = r.view();
        assert_eq!(v.values["cal_banner_1_vis"], true);
        assert_eq!(v.values["cal_banner_1_idx"], 6);
        assert_eq!(v.values["cal_banner_2_vis"], true);
        assert_eq!(v.values["cal_banner_2_idx"], 0);
        r.data.tables.weeks[1].actionable = true;
        r.actions(&[
            "calendar:confirm",
            "office:prepara",
            "prepara:select:1",
            "prepara:exec",
            "modal:confirm",
            "advance",
        ]);
        assert_eq!(r.view().screen_id, "OfficeWnd");
        let c = KaitouState::from_value(&r.p.title_state).unwrap().campaign;
        assert_eq!((c.week, c.prepara_stock[1], c.buildings[0].info), (2, 1, 1));
    }
}
