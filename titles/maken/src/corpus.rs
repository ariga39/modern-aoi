use super::{Data, host, tables};
use aoi_assets::vfs_mount::Mount;
use aoi_core::adapter::{AudioFormat::*, Corpus, Result, TitleConfig};

pub(crate) const BASES: &[&str] = &[
    "chipa", "chipb", "box", "std", "kao", "ev", "logo", "se", "bmdata", "bmap", "unit", "voice",
    "bgm", "obj", "testa", "testb",
];
pub const CONFIG: TitleConfig<Data> = TitleConfig {
    name: "Maken",
    mount: |dir| Ok(Mount::open(dir)?.with_ordered_patches("up", BASES)),
    load: Data::load,
    corpus: Corpus {
        detection_markers: &[
            ("obj", "init.box"),
            ("obj", "dungeon.obj"),
            ("box", "0m0.box"),
        ],
        scripts: &["box", "obj"],
        script_suffix: ".box",
        opcode: host::opcode,
        linear_script: None,
        named_events: tables::events,
        tables: &["obj"],
        table_suffix: ".obj",
        motions: &[],
        motion_suffix: ".txt",
        music: "bgm",
        playlist_suffix: ".asd",
        strategic: |_| false,
        reference: |_, _| Ok(None),
        verify_mount,
        audio: &[
            ("logo", ".wav", PcmWave),
            ("up110", ".wav", PcmWave),
            ("se", ".wav", PcmWave),
            ("chipa", ".wav", PcmWave),
            ("unit", ".wav", PcmWave),
            ("bmap", ".wav", PcmWave),
            ("bgm", ".ogg", OggVorbis),
            ("voice", ".aog", OggVorbis),
        ],
    },
};

fn verify_mount(m: &Mount) -> Result<()> {
    let maps = super::battle_map::load(m, &super::media::Catalog::load(m)?)?;
    let mut missing = 0;
    for board in maps.values() {
        missing += usize::from(board.background.is_none());
        for image in board.background.iter().chain([&board.raster]) {
            let (prefix, size) = m.read_prefix(&image.archive, &image.entry, 128)?;
            aoi_assets::agf::header_prefix(&prefix, size)?;
        }
    }
    let templates = usize::from(m.origin("bmdata", "bm_def.txt").is_some());
    println!(
        "Battle maps: {} numbered, {templates} templates, {missing} absent backgrounds",
        maps.len()
    );
    for id in ["ev", "voice"] {
        println!(
            "{id}: entries={}",
            m.entries().filter(|(a, _)| *a == id).count()
        );
    }
    let patches = m.overlay_archives("up");
    for &patch in &patches {
        let mut replacements = 0;
        let mut additions = 0;
        for (_, name) in m.entries().filter(|(a, _)| *a == patch) {
            let winner = m
                .find_ordered(
                    patches.iter().rev().copied().chain(BASES.iter().copied()),
                    name,
                )
                .ok_or("missing patch")?;
            if winner != patch {
                continue;
            }
            let origin = m.origin(winner, name).ok_or("missing origin")?;
            if let Some(base) = m.find_ordered(BASES.iter().copied(), name) {
                if m.origin(base, name) != Some(origin) {
                    return Err("wrong patch origin".into());
                }
                replacements += 1;
            } else {
                additions += 1;
            }
            m.read(winner, name)?;
        }
        println!("{patch}: overrides={replacements} additions={additions}");
    }
    for (a, n) in m
        .entries()
        .filter(|(a, n)| *a == "ev" && n.starts_with("ani") && n.ends_with(".txt"))
    {
        let file = format!("{}.agf", n.trim_end_matches(".txt"));
        let (prefix, size) = m.read_prefix(a, &file, 128)?;
        let header = aoi_assets::agf::header_prefix(&prefix, size)?;
        let [w, h] = header.cell.map(|v| v as usize);
        if w == 0 || h == 0 || !header.width.is_multiple_of(w) || !header.height.is_multiple_of(h) {
            return Err("invalid animation grid".into());
        }
        aoi_assets::spani::FrameList::parse(
            &m.read(a, n)?,
            ((header.width / w) * (header.height / h)).try_into()?,
        )?;
    }
    tables::load(m)?;
    Ok(())
}
