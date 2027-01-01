use crate::adapter::Result;
use aoi_assets::vfs_mount::Overrides;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

const CONFIG: &str = "modern-aoi.toml";
const HD: &str = "modern-aoi/hd";
const SAVES: &str = "modern-aoi/saves";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UiLang {
    Zh,
    Ja,
    En,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphicsMode {
    Auto,
    Hd,
    Original,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PortableConfig {
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub title: Option<String>,
    pub ui_lang: Option<UiLang>,
    pub graphics: GraphicsMode,
    pub hd_path: Option<String>,
    pub translation: Option<String>,
    pub save_dir: Option<String>,
    pub streamer: bool,
}

fn schema_version<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u32, D::Error> {
    let version = u32::deserialize(d)?;
    validate_version(version).map_err(serde::de::Error::custom)?;
    Ok(version)
}

fn validate_version(version: u32) -> Result<()> {
    if version != 1 {
        return Err(format!("unsupported schema_version {version}, expected 1").into());
    }
    Ok(())
}

impl Default for PortableConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            title: None,
            ui_lang: None,
            graphics: GraphicsMode::Auto,
            hd_path: Some(HD.into()),
            translation: None,
            save_dir: Some(SAVES.into()),
            streamer: false,
        }
    }
}

pub fn load_config(base_dir: &Path) -> Result<PortableConfig> {
    match fs::read_to_string(base_dir.join(CONFIG)) {
        Ok(data) => Ok(toml::from_str(&data)?),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(PortableConfig::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn save_config(base_dir: &Path, cfg: &PortableConfig) -> Result<()> {
    validate_version(cfg.schema_version)?;
    // Refuse to replace a newer or incompatible file sharing this name.
    load_config(base_dir)?;
    let data = toml::to_string_pretty(cfg)?;
    let mut tmp = tempfile::NamedTempFile::new_in(base_dir)?;
    tmp.write_all(data.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(base_dir.join(CONFIG))?;
    Ok(())
}

pub fn default_config_toml() -> String {
    r#"# Leave title and ui_lang commented to detect the game and system language.
schema_version = 1
# title = "orbit"
# ui_lang = "en"  # zh, ja or en

# auto uses a valid HD pack when available. Other modes are hd and original.
graphics = "auto"
hd_path = "modern-aoi/hd"

# Omit for Japanese, or choose a file in modern-aoi/translations.
# translation = "example.tsv"
save_dir = "modern-aoi/saves"
streamer = false
"#
    .into()
}

#[derive(Debug, Serialize)]
pub struct TranslationFile {
    pub file: String,
    pub path: PathBuf,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct DiscoveredAssets {
    pub hd_dir: PathBuf,
    pub hd_available: bool,
    pub active_hd_dir: Option<PathBuf>,
    pub save_dir: PathBuf,
    pub active_tsv_path: Option<PathBuf>,
    pub available_translations: Vec<TranslationFile>,
}

fn is_tsv(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"))
        && path.is_file()
}

pub fn available_translations(base_dir: &Path) -> Vec<TranslationFile> {
    let dir = base_dir.join("modern-aoi/translations");
    let mut available_translations: Vec<_> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if !is_tsv(&path) {
                return None;
            }
            Some(TranslationFile {
                file: path.file_name()?.to_str()?.into(),
                label: path.file_stem()?.to_str()?.into(),
                path,
            })
        })
        .collect();
    available_translations.sort_by(|a, b| a.file.cmp(&b.file));
    available_translations
}

pub fn discover_assets(base_dir: &Path, cfg: &PortableConfig) -> DiscoveredAssets {
    let hd_dir = base_dir.join(cfg.hd_path.as_deref().unwrap_or(HD));
    let hd_available = hd_dir.join("manifest.tsv").is_file() && Overrides::open(&hd_dir).is_ok();
    let use_hd =
        cfg.graphics == GraphicsMode::Hd || (cfg.graphics == GraphicsMode::Auto && hd_available);
    let dir = base_dir.join("modern-aoi/translations");
    let available_translations = available_translations(base_dir);
    let active_tsv_path = cfg.translation.as_ref().and_then(|file| {
        [dir.join(file), base_dir.join(file)]
            .into_iter()
            .find(|p| is_tsv(p))
    });
    DiscoveredAssets {
        active_hd_dir: use_hd.then(|| hd_dir.clone()),
        hd_dir,
        hd_available,
        save_dir: base_dir.join(cfg.save_dir.as_deref().unwrap_or(SAVES)),
        active_tsv_path,
        available_translations,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_round_trip() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        assert_eq!(load_config(root)?, PortableConfig::default());
        assert_eq!(
            toml::from_str::<PortableConfig>(&default_config_toml())?,
            PortableConfig::default()
        );
        let mut cfg: PortableConfig =
            toml::from_str("ui_lang='ja'\ngraphics='original'\nstreamer=true")?;
        assert_eq!(cfg.ui_lang, Some(UiLang::Ja));
        save_config(root, &PortableConfig::default())?;
        save_config(root, &cfg)?;
        assert_eq!(load_config(root)?, cfg);
        cfg.schema_version = 2;
        assert!(save_config(root, &cfg).is_err());
        assert_eq!(load_config(root)?.schema_version, 1);
        for bad in [
            "schema_version=2",
            "graphics='bad'",
            "ui_lang='bad'",
            "typo=true",
        ] {
            fs::write(root.join(CONFIG), bad)?;
            assert!(load_config(root).is_err());
            assert!(save_config(root, &PortableConfig::default()).is_err());
            assert_eq!(fs::read_to_string(root.join(CONFIG))?, bad);
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn failed_replacement_preserves_config() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::write(root.join(CONFIG), "streamer=true")?;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(root.join(CONFIG))?;
        assert!(save_config(root, &PortableConfig::default()).is_err());
        assert_eq!(fs::read_to_string(root.join(CONFIG))?, "streamer=true");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        Ok(())
    }

    #[test]
    fn discovery() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let mut cfg = PortableConfig::default();
        let assets = discover_assets(root, &cfg);
        assert_eq!(assets.save_dir, root.join(SAVES));
        assert!(assets.active_hd_dir.is_none());
        let dir = root.join("modern-aoi/translations");
        fs::create_dir_all(&dir)?;
        for name in ["z.tsv", "a.tsv", "skip.txt"] {
            fs::write(dir.join(name), "")?;
        }
        let hd = root.join(HD);
        fs::create_dir_all(&hd)?;
        fs::write(hd.join("manifest.tsv"), "archive\tentry\tfile\n")?;
        cfg.translation = Some("z.tsv".into());
        let assets = discover_assets(root, &cfg);
        assert_eq!(assets.active_hd_dir, Some(hd.clone()));
        assert_eq!(assets.active_tsv_path, Some(dir.join("z.tsv")));
        assert_eq!(
            assets
                .available_translations
                .iter()
                .map(|t| t.file.as_str())
                .collect::<Vec<_>>(),
            ["a.tsv", "z.tsv"]
        );
        cfg.graphics = GraphicsMode::Original;
        assert!(discover_assets(root, &cfg).active_hd_dir.is_none());
        fs::write(hd.join("manifest.tsv"), "bad")?;
        cfg.graphics = GraphicsMode::Auto;
        assert!(!discover_assets(root, &cfg).hd_available);
        cfg.graphics = GraphicsMode::Hd;
        assert_eq!(discover_assets(root, &cfg).active_hd_dir, Some(hd));
        let file = root.join("other.tsv");
        fs::write(&file, "")?;
        for path in ["other.tsv".into(), file.to_string_lossy().into_owned()] {
            cfg.translation = Some(path);
            assert_eq!(
                discover_assets(root, &cfg).active_tsv_path.as_ref(),
                Some(&file)
            );
        }
        Ok(())
    }
}
