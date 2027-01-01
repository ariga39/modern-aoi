use super::{Data, host, tables};
use aoi_assets::vfs_mount::Mount;
use aoi_core::adapter::{AudioFormat::*, Corpus, Result, TitleConfig};

const BASES: &[&str] = &[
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
    tables::load(m)?;
    Ok(())
}
