//! Immutable per-process catalog. External profiles replace a complete game by ID.
use crate::{
    detect::Engine,
    gen2::{
        self,
        identity::{ORIGINALS, digest},
    },
    library::Backend,
    local,
    paths::Paths,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::HashSet, fs, path::Path, sync::OnceLock};

#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub id: String,
    pub title: String,
    pub exe: String,
    pub engine: Engine,
    pub pack_name: String,
    pub save_dir: Option<String>,
    pub expected_assets: Option<usize>,
    pub default_backend: Option<Backend>,
    pub adm: Option<aoi_assets::profile::Adm>,
    pub script_vm: Option<aoi_assets::profile::ScriptVm>,
    pub dialogue_scale: Option<u32>,
    pub dialogue_tags: Option<Vec<String>>,
    pub editions: Vec<Edition>,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Edition {
    pub name: String,
    pub exe: Option<String>,
    pub ags_dll: String,
    pub ags_sha256: Option<String>,
    pub ags_timestamp: Option<u32>,
    pub ags_image_size: Option<u32>,
    pub acv_original_sha256: Option<String>,
    #[serde(default)]
    pub certified_files: Vec<Fingerprint>,
}
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    pub name: String,
    pub sha256: String,
}

fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
fn leaf(s: &str) -> bool {
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
}
fn hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}
fn matches_hash(dir: &Path, name: &str, hash: &str) -> bool {
    let path = dir.join(name);
    local(&path).is_ok() && fs::read(path).is_ok_and(|b| digest(&b).eq_ignore_ascii_case(hash))
}
impl Profile {
    fn parse(id: &str, data: &str) -> Result<Self> {
        let p: Self = toml::from_str(data)?;
        ensure!(
            p.id == id
                && slug(id)
                && slug(&p.pack_name)
                && !p.title.trim().is_empty()
                && !p.title.chars().any(char::is_control),
            "Invalid profile ID, title or pack name"
        );
        ensure!(
            p.engine.proxy().is_some()
                && !p.editions.is_empty()
                && leaf(&p.exe)
                && p.exe.to_ascii_lowercase().ends_with(".exe")
                && p.save_dir.as_deref().is_none_or(leaf)
                && p.expected_assets != Some(0),
            "Invalid executable, engine, asset count or save directory"
        );
        ensure!(
            p.dialogue_scale.is_none_or(|v| (100..=135).contains(&v))
                && p.dialogue_tags
                    .as_ref()
                    .is_none_or(|tags| tags.iter().all(|s| aoi_assets::dialogue_tag(s).is_some())),
            "Invalid dialogue settings"
        );
        ensure!(
            p.script_vm
                .is_none_or(|v| p.engine == Engine::AcvD3d9 && v.valid()),
            "Invalid ACV script VM layout"
        );
        ensure!(
            match p.engine {
                Engine::Adm40 | Engine::Adm41 => p.adm.as_ref().is_some_and(|layout| layout
                    .valid()
                    && layout.game == p.id
                    && (layout.game == "sounan") == (p.engine == Engine::Adm40)
                    && p.editions
                        .iter()
                        .any(|e| e.ags_timestamp == Some(layout.engine.timestamp)
                            && e.ags_image_size == Some(layout.engine.image_size))),
                _ => p.adm.is_none(),
            },
            "Invalid ADM layout or engine fingerprint"
        );
        let mut names = HashSet::new();
        for e in &p.editions {
            let exe = e.exe.as_deref().unwrap_or(&p.exe);
            ensure!(
                leaf(exe)
                    && exe.to_ascii_lowercase().ends_with(".exe")
                    && leaf(&e.name)
                    && names.insert(e.name.to_lowercase()),
                "Invalid or duplicate edition"
            );
            let mut files = HashSet::new();
            for f in &e.certified_files {
                ensure!(
                    leaf(&f.name) && hash(&f.sha256) && files.insert(f.name.to_ascii_lowercase()),
                    "Invalid or duplicate certification file"
                );
            }
            ensure!(e.ags_sha256.as_deref().is_none_or(hash), "Invalid AGS hash");
            if p.engine == Engine::AcvD3d9 {
                ensure!(
                    e.ags_sha256.is_some()
                        && e.ags_timestamp.is_none()
                        && e.ags_image_size.is_none()
                        && e.acv_original_sha256
                            .as_deref()
                            .is_some_and(|h| ORIGINALS.contains(&h)),
                    "ACV requires exact AGS and supported original renderer hashes"
                );
                let suffix = match e.ags_dll.to_ascii_lowercase().as_str() {
                    "ags4.dll" => "4",
                    "ags5.dll" => "5",
                    _ => anyhow::bail!("Unknown ACV engine DLL"),
                };
                ensure!(
                    files.is_empty()
                        || [
                            exe.to_ascii_lowercase(),
                            format!("aoi{suffix}.dll"),
                            format!("aoicmp{suffix}.dll"),
                            "pgsv.dll".into(),
                            "pgsvtd.dll".into()
                        ]
                        .iter()
                        .all(|s| files.contains(s)),
                    "Incomplete ACV certification"
                );
            } else {
                ensure!(
                    e.ags_dll.eq_ignore_ascii_case("AGS.dll")
                        && e.ags_timestamp.is_some_and(|n| n != 0)
                        && e.ags_image_size
                            .is_some_and(|n| n > 4096 && n.is_multiple_of(4096))
                        && e.acv_original_sha256.is_none(),
                    "ADM requires both AGS PE fields"
                );
            }
        }
        Ok(p)
    }
    pub fn matches(&self, exe: &str) -> bool {
        self.editions.iter().any(|e| {
            e.exe
                .as_deref()
                .unwrap_or(&self.exe)
                .eq_ignore_ascii_case(exe)
        })
    }
    pub fn identify(&self, dir: &Path, exe: &str) -> Result<Option<(&Edition, bool)>> {
        let mut candidate = None;
        for e in self.editions.iter().filter(|e| {
            e.exe
                .as_deref()
                .unwrap_or(&self.exe)
                .eq_ignore_ascii_case(exe)
        }) {
            let ags = dir.join(&e.ags_dll);
            local(&ags)?;
            let Ok(bytes) = fs::read(ags) else { continue };
            if e.ags_sha256
                .as_ref()
                .is_some_and(|h| !digest(&bytes).eq_ignore_ascii_case(h))
            {
                continue;
            }
            if let Some(hash) = &e.acv_original_sha256 {
                let renderer = dir.join("acv_d3d92.dll");
                let backup = dir.join(gen2::BACKUP);
                local(&renderer)?;
                local(&backup)?;
                let Ok(data) = fs::read(renderer) else {
                    continue;
                };
                if digest(&data) != *hash
                    && !(backup.is_file()
                        && gen2::is_proxy(&data)?
                        && digest(&fs::read(backup)?) == *hash)
                {
                    continue;
                }
            } else {
                let Ok(pe) = object::read::pe::PeFile32::parse(bytes.as_slice()) else {
                    continue;
                };
                let nt = pe.nt_headers();
                let le = object::LittleEndian;
                if Some(nt.file_header.time_date_stamp.get(le)) != e.ags_timestamp
                    || Some(nt.optional_header.size_of_image.get(le)) != e.ags_image_size
                {
                    continue;
                }
            }
            if (self.engine != Engine::AcvD3d9 || !e.certified_files.is_empty())
                && e.certified_files
                    .iter()
                    .all(|f| matches_hash(dir, &f.name, &f.sha256))
            {
                return Ok(Some((e, true)));
            }
            candidate.get_or_insert((e, false));
        }
        Ok(candidate)
    }
}

const EMBEDDED: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/profiles.rs"));
static CATALOG: OnceLock<Vec<Profile>> = OnceLock::new();
fn load(dirs: &[&Path]) -> Result<Vec<Profile>> {
    let mut profiles = EMBEDDED
        .iter()
        .map(|&(id, s)| Profile::parse(id, s).with_context(|| format!("Embedded profile {id}")))
        .collect::<Result<Vec<_>>>()?;
    for dir in dirs {
        local(dir)?;
        if !dir.try_exists()? {
            continue;
        }
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|s| s != "toml") {
                continue;
            }
            local(&path)?;
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .context("Invalid profile filename")?;
            let profile = Profile::parse(id, &fs::read_to_string(&path)?)
                .with_context(|| format!("Invalid profile {id}.toml"))?;
            profiles.retain(|p| p.id != id);
            profiles.push(profile);
        }
    }
    for (i, p) in profiles.iter().enumerate() {
        for e in &p.editions {
            let name = e.exe.as_deref().unwrap_or(&p.exe);
            ensure!(
                !profiles[..i].iter().any(|other| other.matches(name)),
                "Duplicate executable {name}"
            );
        }
    }
    Ok(profiles)
}
pub fn initialize(paths: &Paths) -> Result<()> {
    let exe = std::env::current_exe()?.with_file_name("profiles");
    let catalog = load(&[
        &paths.resources.join("profiles"),
        &exe,
        &paths.data.join("profiles"),
    ])?;
    CATALOG
        .set(catalog)
        .map_err(|_| anyhow::anyhow!("Profiles already initialized"))
}
pub fn all() -> &'static [Profile] {
    CATALOG.get_or_init(|| load(&[]).expect("Invalid embedded profile"))
}
pub fn find(id: &str) -> Option<&'static Profile> {
    all().iter().find(|p| p.id == id)
}
pub fn pack_name(id: &str) -> &str {
    find(id).map_or(id, |p| &p.pack_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn embedded_coverage() {
        let profiles = load(&[]).unwrap();
        assert_eq!(profiles.len(), 14);
        let acv: Vec<_> = profiles
            .iter()
            .filter(|p| p.engine == Engine::AcvD3d9)
            .collect();
        assert_eq!(acv.len(), 11);
        assert_eq!(
            acv.iter()
                .filter(|p| !p.editions[0].certified_files.is_empty())
                .count(),
            3
        );
        for p in profiles.iter().filter(|p| p.engine != Engine::AcvD3d9) {
            let layout = p.adm.as_ref().unwrap();
            assert_eq!(layout.buttons.len(), if p.id == "dragon" { 4 } else { 0 });
            assert_eq!(
                aoi_assets::profile::Adm::decode(&layout.encode()).as_ref(),
                Some(layout)
            );
        }
    }
    #[test]
    fn patch_override_and_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let data = include_str!("../../profiles/dragon.toml");
        let path = dir.join("dragon.toml");
        fs::write(dir.join("AGS.dll"), crate::tests::ags_header(123, 8192)).unwrap();
        let exe = &find("dragon").unwrap().exe;
        fs::write(dir.join(exe), []).unwrap();
        fs::write(dir.join("adm41.dll"), []).unwrap();
        fs::write(dir.join("etc.vfs"), []).unwrap();
        let support =
            |catalog: &[Profile]| crate::detect::inspect_with(dir, catalog).unwrap().support();
        assert_eq!(
            support(&load(&[]).unwrap()),
            crate::detect::Support::Experimental
        );
        let check = |catalog: Vec<Profile>| {
            catalog
                .iter()
                .find(|p| p.id == "dragon")
                .unwrap()
                .identify(dir, exe)
                .unwrap()
                .map(|(e, v)| (e.name.clone(), v))
        };
        assert_eq!(check(load(&[]).unwrap()), None);
        fs::write(&path,format!("{data}\n[[editions]]\nname='Patch'\nags_dll='AGS.dll'\nags_timestamp=123\nags_image_size=8192")).unwrap();
        let patched = load(&[dir]).unwrap();
        assert_eq!(support(&patched), crate::detect::Support::Verified);
        assert_eq!(check(patched), Some(("Patch".into(), true)));
        for bad in [
            "[".into(),
            data.replace("client =", "unknown_slot ="),
            data.replace("label = ", "label = '' #"),
            data.replace("dragon.sav", "../escape"),
            data.replace("ags_image_size", "wrong"),
            data.replace("dragon", "other"),
        ] {
            fs::write(&path, bad).unwrap();
            assert!(load(&[dir]).is_err());
        }
        let acv = include_str!("../../profiles/kaitou.toml");
        fs::write(&path, data).unwrap();
        let vm = dir.join("kaitou.toml");
        let layout = find("kaitou").unwrap().script_vm.unwrap();
        let changed = layout.dialogue_caller_rva + 4;
        let rewrite = |field: &str, value: u32| {
            let line = acv.lines().find(|l| l.starts_with(field)).unwrap();
            acv.replace(line, &format!("{field} = {value}"))
        };
        fs::write(&vm, rewrite("dialogue_caller_rva", changed)).unwrap();
        assert_eq!(
            load(&[dir])
                .unwrap()
                .iter()
                .find(|p| p.id == "kaitou")
                .unwrap()
                .script_vm
                .unwrap()
                .dialogue_caller_rva,
            changed
        );
        for invalid in [
            acv.replace("pc_offset", "typo"),
            rewrite("pc_offset", layout.buf_offset),
        ] {
            fs::write(&vm, invalid).unwrap();
            assert!(load(&[dir]).is_err());
        }
        assert!(Profile::parse("kaitou", &acv.replace("PgsvTd.dll", "other.dll")).is_err());
        assert!(Profile::parse("kaitou", &acv.replace(ORIGINALS[2], &"a".repeat(64))).is_err());
    }
}
