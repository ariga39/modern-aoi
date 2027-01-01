use super::{Data, host};
use aoi_assets::{agf, vfs_mount::Mount};
use aoi_core::{
    adapter::{AudioFormat, Corpus, Result, TitleConfig},
    vm::{Instruction, Opcode, Value},
};
const PATCH_PREFIX: &str = "up";
pub const CONFIG: TitleConfig<Data> = TitleConfig {
    name: "Kaitou",
    mount: |dir| Mount::open(dir)?.with_numeric_overlays(PATCH_PREFIX),
    load: Data::load,
    corpus: Corpus {
        named_events: |_| Ok(Default::default()),
        detection_markers: &[
            ("box", "pro.box"),
            ("obj", "calend.obj"),
            ("chipa", "bupos.obj"),
        ],
        table_suffix: ".obj",
        motion_suffix: ".txt",
        playlist_suffix: ".asd",
        script_suffix: ".box",
        verify_mount,
        opcode: host::opcode,
        strategic: |op| matches!(op,Opcode::Host(h) if h.byte>=0x94||h.byte==0x82),
        reference,
        music: "bgm",
        scripts: &["box"],
        linear_script: Some("pro.box"),
        tables: &["obj", "chipa", "unit"],
        motions: &["chipb", "unit"],
        audio: &[
            ("se", ".wav", AudioFormat::PcmWave),
            ("logo", ".wav", AudioFormat::PcmWave),
            ("unit", ".wav", AudioFormat::PcmWave),
            ("bgm", ".ogg", AudioFormat::OggVorbis),
            ("voice", ".aog", AudioFormat::OggVorbis),
        ],
    },
};
fn verify_mount(m: &Mount) -> Result<()> {
    let overlays = m.overlay_archives(PATCH_PREFIX);
    let mut winners = std::collections::BTreeMap::new();
    for &patch in &overlays {
        for (_, name) in m.entries().filter(|(a, _)| *a == patch) {
            agf::decode(&m.read(patch, name)?)?;
            winners.insert(name, patch);
        }
    }
    println!("patch winners: {}", winners.len());
    for (name, patch) in winners {
        let mut bases = m
            .entries()
            .filter(|(a, n)| !overlays.contains(a) && *n == name);
        let (a, _) = bases.next().ok_or("missing patch base")?;
        if bases.next().is_some() || m.origin(a, name) != m.origin(patch, name) {
            return Err("invalid patch mapping".into());
        }
    }
    if m.lists == 0 || m.volumes <= overlays.len() {
        return Err("incomplete volume inventory".into());
    }
    let (_, sample) = m
        .entries()
        .find(|(a, n)| *a == "ev" && n.ends_with(".agf") && m.origin("sam", n).is_some())
        .ok_or("missing shared image")?;
    for (archive, expected) in [("ev", (1280, 720)), ("sam", (200, 113))] {
        let image = agf::decode(&m.read(archive, sample)?)?;
        println!("{archive}: {}x{}", image.width, image.height);
        if (image.width, image.height) != expected {
            return Err("unexpected image dimensions".into());
        }
    }
    Ok(())
}
fn reference(m: &Mount, op: &Instruction) -> Result<Option<(&'static str, bool)>> {
    use Opcode::*;
    let value = |i: usize| &op.operands[i].value;
    let text = |i: usize| match value(i) {
        Value::Text(s) => Ok(s.as_str()),
        _ => Err("expected literal"),
    };
    Ok(Some(match op.opcode {
        Bgset | Bgseto => ("background", m.origin("ev", text(0)?).is_some()),
        Chset | Chseto => ("character", m.origin("std", text(0)?).is_some()),
        Host(h) if h.byte == 0xa0 => (
            "building",
            m.origin("build", text(0)?).is_some() || m.origin("ev", text(0)?).is_some(),
        ),
        Name if !matches!(value(1), Value::Omitted) => {
            let stem = text(1)?.strip_prefix('!').ok_or("expected voice cue")?;
            ("voice", m.origin("voice", &format!("{stem}.aog")).is_some())
        }
        Se | Spset | Spseto | Evntrnd => return Err("unclassified reference".into()),
        _ => return Ok(None),
    }))
}
