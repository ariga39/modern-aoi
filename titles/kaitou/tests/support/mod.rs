use aoi_core::{
    adapter::{Result, TitleAdapter},
    blueprint::ScreenBlueprint,
    profile::{Global, Profile, Progress},
    session::*,
    streamer::StreamerPolicy,
    text::Translations,
    vm::{
        Instruction, Opcode, Operand, Value as Arg,
        runtime::{Program, Script, Vm, VmHost},
    },
};
use aoi_runtime_crux::Session;
use aoi_title_kaitou::{Data, campaign::CampaignState, host, state::KaitouState, tables::*};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeSet, rc::Rc};
use tempfile::TempDir;

#[derive(Clone, Copy, Debug)]
pub enum Scenario {
    Weekly,
    Infiltration,
    Backtrack,
    Stranded,
    Alarm,
    Finale,
    Gallery,
    PlayerPath,
    Imported,
}

fn script(path: &str, ops: Vec<(Opcode, Vec<Arg>)>) -> Vec<Script> {
    vec![Script {
        path: path.into(),
        code: ops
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
                        tag: 0,
                        value,
                        indirect: vec![],
                    })
                    .collect(),
            })
            .collect(),
    }]
}

fn fixture(case: Scenario) -> Data {
    let mut data = Data::default();
    let t = &mut data.tables;
    t.weeks = (0..if matches!(case, Scenario::Finale) {
        2
    } else {
        5
    })
        .map(|i| WeekDef {
            calendar_week: i,
            year: 1,
            month: 1 + i / 4,
            week_of_month: i % 4 + 1,
            season: 1 + i,
            label: format!("Week {i}"),
            banner_idx: None,
            actionable: true,
        })
        .collect();
    t.buildings.push(BuildingDef {
        id: 1,
        name: "Tower".into(),
        short_name: "T".into(),
        sprite_id: 1,
        rank: 1,
        flag: 0,
        start: 0,
        end: -1,
        floors: 1,
        info_max: 3,
    });
    t.rivals.push(RivalDef {
        schedule_count: 5,
        id: 1,
        name: "Team".into(),
        targets: [20; 5],
        var_min: 1,
        var_max: 3,
        cap: 50,
        base_gain: 1,
        difficulty: 0,
    });
    t.stats.push(StatDef {
        name: "Power".into(),
        cost: [0; 6],
        powers: std::array::from_fn(|_| vec![10; 8]),
    });
    t.cards.push(CardDef {
        id: 1,
        attr: 1,
        fixed_power: 10,
        skill_flag: -1,
        ..Default::default()
    });
    t.preparations.push(PreparaDef {
        id: 1,
        name: "Supply".into(),
        desc: String::new(),
        gains: [1; 6],
        capacity: 3,
    });
    t.room_types.push(RoomTypeDef {
        id: 1,
        category_id: 1,
        success_percent: 100,
        ..Default::default()
    });
    for (i, edges) in [vec![1, 2], vec![2, 3], vec![1, 3], vec![]]
        .into_iter()
        .enumerate()
    {
        t.rooms.push(RoomDef {
            id: i as i32 + 1,
            build_id: 1,
            floor: 1,
            obstacle_id: 1,
            gx: i as i32,
            base_diff: if i == 3 && matches!(case, Scenario::Alarm) {
                200
            } else {
                1
            },
            ..Default::default()
        });
        t.routes.push(RouteDef {
            build_id: 1,
            floor: 1,
            room_idx: i as i32,
            edges: edges.into_iter().map(|j| (j, String::new())).collect(),
        });
    }
    t.rooms[2].treasure_capacity = 1;
    t.rooms[2].treasure_rank = [1, 1];
    t.treasure_sites.push(TreasureSite {
        room: 2,
        gx: 0,
        gy: 2,
    });
    t.treasures.push(TreasureDef {
        desc: String::new(),
        id: 7,
        name: "Gem".into(),
        category: "Stone".into(),
        rank: 1,
        seasons: [1; 6],
        placement_tags: "*".into(),
        placement_rank: 1,
        redistribute: true,
        points: 12,
        growth_points: 3,
    });
    t.ex_cgs.push(ExCgDef {
        file: "private".into(),
        flag: 0,
    });
    t.ex_evnts_a.push(ExEvntDef {
        title: "Secret".into(),
        archive: "scene".into(),
        entry: 0,
        flag: 0,
        thumb: "private".into(),
    });
    data.scripts.insert(
        "init.box".into(),
        script(
            "setup",
            vec![(Opcode::Host(host::opcode(0x83).unwrap()), vec![])],
        ),
    );
    let line = || {
        vec![
            (
                Opcode::Name,
                vec![
                    Arg::Text("Guide".into()),
                    Arg::Text("cue".into()),
                    Arg::Omitted,
                ],
            ),
            (Opcode::Text, vec![Arg::Text("Tutorial".into())]),
            (Opcode::Cr, vec![]),
        ]
    };
    data.scripts
        .insert("scene.box".into(), script("scene", line()));
    let mut week = vec![(
        Opcode::Popsel,
        vec![Arg::Text("A\nB".into()), Arg::Variable(8)],
    )];
    week.extend(line());
    if matches!(case, Scenario::Finale) {
        // The calendar's week index gates the ranking at the season change.
        week.push((Opcode::If, vec![Arg::Variable(30), Arg::Integer(6)]));
        week.push((Opcode::Host(host::opcode(0x9b).unwrap()), vec![]));
        week.push((Opcode::Non, vec![]));
    }
    let mut weekly = script("week", week);
    if matches!(case, Scenario::Finale) {
        weekly[0].code[4].operands[0].tag = 2;
    }
    data.scripts.insert("bo0100.box".into(), weekly);
    match case {
        Scenario::Stranded => data.tables.routes[0].edges.clear(),
        Scenario::Backtrack => {
            // The second room is a dead end. The last two are reached via the first.
            data.tables.routes[1].edges = vec![(0, String::new())];
            data.tables.routes[2].edges = vec![(3, String::new())];
            data.tables.rooms[0].guard_name = "Watch".into();
            data.tables.rooms[0].enc_rate = 100;
            data.tables.room_types.push(RoomTypeDef {
                id: 2,
                name: "Watch".into(),
                ..Default::default()
            });
            let mut setup = vec![(Opcode::Host(host::opcode(0x83).unwrap()), vec![])];
            for slot in [9, 30, 35, 36, 31, 32, 33, 12, 15] {
                let name = format!("slot{slot}.box");
                setup.push((
                    Opcode::Evntset,
                    vec![Arg::Integer(slot), Arg::Text(name.clone())],
                ));
                data.scripts.insert(name, script("event", line()));
            }
            data.scripts
                .insert("init.box".into(), script("setup", setup));
        }
        Scenario::Infiltration => {
            for i in 1..=10 {
                data.tables.stats.push(StatDef {
                    name: format!("Stat {i}"),
                    cost: [0; 6],
                    powers: std::array::from_fn(|_| if i == 10 { vec![10] } else { vec![] }),
                });
            }
            data.tables.cards.push(CardDef {
                id: 21,
                fixed_power: 10,
                skill_flag: 0,
                ..Default::default()
            });
        }
        Scenario::PlayerPath => install_player_path(&mut data),
        Scenario::Imported => {
            for (i, week) in data.tables.weeks.iter_mut().enumerate() {
                week.season = if i < 3 { 1 } else { 2 };
            }
            data.tables.ex_evnts_a[0].flag = 45;
            data.scripts.insert(
                "bo0100.box".into(),
                script("week", vec![(Opcode::Exit, vec![])]),
            );
        }
        _ => {}
    }
    data
}

fn install_player_path(data: &mut Data) {
    use Opcode::*;
    let calc = |expr: &str| (Calc, vec![Arg::Text(expr.into())]);
    let branch = |expr: &str, pc| (If, vec![Arg::Expression(expr.into()), Arg::Integer(pc)]);
    let call = |id| (Host(host::opcode(id).unwrap()), vec![]);
    let exit = (Exit, vec![]);
    for (slot, expr) in [(7, "C700+=1"), (8, "C701+=1")] {
        data.scripts.insert(
            format!("action{slot}.box"),
            script("action", vec![calc(expr)]),
        );
    }
    let setup = [(7, "action7.box"), (8, "action8.box"), (19, "mode.box")]
        .into_iter()
        .map(|(slot, name)| (Evntset, vec![Arg::Integer(slot), Arg::Text(name.into())]))
        .collect();
    data.scripts
        .insert("init.box".into(), script("setup", setup));
    let mut mode = script(
        "mode",
        vec![
            branch("C600==0", 6),
            calc("C600=1"),
            branch("CG020>0", 6),
            (
                Popsel,
                vec![Arg::Text("Fresh\nInherit".into()), Arg::Variable(601)],
            ),
            branch("C601==1", 6),
            call(0x83),
            (Exit, vec![]),
        ],
    );
    mode[0].code[3].operands[1].tag = 2;
    data.scripts.insert("mode.box".into(), mode);
    // Only the ending reached by completing both actions awards the replay.
    data.scripts.insert(
        "bo0100.box".into(),
        script(
            "week",
            vec![
                branch("C030>=2 && C700>0 && C701>0", 6),
                calc("FG45=1"),
                calc("CG020=C700+C701"),
                (Text, vec![Arg::Text("Complete &CG020&".into())]),
                (Cr, vec![]),
                (Gotitle, vec![]),
                exit,
            ],
        ),
    );
    data.tables.ex_evnts_a[0].flag = 45;
    data.tables.ex_evnts_a.push(ExEvntDef {
        title: "Another".into(),
        archive: "other".into(),
        entry: 0,
        flag: 46,
        thumb: String::new(),
    });
    data.scripts
        .insert("other.box".into(), script("other", vec![(Exit, vec![])]));
    data.scripts.insert(
        "scene.box".into(),
        script(
            "replay",
            vec![
                calc("FG46=1"),
                call(0x83),
                calc("CG020=99"),
                (Text, vec![Arg::Text("Memory &CG020&".into())]),
                (Cr, vec![]),
                (Exit, vec![]),
            ],
        ),
    );
}

// Observe the real adapter at its projection boundary without adding a session debug API.
type Observation = Rc<RefCell<(Progress, Global)>>;
struct Observed(Data, Observation);
impl VmHost for Observed {}
impl TitleAdapter for Observed {
    fn import_legacy_saves(
        &self,
        source: &std::path::Path,
        staged: &mut Profile,
        options: &aoi_core::adapter::ImportOptions,
        read: &mut BTreeSet<String>,
        progress: &mut Progress,
    ) -> Result<aoi_core::adapter::ImportReport> {
        self.0
            .import_legacy_saves(source, staged, options, read, progress)
    }
    fn autoload_slot0(&self) -> bool {
        self.0.autoload_slot0()
    }
    fn initial_audio(&self, p: &Progress, f: &Profile, s: &StreamerPolicy) -> Vec<AudioCmd> {
        self.0.initial_audio(p, f, s)
    }
    fn project(
        &self,
        p: &Progress,
        f: &Profile,
        s: &StreamerPolicy,
        t: &Translations,
    ) -> TitleProjection {
        self.1.replace((p.clone(), f.global.clone()));
        self.0.project(p, f, s, t)
    }
    fn apply_action(
        &self,
        p: &mut Progress,
        f: &mut Profile,
        s: &StreamerPolicy,
        a: &SemanticAction,
    ) -> Result<Option<Vec<AudioCmd>>> {
        self.0.apply_action(p, f, s, a)
    }
    fn prepare_progress(&self, p: &mut Progress) -> Result<()> {
        self.0.prepare_progress(p)
    }
    fn validate_state(&self, v: &Value) -> Result<()> {
        self.0.validate_state(v)
    }
    fn blueprint(&self, id: &str) -> Result<ScreenBlueprint> {
        self.0.blueprint(id)
    }
    fn program(&self) -> &Program {
        self.0.program()
    }
    fn begin(&self, v: &mut Vm, r: &str) -> Result<()> {
        self.0.begin(v, r)
    }
    fn voice(&self, c: &str) -> Option<String> {
        self.0.voice(c)
    }
    fn classify(&self, p: &mut StreamerPolicy) {
        self.0.classify(p)
    }
}

pub struct Run {
    dir: TempDir,
    case: Scenario,
    game: Session,
    observation: Observation,
    pub view: SemanticSnapshot,
    pub audio: Value,
    pub actions: Vec<SemanticAction>,
    pub screens: BTreeSet<String>,
}

impl Run {
    pub fn new(case: Scenario) -> Self {
        let dir = tempfile::tempdir().unwrap();
        if matches!(case, Scenario::Gallery) {
            let mut f = Profile::open(dir.path()).unwrap();
            f.global
                .unlocked
                .extend(["extra", "private", "scene"].map(String::from));
            f.flush().unwrap();
        }
        Self::open(dir, case, false)
    }
    fn open(dir: TempDir, case: Scenario, active: bool) -> Self {
        let observation = Observation::default();
        let policy = StreamerPolicy {
            active,
            root: dir.path().into(),
            sensitive: ["scene#3", "bgm/3"].map(String::from).into(),
            ..Default::default()
        };
        let mut game = Session::new(
            Box::new(Observed(fixture(case), observation.clone())),
            Profile::open(dir.path()).unwrap(),
            policy,
            Default::default(),
        )
        .unwrap();
        let initial = game.take_initial_audio();
        assert_eq!(initial.len(), 1);
        assert_eq!(initial[0].channel, "se");
        assert!(game.take_initial_audio().is_empty());
        let view = game.observe();
        assert_eq!(view.projection.screen_id, "Logo");
        let mut run = Self {
            dir,
            case,
            game,
            observation,
            view,
            audio: Value::Null,
            actions: vec![],
            screens: Default::default(),
        };
        assert_eq!(
            json!(run.observation.borrow().0.vm.rng),
            json!(aoi_core::vm::prng::Random::new(0))
        );
        run.send("tick", None, json!(90), "Title", true);
        run
    }
    pub fn import(&mut self, source: &std::path::Path) -> aoi_core::adapter::ImportReport {
        let (report, view) = self
            .game
            .import_legacy_saves(source, &Default::default())
            .unwrap();
        self.view = view;
        report
    }
    pub fn files(&self) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
        files(self.dir.path())
    }
    pub fn choice(&self) -> i32 {
        self.observation.borrow_mut().0.vm.vars.get((0, 8))
    }
    pub fn state(&self) -> KaitouState {
        KaitouState::from_progress(&self.observation.borrow().0).unwrap()
    }
    pub fn campaign(&self) -> CampaignState {
        self.state().campaign
    }
    pub fn canonical(&self) -> Value {
        let obs = self.observation.borrow();
        let (p, g) = &*obs;
        let mut v = json!(p);
        v.as_object_mut().unwrap().remove("media_request_id");
        if let Some(st) = v["title_state"].as_object_mut() {
            for key in [
                "feedback",
                "saveload_save_mode",
                "saveload_auto_mode",
                "saveload_page",
                "selected_slot",
            ] {
                st.remove(key);
            }
        }
        let mut canonical = json!({"next_auto":g.next_auto,"read":g.read,"unlocked":g.unlocked,"vars":g.vars,"global":g.title_global});
        canonical["progress"] = v;
        canonical
    }
    pub fn toggle(&mut self, on: bool) {
        let old = self.canonical();
        self.view = self.game.set_streamer(on);
        assert_eq!(old, self.canonical());
        self.check_media();
    }
    fn check_media(&self) {
        let v = &self.view.projection;
        if self.game.policy().active && matches!(v.screen_id.as_str(), "ExtraCg" | "ExtraEvnt") {
            assert!(v.lists.values().flatten().all(|i| i.thumbnail.is_none()
                && !i.label.contains("Secret")
                && !i.label.contains("private")));
            assert!(!v.lists.contains_key("cg_full"));
            assert!(v.tracks.values().all(|m| m.entry != "private"));
        }
    }
    pub fn click(&mut self, target: &str, screen: &str) {
        self.send(target, None, Value::Null, screen, true);
    }
    pub fn item(&mut self, target: &str, id: &str, screen: &str) {
        self.send(target, Some(id), Value::Null, screen, true);
    }
    pub fn reject(&mut self, target: &str, stale: bool) {
        let before = self.canonical();
        let screen = self.view.projection.screen_id.clone();
        self.dispatch(
            SemanticAction {
                target: target.into(),
                expected_rev: Some(self.view.screen_rev - u64::from(stale)),
                ..Default::default()
            },
            &screen,
            false,
        );
        assert_eq!(before, self.canonical());
    }
    pub fn send(
        &mut self,
        target: &str,
        item: Option<&str>,
        value: Value,
        screen: &str,
        accepted: bool,
    ) {
        self.dispatch(
            SemanticAction {
                target: target.into(),
                item_id: item.map(String::from),
                value,
                ..Default::default()
            },
            screen,
            accepted,
        );
    }
    fn dispatch(&mut self, mut a: SemanticAction, screen: &str, accepted: bool) {
        a.expected_rev.get_or_insert(self.view.screen_rev);
        a.policy_gen = Some(self.view.policy_gen);
        let before_state = self.state();
        let old_week = before_state.campaign.week;
        let extra = matches!(self.case, Scenario::Gallery)
            && (self.view.projection.screen_id.starts_with("Extra")
                || a.target.starts_with("extra:")
                || a.target == "open:extra"
                || self.state().replay_backup.is_some());
        let before_extra = extra.then(|| json!(self.campaign()));
        let step = self.game.dispatch(a.clone());
        assert_eq!(
            step.diag.accepted,
            accepted,
            "{} {:?} from {} at {}: {}",
            a.target,
            a.item_id,
            self.view.projection.screen_id,
            self.actions.len(),
            step.diag.reason
        );
        assert_eq!(
            step.view.projection.screen_id,
            screen,
            "{} at {}",
            a.target,
            self.actions.len()
        );
        let c = self.campaign();
        if let Some(old) = before_extra {
            assert_eq!(json!(c), old, "{}", a.target);
        }
        if !matches!(a.target.as_str(), "slot:commit" | "route:new_game") {
            let advance = a.target == "gather:pick"
                || a.target == "raid:finish" && !matches!(self.case, Scenario::Backtrack)
                || a.target == "advance"
                    && before_state.script_owner
                        == aoi_title_kaitou::state::ScriptOwner::WeeklyEvent(15)
                || a.target == "modal:confirm" && self.view.projection.screen_id == "PreparaWnd";
            assert_eq!(
                c.week,
                old_week + usize::from(accepted && advance && screen != "Title"),
                "{}",
                a.target
            );
        }
        assert!(c.levels.iter().all(|&l| l <= 5));
        assert!(
            c.buildings
                .iter()
                .all(|b| (0..=7).contains(&b.vigilance) && (0..=b.info_max).contains(&b.info))
        );
        if let Some(r) = &c.raid {
            let cards: Vec<_> = r
                .hand
                .iter()
                .chain(&r.deck)
                .chain(&r.discard)
                .map(|x| &x.instance_id)
                .collect();
            let ids: BTreeSet<_> = cards.iter().copied().collect();
            assert_eq!(ids.len(), cards.len());
            assert_eq!(
                ids.len(),
                c.deck.iter().filter(|x| x.enabled).count() + r.prepara_used as usize
            );
            assert!(
                c.deck
                    .iter()
                    .filter(|x| x.enabled)
                    .all(|x| ids.contains(&x.instance_id))
            );
            assert!(
                r.selected_cards
                    .iter()
                    .all(|id| r.hand.iter().any(|x| x.instance_id == *id))
            );
            assert_eq!(
                r.room_clears as usize,
                r.cleared_rooms.iter().collect::<BTreeSet<_>>().len()
            );
            assert!(
                r.visited_rooms.contains(&r.current_room_id)
                    && r.visited_rooms.iter().all(|id| (1..=4).contains(id))
            );
            assert!(
                r.cleared_rooms
                    .iter()
                    .all(|id| r.visited_rooms.contains(id))
            );
        }
        if a.target == "deck:confirm" {
            assert!(c.deck.iter().filter(|x| x.enabled).count() >= 5);
        }
        if accepted {
            self.actions.push(a);
        } else {
            assert!(step.audio.is_empty());
            assert_eq!(json!(self.view), json!(step.view));
        }
        assert!(step.audio.iter().all(|c| c.allowed(self.game.policy())));
        self.audio = json!(step.audio);
        self.view = step.view;
        self.screens.insert(screen.into());
        self.check_media();
    }
    pub fn save(&mut self) {
        self.click("open:save", "SaveLoadWnd");
        self.click("slot:select:0", "SaveLoadWnd");
        self.click("slot:commit", "SaveLoadWnd");
        assert!(self.view.projection.modal.is_some());
        self.click("modal:confirm", "SaveLoadWnd");
    }
    pub fn restart(self) -> Self {
        let active = self.game.policy().active;
        drop(self.game);
        let mut fresh = Self::open(self.dir, self.case, active);
        let mut actions = self.actions;
        actions.append(&mut fresh.actions);
        fresh.actions = actions;
        fresh
    }
    pub fn reload(self, screen: &str) -> Self {
        let mut fresh = self.restart();
        fresh.click("open:load", "SaveLoadWnd");
        fresh.click("slot:select:0", "SaveLoadWnd");
        fresh.click("slot:commit", screen);
        assert_eq!(fresh.audio, json!([{"channel":"stop-bgm","cue":""}]));
        fresh
    }
}

pub fn files(dir: &std::path::Path) -> std::collections::BTreeMap<std::ffi::OsString, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let e = entry.unwrap();
            (e.file_name(), std::fs::read(e.path()).unwrap())
        })
        .collect()
}
