use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub resources: PathBuf,
    pub data: PathBuf,
}
impl Paths {
    pub fn current() -> Result<Self> {
        let exe = std::env::current_exe()?;
        Self::resolve(
            exe.parent().context("无法定位程序目录")?,
            std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        )
    }
    pub fn resolve(dir: &Path, local: Option<PathBuf>) -> Result<Self> {
        if let Some(target) = dir.parent().filter(|p| p.ends_with("target"))
            && let Some(repo) = target
                .parent()
                .filter(|p| p.join("launcher/Cargo.toml").is_file())
        {
            return Ok(Self {
                resources: repo.into(),
                data: repo.join("run"),
            });
        }
        let mut data = dir.join("data");
        if writable(&data).is_err() {
            data = local
                .context("无法写入便携数据目录，且未设置 LOCALAPPDATA")?
                .join("modern-aoi");
            writable(&data)?;
        }
        Ok(Self {
            resources: dir.into(),
            data,
        })
    }
    pub fn diagnostics(&self, id: &str) -> PathBuf {
        self.data.join(format!("{id}-diag"))
    }
    pub fn latest_session(&self, id: &str) -> PathBuf {
        let root = self.diagnostics(id);
        std::fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with(&format!("{id}-")))
                    && crate::local(p).is_ok()
                    && p.join("session-meta.tsv").is_file()
            })
            .max()
            .unwrap_or(root)
    }
    pub(crate) fn session(&self, g: &crate::library::Game) -> Result<PathBuf> {
        use std::fs;
        let i = &g.install;
        let root = self.diagnostics(&i.id);
        crate::directory(&root)?;
        let mut t = Default::default();
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        let stamp = format!(
            "{}-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
            i.id, t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        );
        let mut dir = root.join(&stamp);
        for n in 1.. {
            match fs::create_dir(&dir) {
                Ok(()) => break,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    dir = root.join(format!("{stamp}-{n:06}"))
                }
                Err(e) => return Err(e.into()),
            }
        }
        let leaf = |p: &Option<PathBuf>| {
            p.as_ref()
                .and_then(|p| p.file_name())
                .map_or_else(|| "none".into(), |n| n.to_string_lossy().into_owned())
        };
        let backend = if i.engine == crate::detect::Engine::AcvD3d9 {
            "d3d9"
        } else if g.backend() == crate::library::Backend::Gdi {
            "gdi"
        } else {
            "d3d11"
        };
        let dpi = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() };
        let mut data = String::from("key\tvalue\n");
        for (k, v) in [
            ("version", env!("CARGO_PKG_VERSION").to_owned()),
            ("commit", env!("BUILD_REVISION").to_owned()),
            ("game_id", i.id.clone()),
            (
                "edition",
                i.edition.clone().unwrap_or_else(|| "unknown".into()),
            ),
            ("support", format!("{:?}", i.support())),
            ("hd_pack", leaf(&g.pack)),
            ("text_map", leaf(&g.map)),
            ("font", g.font.clone()),
            (
                "dialogue_scale",
                if backend == "d3d9" {
                    crate::profiles::find(&i.id)
                        .and_then(|p| p.dialogue_scale)
                        .unwrap_or(118)
                        .to_string()
                } else {
                    "n/a".into()
                },
            ),
            ("backend", backend.into()),
            ("fullscreen", g.fullscreen.to_string()),
            ("display_scale", format!("{}%", dpi * 100 / 96)),
            ("scene_scale", "2x".into()),
        ] {
            data.push_str(&format!(
                "{k}\t{}\n",
                aoi_assets::context::escape(&v.replace('\r', " "))
            ))
        }
        fs::write(dir.join("session-meta.tsv"), data)?;
        Ok(dir)
    }
    pub fn evidence(&self) -> PathBuf {
        if self.data == self.resources.join("run") {
            self.resources.join("target/launcher-evidence")
        } else {
            self.data.join("launcher-evidence")
        }
    }
}
fn writable(path: &Path) -> Result<()> {
    crate::directory(path)?;
    tempfile::NamedTempFile::new_in(path)?;
    Ok(())
}
