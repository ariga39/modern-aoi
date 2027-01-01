//! Resolve once at first dispatch, outside the loader lock. Never write settings.
use aoi_assets::profile::ScriptVm;
use serde::Deserialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize)]
#[serde(untagged)]
enum Layout {
    Wire(String),
    Fields(ScriptVm),
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    scale: Option<u8>,
    font: Option<String>,
    dialogue_scale: Option<i32>,
    hd_dir: Option<PathBuf>,
    text_map: Option<PathBuf>,
    script_vm: Option<Layout>,
    fullscreen: Option<bool>,
    diag_dir: Option<PathBuf>,
}
pub struct Config {
    pub hd: bool,
    pub font: Option<String>,
    pub dialogue_scale: i32,
    pub hd_dir: Option<PathBuf>,
    pub text_map: Option<PathBuf>,
    pub script_vm: Option<ScriptVm>,
    pub fullscreen: bool,
    pub diag_dir: Option<PathBuf>,
    pub harness: Option<String>,
    pub harness_ready: Option<PathBuf>,
    pub headless: bool,
    pub fast_present: bool,
    pub asset_catalog: Option<PathBuf>,
    pub game_dir: PathBuf,
    pub save_dir: Option<PathBuf>,
}
static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn init(dir: &Path) {
    CONFIG.get_or_init(|| resolve(dir, load(dir), |key| std::env::var_os(key)));
}
pub fn get() -> &'static Config {
    CONFIG.get_or_init(|| {
        resolve(Path::new(""), Settings::default(), |key| {
            std::env::var_os(key)
        })
    })
}
fn load(dir: &Path) -> Settings {
    std::fs::read_to_string(dir.join("modern-aoi.toml"))
        .ok()
        .and_then(|s| toml::from_str(s.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_default()
}
fn resolve(dir: &Path, file: Settings, env: impl Fn(&str) -> Option<OsString>) -> Config {
    let local = |p: PathBuf| dir.join(p);
    let path = |key: &str, value: Option<PathBuf>| {
        env(key)
            .map(PathBuf::from)
            .or_else(|| value.filter(|p| !p.as_os_str().is_empty()).map(local))
    };
    let enabled = |p: &PathBuf| !p.as_os_str().is_empty();
    let hd = if let Some(scale) = env("MODERN_AOI_2X") {
        scale == "1"
    } else if env("MODERN_AOI_HD_DIR").is_some() {
        true
    } else {
        file.scale.map_or_else(
            || {
                file.hd_dir
                    .as_ref()
                    .is_some_and(|p| !p.as_os_str().is_empty())
            },
            |v| v == 2,
        )
    };
    let harness = env("MODERN_AOI_HARNESS")
        .and_then(|v| v.into_string().ok())
        .filter(|s| !s.trim().is_empty());
    let text_map = path("MODERN_AOI_TEXT_MAP", file.text_map).filter(enabled);
    let font = (hd || (harness.is_some() && text_map.is_some())).then(|| {
        env("MODERN_AOI_FONT")
            .and_then(|v| v.into_string().ok())
            .or(file.font)
            .filter(|v| {
                !v.trim().is_empty() && !v.contains('\0') && v.trim().encode_utf16().count() < 32
            })
            .unwrap_or_else(|| "Microsoft YaHei UI".to_owned())
    });
    let dialogue_scale = env("MODERN_AOI_DIALOGUE_SCALE")
        .map_or(file.dialogue_scale, |v| v.to_str()?.parse().ok())
        .filter(|v| (100..=135).contains(v))
        .unwrap_or(118);
    let script_vm = match env("MODERN_AOI_SCRIPT_VM") {
        Some(v) => v.to_str().and_then(ScriptVm::decode),
        None => match file.script_vm {
            Some(Layout::Wire(s)) => ScriptVm::decode(&s),
            Some(Layout::Fields(v)) => v.valid().then_some(v),
            None => None,
        },
    };
    Config {
        hd,
        font,
        dialogue_scale,
        hd_dir: path("MODERN_AOI_HD_DIR", file.hd_dir),
        text_map,
        script_vm,
        fullscreen: env("MODERN_AOI_FULLSCREEN")
            .map_or(file.fullscreen.unwrap_or(false), |v| v == "1"),
        diag_dir: path("MODERN_AOI_DIAG_DIR", file.diag_dir).filter(enabled),
        harness,
        harness_ready: path("MODERN_AOI_HARNESS_READY", None).filter(enabled),
        fast_present: env("MODERN_AOI_FAST_PRESENT").is_some_and(|v| v == "1"),
        headless: env("MODERN_AOI_HEADLESS").is_some_and(|v| v == "1"),
        game_dir: dir.to_owned(),
        save_dir: path("MODERN_AOI_SAVE_DIR", None).filter(enabled),
        asset_catalog: path("MODERN_AOI_ASSET_CATALOG", None).filter(enabled),
    }
}

#[test]
fn local_file_and_environment() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let settings = |pairs: &[(&str, &str)]| {
        resolve(dir, load(dir), |k| {
            pairs.iter().find(|p| p.0 == k).map(|p| p.1.into())
        })
    };
    let stock = settings(&[]);
    assert!(!stock.hd && stock.font.is_none() && stock.diag_dir.is_none());
    assert!(stock.save_dir.is_none());
    assert!(settings(&[("MODERN_AOI_SAVE_DIR", "")]).save_dir.is_none());
    assert_eq!(
        settings(&[("MODERN_AOI_SAVE_DIR", "isolated")]).save_dir,
        Some(PathBuf::from("isolated"))
    );
    let path = dir.join("modern-aoi.toml");
    assert!(!path.exists());
    std::fs::write(
        &path,
        r#"scale=2
font="Local"
dialogue_scale=124
hd_dir="pack"
text_map="zh.tsv"
script_vm="557124c3:cc000:d334:150e:7f818:34:44:40"
fullscreen=true
diag_dir="logs""#,
    )
    .unwrap();
    let c = settings(&[]);
    assert!(c.hd && c.fullscreen);
    assert_eq!(c.dialogue_scale, 124);
    assert_eq!(c.font.as_deref(), Some("Local"));
    assert_eq!(c.hd_dir, Some(dir.join("pack")));
    assert_eq!(c.text_map, Some(dir.join("zh.tsv")));
    assert_eq!(c.diag_dir, Some(dir.join("logs")));
    assert_eq!(c.script_vm.unwrap().pc_offset, 0x40);
    let c = settings(&[
        ("MODERN_AOI_FONT", "Env"),
        ("MODERN_AOI_DIALOGUE_SCALE", "112"),
        ("MODERN_AOI_FULLSCREEN", "0"),
        ("MODERN_AOI_SCRIPT_VM", "invalid"),
        ("MODERN_AOI_TEXT_MAP", "env.tsv"),
    ]);
    assert_eq!(c.font.as_deref(), Some("Env"));
    assert_eq!(c.dialogue_scale, 112);
    assert!(!c.fullscreen && c.script_vm.is_none());
    assert_eq!(c.text_map, Some("env.tsv".into()));
    let map = "MODERN_AOI_TEXT_MAP";
    let diag = "MODERN_AOI_DIAG_DIR";
    let c = settings(&[(map, "")]);
    assert!(c.hd && c.text_map.is_none());
    assert_eq!(c.diag_dir, Some(dir.join("logs")));
    let c = settings(&[(diag, "")]);
    assert!(c.hd && c.diag_dir.is_none());
    assert_eq!(c.text_map, Some(dir.join("zh.tsv")));
    let c = settings(&[(map, "selected.tsv"), (diag, "session")]);
    assert_eq!(c.text_map, Some("selected.tsv".into()));
    assert_eq!(c.diag_dir, Some("session".into()));
    for scale in ["0", "1"] {
        let c = settings(&[("MODERN_AOI_2X", scale), (map, ""), (diag, "")]);
        assert_eq!(c.hd, scale == "1");
        assert!(c.text_map.is_none() && c.diag_dir.is_none());
    }
    std::fs::write(&path, "scale=2").unwrap();
    assert_eq!(settings(&[]).font.as_deref(), Some("Microsoft YaHei UI"));
    std::fs::write(&path, "scale=1\nhd_dir='pack'").unwrap();
    assert!(!settings(&[]).hd);
    assert!(settings(&[("MODERN_AOI_HD_DIR", "other")]).hd);
    std::fs::write(path, "scale=[").unwrap();
    assert!(!settings(&[]).hd);
}
