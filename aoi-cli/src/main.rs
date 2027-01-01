#![forbid(unsafe_code)]
mod audio;
mod scripts;
use aoi_assets::{obj, spact};
#[path = "../../aoi-gdext/src/registry.rs"]
pub mod registry;
use registry::{Game, TITLES, Title};
use std::{collections::BTreeMap, env, path::Path};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    let selected = if args.peek().is_some_and(|a| a == "--title") {
        args.next();
        Some(
            args.next()
                .and_then(|s| s.into_string().ok())
                .ok_or("missing title ID")?,
        )
    } else {
        None
    };
    let args: Vec<_> = args.collect();
    if selected.is_none() && args.len() == 1 && args[0] == "list-titles" {
        for (id, _) in TITLES {
            println!("{id}");
        }
        return Ok(());
    }
    let id = match selected.as_deref() {
        Some(id) => id,
        None if args.len() == 3 && args[0] == "corpus" && args[1] == "--game-dir" => {
            let id = registry::detect_title(Path::new(&args[2]))?;
            println!("detected title={id}");
            id
        }
        None => return Err("specify --title ID".into()),
    };
    let title = registry::lookup(id)?;
    if args.len() == 1
        && args[0] == "inspect"
        && let Title::Fixture(create) = title
    {
        let (bp, view) = aoi_core::session::preview(create())?;
        let errors = aoi_core::ui::contract::validate_blueprint_contract(&bp, &view);
        if !errors.is_empty() {
            return Err(format!("invalid blueprint: {errors:?}").into());
        }
        println!("{id}: {}", view.screen_id);
        return Ok(());
    }
    if args.len() == 3
        && args[0] == "corpus"
        && args[1] == "--game-dir"
        && let Title::Game(config) = title
    {
        return corpus(*config, Path::new(&args[2]));
    }
    Err(
        "usage: aoi-cli list-titles | [--title ID] corpus --game-dir DIR | --title FIXTURE inspect"
            .into(),
    )
}
fn corpus(config: &dyn Game, dir: &Path) -> Result<()> {
    let m = config.mount(dir)?;
    let spec = config.corpus();
    println!("{}: {} VF, {} VL", config.name(), m.volumes, m.lists);
    (spec.verify_mount)(&m)?;
    let mut tables = BTreeMap::new();
    let mut motions = BTreeMap::new();
    let bgm = scripts::playlist(&m, spec)?;
    let refs = bgm.len();
    let mut audit = scripts::Audit::default();
    audit.scan(&m, dir, &bgm, spec)?;
    audit.report(spec)?;
    let (boxes, scripts) = (audit.boxes, audit.scripts);
    for (a, n) in m.entries() {
        let read = || m.read(a, n);
        if n.ends_with(spec.table_suffix) {
            obj::Table::parse(&read()?).map_err(|e| format!("{a}/{n}: {e}"))?;
            *tables.entry(a).or_insert(0) += 1;
        } else if spec.motions.contains(&a) && n.ends_with(spec.motion_suffix) {
            spact::parse(&read()?).map_err(|e| format!("{a}/{n}: {e}"))?;
            *motions.entry(a).or_insert(0) += 1;
        }
    }
    println!(
        "BOX directories={boxes} entries={scripts}, OBJ={tables:?}, SpAct={motions:?}, playlist references={refs}"
    );
    if boxes == 0
        || scripts == 0
        || refs == 0
        || spec.tables.iter().any(|a| !tables.contains_key(a))
        || spec.motions.iter().any(|a| !motions.contains_key(a))
    {
        return Err("incomplete inventory".into());
    }
    for &(archive, extension, format) in spec.audio {
        let mut volumes = std::collections::BTreeSet::new();
        let wav = format == aoi_core::adapter::AudioFormat::PcmWave;
        let mut audit = audio::Audit::default();
        for (a, n) in m
            .entries()
            .filter(|(a, n)| *a == archive && n.ends_with(extension))
        {
            let origin = m.origin(a, n).ok_or("missing volume")?;
            volumes.insert(origin);
            audit
                .check(origin, m.read(a, n)?, wav)
                .map_err(|e| format!("{a}/{n}: {e}"))?;
        }
        println!(
            "{archive}: headers={} decoded to EOF={}",
            audit.headers, audit.decoded
        );
        let samples = if wav { audit.headers } else { volumes.len() };
        if audit.headers == 0 || audit.decoded != samples {
            return Err("incomplete audio inventory".into());
        }
    }
    println!(
        "unknown opcodes=0, operand errors=0, invalid branches=0, unresolved literals=0, skipped checks=0"
    );
    Ok(())
}

#[test]
fn registered_fixtures_boot_with_valid_contracts() -> Result<()> {
    let mut ids = std::collections::BTreeSet::new();
    for (id, _) in TITLES {
        assert!(ids.insert(*id));
        if let Title::Fixture(create) = registry::lookup(id)? {
            let (bp, view) = aoi_core::session::preview(create())?;
            assert_eq!(bp.screen_id, view.screen_id);
            assert!(aoi_core::ui::contract::validate_blueprint_contract(&bp, &view).is_empty());
        }
    }
    assert!(registry::lookup("unknown").is_err());
    Ok(())
}
