use crate::{
    detect::{Engine, Install, inspect},
    packs,
    paths::Paths,
    translations,
};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    D3d11,
    Gdi,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Game {
    #[serde(flatten)]
    pub install: Install,
    pub hd: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<Backend>,
    #[serde(default)]
    pub fullscreen: bool,
    pub packs: Vec<PathBuf>,
    pub pack: Option<PathBuf>,
    pub maps: Vec<PathBuf>,
    pub map: Option<PathBuf>,
    pub font: String,
    pub capture: bool,
}
impl Game {
    pub fn recommended_backend(&self) -> Backend {
        if let Some(b) = crate::profiles::find(&self.install.id).and_then(|p| p.default_backend) {
            return b;
        }
        match self.install.engine {
            Engine::Adm40 => Backend::Gdi,
            _ => Backend::D3d11,
        }
    }
    pub fn backend(&self) -> Backend {
        self.backend.unwrap_or_else(|| self.recommended_backend())
    }

    pub fn discover(&mut self, root: &Path) -> Result<()> {
        let id = &self.install.id;
        let pack_id = crate::profiles::pack_name(id);
        let default = root.join(format!("packs/{pack_id}-2x"));
        if default.is_dir() && !self.packs.contains(&default) {
            self.packs.push(default)
        }
        let dir = root.join("translations");
        if dir.is_dir() {
            for e in fs::read_dir(dir)? {
                let p = e?.path();
                if p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(&format!("{pack_id}-"))
                    && p.extension().is_some_and(|s| s == "tsv")
                    && !self.maps.contains(&p)
                {
                    self.maps.push(p)
                }
            }
        }
        Ok(())
    }
    pub fn cover(&self, data: &Path) -> Option<PathBuf> {
        let path = data.join(format!("covers/{}.png", self.install.id));
        if !path.exists() {
            packs::cover(self.pack.as_ref()?, &path).ok()?;
        }
        Some(path)
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct Library(pub Vec<Game>);
impl Library {
    pub fn load(paths: &Paths) -> Result<Self> {
        let path = paths.data.join("launcher-library.json");
        crate::local(&path)?;
        if path.try_exists()? {
            let mut lib: Self = serde_json::from_slice(&fs::read(path)?)?;
            for g in &mut lib.0 {
                ensure!(
                    g.install
                        .id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        && !g.install.id.is_empty(),
                    "游戏编号无效"
                );
                g.install.verified = g.install.engine.proxy().is_some()
                    && inspect(&g.install.dir).is_ok_and(|i| {
                        if i.id != g.install.id || i.engine != g.install.engine {
                            return false;
                        }
                        let verified = i.verified;
                        g.install = i;
                        verified
                    });
                g.hd &= g.install.verified;
                let first_acv = g.install.engine == Engine::AcvD3d9 && g.maps.is_empty();
                g.discover(&paths.resources)?;
                if first_acv && g.map.is_none() {
                    g.map = g
                        .maps
                        .iter()
                        .find(|m| {
                            m.ends_with(format!(
                                "{}-opening-zh.tsv",
                                crate::profiles::pack_name(&g.install.id)
                            ))
                        })
                        .cloned();
                }
            }
            return Ok(lib);
        }
        Ok(Self::default())
    }
    pub fn save(&self, paths: &Paths) -> Result<()> {
        let run = &paths.data;
        crate::directory(run)?;
        let path = run.join("launcher-library.json");
        crate::local(&path)?;
        let mut tmp = tempfile::NamedTempFile::new_in(run)?;
        serde_json::to_writer_pretty(&mut tmp, self)?;
        tmp.persist(path)?;
        Ok(())
    }
    pub fn add(&mut self, root: &Path, dir: &Path) -> Result<usize> {
        let install = inspect(dir)?;
        if let Some((i, g)) = self
            .0
            .iter()
            .enumerate()
            .find(|(_, g)| g.install.id == install.id)
        {
            ensure!(
                g.install
                    .dir
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&dir.to_string_lossy()),
                "已有同一游戏的其他安装目录"
            );
            return Ok(i);
        }
        let mut g = Game {
            install,
            hd: false,
            backend: None,
            fullscreen: false,
            packs: vec![],
            pack: None,
            maps: vec![],
            map: None,
            font: translations::default_font().into(),
            capture: false,
        };
        g.discover(root)?;
        g.pack = g.packs.first().cloned();
        g.hd = g.install.verified && g.pack.is_some();
        g.map = g
            .maps
            .iter()
            .find(|m| {
                m.ends_with(format!(
                    "{}-opening-zh.tsv",
                    crate::profiles::pack_name(&g.install.id)
                ))
            })
            .cloned();
        self.0.push(g);
        Ok(self.0.len() - 1)
    }
    pub fn scan(&mut self, root: &Path, parent: &Path) -> Result<usize> {
        crate::local(parent)?;
        let before = self.0.len();
        for e in fs::read_dir(parent)? {
            let e = e?;
            if e.file_type()?.is_dir() {
                let _ = self.add(root, &e.path());
            }
        }
        Ok(self.0.len() - before)
    }
}
