use aoi_core::{adapter::Result, blueprint::*, ui::controls::SpriteBtn};

pub fn media(archive: &str, entry: &str) -> MediaId {
    MediaId {
        archive: archive.into(),
        entry: entry.into(),
    }
}

pub fn blueprint(id: &str) -> Result<ScreenBlueprint> {
    let mut roles = ScreenRoles::default();
    let mut nodes = vec![];
    match id {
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
            nodes.push(NodeKind::Sprite {
                id: "background".into(),
                media_id: media("chipb", "tit_a00.agf"),
                placement: PlacementRule::AgfOrigin,
                crop: CropMode::Full,
                z: 0,
                visible_when: None,
                use_item_media: false,
            });
            for (action, file) in [
                ("prologue", "tit_a10.agf"),
                ("start", "tit_a11.agf"),
                ("quit", "tit_a15.agf"),
            ] {
                nodes.push(
                    SpriteBtn::new(action, media("chipb", file), format!("title:{action}"))
                        .crop(CropMode::VerticalStates(2))
                        .node(1),
                );
            }
        }
        "Prologue" | "Start" => {
            nodes.push(NodeKind::TimelineTrack {
                id: "background".into(),
                track_key: "background".into(),
                placement: PlacementRule::AgfOrigin,
                z: 0,
            });
            nodes.push(NodeKind::TextBox {
                id: "message".into(),
                rect: [60, 490, 1160, 200],
                padding: 16,
                font_size: 28,
                text_key: "message".into(),
                scrollable: false,
                z: 1,
            });
            roles.dialogue_box = Some("message".into());
            roles.dialogue_value_key = Some("message".into());
            roles.streamer_text_keys.push("message".into());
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
