use super::{campaign::CampaignState, tables::Tables};
use aoi_core::{adapter::Result, profile::Progress};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TitleGlobal {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub puzzle: Vec<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub puzzle_mode: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub puzzle2: Vec<bool>,
    pub loot_counts: std::collections::BTreeMap<i32, i32>,
    pub ng_plus_carryover: i32,
    pub card_combo_counts: std::collections::BTreeMap<i32, i32>,
    pub res_combo_counts: std::collections::BTreeMap<i32, i32>,
    pub trea_combo_counts: std::collections::BTreeMap<i32, i32>,
}

impl TitleGlobal {
    pub(super) fn title_tiles(&self) -> Option<&[bool]> {
        let board = match self.puzzle_mode.unwrap_or(2) {
            2 => &self.puzzle,
            3 => &self.puzzle2,
            _ => return None,
        };
        (board.len() == 143).then_some(board)
    }

    pub(super) fn merge_into(value: &Value, c: &mut CampaignState) -> Result<()> {
        let global: Self = extension(value)?;
        c.ng_plus_carryover = c.ng_plus_carryover.max(global.ng_plus_carryover);
        for (src, dst) in [
            (global.loot_counts, &mut c.global_loot_counts),
            (global.card_combo_counts, &mut c.global_card_combo_counts),
            (global.res_combo_counts, &mut c.global_res_combo_counts),
            (global.trea_combo_counts, &mut c.global_trea_combo_counts),
        ] {
            for (id, count) in src {
                let old = dst.entry(id).or_default();
                *old = (*old).max(count);
            }
        }
        c.loot_ever.extend(c.global_loot_counts.keys());
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
pub struct TitleSettings {
    pub window_alpha: u8,
    pub effect_on: bool,
    pub frame_keep: bool,
    pub click_all: bool,
    pub auto_voice_wait: bool,
    pub right_click_hide: bool,
    pub cursor_hide: u8,
    pub auto_mouse: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_manual_slot: Option<u8>,
    pub confirm_level: u8,
    pub popup_speed: u8,
    pub inactive_audio: u8,
    pub page_voice_keep: bool,
    pub game_speed: u8,
    pub act_fast: bool,
}

impl Default for TitleSettings {
    fn default() -> Self {
        Self {
            window_alpha: 2,
            effect_on: true,
            frame_keep: false,
            click_all: true,
            auto_voice_wait: true,
            right_click_hide: false,
            cursor_hide: 4,
            auto_mouse: false,
            last_manual_slot: None,
            confirm_level: 0,
            popup_speed: 2,
            inactive_audio: 0,
            page_voice_keep: true,
            game_speed: 0,
            act_fast: true,
        }
    }
}

pub(super) fn extension<'a, T: Default + Deserialize<'a>>(
    value: &'a Value,
) -> serde_json::Result<T> {
    Option::<T>::deserialize(value).map(Option::unwrap_or_default)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Screen {
    Logo,
    #[default]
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModalState {
    #[default]
    None,
    Confirm {
        message: String,
        action: String,
    },
    SaveNoteInput {
        slot: u8,
        #[serde(default)]
        has_existing: bool,
    },
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OfficeState {
    pub selected: Option<i32>,
    pub growth_stat: usize,
    pub card: Option<String>,
    pub floor: usize,
    pub room: Option<usize>,
    pub view_only: bool,
    pub raid: bool,
    pub browse: bool,
    pub sidebar: usize,
    pub rivals: bool,
    pub reverse: bool,
    pub page: usize,
    pub treasure_tab: usize,
    pub detail: Option<Detail>,
    pub deck_before: Option<Vec<super::campaign::DeckCard>>,
    pub growth_before: Option<(Vec<usize>, i32)>,
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Detail {
    Card(i32),
    Treasure(i32),
    Combo(usize),
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScreenState {
    #[serde(default)]
    pub title_hover: Option<u8>,
    pub option_other: bool,
    pub event_b: bool,
    pub sound_paused: bool,
    pub key_tab: usize,
    pub applied_key_tab: usize,
    pub key_row: Option<usize>,
    pub bindings: [[Option<String>; 10]; 3],
    pub draft: [[Option<String>; 10]; 3],
    #[serde(default)]
    pub result_turns: Vec<super::campaign::TurnResult>,
    pub result_room_clears: i32,
    #[serde(deserialize_with = "super::campaign::RaidOutcome::load")]
    pub result_last_outcome: super::campaign::RaidOutcome,
    pub vigilance_raised: bool,
    pub result_points: [i32; 6],
    pub result_items: Vec<i32>,
    pub result_page: usize,
    pub outcome: u8,
    pub hand_page: usize,
    pub hand_focus: Option<usize>,
    pub cutin: Option<String>,
    pub unit_motion: SpActPlayer,
    pub cutin_motion: SpActPlayer,
}

use aoi_core::spact_rt::{Grid, MotionSprite, Pose};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct SpActPlayer {
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sprites: std::collections::BTreeMap<u32, std::collections::BTreeMap<u32, MotionSprite>>,
    pub scripted: bool,
    #[serde(default)]
    pub player: aoi_core::spact_rt::MultiTrackState,
    #[serde(default)]
    pub action: Option<String>,
    ticks: u32,
    pub frame: Option<String>,
}

#[test]
fn cutin_waits_for_tlplay_with_or_without_a_mode() {
    for mode in ["NEXT ", "", "FREE ", "PLAY "] {
        let source = format!(
            ";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 2\nTL 0 1 1\nWAIT 1\n{mode}TLPLAY 1\nTL 1 1 1\nSP 2 LOAD spark.agf 0"
        );
        let script = aoi_assets::spact::script(source.as_bytes()).unwrap();
        let mut player = SpActPlayer::default();
        let target = Some((1, 2));
        player
            .advance_selected(Some(&script), target, 0, |_, _| Ok(Grid::default()))
            .unwrap();
        assert_eq!(player.frame, None, "{mode}TLPLAY started early");
        player
            .advance_selected(Some(&script), target, 1, |_, _| Ok(Grid::default()))
            .unwrap();
        assert_eq!(player.frame.as_deref(), Some("spark"), "{mode}TLPLAY");
    }
}

#[test]
fn audio_regression_flags_do_not_interrupt_the_track() {
    let script = aoi_assets::spact::script(
        b";SpAct\nVER 100\nOFFSET 0 0\nTLMAX 1\nTL 0 1 1\n\
          FREE VOICE 9 3 0\nFREE WAVE bad.wav invalid\nFREE VOICE 8 99\n\
          FREE WAVE tone.wav 2 extra\nSP 0 LOAD final.agf 0",
    )
    .unwrap();
    let mut player = SpActPlayer::default();
    let audio = player
        .advance_selected(Some(&script), None, 0, |_, _| Ok(Grid::default()))
        .unwrap();
    assert_eq!(
        audio
            .iter()
            .map(|cmd| (cmd.channel.as_str(), cmd.cue.as_str()))
            .collect::<Vec<_>>(),
        [("voice:5", "9"), ("se:13", "tone.wav")]
    );
    assert_eq!(player.frame.as_deref(), Some("final"));
}

impl SpActPlayer {
    pub(super) fn advance_selected(
        &mut self,
        motion: Option<&aoi_assets::spact::Script>,
        target: Option<(u32, u32)>,
        n: u32,
        grid: impl Fn(&str, Pose) -> Result<Grid>,
    ) -> Result<Vec<aoi_core::session::AudioCmd>> {
        use aoi_core::{
            session::AudioCmd,
            spact_rt::{SpActEvent, Tick, step_with_grid},
        };
        self.ticks = self.ticks.saturating_add(n);
        self.scripted = motion.is_some();
        let mut audio = Vec::new();
        let Some(script) = motion else {
            self.frame = None;
            return Ok(audio);
        };
        let ticks = n.saturating_add(u32::from(self.player.tracks.is_empty()));
        let root = *script.tracks.keys().next().ok_or("missing track")?;
        let (frame_track, frame_slot) = target.unwrap_or((root, 0));
        // Standalone cut-ins can start on a non-root track. A linked track must
        // wait for its TLPLAY so the parent retains control of the start time.
        if self.player.tracks.is_empty() && frame_track != root {
            let linked = script.tracks.values().flatten().any(|line| {
                let mut words = line.split_ascii_whitespace();
                let op = match words.next() {
                    Some("FREE" | "PLAY" | "NEXT") => words.next(),
                    first => first,
                };
                op == Some("TLPLAY")
                    && words.next().and_then(|id| id.parse().ok()) == Some(frame_track)
            });
            if !linked {
                self.player.tracks.entry(frame_track).or_default();
            }
        }
        for event in step_with_grid(script, &mut self.player, Tick(ticks), grid)? {
            let voice = matches!(event, SpActEvent::Voice { .. });
            match event {
                SpActEvent::Voice { cue, flags, .. }
                | SpActEvent::Wave {
                    file: cue, flags, ..
                } => {
                    let default_group = if voice { "3" } else { "2" };
                    let group = flags
                        .split_ascii_whitespace()
                        .next()
                        .unwrap_or(default_group);
                    let channel = match group.parse::<u32>() {
                        Ok(2) => "se:13",
                        Ok(3) => "voice:5",
                        _ => continue,
                    };
                    let source = if voice { "voice" } else { "unit" };
                    audio.push(AudioCmd {
                        channel: channel.into(),
                        source: Some(source.into()),
                        cue,
                    });
                }
                SpActEvent::Sprite { .. } => {}
            }
        }
        self.frame = self
            .player
            .sprites
            .get(&frame_track)
            .and_then(|slots| slots.get(&frame_slot))
            .map(|sprite| sprite.image.to_ascii_lowercase())
            .filter(|s| !s.starts_with('@') && !s.is_empty())
            .map(|name| name.strip_suffix(".agf").unwrap_or(&name).into());
        Ok(audio)
    }
    pub fn elapsed(&self) -> u32 {
        self.ticks
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScriptOwner {
    #[default]
    None,
    Prologue,
    CampaignWeek,
    PreOffice,
    WeeklyEvent(i32),
    OfficeEvent {
        return_screen: Screen,
        return_stack: Vec<Screen>,
    },
    ExtraReplay,
}

#[derive(Clone, Default)]
pub struct TransientUi {
    pub hovered: Option<i32>,
    pub preparation_preview: bool,
    pub backlog_scroll: usize,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct KaitouState {
    #[serde(skip)]
    pub transient: TransientUi,
    #[serde(default)]
    pub script_owner: ScriptOwner,
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub ui: ScreenState,
    #[serde(default)]
    pub office: OfficeState,
    #[cfg_attr(test, serde(with = "state_io"))]
    pub screen: Screen,
    #[serde(default)]
    pub nav_stack: Vec<Screen>,
    pub saveload_save_mode: bool,
    pub saveload_auto_mode: bool,
    pub saveload_page: u8,
    pub selected_slot: Option<u8>,
    pub modal: ModalState,
    pub hide_box: bool,
    pub auto_mode: bool,
    pub skip_mode: bool,
    pub logo_ticks: u32,
    pub feedback: String,
    #[serde(default)]
    pub campaign: CampaignState,
    #[serde(default)]
    pub deck_filter: String,
    #[serde(default)]
    pub combo_tab: String,
    #[serde(default)]
    pub prepara_selected: usize,
    #[serde(default)]
    pub extra_cg_page: usize,
    #[serde(default)]
    pub extra_evnt_page: usize,
    #[serde(default)]
    pub active_cg: Option<String>,
    #[serde(default)]
    pub sound_track: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay_backup: Option<Box<Progress>>,
}

fn default_schema_version() -> u32 {
    1
}
impl Default for KaitouState {
    fn default() -> Self {
        Self {
            transient: TransientUi::default(),
            schema_version: default_schema_version(),
            script_owner: ScriptOwner::None,
            screen: Screen::Logo,
            ui: ScreenState::default(),
            office: OfficeState::default(),
            nav_stack: Vec::new(),
            saveload_save_mode: false,
            saveload_auto_mode: false,
            saveload_page: 0,
            selected_slot: None,
            modal: ModalState::None,
            hide_box: false,
            auto_mode: false,
            skip_mode: false,
            logo_ticks: 0,
            feedback: String::new(),
            campaign: CampaignState::default(),
            deck_filter: "all".into(),
            combo_tab: "trea".into(),
            prepara_selected: 0,
            extra_cg_page: 0,
            extra_evnt_page: 0,
            active_cg: None,
            sound_track: 1,
            replay_backup: None,
        }
    }
}

impl KaitouState {
    pub fn with_tables(t: &Tables) -> Self {
        Self {
            campaign: CampaignState::new(t),
            ..Default::default()
        }
    }

    pub fn from_value(v: &Value) -> Result<Self> {
        if v.is_null() {
            return Ok(Self::default());
        }
        let mut state: Self =
            serde_json::from_value(v.clone()).map_err(|e| format!("invalid kaitou state: {e}"))?;
        if state.schema_version > 1 {
            return Err("unsupported kaitou schema".into());
        }
        for motion in [&mut state.ui.unit_motion, &mut state.ui.cutin_motion] {
            if !motion.sprites.is_empty() {
                motion.player.sprites = std::mem::take(&mut motion.sprites);
            }
        }
        Ok(state)
    }

    pub fn to_value(&self) -> Result<Value> {
        serde_json::to_value(self).map_err(|e| e.into())
    }

    pub fn from_progress(p: &Progress) -> Result<Self> {
        if let Some(st) = p.runtime::<Self>() {
            return Ok(st.clone());
        }
        let mut st = Self::from_value(&p.title_state)?;
        if !p.transient.is_null() {
            (
                st.transient.hovered,
                st.transient.backlog_scroll,
                st.transient.preparation_preview,
            ) = serde_json::from_value(p.transient.clone())?;
        }
        Ok(st)
    }

    pub(crate) fn take(p: &mut Progress) -> Result<Self> {
        match p.take_runtime::<Self>() {
            Some(st) => Ok(st),
            None => Self::from_progress(p),
        }
    }

    pub(super) fn can_commit_map(&self) -> bool {
        self.screen == Screen::OfficeMapView
            && self.script_owner == ScriptOwner::None
            && !self.office.view_only
            && self.campaign.raid.is_none()
    }

    pub fn push_screen(&mut self, next: Screen) {
        if self.screen != next {
            let cur = std::mem::replace(&mut self.screen, next);
            self.transient.hovered = None;
            self.nav_stack.push(cur);
            self.ui.title_hover = None;
        }
        self.modal = ModalState::None;
    }

    pub fn pop_screen(&mut self) {
        if self.screen == Screen::OfficeMapView
            && self.nav_stack.last() == Some(&Screen::OfficeGatherMap)
        {
            self.office.selected = None;
        }
        self.transient.hovered = None;
        self.office.detail = None;
        self.office.deck_before = None;
        self.office.growth_before = None;
        self.screen = self.nav_stack.pop().unwrap_or(Screen::Title);
        self.modal = ModalState::None;
    }

    pub fn reset_nav(&mut self, root: Screen) {
        self.office = OfficeState::default();
        self.restore_nav(root);
    }

    pub fn restore_nav(&mut self, root: Screen) {
        self.transient.hovered = None;
        self.nav_stack.clear();
        self.ui.title_hover = None;
        self.screen = root;
        self.modal = ModalState::None;
    }

    pub fn screen_id(&self) -> &'static str {
        match self.screen {
            Screen::Logo => "Logo",
            Screen::Title => "Title",
            Screen::MessageWnd => "MessageWnd",
            Screen::BackLogWnd => "BackLogWnd",
            Screen::SaveLoadWnd => "SaveLoadWnd",
            Screen::OptionWnd => "OptionWnd",
            Screen::KeyConfig => "KeyConfig",
            Screen::CalendarTransition => "CalendarTransition",
            Screen::OfficeWnd => "OfficeWnd",
            Screen::OfficeGatherMap => "OfficeGatherMap",
            Screen::OfficeMapView => "OfficeMapView",
            Screen::PreparaWnd => "PreparaWnd",
            Screen::CardCtrl => "CardCtrl",
            Screen::StatusGrowth => "StatusGrowth",
            Screen::RankingWnd => "RankingWnd",
            Screen::TreasureList => "TreasureList",
            Screen::ComboList => "ComboList",
            Screen::InfiltrationWnd => "InfiltrationWnd",
            Screen::BuildResult => "BuildResult",
            Screen::ExtraMain => "ExtraMain",
            Screen::ExtraCg => "ExtraCg",
            Screen::ExtraEvnt => "ExtraEvnt",
            Screen::ExtraSound => "ExtraSound",
            Screen::ExtraHint => "ExtraHint",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_stack_preserves_nested_returns() {
        let mut st = KaitouState::default();
        st.reset_nav(Screen::OfficeWnd);
        st.push_screen(Screen::PreparaWnd);
        st.push_screen(Screen::CardCtrl);
        assert_eq!(st.screen, Screen::CardCtrl);
        st.pop_screen();
        assert_eq!(st.screen, Screen::PreparaWnd);
        st.pop_screen();
        assert_eq!(st.screen, Screen::OfficeWnd);
        st.pop_screen();
        assert_eq!(st.screen, Screen::Title);
    }
}

#[cfg(test)]
pub(crate) mod state_io {
    use super::*;
    thread_local! {
        pub static COUNTS: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
    }

    pub fn serialize<S: serde::Serializer>(
        screen: &Screen,
        s: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        let (w, r) = COUNTS.get();
        COUNTS.set((w + 1, r));
        screen.serialize(s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        d: D,
    ) -> std::result::Result<Screen, D::Error> {
        let (w, r) = COUNTS.get();
        COUNTS.set((w, r + 1));
        Screen::deserialize(d)
    }
}
