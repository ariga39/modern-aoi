use super::*;
use aoi_assets::save_codec::unpack;
use aoi_core::adapter::{ImportOptions, ImportReport, SkippedSlot};
use campaign::{CampaignState, Carryover, Gear, Slot, Stock};
use std::{collections::BTreeSet, fs, path::Path};

const OPTIONS: usize = 184384;
const SLOT: usize = 330416;
const COUNTERS: usize = 0x25b38;
const FLAGS: usize = COUNTERS + 4000;
const INVALID: &str = "invalid_slot_data";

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
    if used > capacity || capacity != 1420 {
        return Err(INVALID.into());
    }
    let records = unpack(&bytes[16..], capacity * 56).ok_or(INVALID)?;
    for row in records.as_chunks::<56>().0.iter().take(used) {
        let archive = name(&row[..48])?.to_ascii_lowercase();
        let (from, to) = (word(row, 48), word(row, 52));
        if from > to {
            return Err(INVALID.into());
        }
        let Some(scripts) = data.program.get(&archive) else {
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

fn events(data: &Data, b: &[u8], width: usize, dest: &mut serde_json::Value) -> Result<()> {
    let count = word(b, width * 400);
    if count > 400 {
        return Err(INVALID.into());
    }
    for row in b[..width * count].chunks_exact(width) {
        let file = name(&row[..48])?.to_lowercase();
        let bits = |i| u64::from_le_bytes(row[i..i + 8].try_into().unwrap());
        let start = bits(width - 16);
        let end = bits(width - 8);
        // A partially entered event cannot be resumed at the office boundary.
        if width == 80 && start & !end != 0 {
            return Err("unsupported_script".into());
        }
        let Some(entries) = data.program.get(&file) else {
            continue;
        };
        for i in 0..entries.len().min(64) {
            for (key, mask) in [("started", start), ("complete", end)] {
                if mask & (1 << i) != 0 {
                    dest[format!("{file}/{i}")][key] = json!(true);
                }
            }
        }
    }
    Ok(())
}

fn settings(b: &[u8], profile: &mut Profile) -> Result<()> {
    let s = &mut profile.settings;
    if b[0x6408] > 2
        || [0x6411, 0x6415, 0x6416].iter().any(|&i| b[i] > 4)
        || b[0x641a..0x641f].iter().any(|&v| v > 15)
    {
        return Err("invalid original options".into());
    }
    s.fullscreen = b[0x6408] == 2;
    s.auto_save = b[0x640f] == 0;
    s.title_settings["alpha"] = json!(b[0x6411]);
    s.text_speed = b[0x6415];
    s.auto_speed = (5 - b[0x6416]) * 10;
    s.skip_all = b[0x6418] == 0;
    for i in 0..4 {
        s.volumes[i] = ((u16::from(b[0x641b + i]) * 100 + 7) / 15) as u8;
        s.muted[i] = b[0x641f + i] != 0;
    }
    let keys: Vec<_> = b[0x6466..0x647a]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|k| {
            let code = u16::from_le_bytes([k[0], k[1]]);
            let key = match code {
                0x48 => "Up",
                0x50 => "Down",
                0x4b => "Left",
                0x4d => "Right",
                0x47 => "Home",
                0x49 => "PageUp",
                0x53 => "Delete",
                0x52 => "Insert",
                0x4f => "End",
                0x51 => "PageDown",
                0x1c => "Enter",
                1 => "Escape",
                0x39 => "Space",
                0x1d => "Ctrl",
                0x0e => "Backspace",
                0x0f => "Tab",
                0x2a | 0x36 => "Shift",
                0x38 => "Alt",
                0x02..=0x0b => {
                    return "1234567890".get(usize::from(code - 2)..usize::from(code - 1));
                }
                0x10..=0x19 => {
                    return "QWERTYUIOP".get(usize::from(code - 16)..usize::from(code - 15));
                }
                0x1e..=0x26 => {
                    return "ASDFGHJKL".get(usize::from(code - 30)..usize::from(code - 29));
                }
                0x2c..=0x32 => {
                    return "ZXCVBNM".get(usize::from(code - 44)..usize::from(code - 43));
                }
                _ => return None,
            };
            Some(key)
        })
        .collect();
    s.key_bindings = Some(json!(keys));
    Ok(())
}

fn inventory(b: &[u8], carry: bool) -> Result<CampaignState> {
    let mut c = CampaignState::default();
    let (weapons, items, skills, pack, abilities, accessories, stock) = if carry {
        (0x652c, 0x6e8c, 0x74cc, 0x8dcc, 0x8ea8, 0x9058, 0x9068)
    } else {
        (
            0x27e8c, 0x287ec, 0x28f08, 0x28e2c, 0x2a808, 0x2aa00, 0x2aa10,
        )
    };
    for (base, count, bank) in [
        (weapons, 150, &mut c.weapons),
        (items, 100, &mut c.items),
        (skills, 400, &mut c.skills),
    ] {
        for row in b[base..][..count * 16].as_chunks::<16>().0 {
            let id = number(row, 0);
            if id == 0 {
                continue;
            }
            let level = number(row, 8);
            if level < 0 {
                return Err("invalid_level".into());
            }
            bank.insert(
                id,
                Gear {
                    owned: number(row, 4) != 0,
                    level,
                },
            );
        }
    }
    for row in b[stock..][..1200].as_chunks::<12>().0 {
        let id = number(row, 0);
        if id != 0 {
            let count = number(row, 4);
            let received = number(row, 8);
            if count < 0 || received < 0 {
                return Err("invalid_stock".into());
            }
            c.materials.insert(id, Stock { count, received });
        }
    }
    for (base, n) in [(pack, 6), (abilities, 12)] {
        for (i, row) in b[base..][..n * 36].as_chunks::<36>().0.iter().enumerate() {
            let id = number(row, 4);
            match number(row, 0) {
                0 | 2 => (),
                3 if i == 0 => c.special = Some(id),
                3 => c.pack.push(Slot::Weapon(id)),
                4 => c.pack.push(Slot::Item(id)),
                1 => c.abilities.push(Slot::Skill(id)),
                _ => return Err("unsupported_deck".into()),
            }
        }
    }
    for i in 0..4 {
        let id = number(b, accessories + 4 * i);
        if id != 0 {
            c.accessories.push(Slot::Item(id))
        }
    }
    let index = number(b, pack + 216);
    if (0..6).contains(&index) && number(b, pack + index as usize * 36) == 3 {
        c.equipped = Some(number(b, pack + index as usize * 36 + 4));
    } else {
        c.equipped = c.special
    }
    Ok(c)
}

fn carryover(b: &[u8]) -> Result<Carryover> {
    let mut variables = Vec::new();
    for row in b[0x29618..][..600].as_chunks::<12>().0 {
        let (tag, limit) = match number(row, 0) {
            0 => continue,
            1 => (2, 1000),
            2 => (0x42, 100),
            3 => (4, 5000),
            4 => (0x44, 1200),
            _ => return Err(INVALID.into()),
        };
        let i = word(row, 4);
        if i >= limit {
            return Err(INVALID.into());
        }
        variables.push(((tag, i as u16), number(row, 8)));
    }
    let counters = [
        50, 130, 131, 132, 133, 134, 135, 136, 139, 122, 123, 124, 125, 126, 127, 110, 52, 54, 111,
        53, 55, 128, 129,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, key)| (key, number(b, 0x64d0 + i * 4)))
    .collect();
    Ok(Carryover {
        campaign: inventory(b, true)?,
        variables,
        counters,
    })
}

fn globals(data: &Data, b: &[u8], profile: &mut Profile) -> Result<()> {
    if number(b, 0x2c8c0) != i32::MAX {
        return Err("invalid original options".into());
    }
    let g = &mut profile.global;
    if !g.vars.contains_key(&((0x42 << 16) | 4)) {
        g.next_auto = (word(b, 0x2c8d0) % 10) as u8;
    }
    for i in 0..100 {
        let n = number(b, 0x2c8c0 + 4 * i);
        if n != 0 {
            g.vars.entry(0x42 << 16 | i as u32).or_insert(n);
        }
    }
    for (i, &v) in b[0x2ca50..0x2cf00].iter().enumerate() {
        if v != 0 {
            g.vars.insert(0x44 << 16 | i as u32, 1);
        }
    }
    events(data, b, 64, &mut g.title_global["events"])?;
    for row in b[0x29870..][..3600].as_chunks::<12>().0 {
        let id = number(row, 0);
        let count = number(row, 8);
        if id > 0 && count > 0 {
            let old = &mut g.title_global["units"][id.to_string()];
            *old = json!(count.max(old.as_i64().unwrap_or_default() as i32));
        }
    }
    if b[0x2ca5e] != 0 && g.title_global["carryover"].is_null() {
        g.title_global["carryover"] = json!(carryover(b)?);
    }
    if b[0x2ca5a] != 0 {
        g.unlocked.insert(SEEN.into());
    }
    for panel in ["ExtraCG", "ExtraEvnt", "ExtraUnit"] {
        for item in data.extras(panel, profile, &StreamerPolicy::default()) {
            if item.enabled {
                profile
                    .global
                    .unlocked
                    .insert(format!("{panel}/{}", item.instance_id));
            }
        }
    }
    Ok(())
}

fn slot(data: &Data, b: &[u8], profile: &Profile) -> Result<(String, Progress)> {
    if number(b, COUNTERS) != i32::MAX || number(b, COUNTERS + 8) <= 0 {
        return Err(INVALID.into());
    }
    if number(b, COUNTERS + 20) != 1 {
        return Err("unsupported_checkpoint".into());
    }
    let mut p = Progress {
        route: "Start".into(),
        checkpoint: Some("Office".into()),
        boundary: Boundary::End,
        title_state: json!({
            "route":"Start",
            "day_started":true,
            "global_events":profile.global.title_global["events"],
            "carryover":profile.global.title_global["carryover"]
        }),
        ..Default::default()
    };
    p.vm.vars.global.clone_from(&profile.global.vars);
    events(data, b, 80, &mut p.title_state["events"])?;
    for (i, row) in b[32004..][..2400].as_chunks::<48>().0.iter().enumerate() {
        let archive = name(row)?.to_lowercase();
        if data.program.contains_key(&archive) {
            p.vm.boxes.insert(i as i32, archive);
        }
    }
    for i in 0..1000 {
        let v = number(b, COUNTERS + 4 * i);
        if v != 0 {
            p.vm.vars.set((2, i as u16), v);
        }
    }
    for (i, &v) in b[FLAGS..FLAGS + 5000].iter().enumerate() {
        if v != 0 {
            p.vm.vars.set((4, i as u16), 1);
        }
    }
    p.vm.rng = aoi_core::vm::prng::Random::new(flow::number(&p, 6) as u32);
    let track = flow::number(&p, 4);
    if data.media.music.contains_key(&track) {
        p.vm.bgm = Some(track);
    }
    let mut campaign = inventory(b, false)?;
    if data.by_id("unit.obj", 1).is_some() {
        campaign.units.insert(0, 1);
    }
    for row in b[0x307b0..][..64 * 8].as_chunks::<8>().0 {
        if number(row, 0) > 0 {
            campaign.visits.insert(number(row, 0), number(row, 4));
        }
    }
    for row in b[0x304b0..][..64 * 12].as_chunks::<12>().0 {
        if number(row, 0) > 0 {
            campaign.training.insert(number(row, 0), number(row, 8));
        }
    }
    if let Some(table) = data.tables.get("quest.obj") {
        let index: BTreeMap<_, _> = table
            .rows()
            .enumerate()
            .map(|(i, r)| ([1, 2, 3].map(|col| campaign::int(r, col)), i))
            .collect();
        for row in b[0x2aec0..][..500 * 44].as_chunks::<44>().0 {
            let status = number(row, 20);
            if matches!(status, 1 | 2)
                && let Some(&i) = index.get(&[number(row, 0), number(row, 4), number(row, 8)])
            {
                campaign.quests.insert(i, status);
            }
        }
    }
    campaign.store(&mut p.title_state);
    Ok((name(&b[FLAGS + 5000..FLAGS + 5042])?, p))
}

pub(super) fn import(
    data: &Data,
    source: &Path,
    profile: &mut Profile,
    options: &ImportOptions,
    read: &mut BTreeSet<String>,
) -> Result<ImportReport> {
    let mut report = ImportReport::default();
    let path = |suffix: &str| source.join(format!("Maken{suffix}"));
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
    for n in (0u8..90).chain(100..110) {
        let file = if n < 90 {
            path(&format!("{n:02}.dat"))
        } else {
            path(&format!("A{}.dat", n - 100))
        };
        if !file.try_exists()? {
            continue;
        }
        found = true;
        let result = (|| -> Result<_> {
            if !options.overwrite_existing_slots && profile.load(n)?.is_some() {
                return Err("existing_slot".into());
            }
            let bytes = read_file(&file)?.ok_or(INVALID)?;
            let raw = unpack(&bytes, SLOT).ok_or(INVALID)?;
            slot(data, &raw, profile)
        })();
        match result {
            Ok((note, p)) => {
                profile.save(n, note, &p)?;
                report.slots_imported.push(n);
            }
            Err(e) => {
                let reason = match e.to_string().as_str() {
                    "existing_slot"
                    | "unsupported_checkpoint"
                    | "unsupported_script"
                    | "invalid_stock"
                    | "invalid_level"
                    | "unsupported_deck" => e.to_string(),
                    _ => INVALID.into(),
                };
                report.slots_skipped.push(SkippedSlot { slot: n, reason });
            }
        }
    }
    if !found {
        return Err("no original saves".into());
    }
    Ok(report)
}
