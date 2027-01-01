use aoi_core::adapter::{serde, serde_json};
use aoi_core::{
    adapter::{Result, TitleAdapter},
    blueprint::*,
    profile::{Profile, Progress},
    session::*,
    spact_rt::{Tick, Timeline},
    streamer::StreamerPolicy,
    text::Translations,
    vm::runtime::{Boundary, Program, Vm, VmHost},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Default)]
pub struct SyntheticTitle(Program);

#[derive(Serialize, Deserialize)]
#[serde(crate = "serde", deny_unknown_fields)]
struct State {
    reverse: bool,
    page: bool,
    modal: bool,
    note: String,
    volume: u8,
    selected: String,
    commits: u32,
    ticks: u32,
}
fn state(v: &Value) -> Result<State> {
    if v.is_null() {
        return Ok(State {
            reverse: false,
            page: false,
            modal: false,
            note: String::new(),
            volume: 50,
            selected: String::new(),
            commits: 0,
            ticks: 0,
        });
    }
    let s: State = serde_json::from_value(v.clone())?;
    if s.volume > 100
        || s.note.chars().count() > 64
        || !matches!(s.selected.as_str(), "" | "inst_a" | "inst_b")
    {
        return Err("invalid fixture state".into());
    }
    Ok(s)
}
fn media(name: &str) -> MediaId {
    MediaId {
        archive: "art".into(),
        entry: format!("{name}.agf"),
    }
}
fn pos(x: f32, y: f32) -> PlacementRule {
    PlacementRule::ExplicitPos { x, y }
}
fn button(id: &str, asset: &str, target: &str, x: f32, y: f32) -> NodeKind {
    NodeKind::SpriteButton {
        id: id.into(),
        media_id: media(asset),
        placement: pos(x, y),
        crop: CropMode::VerticalStates(3),
        visible_when: None,
        hover_target: None,
        action_target: target.into(),
        z: 1,
        hit_only: false,
        alpha_mask: true,
        use_item_media: false,
    }
}
impl VmHost for SyntheticTitle {}
impl TitleAdapter for SyntheticTitle {
    fn program(&self) -> &Program {
        &self.0
    }
    fn begin(&self, _: &mut Vm, _: &str) -> Result<()> {
        Err("no script".into())
    }
    fn voice(&self, cue: &str) -> Option<String> {
        Some(cue.into())
    }
    fn classify(&self, p: &mut StreamerPolicy) {
        for name in ["card1", "card2", "card4", "thumb_a", "thumb_b"] {
            p.sensitive.insert(format!("art/{name}.agf"));
        }
        p.sensitive.insert("se/tone.wav".into());
    }
    fn validate_state(&self, v: &Value) -> Result<()> {
        state(v).map(drop)
    }
    fn project(
        &self,
        p: &Progress,
        _: &Profile,
        _: &StreamerPolicy,
        _: &Translations,
    ) -> TitleProjection {
        let Ok(s) = state(&p.title_state) else {
            return TitleProjection::default();
        };
        let mut hand: Vec<_> = ["inst_a", "inst_b"]
            .into_iter()
            .map(|id| ListItem::new(id, "card_alpha", id))
            .collect();
        if s.reverse {
            hand.reverse()
        }
        let rows = (0..12)
            .map(|i| ListItem {
                instance_id: format!("row_{i}"),
                template_id: "slot".into(),
                thumbnail: Some(media(if s.page { "thumb_b" } else { "thumb_a" })),
                label: format!("Record   {:02}", i + if s.page { 13 } else { 1 }),
                enabled: true,
                selected: false,
            })
            .collect();
        let actions = if s.modal {
            vec!["save", "cancel"]
        } else {
            vec![
                "select",
                "flip",
                "nav:right",
                "reorder",
                "open",
                "volume",
                "play",
                "tick",
            ]
        };
        let script = aoi_assets::spact::script(
            b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\nSP 0 pulse\nWAIT 1\nSP 0 glow",
        )
        .expect("fixture");
        let mut timeline = Timeline::new(&script, 0).expect("fixture");
        let frame = timeline
            .step(Tick(s.ticks))
            .expect("fixture")
            .last()
            .and_then(|line| line.split_whitespace().last())
            .unwrap_or("idle");
        TitleProjection {
            screen_id: "studio".into(),
            modal: s.modal.then(|| "editor".into()),
            lists: [("hand".into(), hand), ("rows".into(), rows)].into(),
            values: [
                ("note".into(), json!(s.note)),
                ("selected_item".into(), json!(s.selected)),
                ("volume".into(), json!(s.volume)),
                ("commits".into(), json!(s.commits)),
                (
                    "headline".into(),
                    json!("[s32]星图档案[r]    /    ORBITAL ARCHIVE"),
                ),
            ]
            .into(),
            variants: [(
                "dialog".into(),
                if s.modal { "open" } else { "closed" }.into(),
            )]
            .into(),
            available_actions: actions.into_iter().map(String::from).collect(),
            feedback: s.selected,
            tracks: [("beacon".into(), media(frame))].into(),
        }
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        _: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        let mut s = state(&p.title_state)?;
        let mut audio = vec![];
        match a.target.as_str() {
            "select" => s.selected = a.item_id.clone().ok_or("missing item")?,
            "flip" => s.page = !s.page,
            "nav:right" | "reorder" => s.reverse = !s.reverse,
            "open" => s.modal = true,
            "cancel" => s.modal = false,
            "save" => {
                s.note = a.value.as_str().ok_or("invalid note")?.into();
                s.modal = false;
                s.commits = s.commits.checked_add(1).ok_or("overflow")?;
            }
            "volume" => {
                let v = a.value.as_f64().ok_or("missing volume")?;
                if !(0.0..=100.0).contains(&v) || v.fract() != 0.0 {
                    return Err("bad volume".into());
                }
                s.volume = v as u8;
            }
            "play" => audio.push(AudioCmd {
                source: None,
                channel: "voice".into(),
                cue: "tone.wav".into(),
            }),
            "tick" => {
                s.ticks = s
                    .ticks
                    .saturating_add(serde_json::from_value::<u32>(a.value.clone())?)
            }
            _ => return Err("unsupported".into()),
        }
        p.title_state = serde_json::to_value(s)?;
        p.boundary = Boundary::Custom("studio".into());
        p.checkpoint = Some("studio".into());
        if a.target == "save" {
            profile.save(0, a.value.as_str().unwrap_or_default().into(), p)?;
        }
        Ok(Some(audio))
    }
    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        use NodeKind::*;
        if id != "studio" {
            return Err("unknown screen".into());
        }
        let popup = NineSlicePopup {
            id: "editor".into(),
            edge_strips: false,
            pieces: ["panel", "top", "side", "base", "corner"].map(media),
            placement: PlacementRule::NineSliceMargins {
                x: 390,
                y: 222,
                w: 500,
                h: 276,
                margin_l: 16,
                margin_t: 16,
                margin_r: 16,
                margin_b: 16,
            },
            z: 20,
            text_box: None,
            input_box: Some(InputBox {
                rect: [40, 54, 420, 52],
                value_key: "note".into(),
                commit_target: "save".into(),
            }),
            buttons: vec![
                button("confirm", "confirm", "save", 40., 154.),
                button("cancel", "cancel", "cancel", 272., 154.),
            ],
        };
        Ok(ScreenBlueprint {
            roles: Default::default(),
            screen_id: id.into(),
            canvas: (1280, 720),
            nodes: vec![
                Sprite {
                    id: "backdrop".into(),
                    media_id: media("background"),
                    placement: PlacementRule::AgfOrigin,
                    crop: CropMode::Full,
                    z: 0,
                    visible_when: None,
                    use_item_media: false,
                },
                TextBox {
                    id: "heading".into(),
                    rect: [72, 44, 700, 62],
                    padding: 2,
                    font_size: 32,
                    text_key: "headline".into(),
                    scrollable: false,
                    z: 1,
                },
                Repeated {
                    id: "cards".into(),
                    list_key: "hand".into(),
                    layout: RepeatedLayout::Grid {
                        origin_x: 72,
                        origin_y: 164,
                        cols: 2,
                        cell_w: 236,
                        cell_h: 0,
                    },
                    item_template: vec![button("card", "card1", "select", 0., 0.)],
                    z: 1,
                },
                button("double", "card2", "reorder", 544., 164.),
                button("quad", "card4", "flip", 780., 164.),
                ScrollList {
                    id: "records".into(),
                    rect: [1020, 164, 230, 424],
                    row_height: 68,
                    list_key: "rows".into(),
                    item_template: vec![SpriteButton {
                        id: "replay".into(),
                        media_id: media("replay"),
                        placement: pos(170., 11.),
                        crop: CropMode::Grid { cols: 2, rows: 2 },
                        visible_when: None,
                        hover_target: None,
                        action_target: "play".into(),
                        z: 1,
                        hit_only: false,
                        alpha_mask: true,
                        use_item_media: false,
                    }],
                    z: 2,
                },
                RangeSlider {
                    id: "gain".into(),
                    track_media: media("track"),
                    thumb_media: media("thumb"),
                    placement: pos(72., 520.),
                    value_key: "volume".into(),
                    min: 0.,
                    max: 100.,
                    step: 1.,
                    commit_target: "volume".into(),
                    z: 1,
                },
                DigitStrip {
                    id: "digits".into(),
                    media_id: media("digits"),
                    glyph_w: 22,
                    glyph_h: 36,
                    placement: pos(540., 518.),
                    value_key: "volume".into(),
                    z: 1,
                },
                button("edit", "edit", "open", 780., 510.),
                button("listen", "listen", "play", 72., 604.),
                TimelineTrack {
                    id: "light".into(),
                    track_key: "beacon".into(),
                    placement: PlacementRule::AnchorOffset {
                        anchor_x: 1.,
                        anchor_y: 0.,
                        dx: -88.,
                        dy: 56.,
                    },
                    z: 1,
                },
                Variant {
                    id: "overlay".into(),
                    state_key: "dialog".into(),
                    variants: [(
                        "open".into(),
                        vec![
                            ModalDim {
                                id: "shade".into(),
                                color_rgba: [0., 0., 0., 0.65],
                                z: 10,
                            },
                            popup,
                        ],
                    )]
                    .into(),
                    z: 10,
                },
            ],
        })
    }
}
