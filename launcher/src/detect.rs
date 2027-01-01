use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum Engine {
    #[serde(alias = "adm41")]
    Adm41,
    #[serde(alias = "adm40")]
    Adm40,
    D3D9,
    #[serde(alias = "acv_d3d9")]
    AcvD3d9,
    Native,
}
impl Engine {
    pub fn proxy(self) -> Option<&'static str> {
        match self {
            Self::Adm41 => Some("adm41"),
            Self::Adm40 => Some("adm40"),
            Self::AcvD3d9 => Some(crate::gen2::DLL),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Install {
    pub id: String,
    pub title: String,
    pub dir: PathBuf,
    pub exe: String,
    pub engine: Engine,
    pub ags: bool,
    #[serde(skip)]
    pub verified: bool,
    #[serde(skip)]
    pub edition: Option<String>,
    pub vfs: usize,
    pub save: Option<String>,
    pub expected: Option<usize>,
}
pub fn inspect(dir: &Path) -> Result<Install> {
    inspect_with(dir, crate::profiles::all())
}
pub(crate) fn inspect_with(dir: &Path, profiles: &[crate::profiles::Profile]) -> Result<Install> {
    crate::local(dir)?;
    let mut exes = vec![];
    let mut vfs = 0;
    let mut save = None;
    let mut dll = None;
    let mut ags = false;
    let mut d3d = false;
    for e in fs::read_dir(dir)? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let n = name.to_lowercase();
        if e.file_type()?.is_dir() {
            if n.ends_with(".sav") {
                save = Some(name)
            }
            continue;
        }
        match n.as_str() {
            "adm41.dll" => dll = Some(Engine::Adm41),
            "adm40.dll" => dll = Some(Engine::Adm40),
            "ags.dll" => ags = true,
            "d3d9.dll" => d3d = true,
            _ if n.ends_with(".vfs") => vfs += 1,
            _ if n.ends_with(".exe")
                && ![
                    "unins",
                    "setup",
                    "config",
                    "install",
                    "update",
                    "crashhandler",
                    "unitycrashhandler",
                    "uninst",
                    "dxsetup",
                ]
                .iter()
                .any(|s| n.starts_with(s)) =>
            {
                exes.push((
                    profiles.iter().any(|p| p.matches(&n)),
                    e.metadata()?.len(),
                    name,
                ))
            }
            _ => (),
        }
    }
    let exe = exes.into_iter().max().context("未找到游戏程序")?.2;
    crate::local(&dir.join(&exe))?;
    let profile = profiles.iter().find(|p| p.matches(&exe));
    let edition = profile
        .map(|p| p.identify(dir, &exe))
        .transpose()?
        .flatten();
    if edition.is_some() && profile.is_some_and(|p| p.engine == Engine::AcvD3d9) {
        dll = Some(Engine::AcvD3d9);
        ags = true;
    }
    if dll.is_none() && !d3d {
        let mut header = Vec::new();
        fs::File::open(dir.join(&exe))?
            .take(8 << 20)
            .read_to_end(&mut header)?;
        header.make_ascii_lowercase();
        d3d = header.windows(8).any(|s| s == b"d3d9.dll");
    }
    let title = dir
        .file_name()
        .context("请选择游戏目录")?
        .to_string_lossy()
        .into_owned();
    let mut game = Install {
        id: format!(
            "game-{:08x}",
            crc32fast::hash(dir.to_string_lossy().to_lowercase().as_bytes())
        ),
        title,
        dir: dir.into(),
        exe,
        engine: dll.unwrap_or(if d3d { Engine::D3D9 } else { Engine::Native }),
        ags,
        verified: false,
        edition: None,
        vfs,
        save,
        expected: None,
    };
    if let Some(p) = profile
        && (p.engine != Engine::AcvD3d9 || edition.is_some())
    {
        ensure!(dll.is_some(), "游戏文件不完整，缺少 ADM");
        game.id = p.id.clone();
        game.title = p.title.clone();
        game.save = p.save_dir.clone().or(game.save);
        game.expected = p.expected_assets;
        if let Some((e, verified)) = edition {
            game.edition = Some(e.name.clone());
            game.verified = verified
                && game.engine == p.engine
                && (p.engine == Engine::AcvD3d9 || (ags && vfs > 0));
        }
    }
    Ok(game)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    Verified,
    Experimental,
    Native,
}
impl Install {
    pub fn support(&self) -> Support {
        if self.engine.proxy().is_none() {
            Support::Native
        } else if self.verified {
            Support::Verified
        } else {
            Support::Experimental
        }
    }
}
