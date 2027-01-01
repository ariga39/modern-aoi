//! Shared execution up to one observable VM boundary.
use crate::{
    adapter::Result,
    profile::{Profile, Progress},
    session::{AudioCmd, SemanticAction},
    vm::runtime::{Boundary, Program, VmHost},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ExecutionScope {
    Main,
    Replay,
}

pub enum SlotInvokeMode {
    Standalone,
    Nested { entry: usize },
}

#[derive(Debug, PartialEq, Eq)]
pub enum SlotStart {
    Started,
    OptionalUnregistered,
}

pub fn prepare_event_slot(
    program: &Program,
    p: &mut Progress,
    slot: i32,
    mode: SlotInvokeMode,
    allow_unregistered: bool,
    context: &str,
) -> Result<SlotStart> {
    let Some(name) = p.vm.boxes.get(&slot).cloned() else {
        if allow_unregistered {
            return Ok(SlotStart::OptionalUnregistered);
        }
        return Err(format!("unregistered event slot {slot} ({context})").into());
    };
    let entry = match mode {
        SlotInvokeMode::Standalone => 0,
        SlotInvokeMode::Nested { entry } => entry,
    };
    if program
        .get(&name)
        .and_then(|scripts| scripts.get(entry))
        .is_none()
    {
        return Err(format!(
            "missing script '{name}' for registered event slot {slot} ({context})"
        )
        .into());
    }
    match mode {
        SlotInvokeMode::Standalone => p.vm.start(&name),
        SlotInvokeMode::Nested { entry } => p.vm.call_event(&name, entry)?,
    }
    Ok(SlotStart::Started)
}

/// Call when replacing progress, not when observing an already active movie.
/// Restoring a movie starts a new playback even if its saved ID equals the live ID.
pub fn preserve_media_watermark(restored: &mut Progress, live_id: u64) -> Result<()> {
    let watermark = restored.media_request_id.max(live_id);
    restored.media_request_id = if matches!(restored.boundary, Boundary::Movie(_)) {
        next_media_request(watermark)?
    } else {
        watermark
    };
    Ok(())
}

fn next_media_request(id: u64) -> Result<u64> {
    id.checked_add(1)
        .ok_or_else(|| "media request ID exhausted".into())
}

pub fn run_once(
    program: &Program,
    host: &dyn VmHost,
    p: &mut Progress,
    profile: &mut Profile,
    scope: ExecutionScope,
) -> Result<Vec<AudioCmd>> {
    let replay = scope == ExecutionScope::Replay;
    // PopSel has already written its result to the live VM, possibly to a global key.
    if !replay && !matches!(p.boundary, Boundary::PopSel { .. }) {
        p.vm.vars.global = profile.global.vars.clone();
    }
    let mut sounds = Vec::new();

    p.boundary =
        p.vm.run_with_state(program, host, &mut sounds, &mut p.title_state)?;
    p.checkpoint = None;
    p.elapsed = 0;
    if matches!(p.boundary, Boundary::Movie(_)) {
        p.media_request_id = next_media_request(p.media_request_id)?;
    }
    if !replay {
        profile.global.vars = p.vm.vars.global.clone();
    }
    let mut audio: Vec<AudioCmd> = sounds
        .into_iter()
        .map(|(channel, cue)| AudioCmd {
            source: None,
            channel,
            cue,
        })
        .collect();
    if let Boundary::Line(line) = &p.boundary {
        p.was_read = if replay {
            profile.global.read.contains(&line.id())
        } else {
            !profile.global.read.insert(line.id())
        };
        p.history.push(line.clone());
        if !line.voice.is_empty() {
            audio.push(AudioCmd {
                source: None,
                channel: "voice".into(),
                cue: line.voice.clone(),
            });
        }
    }
    Ok(audio)
}

pub fn tick_boundary(
    p: &mut Progress,
    profile: &Profile,
    n: u32,
    auto_mode: bool,
    skip_mode: bool,
) -> bool {
    if !matches!(p.boundary, Boundary::Wait(_) | Boundary::Line(_)) {
        return false;
    }
    p.elapsed = p.elapsed.saturating_add(n);
    match p.boundary {
        Boundary::Wait(frames) => skip_mode || p.elapsed >= frames,
        _ => {
            (skip_mode && (profile.settings.skip_all || p.was_read) && p.elapsed >= 2)
                || (auto_mode && p.elapsed >= u32::from(profile.settings.auto_speed.max(10)) * 3)
        }
    }
}

pub fn apply_choice(p: &mut Progress, index: usize) -> Result<()> {
    match &p.boundary {
        Boundary::Choices(choices) => {
            p.vm.jump(choices.get(index).ok_or("choice out of range")?.pc)
        }
        Boundary::PopSel { choices, key } => {
            choices.get(index).ok_or("choice out of range")?;
            if let Some(k) = key {
                p.vm.vars.set(*k, index.try_into()?);
            }
        }
        _ => return Err("no active choices".into()),
    }
    Ok(())
}

pub fn complete_movie(p: &Progress, expected_request_id: Option<u64>) -> Result<()> {
    if !matches!(p.boundary, Boundary::Movie(_)) {
        return Err("no active movie".into());
    }
    if expected_request_id.is_some_and(|id| id != p.media_request_id) {
        return Err("stale movie request".into());
    }
    Ok(())
}

pub(crate) fn require_no_choice(p: &Progress) -> Result<()> {
    if matches!(p.boundary, Boundary::Choices(_) | Boundary::PopSel { .. }) {
        return Err("choice required".into());
    }
    Ok(())
}

/// A true result authorizes one resume. The caller handles title-specific stops.
pub fn complete_generic(p: &mut Progress, action: &SemanticAction) -> Result<bool> {
    match action.target.as_str() {
        "choose" => {
            let index = action
                .item_id
                .as_deref()
                .and_then(|s| s.strip_prefix("choice_"))
                .and_then(|n| n.parse().ok())
                .ok_or("missing choice index")?;
            apply_choice(p, index)?;
        }
        "advance" => {
            require_no_choice(p)?;
            // The adapter authorizes advance on its host stops via available_actions.
            return Ok(matches!(
                p.boundary,
                Boundary::Line(_)
                    | Boundary::Wait(_)
                    | Boundary::Popup { .. }
                    | Boundary::Custom(_)
            ));
        }
        "movie:complete" | "movie:skip" => {
            let request = if action.value.is_null() {
                None
            } else {
                Some(action.value.as_u64().ok_or("invalid movie request")?)
            };
            complete_movie(p, request)?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}
