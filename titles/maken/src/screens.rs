use aoi_core::{adapter::Result, blueprint::*, ui::controls::SpriteBtn};

pub fn media(archive: &str, entry: &str) -> MediaId {
    MediaId {
        archive: archive.into(),
        entry: entry.into(),
    }
}

use aoi_core::ui::stage::{MessageBox, StageLayer};

fn art(file: &str) -> MediaId {
    media("chipb", &format!("{file}.agf"))
}
fn button(file: &str, target: &str, rows: u8) -> NodeKind {
    SpriteBtn::new(file, art(file), target)
        .crop(CropMode::VerticalStates(rows))
        .node(12)
}
fn toggle(file: &str, target: &str) -> NodeKind {
    let cells = |idle, hover| ButtonCells {
        idle,
        hover,
        pressed: 2,
        disabled: idle,
    };
    SpriteBtn::new(file, art(file), target)
        .crop(CropMode::ButtonStates {
            cols: 1,
            rows: 3,
            cells: cells(0, 1),
            active: Some(ActiveCells {
                value_key: target.into(),
                cells: cells(2, 2),
            }),
        })
        .node(12)
}
fn switch(file: &str, target: &str, key: &str) -> NodeKind {
    let cells = |idle| ButtonCells {
        idle,
        hover: idle + 2,
        pressed: idle + 2,
        disabled: idle,
    };
    SpriteBtn::new(file, art(file), target)
        .crop(CropMode::ButtonStates {
            cols: 2,
            rows: 2,
            cells: cells(0),
            active: Some(ActiveCells {
                value_key: key.into(),
                cells: cells(1),
            }),
        })
        .node(12)
}
fn sprite(file: &str) -> NodeKind {
    NodeKind::Sprite {
        id: file.into(),
        media_id: art(file),
        placement: PlacementRule::AgfOrigin,
        crop: CropMode::Full,
        z: 0,
        visible_when: None,
        use_item_media: false,
    }
}
fn text(id: &str, rect: Rect) -> NodeKind {
    NodeKind::TextBox {
        id: id.into(),
        rect,
        padding: 0,
        font_size: 20,
        text_key: id.into(),
        scrollable: false,
        z: 15,
    }
}
fn list(target: &str) -> NodeKind {
    NodeKind::ScrollList {
        id: "items".into(),
        list_key: "items".into(),
        rect: [0, 30, 1166, 660],
        row_height: 60,
        item_template: vec![
            SpriteBtn::new("row", art("msg_c01"), target)
                .pos(0, 0)
                .alpha_mask(false)
                .crop(CropMode::VerticalStates(2))
                .hit_only()
                .node(1),
        ],
        z: 1,
    }
}
pub const OFFICE: [&str; 9] = [
    "Training",
    "Smith",
    "Items",
    "Rest",
    "Map",
    "Party",
    "Learn",
    "Equipment",
    "Skills",
];
pub const EXTRA: [&str; 4] = ["ExtraCG", "ExtraEvnt", "ExtraSound", "ExtraUnit"];
pub const TABS: [&str; 4] = ["OptionWnd", "OptionText", "OptionSound", "OptionKey"];

pub fn blueprint(id: &str, catalog: &super::media::Catalog) -> Result<ScreenBlueprint> {
    let mut roles = ScreenRoles::default();
    let mut nodes = vec![];
    match id {
        "Office" | "Dungeon" => {
            nodes.push(NodeKind::TimelineTrack {
                id: "backdrop".into(),
                track_key: "backdrop".into(),
                placement: PlacementRule::AgfOrigin,
                z: -1,
            });
            nodes.push(sprite("ofc_a00"));
            nodes.push(text("calendar", [0, 0, 1090, 80]));
            if id == "Office" {
                for (j, target) in OFFICE.iter().enumerate() {
                    let file = if j < 5 {
                        format!("ofc_c0{j}")
                    } else {
                        format!("ofc_d0{}", j - 5)
                    };
                    nodes.push(button(&file, target, 3));
                }
                nodes.push(button("ofc_e03", "open:log", 2));
            } else {
                nodes.push(text("board_status", [16, 568, 900, 36]));
                nodes.push(text("board_log", [16, 608, 900, 36]));
                for (action, x) in [
                    ("return", 16),
                    ("confirm", 16),
                    ("cancel", 220),
                    ("attack", 220),
                    ("skill", 424),
                    ("item", 628),
                    ("wait", 832),
                    ("next", 1036),
                ] {
                    let id = format!("board_{action}");
                    let target = format!("board:{action}");
                    nodes.push(
                        SpriteBtn::new(&id, art("btl_b00"), &target)
                            .pos(x, 655)
                            .alpha_mask(false)
                            .visible_when(&target)
                            .crop(CropMode::VerticalStates(2))
                            .hit_only()
                            .node(14),
                    );
                    nodes.push(text(&format!("{id}_label"), [x + 6, 658, 174, 36]));
                }
            }
            for (j, target) in ["open:save", "open:load", "open:option"].iter().enumerate() {
                nodes.push(button(&format!("ofc_e0{j}"), target, 2));
            }
        }
        "Map" => {
            nodes.push(sprite("adv_a00"));
            for n in 1..=12 {
                let file = format!("adv_c{n:02}");
                let target = format!("enter:{n}");
                let Some(source) = catalog.sprite(&file) else {
                    continue;
                };
                nodes.push(
                    SpriteBtn::new(&file, source, &target)
                        .visible_when(&target)
                        .crop(CropMode::VerticalStates(3))
                        .node(1),
                );
            }
            nodes.push(button("adv_b00", "back", 2));
        }
        n if OFFICE.contains(&n) || matches!(n, "Quests" | "Carryover") => {
            nodes.extend([sprite("log_a00"), list("manage")]);
            if n != "Carryover" {
                nodes.push(button("log_a01", "back", 2));
            }
        }
        "Logo" => nodes.push(
            SpriteBtn::new("logo", media("logo", "logoani.agf"), "logo:skip")
                .pos(430, 240)
                .alpha_mask(false)
                .crop(CropMode::Cell {
                    cols: 4,
                    rows: 6,
                    index_key: "logo_frame".into(),
                })
                .node(1),
        ),
        "Title" => {
            nodes.push(sprite("tit_a00"));
            for (i, action) in [
                "prologue", "start", "load", "option", "extra", "quit", "manual",
            ]
            .iter()
            .enumerate()
            {
                let file = format!("tit_a1{i}");
                let mut b = SpriteBtn::new(&file, art(&file), format!("title:{action}"))
                    .crop(CropMode::VerticalStates(2));
                if i == 4 {
                    b = b.visible_when("extra");
                }
                nodes.push(b.node(1));
            }
        }
        "Prologue" | "Start" | "Replay" => {
            let layer = StageLayer {
                frame_id: "frame",
                dialogue_key: "message",
                choice_list: "choices",
                portrait_count: 10,
                face: true,
                message: MessageBox {
                    frame: art("msg_a00"),
                    namebar: art("msg_a01"),
                    speaker: [0, 490, 676, 46],
                    dialogue: [0, 536, 1185, 184],
                    indicator: art("msg_a03"),
                    font_size: 28,
                },
                choice_media: art("msg_c01"),
                choice_layout: RepeatedLayout::Grid {
                    origin_x: 340,
                    origin_y: 70,
                    cols: 1,
                    cell_w: 552,
                    cell_h: 60,
                },
                choice_label: [0, 0, 552, 60],
            };
            roles = layer.roles();
            roles.streamer_text_keys = vec!["message".into(), "speaker".into()];
            nodes = layer.build_with_advance(
                0,
                None,
                PlacementRule::AgfOrigin,
                CropMode::Cell {
                    cols: 13,
                    rows: 1,
                    index_key: "indicator".into(),
                },
            );
            for (i, action) in [
                "ui:skip",
                "open:log",
                "voice:repeat",
                "open:option",
                "ui:auto",
            ]
            .iter()
            .enumerate()
            {
                let file = format!("msg_b0{}", i + 2);
                let mut btn =
                    SpriteBtn::new(&file, art(&file), *action).visible_when("show_message_box");
                btn = if matches!(i, 0 | 4) {
                    btn.crop(CropMode::Grid { cols: 2, rows: 2 })
                } else {
                    btn.crop(CropMode::VerticalStates(2))
                };
                nodes.push(btn.node(10));
            }
        }
        "BackLogWnd" => {
            nodes.extend([
                sprite("log_a00"),
                sprite("log_b00"),
                list("history:voice"),
                button("log_a01", "back", 2),
                button("log_c00", "ui:skip", 2),
                button("log_c01", "ui:auto", 2),
            ]);
        }
        "Save" | "Load" => {
            let save = id == "Save";
            nodes.push(sprite(if save { "sav_a01" } else { "sav_a00" }));
            nodes.push(button("sav_a05", "back", 2));
            nodes.push(button(
                if save { "sav_a02" } else { "sav_a03" },
                if save { "open:load" } else { "open:save" },
                2,
            ));
            if !save {
                nodes.push(button("sav_a07", "page:10", 3));
            }
            for i in 0..10 {
                nodes.push(button(
                    &format!("sav_{}0{i}", if save { "d" } else { "b" }),
                    &format!("page:{i}"),
                    3,
                ));
                nodes.push(button(
                    &format!("sav_{}0{i}", if save { "e" } else { "c" }),
                    &format!("slot:{i}"),
                    3,
                ));
                nodes.push(text(
                    &format!("note{i}"),
                    [645 * (i / 5), 447 + 55 * (i % 5), 635, 50],
                ));
            }
        }
        "Manual" => {
            nodes.extend([sprite("hlp_a00"), button("hlp_a01", "back", 2)]);
            for i in 0..12 {
                nodes.push(button(&format!("hlp_b{i:02}"), &format!("manual:{i}"), 3));
            }
            nodes.push(NodeKind::TimelineTrack {
                id: "page".into(),
                track_key: "page".into(),
                placement: PlacementRule::AgfOrigin,
                z: 1,
            });
        }
        "ExtraMain" => {
            nodes.push(sprite("exm_a00"));
            for (i, target) in EXTRA.iter().enumerate() {
                nodes.push(button(&format!("exm_b0{i}"), target, 2));
            }
            nodes.push(button("log_a01", "back", 2));
        }
        "Gallery" => {
            nodes.push(NodeKind::TimelineTrack {
                id: "picture".into(),
                track_key: "picture".into(),
                placement: PlacementRule::AgfOrigin,
                z: 0,
            });
            nodes.push(button("log_a01", "back", 2));
        }
        name if EXTRA.contains(&name) => {
            let (background, close) = match name {
                "ExtraCG" => ("exc_a00", "exc_a02"),
                "ExtraEvnt" => ("ext_a00", "ext_a03"),
                "ExtraSound" => ("exs_a00", "exs_a05"),
                _ => ("exu_a00", "log_a01"),
            };
            nodes.extend([
                sprite(background),
                list("extra:select"),
                button(close, "back", 2),
            ]);
        }
        name if TABS.contains(&name) => {
            let tab = TABS.iter().position(|s| *s == name).unwrap();
            nodes.push(sprite("op_000"));
            nodes.push(sprite(["op_a", "op_b", "op_c", "op_d"][tab]));
            for (i, target) in TABS.iter().enumerate() {
                let file = format!("op_01{i}");
                nodes.push(switch(&file, target, target));
            }
            for (i, target) in [
                "open:save",
                "return:title",
                "title:quit",
                "back",
                "title:manual",
                "settings:reset",
            ]
            .iter()
            .enumerate()
            {
                if i != 0 {
                    nodes.push(button(&format!("op_00{}", i + 1), target, 2));
                }
            }
            match tab {
                0 => {
                    for i in 0..2 {
                        nodes.push(toggle(&format!("op_a00{i}"), &format!("fullscreen:{i}")));
                        nodes.push(toggle(&format!("op_a07{i}"), &format!("autosave:{i}")));
                    }
                    nodes.extend([
                        button("sav_a03", "open:save", 2),
                        button("sav_a02", "open:load", 2),
                    ]);
                    if let Some(NodeKind::SpriteButton { placement, .. }) = nodes.last_mut() {
                        *placement = PlacementRule::ExplicitPos { x: 20., y: 630. };
                    }
                }
                1 => {
                    for (group, key, count) in [
                        (0, "alpha", 5),
                        (4, "speed", 5),
                        (5, "auto", 5),
                        (7, "skip", 2),
                    ] {
                        for i in 0..count {
                            nodes.push(toggle(&format!("op_b0{group}{i}"), &format!("{key}:{i}")));
                        }
                    }
                }
                2 => {
                    for i in 0..4 {
                        for (n, key) in [(0, "down"), (2, "up"), (3, "unmute"), (4, "mute")] {
                            let file = format!("op_c0{}{n}", i + 1);
                            let target = format!("{key}:{i}");
                            nodes.push(if n < 3 {
                                button(&file, &target, 2)
                            } else {
                                toggle(&file, &target)
                            });
                        }
                        nodes.push(text(&format!("volume{i}"), [458, 173 + i * 75, 62, 58]));
                    }
                }
                _ => {
                    for i in 0..10 {
                        nodes.push(button(&format!("op_d00{i}"), &format!("bind:{i}"), 2));
                        nodes.push(text(&format!("key{i}"), [640, 138 + i * 45, 295, 43]));
                    }
                }
            }
        }
        _ => return Err("unknown screen".into()),
    }
    Ok(ScreenBlueprint {
        roles,
        screen_id: id.into(),
        canvas: (1280, 720),
        nodes,
    })
}
