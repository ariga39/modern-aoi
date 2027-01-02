use super::{
    CONFIG, Data,
    state::{KaitouState, Screen, TitleGlobal, TitleSettings, extension},
};
#[cfg(test)]
use aoi_assets::save_codec::range_decode;
use aoi_assets::save_codec::unpack;
use aoi_core::{
    adapter::{ImportOptions, ImportReport, Result, SkippedSlot},
    profile::{Profile, Progress},
    vm::runtime::Boundary,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const OPTIONS: usize = 4008;
const SLOT: usize = 134656;
const BOX_TABLE: usize = 22404;
const COUNTERS: usize = 106420;
const FLAGS: usize = COUNTERS + 1000 * 4;
const NOTE: usize = FLAGS + 5000;
const STATS: usize = 121704;
const RIVALS: usize = 123896;
const BUILDINGS: usize = 125936;
const TREASURES: usize = 127376;
const INVALID: &str = "invalid original save data";

fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}
fn number(data: &[u8], at: usize) -> i32 {
    word(data, at) as i32
}
fn name(data: &[u8]) -> Result<String> {
    let units: Vec<_> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .take_while(|&v| v != 0)
        .collect();
    Ok(String::from_utf16(&units)?)
}

fn history(data: &Data, bytes: &[u8], read: &mut BTreeSet<String>) -> Result<()> {
    if bytes.get(..6) != Some(b"ARead\0") || bytes.len() < 16 {
        return Err(INVALID.into());
    }
    let capacity = word(bytes, 8);
    let used = word(bytes, 12);
    if used > capacity || capacity > 100_000 {
        return Err(INVALID.into());
    }
    let records = unpack(&bytes[16..], capacity * 56).ok_or(INVALID)?;
    for row in records.as_chunks::<56>().0.iter().take(used) {
        let archive = name(&row[..48])?.to_ascii_lowercase();
        let (from, to) = (word(row, 48), word(row, 52));
        if from > to {
            return Err(INVALID.into());
        }
        let Some(scripts) = data.scripts.get(&archive) else {
            continue;
        };
        let offsets = data.script_offsets.get(&archive).ok_or(INVALID)?;
        for (script, &base) in scripts.iter().zip(offsets) {
            if base >= to {
                continue;
            }
            let first = script.code.partition_point(|op| base + op.pc < from);
            for op in script.code[first..]
                .iter()
                .take_while(|op| base + op.end_pc <= to)
            {
                if let Some(end) = op.message_end_pc() {
                    read.insert(format!("{}#{end}", script.path));
                }
            }
        }
    }
    Ok(())
}

fn counts(bytes: &[u8], at: usize, n: usize, target: &mut BTreeMap<i32, i32>) -> Result<()> {
    for i in 0..n {
        let value = number(bytes, at + 4 * i);
        if !(0..=9_999_999).contains(&value) {
            return Err(INVALID.into());
        }
        if value > 0 {
            let old = target.entry(i as i32 + 1).or_default();
            *old = (*old).max(value);
        }
    }
    Ok(())
}

fn globals(data: &Data, bytes: &[u8], profile: &mut Profile) -> Result<()> {
    let g = &mut profile.global;
    let flags = &bytes[488..1288];
    for (i, &flag) in flags.iter().enumerate() {
        if flag != 0 {
            g.vars
                .entry((68 << 16) | i as u32)
                .and_modify(|v| *v = (*v).max(1))
                .or_insert(1);
        }
    }
    // Include the three global difficulty inputs, skipping UI and save bookkeeping.
    for i in (10..=12).chain(20..100) {
        let value = number(bytes, 88 + 4 * i);
        if value > 0 {
            let old = g.vars.entry((66 << 16) | i as u32).or_default();
            *old = (*old).max(value);
        }
    }
    let unlocked = |flag: u16| flag != 0 && flags.get(usize::from(flag)).is_some_and(|&v| v != 0);
    for cg in &data.tables.ex_cgs {
        if unlocked(cg.flag) {
            g.unlocked.insert(cg.file.clone());
        }
    }
    for ev in data.tables.ex_evnts_a.iter().chain(&data.tables.ex_evnts_b) {
        if unlocked(ev.flag) {
            g.unlocked.insert(format!("{}:{}", ev.archive, ev.entry));
        }
    }
    if unlocked(11) || (20..28).any(unlocked) {
        g.unlocked.insert("extra".into());
    }
    let mut title: TitleGlobal = extension(&g.title_global)?;
    title.puzzle_mode.get_or_insert(word(bytes, 112) as u32);
    title.ng_plus_carryover = title.ng_plus_carryover.max(number(bytes, 168));
    counts(bytes, 2768, 20, &mut title.card_combo_counts)?;
    counts(bytes, 2848, 40, &mut title.res_combo_counts)?;
    counts(bytes, 3008, 200, &mut title.loot_counts)?;
    counts(bytes, 3808, 50, &mut title.trea_combo_counts)?;
    g.title_global = serde_json::to_value(title)?;
    Ok(())
}

fn settings(bytes: &[u8], profile: &mut Profile) -> Result<()> {
    let s = &mut profile.settings;
    let mut title: TitleSettings = extension(&s.title_settings)?;
    if [1, 5, 6, 10].iter().any(|&i| bytes[i] > 4)
        || [12, 13, 18, 64].iter().any(|&i| bytes[i] > 2)
        || bytes[20..24].iter().any(|&v| v > 10)
        || [2, 3, 4, 7, 8, 9, 11, 14, 15, 16, 17, 19, 65, 66]
            .iter()
            .any(|&i| bytes[i] > 1)
    {
        return Err(INVALID.into());
    }
    title.window_alpha = bytes[1];
    title.effect_on = bytes[2] == 0;
    title.frame_keep = bytes[3] != 0;
    title.click_all = bytes[4] == 0;
    s.text_speed = bytes[5];
    s.auto_speed = super::flow::AUTO_SPEED[bytes[6] as usize];
    title.auto_voice_wait = bytes[7] == 0;
    s.skip_all = bytes[8] == 0;
    title.right_click_hide = bytes[9] == 0;
    title.cursor_hide = bytes[10];
    title.auto_mouse = bytes[11] != 0;
    if title.last_manual_slot.is_none() && word(bytes, 96) != 0 && word(bytes, 100) < 100 {
        title.last_manual_slot = Some(word(bytes, 100) as u8);
    }
    title.confirm_level = bytes[12];
    title.popup_speed = bytes[13];
    title.inactive_audio = bytes[18];
    title.page_voice_keep = bytes[19] != 0;
    title.game_speed = bytes[64];
    title.act_fast = bytes[65] != 0;
    s.auto_save = bytes[66] == 0;
    s.volumes = std::array::from_fn(|i| bytes[20 + i] * 10);
    s.muted = std::array::from_fn(|i| bytes[14 + i] != 0);
    s.title_settings = serde_json::to_value(title)?;
    Ok(())
}

fn slot(data: &Data, bytes: &[u8], profile: &Profile) -> Result<(String, Progress)> {
    let counters = |i: usize| number(bytes, COUNTERS + i * 4);
    if counters(0) != i32::MAX {
        return Err(INVALID.into());
    }
    // Zero marks an inactive slot. Mode 99 starts the prologue from its entry point.
    // Only the office is a resumable save boundary without a script frame.
    match counters(5) {
        1 => {}
        0 => return Err("invalid_slot_data".into()),
        _ => return Err("unsupported_checkpoint".into()),
    }
    let t = &data.tables;
    let week = counters(30) as usize;
    let w = t.weeks.get(week).ok_or(INVALID)?;
    if std::array::from_fn(|i| counters(30 + i)) != w.counters(week) {
        return Err("calendar_mismatch".into());
    }
    let mut p = Progress {
        route: "new_game".into(),
        boundary: Boundary::Custom("OfficeWnd".into()),
        checkpoint: Some("OfficeWnd".into()),
        ..Default::default()
    };
    // Office resumes outside the interpreter. The next week starts a fresh frame.
    for (index, record) in bytes[BOX_TABLE..BOX_TABLE + 50 * 48]
        .as_chunks::<48>()
        .0
        .iter()
        .enumerate()
    {
        if record[0] == 0 {
            continue;
        }
        let archive = name(record)?.to_ascii_lowercase();
        if !data.scripts.contains_key(&archive) {
            continue;
        }
        p.vm.boxes.insert(index as i32, archive);
    }
    if p.vm.boxes.get(&1) != Some(&name(&bytes[..48])?.to_ascii_lowercase()) {
        return Err("unsupported_script".into());
    }
    for i in 0..1000 {
        let v = counters(i);
        if v != 0 {
            p.vm.vars.set((2, i as u16), v);
        }
    }
    for (i, &v) in bytes[FLAGS..NOTE].iter().enumerate() {
        if v != 0 {
            p.vm.vars.set((4, i as u16), 1);
        }
    }
    p.vm.vars.global.clone_from(&profile.global.vars);
    let mut st = KaitouState::with_tables(t);
    st.reset_nav(Screen::OfficeWnd);
    let c = &mut st.campaign;
    c.week = week;
    c.season = w.season;
    c.player_rank = counters(198);
    c.ranking_published = counters(199) > 0 && c.player_rank <= c.rivals.len() as i32 + 1;
    c.total_points = counters(40);
    c.season_points = counters(45);
    c.carryover_points = counters(20);
    for (i, level) in c.levels.iter_mut().take(20).enumerate() {
        *level = counters(100 + i) as usize;
        if *level > 5 {
            return Err("invalid_level".into());
        }
    }
    c.rebuild_deck(t);
    for (i, card_id) in crate::tables::STAT_CARDS.into_iter().enumerate() {
        let mut excluded = word(bytes, STATS + 16 * i + 12);
        for card in c.deck.iter_mut().filter(|card| card.card_id == card_id) {
            let (shift, mask) = match card.power {
                _ if i >= 10 => (12, 15),
                1 => (0, 7),
                2 => (3, 7),
                3 => (6, 3),
                4 => (8, 3),
                5 => (10, 3),
                _ => continue,
            };
            if (excluded >> shift) & mask != 0 {
                card.enabled = false;
                excluded -= 1 << shift;
            }
        }
        if excluded != 0 {
            return Err("unsupported_deck".into());
        }
    }
    TitleGlobal::merge_into(&profile.global.title_global, c)?;
    for (i, stock) in c.prepara_stock.iter_mut().take(10).enumerate() {
        *stock = counters(60 + i);
        if !(0..=127).contains(stock) {
            return Err("invalid_stock".into());
        }
    }
    for i in 0..=c.rivals.len().min(49) {
        let id = counters(200 + i);
        if id != 0 {
            c.sorted_ranking.push((id, counters(250 + i)))
        }
    }
    counts(bytes, 133416, 20, &mut c.card_combo_counts)?;
    counts(bytes, 133496, 40, &mut c.res_combo_counts)?;
    counts(bytes, 133656, 200, &mut c.loot_counts)?;
    counts(bytes, 134456, 50, &mut c.trea_combo_counts)?;
    c.loot_ever.extend(c.loot_counts.keys());
    c.trea_slots.clear();
    for r in bytes[TREASURES..TREASURES + 200 * 24]
        .as_chunks::<24>()
        .0
        .iter()
    {
        let tid = number(r, 0);
        if tid == 0 {
            continue;
        }
        let item = super::rules::TreaSlot {
            tid,
            state: number(r, 4),
            build_id: number(r, 8),
            floor: number(r, 12),
            gx: number(r, 16),
            gy: number(r, 20),
        };
        if !(0..=2).contains(&item.state) || !t.treasures.iter().any(|tr| tr.id == tid) {
            return Err("invalid_treasure".into());
        }
        if item.is_held() {
            c.loot_held.insert(tid);
        }
        c.trea_slots.push(item);
    }
    for b in &mut c.buildings {
        b.open_week = -1;
    }
    for r in bytes[BUILDINGS..TREASURES].as_chunks::<48>().0.iter() {
        let id = number(r, 0);
        if id == 0 {
            continue;
        }
        let b = c
            .buildings
            .iter_mut()
            .find(|b| b.id == id)
            .ok_or("unknown_building")?;
        b.info = number(r, 4);
        let placed = number(r, 8);
        if !(0..=200).contains(&placed) {
            return Err("invalid_building".into());
        }
        b.placed_count = Some(placed);
        b.force_open = number(r, 28);
        b.vigilance = number(r, 32);
        b.open_week = number(r, 24);
        b.rival_id = number(r, 36);
        b.rival_start_week = number(r, 40);
        b.sabotage = number(r, 44);
        if !(0..=7).contains(&b.vigilance)
            || !(0..=b.info_max).contains(&b.info)
            || !(0..=12).contains(&b.info_max)
        {
            return Err("invalid_building".into());
        }
    }
    for r in bytes[RIVALS..RIVALS + 40 * 40].as_chunks::<40>().0.iter() {
        let id = i16::from_le_bytes([r[0], r[1]]);
        if id == 0 {
            continue;
        }
        let rival = c
            .rivals
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or("unknown_rival")?;
        rival.points = number(r, 4) >> 6;
        let n = word(r, 8);
        if n > 14 || rival.points < 0 {
            return Err("invalid_rival".into());
        }
        rival.scheduled_weeks = r[12..]
            .as_chunks::<2>()
            .0
            .iter()
            .take(n)
            .map(|v| u16::from_le_bytes([v[0], v[1]]))
            .collect();
    }
    let note = name(&bytes[NOTE..NOTE + 42])?;
    p.title_state = st.to_value()?;
    Ok((note, p))
}

pub(super) fn detect(game: &Path) -> Option<PathBuf> {
    let dir = game.join(format!("{}.sav", CONFIG.name));
    dir.is_dir().then_some(dir)
}

fn read_file(path: &Path) -> Result<Option<Vec<u8>>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return Err(INVALID.into());
    }
    Ok(Some(fs::read(path)?))
}

fn puzzle_board(bytes: &[u8]) -> Result<Vec<bool>> {
    // The last payload byte pads the 13 by 11 tile grid to a word boundary.
    if bytes.len() != 160
        || &bytes[144..148] != b"DAT\0"
        || word(bytes, 148) != 143
        || word(bytes, 152) != 143
        || word(bytes, 156) != 0
    {
        return Err(INVALID.into());
    }
    bytes[..143]
        .iter()
        .map(|&b| match !b {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(INVALID.into()),
        })
        .collect()
}

pub(super) fn import(
    data: &Data,
    source: &Path,
    profile: &mut Profile,
    options: &ImportOptions,
    read: &mut BTreeSet<String>,
) -> Result<ImportReport> {
    let mut report = ImportReport::default();
    let path = |suffix: &str| source.join(format!("{}{suffix}", CONFIG.name));
    let mut found = false;
    if let Some(bytes) = read_file(&path(".red"))? {
        history(data, &bytes, read)?;
        found = true;
    }
    let mut invalid = false;
    for suffix in [".opt", ".opt2"] {
        let Some(bytes) = read_file(&path(suffix))? else {
            continue;
        };
        let Some(raw) = unpack(&bytes, OPTIONS) else {
            invalid = true;
            continue;
        };
        globals(data, &raw, profile)?;
        // A wrapped cursor can be zero even when the destination has saves.
        if profile.global.next_auto == 0 && (0..110).all(|n| matches!(profile.load(n), Ok(None))) {
            profile.global.next_auto = (word(&raw, 0x68) % 10) as u8;
        }
        if options.import_options {
            settings(&raw, profile)?;
            report.options_imported = true;
        }
        found = true;
        invalid = false;
        break;
    }
    if invalid {
        return Err("invalid original options".into());
    }
    let mut title: TitleGlobal = extension(&profile.global.title_global)?;
    for (name, board) in [
        ("puzzle.dat", &mut title.puzzle),
        ("puzzle2.dat", &mut title.puzzle2),
    ] {
        if let Some(bytes) = read_file(&source.join(name))? {
            // Tiles can be hidden again. Never union two snapshots.
            let imported = puzzle_board(&bytes)?;
            if board.is_empty() || options.overwrite_existing_slots {
                *board = imported;
            }
            found = true;
        }
    }
    if !title.puzzle.is_empty() || !title.puzzle2.is_empty() {
        profile.global.title_global = serde_json::to_value(title)?;
    }
    for n in 0u8..110 {
        let file = if n < 100 {
            path(&format!("{n:02}.dat"))
        } else {
            path(&format!("A{}.dat", n - 100))
        };
        if !file.try_exists()? {
            continue;
        }
        found = true;
        let result = (|| -> Result<()> {
            if profile.load(n)?.is_some() && !options.overwrite_existing_slots {
                return Err("existing_slot".into());
            }
            let bytes = read_file(&file)?.ok_or(INVALID)?;
            let raw = unpack(&bytes, SLOT).ok_or("invalid_slot_data")?;
            let (note, p) = slot(data, &raw, profile)?;
            let saved_at =
                (i64::from(number(&raw, COUNTERS + 4)) << 32) | word(&raw, COUNTERS + 8) as i64;
            if saved_at <= 0 || jiff::Timestamp::from_second(saved_at).is_err() {
                return Err("invalid_slot_data".into());
            }
            profile.save_with_timestamp(n, note, &p, Some(saved_at))?;
            Ok(())
        })();
        match result {
            Ok(()) => report.slots_imported.push(n),
            Err(error) => report.slots_skipped.push(SkippedSlot {
                slot: n,
                reason: error.to_string(),
            }),
        }
    }
    if !found {
        return Err("no original saves".into());
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::{ExCgDef, WeekDef};
    use aoi_core::adapter::TitleAdapter;
    use aoi_core::{
        session::GameSession,
        vm::{Instruction, Opcode, runtime::Script},
    };

    fn put(b: &mut [u8], i: usize, v: u32) {
        b[i..i + 4].copy_from_slice(&v.to_le_bytes())
    }
    fn wide(b: &mut [u8], text: &str) {
        for (dst, unit) in b.as_chunks_mut::<2>().0.iter_mut().zip(text.encode_utf16()) {
            dst.copy_from_slice(&unit.to_le_bytes())
        }
    }
    fn packed(body: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; 21];
        let n = body.len() as u32;
        for (i, value) in [(0, n), (4, n + 21), (8, n), (16, n)] {
            put(&mut bytes, i, value)
        }
        bytes.extend_from_slice(body);
        bytes
    }
    fn sample() -> Data {
        let mut d = Data::default();
        d.tables.weeks.push(WeekDef {
            calendar_week: 7,
            year: 1,
            month: 2,
            week_of_month: 3,
            season: 1,
            actionable: true,
            label: "Start".into(),
            banner_idx: None,
        });
        d.tables.ex_cgs.push(ExCgDef {
            file: "sample".into(),
            flag: 45,
        });
        d.scripts.insert(
            "sample.box".into(),
            vec![Script {
                path: "sample.box/a".into(),
                code: (0..3)
                    .map(|pc| Instruction {
                        opcode: Opcode::Cr,
                        pc,
                        end_pc: pc + 1,
                        operands: vec![],
                        target: None,
                    })
                    .collect(),
            }],
        );
        d.script_offsets.insert("sample.box".into(), vec![64]);
        d
    }
    fn office() -> Vec<u8> {
        let mut b = vec![0; SLOT];
        wide(&mut b, "sample.box");
        wide(&mut b[BOX_TABLE + 48..], "sample.box");
        for (i, v) in [
            (0, i32::MAX as u32),
            (2, 1),
            (5, 1),
            (31, 7),
            (32, 1),
            (33, 2),
            (34, 3),
            (35, 1),
            (80, 23),
        ] {
            put(&mut b, COUNTERS + 4 * i, v);
        }
        packed(&b)
    }
    #[test]
    fn puzzle_boards_and_slot_time_survive_import() -> Result<()> {
        let source = tempfile::tempdir()?;
        let dest = tempfile::tempdir()?;
        let mut board = vec![255; 144];
        board.extend_from_slice(b"DAT\0");
        for n in [143u32, 143, 0] {
            board.extend(n.to_le_bytes());
        }
        board[0] = 254;
        fs::write(source.path().join("puzzle.dat"), &board)?;
        board[142] = 254;
        fs::write(source.path().join("puzzle2.dat"), &board)?;
        let mut opt = vec![0; OPTIONS];
        opt[11] = 1;
        put(&mut opt, 112, 3);
        put(&mut opt, 96, 1);
        put(&mut opt, 100, 4);
        fs::write(
            source.path().join(format!("{}.opt", CONFIG.name)),
            packed(&opt),
        )?;
        let mut slot = office();
        put(&mut slot, 21 + COUNTERS + 4, 1);
        put(&mut slot, 21 + COUNTERS + 8, 0x80000000);
        fs::write(source.path().join(format!("{}04.dat", CONFIG.name)), &slot)?;
        use aoi_core::profile::SlotStatus;
        let mut parent = Profile::open(dest.path())?;
        assert!(matches!(parent.slot_summary(4), SlotStatus::Empty));
        let mut profile = parent.staged();
        import(
            &sample(),
            source.path(),
            &mut profile,
            &ImportOptions {
                import_options: true,
                ..Default::default()
            },
            &mut Default::default(),
        )?;
        profile.flush()?;
        profile.settings_changed()?;
        parent.commit(profile)?;
        assert!(
            matches!(parent.slot_summary(4), SlotStatus::Occupied(s) if s.saved_at == Some(0x180000000))
        );
        let profile = Profile::open(dest.path())?;
        let g = &profile.global.title_global;
        assert_eq!(g["puzzle"][0], true);
        assert_eq!(g["puzzle"][142], false);
        assert_eq!(g["puzzle2"][142], true);
        let save = profile.load(4)?.unwrap();
        assert_eq!(save.saved_at, Some(0x180000000));
        let mut state = KaitouState {
            screen: Screen::Title,
            ..Default::default()
        };
        state.ui.title_hover = Some(1);
        let project = |state: &KaitouState| {
            crate::flow::project_session(
                &sample(),
                &Progress {
                    title_state: state.to_value().unwrap(),
                    ..Default::default()
                },
                &profile,
                &Default::default(),
                &Default::default(),
            )
        };
        let title = project(&state);
        assert_eq!(title.values["cursor_target"], "open:load");
        assert!(title.lists["title_tiles"][142].enabled);
        assert_eq!(
            title.lists["title_tiles"]
                .iter()
                .filter(|t| t.enabled)
                .count(),
            2
        );
        state.screen = Screen::SaveLoadWnd;
        state.selected_slot = Some(4);
        let view = project(&state);
        assert_eq!(view.values["cursor_target"], "slot:select:4");
        let time =
            jiff::Timestamp::from_second(0x180000000)?.to_zoned(jiff::tz::TimeZone::system());
        assert!(
            view.values["selected_slot_info"]
                .as_str()
                .unwrap()
                .starts_with(&time.strftime("%Y-%m-%d %H:%M").to_string())
        );
        assert_eq!(fs::read(source.path().join("puzzle2.dat"))?, board);
        assert_eq!(
            fs::read(source.path().join(format!("{}04.dat", CONFIG.name)))?,
            slot
        );
        profile.save(4, String::new(), &save.progress)?;
        assert_eq!(profile.load(4)?.unwrap().saved_at, None);
        Ok(())
    }

    #[test]
    fn checkpoint_bounds() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let mut raw = unpack(&office(), SLOT).unwrap();
        for (id, reason) in [
            (0, "invalid_slot_data"),
            (99, "unsupported_checkpoint"),
            (2, "unsupported_checkpoint"),
        ] {
            put(&mut raw, COUNTERS + 20, id);
            assert!(matches!(slot(&sample(),&raw,&profile), Err(e) if e.to_string()==reason));
        }
        Ok(())
    }

    #[test]
    fn malformed_boards_are_rejected() {
        assert!(puzzle_board(&[0; 159]).is_err());
        let mut board = [255; 160];
        board[144..148].copy_from_slice(b"DAT\0");
        put(&mut board, 148, 143);
        put(&mut board, 152, 143);
        put(&mut board, 156, 0);
        for index in [142, 144, 148, 152, 156] {
            let mut broken = board;
            broken[index] = 0x42;
            assert!(puzzle_board(&broken).is_err());
        }
    }

    fn skill_data() -> Data {
        let mut data = sample();
        data.tables.stats = (0..18)
            .map(|i| crate::tables::StatDef {
                name: format!("Stat {i}"),
                cost: [1; 6],
                powers: std::array::from_fn(|lv| if lv == 1 { vec![0, 0] } else { vec![] }),
            })
            .collect();
        data.tables.cards = [21, 24, 25, 26, 27, 28, 29, 30]
            .map(|id| crate::tables::CardDef {
                id,
                fixed_power: id,
                ..Default::default()
            })
            .into();
        data
    }

    #[test]
    fn mid_raid_slot_migrates_generated_skill_copies() -> Result<()> {
        use crate::campaign::{DeckCard, PlayedTurn, RaidState};

        let data = skill_data();
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let (_, mut progress) = slot(&data, &unpack(&office(), SLOT).unwrap(), &profile)?;
        let mut st = KaitouState::from_progress(&progress)?;
        st.reset_nav(Screen::InfiltrationWnd);
        st.campaign.levels[13] = 1;
        let stale = DeckCard {
            instance_id: "c_13_0".into(),
            card_id: 24,
            power: 24,
            enabled: false,
        };
        let active = DeckCard {
            enabled: true,
            ..stale.clone()
        };
        let injected = DeckCard {
            instance_id: "injected_1".into(),
            power: 4,
            ..active.clone()
        };
        let mut buffed = active.clone();
        buffed.power += 2;
        st.campaign.deck = vec![stale];
        st.campaign.raid = Some(RaidState {
            deck: vec![active.clone()],
            hand: vec![buffed, injected],
            discard: vec![active.clone()],
            played_history: vec![PlayedTurn {
                cards: vec![active],
                ..Default::default()
            }],
            ..Default::default()
        });
        progress.title_state = st.to_value()?;
        profile.save(1, String::new(), &progress)?;
        drop(profile);
        let profile = Profile::open(dir.path())?;
        let saved = data.load_slot(&profile, 1)?.unwrap();
        let c = KaitouState::from_progress(&saved.progress)?.campaign;
        let raid = c.raid.unwrap();
        for (card, power, enabled) in [
            (&c.deck[0], 26, false),
            (&raid.deck[0], 26, true),
            (&raid.hand[0], 28, true),
            (&raid.discard[0], 26, true),
            (&raid.played_history[0].cards[0], 26, true),
        ] {
            assert_eq!(card.instance_id, "c_13_0");
            assert_eq!(
                (card.card_id, card.power, card.enabled),
                (26, power, enabled)
            );
        }
        assert_eq!((raid.hand[1].card_id, raid.hand[1].power), (24, 4));
        Ok(())
    }

    #[test]
    fn skill_exclusions_survive_cold_load_and_rebuild() -> Result<()> {
        let data = skill_data();
        let ids = [21, 24, 25, 26, 27, 28, 29, 30];
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let mut raw = unpack(&office(), SLOT).unwrap();
        for i in 10..18 {
            put(&mut raw, COUNTERS + 4 * (100 + i), 1);
            put(&mut raw, STATS + 16 * i + 12, (1 + i as u32 % 2) << 12);
        }
        let (_, mut progress) = slot(&data, &raw, &profile)?;
        let check = |c: &crate::campaign::CampaignState| {
            assert_eq!(c.deck.len(), 16);
            for (i, (pair, id)) in c.deck.as_chunks::<2>().0.iter().zip(ids).enumerate() {
                assert_eq!(
                    pair.iter()
                        .map(|x| (x.card_id, x.power, x.enabled))
                        .collect::<Vec<_>>(),
                    [(id, id, false), (id, id, i % 2 == 0)]
                );
            }
        };
        let mut st = KaitouState::from_progress(&progress)?;
        check(&st.campaign);
        profile.save(1, String::new(), &progress)?;
        for (pair, id) in st
            .campaign
            .deck
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(21..=28)
        {
            for card in pair {
                card.card_id = id;
                // Undefined legacy IDs used the stat copy's power.
                card.power = if matches!(id, 22 | 23) { 0 } else { id };
            }
        }
        progress.title_state = st.to_value()?;
        profile.save(2, String::new(), &progress)?;
        drop(profile);
        let profile = Profile::open(dir.path())?;
        for n in [1, 2] {
            let saved = data.load_slot(&profile, n)?.unwrap();
            let mut c = KaitouState::from_progress(&saved.progress)?.campaign;
            check(&c);
            c.rebuild_deck(&data.tables);
            check(&c);
        }
        Ok(())
    }

    #[test]
    fn weekly_unvisited_pool_matches_import() -> Result<()> {
        use crate::{campaign::CampaignState, rules::run_rival_action_week, tables::BuildingDef};
        let mut data = sample();
        let mut raw = unpack(&office(), SLOT).unwrap();
        data.tables.treasures.push(crate::tables::TreasureDef {
            id: 1,
            ..Default::default()
        });
        put(&mut raw, TREASURES, 1);
        put(&mut raw, TREASURES + 4, 1);
        put(&mut raw, TREASURES + 8, 2);
        for (i, placed) in [0, 1, 0].into_iter().enumerate() {
            let id = i as i32 + 1;
            data.tables.buildings.push(BuildingDef {
                id,
                name: format!("Site {id}"),
                short_name: String::new(),
                sprite_id: 1,
                rank: 1,
                flag: 0,
                start: 0,
                end: -1,
                floors: 1,
                info_max: 3,
            });
            put(&mut raw, BUILDINGS + 48 * i, id as u32);
            put(&mut raw, BUILDINGS + 48 * i + 8, placed);
        }
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let (_, p) = slot(&data, &raw, &profile)?;
        let imported = KaitouState::from_progress(&p)?.campaign;
        let mut fresh = CampaignState::new(&data.tables);
        fresh.trea_slots.push(crate::rules::TreaSlot {
            tid: 1,
            state: 1,
            build_id: 2,
            ..Default::default()
        });
        assert_eq!(imported.buildings[1].placed_count, Some(1));
        assert_eq!(imported.buildings[1].info_max, 3);
        let mut old = serde_json::to_value(&fresh)?;
        for b in old["buildings"].as_array_mut().unwrap() {
            b.as_object_mut().unwrap().remove("placed_count");
        }
        for mut c in [fresh, imported, serde_json::from_value(old)?] {
            assert_eq!(c.buildings[1].visited, 0);
            c.buildings[0].rival_id = -1;
            c.buildings[2].visited = 1;
            let mut rng = aoi_core::vm::prng::Random::new(2);
            c.week = 1;
            run_rival_action_week(&mut c, &data.tables, &mut Default::default(), &mut rng);
            assert_eq!(c.buildings[1].rival_id, -1);
            assert_eq!(serde_json::to_value(&rng)?["index"], 1);
        }
        Ok(())
    }

    #[test]
    fn imported_calendar_matches_runtime_sync() -> Result<()> {
        let data = sample();
        let dir = tempfile::tempdir()?;
        let profile = Profile::open(dir.path())?;
        let raw = unpack(&office(), SLOT).unwrap();
        let (_, mut progress) = slot(&data, &raw, &profile)?;
        let state = KaitouState::from_progress(&progress)?;
        let mut runtime = aoi_core::vm::calc::Vars::default();
        state.campaign.sync_counters(&data.tables, &mut runtime);
        for (key, expected) in (30..=35).zip([0, 7, 1, 2, 3, 1]) {
            assert_eq!(progress.vm.vars.get((2, key)), expected, "import C{key}");
            assert_eq!(runtime.get((2, key)), expected, "runtime C{key}");
        }
        let mut mismatched = raw;
        put(&mut mismatched, COUNTERS + 31 * 4, 1);
        assert!(
            matches!(slot(&data, &mismatched, &profile), Err(e) if e.to_string()=="calendar_mismatch")
        );
        Ok(())
    }

    #[test]
    fn cold_extra_shows_imported_collections_without_loading_a_slot() -> Result<()> {
        let source = tempfile::tempdir()?;
        let dest = tempfile::tempdir()?;
        let mut opt = vec![0; OPTIONS];
        opt[488 + 11] = 1;
        put(&mut opt, 3008, 3);
        put(&mut opt, 3808, 7);
        fs::write(
            source.path().join(format!("{}.opt", CONFIG.name)),
            packed(&opt),
        )?;
        let open = || {
            let mut data = sample();
            data.tables.treasures.push(crate::tables::TreasureDef {
                desc: String::new(),
                id: 1,
                name: "Token".into(),
                rank: 1,
                category: "Test".into(),
                points: 10,
                growth_points: 0,
                seasons: [1; 6],
                placement_tags: "*".into(),
                placement_rank: 1,
                redistribute: true,
            });
            data.tables.trea_combos.push(crate::tables::TreaComboDef {
                id: 1,
                name: "Set".into(),
                points: 10,
                items: vec![],
                desc: String::new(),
            });
            GameSession::new(
                Box::new(data),
                Profile::open(dest.path())?,
                Default::default(),
                Default::default(),
            )
        };
        let mut first = open()?;
        let (report, _) = first.import_legacy_saves(source.path(), &ImportOptions::default())?;
        assert!(report.slots_imported.is_empty());
        drop(first);

        let mut cold = open()?;
        let mut click = |target: &str| {
            let step = cold.dispatch(aoi_core::session::SemanticAction {
                target: target.into(),
                ..Default::default()
            });
            assert!(step.diag.accepted, "{target}: {}", step.diag.reason);
            step.view.projection
        };
        click("logo:skip");
        click("open:extra");
        let treasures = click("extra:treasures");
        assert_eq!(treasures.values["owned"], 1);
        assert!(treasures.lists["treasure_page"][0].enabled);
        click("back");
        let combos = click("extra:combos");
        assert_eq!(combos.values["hits_0"], 7);
        Ok(())
    }

    #[test]
    fn imported_rotation_survives_reopen_and_merge() -> Result<()> {
        let source = tempfile::tempdir()?;
        let path = |suffix: &str| source.path().join(format!("{}{suffix}", CONFIG.name));
        let mut opt = vec![0; OPTIONS];
        for n in 0..8 {
            fs::write(path(&format!("A{n}.dat")), office())?;
        }
        let data = sample();
        for (import_options, counter) in [(false, 8), (true, 18)] {
            put(&mut opt, 0x68, counter);
            fs::write(path(".opt"), packed(&opt))?;
            let dest = tempfile::tempdir()?;
            let options = ImportOptions {
                import_options,
                ..Default::default()
            };
            let mut session = GameSession::new(
                Box::new(sample()),
                Profile::open(dest.path())?,
                Default::default(),
                Default::default(),
            )?;
            let (report, _) = session.import_legacy_saves(source.path(), &options)?;
            assert_eq!(report.options_imported, import_options);
            assert_eq!(report.slots_imported, (100..108).collect::<Vec<_>>());
            drop(session);
            let mut profile = Profile::open(dest.path())?;
            assert_eq!(profile.global.next_auto, 8);
            assert!(profile.load(108)?.is_none() && profile.load(109)?.is_none());
            let mut p = data.load_slot(&profile, 105)?.unwrap().progress;
            let mut st = KaitouState::from_progress(&p)?;
            st.screen = Screen::SaveLoadWnd;
            p.title_state = st.to_value()?;
            let view = crate::flow::project_session(
                &data,
                &p,
                &profile,
                &Default::default(),
                &Default::default(),
            );
            assert!(
                view.values["auto_summary"]
                    .as_str()
                    .unwrap()
                    .starts_with("自動 07\n")
            );
            let first = serde_json::to_value(profile.load(100)?)?;
            crate::script_flow::enter_office_with_autosave(&mut st, &mut p, &mut profile)?;
            assert_eq!(profile.load(108)?.unwrap().note, "Auto 8");
            assert_eq!(serde_json::to_value(profile.load(100)?)?, first);
            import(
                &data,
                source.path(),
                &mut profile,
                &options,
                &mut BTreeSet::new(),
            )?;
            assert_eq!(profile.global.next_auto, 9);
        }
        Ok(())
    }

    #[test]
    fn import_is_additive_and_slots_survive_reopen() -> Result<()> {
        let source = tempfile::tempdir()?;
        let dest = tempfile::tempdir()?;
        let path = |suffix: &str| source.path().join(format!("{}{suffix}", CONFIG.name));
        let mut red = vec![0; 16];
        red[..5].copy_from_slice(b"ARead");
        put(&mut red, 8, 1);
        put(&mut red, 12, 1);
        let mut row = [0; 56];
        wide(&mut row, "sample.box");
        put(&mut row, 48, 65);
        put(&mut row, 52, 67);
        red.extend(packed(&row));
        let mut opt = vec![0; OPTIONS];
        opt[488 + 45] = 1;
        opt[488 + 11] = 1;
        opt[20..24].copy_from_slice(&[2, 3, 4, 5]);
        opt[14] = 1;
        opt[5] = 3;
        opt[6] = 4;
        put(&mut opt, 168, 17);
        put(&mut opt, 0x68, 8);
        put(&mut opt, 3008, 2);
        put(&mut opt, 3012, 5);
        put(&mut opt, 2768, 4);
        let mut unsupported = office();
        put(&mut unsupported, 21 + COUNTERS + 20, 99);
        let files = [
            (".red", red),
            (".opt", packed(&opt)),
            ("00.dat", office()),
            ("A0.dat", office()),
            ("01.dat", vec![0; 20]),
            ("02.dat", unsupported),
        ];
        for (suffix, bytes) in &files {
            fs::write(path(suffix), bytes)?;
        }
        let mut p = Profile::open(dest.path())?;
        p.global
            .read
            .extend(["prior".into(), "sample.box/a#2".into()]);
        p.global.unlocked.insert("old".into());
        p.global.title_global = serde_json::json!({"loot_counts":{"1":7},"ng_plus_carryover":21});
        p.settings.fullscreen = true;
        for n in 0..3 {
            p.save(
                n,
                "keep".into(),
                &Progress {
                    checkpoint: Some("Title".into()),
                    ..Default::default()
                },
            )?;
        }
        let mut s = GameSession::new(
            Box::new(sample()),
            p,
            Default::default(),
            Default::default(),
        )?;
        let mut options = ImportOptions {
            import_options: true,
            ..Default::default()
        };
        let (r, view) = s.import_legacy_saves(source.path(), &options)?;
        assert_eq!((r.read_imported, r.unlocks_imported), (1, 2));
        assert_eq!(r.slots_imported, [100]);
        assert_eq!(r.slots_skipped[0].reason, "existing_slot");
        assert_eq!(s.observe().screen_rev, view.screen_rev);
        assert_eq!(s.settings().volumes, [20, 30, 40, 50]);
        assert_eq!(s.settings().muted, [true, false, false, false]);
        assert!(s.settings().fullscreen);
        assert_eq!((s.settings().text_speed, s.settings().auto_speed), (3, 65));
        options.overwrite_existing_slots = true;
        let (r, _) = s.import_legacy_saves(source.path(), &options)?;
        assert_eq!((r.read_imported, r.unlocks_imported), (0, 0));
        assert_eq!(r.slots_imported, [0, 100]);
        assert_eq!(r.slots_skipped[0].reason, "invalid_slot_data");
        assert_eq!(r.slots_skipped[1].reason, "unsupported_checkpoint");
        drop(s);
        let p = Profile::open(dest.path())?;
        assert_eq!(
            p.global.read,
            ["prior", "sample.box/a#2", "sample.box/a#3"]
                .map(String::from)
                .into()
        );
        assert!(p.global.unlocked.contains("old") && p.global.unlocked.contains("sample"));
        assert_eq!(p.global.next_auto, 0);
        assert_eq!(p.global.vars[&((68 << 16) | 45)], 1);
        let g: TitleGlobal = extension(&p.global.title_global)?;
        assert_eq!(
            (
                g.loot_counts[&1],
                g.loot_counts[&2],
                g.ng_plus_carryover,
                g.card_combo_counts[&1]
            ),
            (7, 5, 21, 4)
        );
        for n in [0, 100] {
            let mut save = sample().load_slot(&p, n)?.unwrap();
            let wire = serde_json::to_value(&save.progress)?;
            sample().prepare_progress(&mut save.progress)?;
            assert!(save.progress.runtime::<KaitouState>().is_some());
            assert_eq!(serde_json::to_value(&save.progress)?, wire);
            assert_eq!(save.progress.vm.vars.get((2, 80)), 23);
            assert_eq!(
                KaitouState::from_progress(&save.progress)?.screen,
                Screen::OfficeWnd
            );
        }
        for n in [1, 2] {
            assert_eq!(p.load(n)?.unwrap().note, "keep")
        }
        for (suffix, bytes) in files {
            assert_eq!(fs::read(path(suffix))?, bytes)
        }
        Ok(())
    }

    #[test]
    fn compressed_blocks_are_bounded() {
        for (method, src, expected) in [
            (1, &[2, 3, 1, 2][..], vec![1, 2, 1, 2, 1, 2]),
            (2, &[1, 7, 0, 1, 0, 4], vec![7; 5]),
        ] {
            let mut b = packed(src);
            b[20] = method;
            let n = expected.len();
            put(&mut b, 0, n as u32);
            put(&mut b, 8, n as u32);
            assert_eq!(unpack(&b, n), Some(expected));
            for i in 0..b.len() {
                assert!(unpack(&b[..i], n).is_none())
            }
        }
        assert!(range_decode(&[0; 259], 16).is_none());
        // Equal probability for one literal and the end marker.
        let mut encoded = vec![0; 256];
        encoded[255 - 42] = 1;
        encoded.extend(0x5000_0000u32.to_be_bytes());
        assert_eq!(range_decode(&encoded, 1), Some(vec![42]));
        assert!(range_decode(&encoded, 0).is_none());
    }
}
