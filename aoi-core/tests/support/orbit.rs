//! Synthetic compiled scripts shared by headless sessions and the Godot fixture.
use aoi_assets::aoimy01::HostOpcode;
use aoi_core::adapter::{serde, serde_json};
use aoi_core::{
    adapter::{Result, TitleAdapter},
    blueprint::{
        CropMode, MediaId, NodeKind, PlacementRule, RepeatedLayout, ScreenBlueprint, ScreenRoles,
    },
    profile::{Profile, Progress},
    script_rt::{self, ExecutionScope, SlotInvokeMode},
    session::{AudioCmd, ListItem, SemanticAction, TitleProjection},
    streamer::StreamerPolicy,
    text::Translations,
    vm::{Instruction, Opcode, Operand, Value as Arg, calc::Vars, runtime::*},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub struct TestScriptTitle(pub Program);
const CONNECT: Opcode = Opcode::Host(HostOpcode {
    byte: 0x91,
    name: "@CONNECT",
    arity: 0,
});
const PING: Opcode = Opcode::Host(HostOpcode {
    byte: 0x90,
    name: "@PING",
    arity: 0,
});

fn script(path: &str, ops: Vec<(Opcode, Vec<Arg>)>) -> Script {
    let code = ops
        .into_iter()
        .enumerate()
        .map(|(pc, (opcode, args))| Instruction {
            pc,
            end_pc: pc + 1,
            opcode,
            target: None,
            operands: args
                .into_iter()
                .map(|value| Operand {
                    tag: if matches!(value, Arg::Variable(_)) {
                        66
                    } else {
                        0
                    },
                    value,
                    indirect: vec![],
                })
                .collect(),
        })
        .collect();
    Script {
        path: path.into(),
        code,
    }
}

impl Default for TestScriptTitle {
    fn default() -> Self {
        use Arg::{Integer as N, Omitted as O, Variable as V};
        use Opcode::*;
        let t = |s: &str| Arg::Text(s.into());
        let scripts = [
            script(
                "signal",
                vec![
                    (Wait, vec![N(5)]),
                    (Name, vec![O, t("tone.wav"), O]),
                    (Text, vec![t("Signal acquired")]),
                    (Cr, vec![]),
                    (Text, vec![t("Next")]),
                    (Cr, vec![]),
                ],
            ),
            script(
                "parent",
                vec![
                    (Evntset, vec![N(88), t("relay")]),
                    (Calc, vec![t("CL000=42")]),
                    (Gosub, vec![N(6)]),
                    (Text, vec![t("Returned")]),
                    (Cr, vec![]),
                    (Exit, vec![]),
                    (Text, vec![t("Calling")]),
                    (Cr, vec![]),
                    (CONNECT, vec![]),
                    (Return, vec![]),
                ],
            ),
            script(
                "relay",
                vec![
                    (Calc, vec![t("CL000=7")]),
                    (Wait, vec![N(5)]),
                    (Text, vec![t("Relay")]),
                    (Cr, vec![]),
                    (Exit, vec![]),
                ],
            ),
            script("dock", vec![(Evntset, vec![N(77), t("guide")])]),
            script(
                "guide",
                vec![(Text, vec![t("Welcome")]), (Cr, vec![]), (PING, vec![])],
            ),
            script(
                "vote",
                vec![
                    (Popsel, vec![t("Left\nRight"), V(0)]),
                    (Select, vec![N(3), t("Near"), O]),
                    (Select, vec![N(5), t("Far"), O]),
                    (Text, vec![t("Near")]),
                    (Cr, vec![]),
                    (Text, vec![t("Far")]),
                    (Cr, vec![]),
                ],
            ),
            script(
                "recording",
                vec![
                    (Popsel, vec![t("Zero\nOne"), V(0)]),
                    (Text, vec![t("Echo")]),
                    (Cr, vec![]),
                ],
            ),
            script(
                "films",
                vec![
                    (Movie, vec![t("a")]),
                    (Movie, vec![t("b")]),
                    (Text, vec![t("Credits")]),
                    (Cr, vec![]),
                ],
            ),
        ];
        Self(
            scripts
                .into_iter()
                .map(|s| (s.path.clone(), vec![s]))
                .collect(),
        )
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(crate = "serde", deny_unknown_fields)]
struct Dock {
    enabled: bool,
    visits: u32,
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    listening: bool,
}
fn dock(value: &Value) -> Result<Dock> {
    if value.is_null() {
        Ok(Dock::default())
    } else {
        Ok(serde_json::from_value(value.clone())?)
    }
}

impl VmHost for TestScriptTitle {
    fn execute(
        &self,
        i: &Instruction,
        _: &mut Vars,
        _: &mut Stage,
        state: &mut Value,
        _: &mut aoi_core::vm::prng::Random,
    ) -> std::result::Result<Option<Boundary>, VmError> {
        if i.opcode == CONNECT {
            return Ok(Some(Boundary::Custom("connect".into())));
        }
        if i.opcode != PING {
            return Err(VmError::Invalid("unknown signal".into()));
        }
        let mut d = dock(state).map_err(|e| VmError::Invalid(e.to_string()))?;
        d.visits += 1;
        *state = json!(d);
        Ok(None)
    }
}
impl TitleAdapter for TestScriptTitle {
    fn initial_audio(&self, p: &Progress, _: &Profile, _: &StreamerPolicy) -> Vec<AudioCmd> {
        p.vm.bgm.map_or_else(Vec::new, |id| {
            vec![
                AudioCmd {
                    source: None,
                    channel: "bgm".into(),
                    cue: id.to_string(),
                },
                AudioCmd {
                    source: Some("chime".into()),
                    channel: "se".into(),
                    cue: "tone.wav".into(),
                },
            ]
        })
    }
    fn program(&self) -> &Program {
        &self.0
    }
    fn begin(&self, vm: &mut Vm, route: &str) -> Result<()> {
        if !matches!(route, "signal" | "parent" | "dock" | "vote" | "films") {
            return Err("unknown route".into());
        }
        vm.start(route);
        Ok(())
    }
    fn voice(&self, cue: &str) -> Option<String> {
        Some(cue.into())
    }
    fn classify(&self, policy: &mut StreamerPolicy) {
        policy
            .sensitive
            .extend(["signal#4".into(), "chime/tone.wav".into()]);
    }
    fn validate_state(&self, state: &Value) -> Result<()> {
        dock(state).map(drop)
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        profile: &mut Profile,
        _: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        let mut d = dock(&p.title_state)?;
        let scope = match a.target.as_str() {
            "bind" => {
                d.listening = true;
                p.title_state = json!(d);
                return Ok(Some(vec![]));
            }
            "keyconfig:rebind:2" if d.listening => {
                d.confirm = Some(a.value.as_str().ok_or("missing key")?.into());
                d.listening = false;
                p.title_state = json!(d);
                return Ok(Some(vec![]));
            }
            "receive" | "parent" | "dock" | "vote" | "films" => {
                p.route = if a.target == "receive" {
                    "signal".into()
                } else {
                    a.target.clone()
                };
                self.begin(&mut p.vm, &p.route)?;
                ExecutionScope::Main
            }
            "enable" => {
                d.enabled = true;
                p.title_state = json!(d);
                return Ok(Some(vec![]));
            }
            "visit" => {
                if !d.enabled {
                    return Err("locked".into());
                }
                if d.visits > 0 {
                    d.visits += 1;
                    p.title_state = json!(d);
                    return Ok(Some(vec![]));
                }
                script_rt::prepare_event_slot(
                    &self.0,
                    p,
                    77,
                    SlotInvokeMode::Standalone,
                    false,
                    "dock",
                )?;
                ExecutionScope::Main
            }
            "relay" => {
                script_rt::prepare_event_slot(
                    &self.0,
                    p,
                    88,
                    SlotInvokeMode::Nested { entry: 0 },
                    false,
                    "relay",
                )?;
                ExecutionScope::Main
            }
            "replay" => {
                p.route = "recording".into();
                p.vm.start(&p.route);
                ExecutionScope::Replay
            }
            _ if p.route == "recording" && script_rt::complete_generic(p, a)? => {
                ExecutionScope::Replay
            }
            _ => return Ok(None),
        };
        let mut audio = script_rt::run_once(&self.0, self, p, profile, scope)?;
        if a.target == "receive" {
            audio.push(AudioCmd {
                channel: "se".into(),
                source: Some("chime".into()),
                cue: "tone.wav".into(),
            });
        }
        Ok(Some(audio))
    }

    fn project(
        &self,
        p: &Progress,
        profile: &Profile,
        policy: &StreamerPolicy,
        translations: &Translations,
    ) -> TitleProjection {
        let d = dock(&p.title_state).unwrap_or_default();
        let mut view = TitleProjection {
            screen_id: if matches!(p.boundary, Boundary::End) {
                "Lobby"
            } else {
                "Briefing"
            }
            .into(),
            ..Default::default()
        };
        let mut actions = vec!["tick", "restore"];
        view.lists.insert("options".into(), vec![]);
        let mut caption = String::new();
        let mut line_id = None;
        match &p.boundary {
            Boundary::End => {
                actions.extend([
                    "begin", "replay", "receive", "parent", "dock", "vote", "films", "bind",
                ]);
                if d.listening {
                    actions.push("keyconfig:rebind:2");
                }
                if p.route == "dock" {
                    actions.extend(["enable", "visit"]);
                }
            }
            Boundary::Line(m) => {
                if p.route != "recording" {
                    actions.push("save");
                }
                caption = translations.dialogue(&m.path, m.end, &m.text).to_owned();
                line_id = Some(m.id());
                actions.push("advance");
            }
            Boundary::Custom(stop) if stop == "connect" => actions.push("relay"),
            Boundary::Wait(_) => {
                actions.push("advance");
                view.tracks.insert("beacon".into(), art("pulse"));
            }
            Boundary::Movie(_) => actions.extend(["movie:skip", "movie:complete", "save"]),
            Boundary::Choices(items) | Boundary::PopSel { choices: items, .. } => {
                actions.push("choose");
                view.lists.insert(
                    "options".into(),
                    items
                        .iter()
                        .enumerate()
                        .map(|(i, c)| ListItem::new(format!("choice_{i}"), "route", &c.label))
                        .collect(),
                );
            }
            _ => {}
        }
        view.available_actions = actions.into_iter().map(String::from).collect();
        let mut vars = p.vm.vars.clone();
        view.values = [
            ("caption".into(), json!(caption)),
            ("line_id".into(), json!(line_id)),
            ("history_len".into(), json!(p.history.len())),
            ("text_speed_cps".into(), json!(12)),
            ("window_alpha_opacity".into(), json!(0.42)),
            (
                "keyconfig_listening".into(),
                json!(d.listening.then_some(2)),
            ),
            (
                "key_bindings".into(),
                json!([
                    "S", "X", d.confirm, "R", "P", "D", "V", "F", "E", "B", "L", "Y", "M", "K", "J"
                ]),
            ),
            ("operator".into(), json!("Pilot")),
            ("elapsed".into(), json!(p.elapsed)),
            ("receive_key".into(), json!("R")),
            (
                "history".into(),
                json!(
                    p.history
                        .iter()
                        .map(|m| policy.filter(&m.id(), &m.text))
                        .collect::<Vec<_>>()
                ),
            ),
            ("local".into(), json!(vars.get((34, 0)))),
            ("vote".into(), json!(vars.get((66, 0)))),
            ("global".into(), json!(profile.global.vars.get(&(66 << 16)))),
            ("read".into(), json!(profile.global.read)),
            ("visits".into(), json!(d.visits)),
            (
                "movie_active".into(),
                json!(matches!(p.boundary, Boundary::Movie(_))),
            ),
            (
                "movie_file".into(),
                json!(match &p.boundary {
                    Boundary::Movie(file) => file.as_str(),
                    _ => "",
                }),
            ),
            ("media_request_id".into(), json!(p.media_request_id)),
        ]
        .into();
        view
    }

    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        use aoi_core::ui::controls::SpriteBtn;
        if !matches!(id, "Lobby" | "Briefing") {
            return Err("unknown screen".into());
        }
        let mut nodes = vec![NodeKind::TextBox {
            id: "caption_box".into(),
            rect: [72, 44, 700, 62],
            padding: 2,
            font_size: 32,
            text_key: "caption".into(),
            scrollable: false,
            z: 1,
        }];
        if id == "Lobby" {
            nodes.push(
                SpriteBtn::new("receive", art("listen"), "receive")
                    .pos(72, 164)
                    .crop(CropMode::VerticalStates(3))
                    .alpha_mask(true)
                    .node(1),
            );
        } else {
            nodes.extend([
                NodeKind::Sprite {
                    id: "panel_bg".into(),
                    media_id: art("background"),
                    placement: PlacementRule::ExplicitPos { x: 0., y: 0. },
                    crop: CropMode::Full,
                    z: 0,
                    visible_when: None,
                    use_item_media: false,
                },
                NodeKind::TimelineTrack {
                    id: "light".into(),
                    track_key: "beacon".into(),
                    placement: PlacementRule::ExplicitPos { x: 830., y: 58. },
                    z: 1,
                },
                NodeKind::Repeated {
                    id: "responses".into(),
                    list_key: "options".into(),
                    layout: RepeatedLayout::ExplicitItems(vec![[72., 164.], [72., 244.]]),
                    item_template: vec![
                        SpriteBtn::new("pick", art("confirm"), "choose")
                            .pos(0, 0)
                            .crop(CropMode::VerticalStates(3))
                            .node(0),
                        NodeKind::TextBox {
                            id: "label".into(),
                            rect: [200, 0, 300, 58],
                            padding: 2,
                            font_size: 24,
                            text_key: "$item_label".into(),
                            scrollable: false,
                            z: 1,
                        },
                    ],
                    z: 2,
                },
            ]);
        }
        let mut roles = ScreenRoles {
            streamer_text_keys: vec!["operator".into()],
            ..Default::default()
        };
        if id == "Briefing" {
            roles.dialogue_box = Some("caption_box".into());
            roles.dialogue_value_key = Some("caption".into());
            roles.alpha_nodes.push("panel_bg".into());
            roles.choice_list = Some("options".into());
            roles.tick_tracks.push("beacon".into());
        }
        Ok(ScreenBlueprint {
            roles,
            screen_id: id.into(),
            canvas: (1280, 720),
            nodes,
        })
    }
}

fn art(name: &str) -> MediaId {
    MediaId {
        archive: "art".into(),
        entry: format!("{name}.agf"),
    }
}
