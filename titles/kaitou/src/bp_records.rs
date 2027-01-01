use super::bp_office::media;
use super::bp_office::{
    A, B, BUILD, button, cell, detail, digits, digits_at, item_button, items, sheet, show, sprite,
    text, variant,
};
use aoi_core::blueprint::NodeKind as Node;
use aoi_core::ui::{controls::TabStrip, scene::UiComponent};

pub(super) const RANKS: usize = 16;
pub(super) const TREASURES: usize = 50;
pub(super) const COMBOS: usize = 30;
pub(super) const TABS: [&str; 3] = ["trea", "card", "res"];

pub(super) fn screen(id: &str) -> Option<Vec<Node>> {
    Some(match id {
        "RankingWnd" => ranking(),
        "TreasureList" => treasures(),
        "ComboList" => combos(),
        "CalendarTransition" => vec![
            sheet(A, "cal_a01", 0, 295, "advance", (1, 1)),
            sheet(A, "cal_a02", 525, 195, "advance", (1, 1)),
            cell(
                A,
                "cal_a03",
                (308, 350),
                (1, 20),
                "cal_banner_1_idx",
                6,
                Some("cal_banner_1_vis".into()),
            ),
            cell(
                A,
                "cal_a03",
                (308, 450),
                (1, 20),
                "cal_banner_2_idx",
                6,
                Some("cal_banner_2_vis".into()),
            ),
            digits(A, "cal_a04", (75, 92), 375, 195, "month_tens"),
            digits(A, "cal_a04", (75, 92), 450, 195, "month_ones"),
            digits(A, "cal_a04", (75, 92), 765, 195, "week"),
        ],
        _ => return None,
    })
}

const RANK_YS: [i32; RANKS] = [
    150, 196, 219, 242, 265, 288, 311, 334, 357, 380, 422, 454, 486, 518, 550, 587,
];
fn ranking() -> Vec<Node> {
    let mut n = vec![
        sprite(A, "rnk_a00", 461, 37, 1),
        digits(A, "rnk_a_2023", (20, 23), 739, 87, "season_num_str"),
        button(A, "rnk_a02", 737, 644, "ranking:close"),
        show(
            "pages",
            vec![
                button(B, "cml_b02", 480, 644, "list:prev"),
                button(B, "cml_b03", 530, 644, "list:next"),
            ],
        ),
        text("unpublished", [490, 118, 360, 36]),
    ];
    for (i, y) in RANK_YS.into_iter().enumerate() {
        let mut row = vec![];
        if (10..=14).contains(&i) {
            row.push(sprite(A, "rnk_a01", 478, y, 3));
        }
        if i < 15 {
            row.push(digits_at(
                A,
                "rnk_a_2023",
                (20, 23),
                484,
                y,
                &format!("position_{i}"),
                5,
            ));
        }
        row.push(cell(
            A,
            "rnk_a10",
            (548, y),
            (1, 41),
            &format!("rank_name_idx_{i}"),
            5,
            None,
        ));
        row.push(digits_at(
            A,
            "rnk_a_1822",
            (18, 22),
            714,
            y + 1,
            &format!("score_{i}"),
            5,
        ));
        n.push(show(&format!("rank_{i}"), row));
    }
    n
}

fn count(x: i32, y: i32, key: &str) -> Node {
    digits(B, "pnm_a00", (22, 23), x, y, key)
}

fn treasures() -> Vec<Node> {
    let mut n = vec![
        sprite(B, "trl_a00", 40, 30, 1),
        sprite(B, "trl_a01", 40, 644, 2),
        count(95, 656, "owned_str"),
        count(176, 656, "total_treasures_str"),
        button(B, "trl_b00", 1104, 644, "treasures:close"),
        show(
            "pages",
            vec![
                button(B, "cml_b02", 780, 654, "list:prev"),
                button(B, "cml_b03", 834, 654, "list:next"),
            ],
        ),
        items(
            "treasure_page",
            40,
            30,
            10,
            120,
            120,
            vec![sprite(BUILD, "tre_waku", 0, 0, 0), {
                let mut icon = item_button(BUILD, "tre_a001", "treasures:inspect");
                if let Node::SpriteButton { placement, .. } = &mut icon {
                    *placement = aoi_core::blueprint::PlacementRule::ExplicitPos { x: 5., y: 5. };
                }
                icon
            }],
        ),
        detail(
            "treasure_popup",
            media(B, "ptr_a00"),
            455,
            30,
            vec![
                sprite(B, "ptr_a01", 455, 494, 7),
                sprite(B, "ptr_a02", 420, 544, 7),
                variant(
                    "category",
                    (0..4).map(|i| {
                        (
                            i.to_string(),
                            vec![sprite(B, &format!("ptr_b{i:02}"), 480, 412, 1)],
                        )
                    }),
                    7,
                ),
                count(635, 447, "treasure_points"),
                text("treasure_text", [475, 88, 330, 280]),
            ],
        ),
    ];
    n.extend(
        TabStrip {
            id_prefix: "treasure_page_tab".into(),
            items: (0..3)
                .map(|i| {
                    (
                        media(B, &format!("trl_a0{}", i + 2)),
                        330 + i * 110,
                        640,
                        format!("treasures:page:{i}"),
                    )
                })
                .collect(),
        }
        .build(6),
    );
    n
}

fn combos() -> Vec<Node> {
    let mut n = vec![
        sprite(B, "cml_a00", 32, 70, 1),
        button(B, "cml_b02", 50, 96, "list:prev"),
        sprite(B, "cml_b00", 50, 129, 2),
        sprite(B, "cml_b01", 50, 129, 3),
        button(B, "cml_b03", 50, 642, "list:next"),
        button(B, "cml_c00", 1104, 644, "combos:close"),
    ];
    n.extend(
        TabStrip {
            id_prefix: "combo_tab".into(),
            items: TABS
                .iter()
                .enumerate()
                .map(|(i, tab)| {
                    (
                        media(B, &format!("cml_a0{}", i + 1)),
                        116 + i as i32 * 225,
                        24,
                        format!("combo:tab:{tab}"),
                    )
                })
                .collect(),
        }
        .build(6),
    );
    for i in 0..COMBOS {
        let (x, y) = (103 + (i % 2) as i32 * 338, 100 + (i / 2) as i32 * 39);
        n.push(variant(
            &format!("combo_{i}"),
            (0..4).map(|kind| {
                let mut row = vec![button(
                    B,
                    &format!("cml_d{kind:02}"),
                    x,
                    y,
                    &format!("combo:inspect:{i}"),
                )];
                if kind != 3 {
                    row.extend([
                        sprite(
                            B,
                            if kind == 0 { "cml_e00" } else { "cml_e01" },
                            x + 5,
                            y + 10,
                            7,
                        ),
                        text(&format!("name_{i}"), [x + 38, y + 6, 210, 24]),
                        digits(B, "act_c02", (17, 18), x + 252, y + 8, &format!("hits_{i}")),
                    ]);
                }
                (kind.to_string(), row)
            }),
            2,
        ));
    }
    n.push(variant(
        "combo_popup",
        TABS.into_iter()
            .zip(["pcc_a00", "pcr_a00", "pct_a00"])
            .map(|(tab, name)| {
                let mut detail = vec![
                    sheet(B, name, 812, 110, "detail:close", (1, 1)),
                    sprite(B, "pcm_a01", 847, 394, 8),
                    count(960, 403, "bonus"),
                    text("combo_text", [830, 136, 396, 136]),
                ];
                if tab == "trea" {
                    detail.push(sprite(B, "pct_a01", 812, 276, 7));
                }
                (tab.into(), detail)
            }),
        12,
    ));
    n
}
