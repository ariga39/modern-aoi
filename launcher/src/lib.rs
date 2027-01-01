pub mod detect;
mod gen2;
pub mod library;
pub mod packs;
pub mod paths;
pub mod profiles;
pub mod runner;
pub mod translations;

use anyhow::{Result, ensure};
use std::{
    fs,
    io::ErrorKind,
    os::windows::fs::MetadataExt,
    path::{Component, Path},
};

pub fn local(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && !path.components().any(|c| c == Component::ParentDir),
        "路径无效 {}",
        path.display()
    );
    for p in path.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) => ensure!(
                m.file_attributes() & 0x400 == 0,
                "拒绝链接或重解析点 {}",
                p.display()
            ),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
pub fn tree(path: &Path) -> Result<()> {
    local(path)?;
    if path.is_dir() {
        for e in fs::read_dir(path)? {
            let e = e?;
            ensure!(
                e.metadata()?.file_attributes() & 0x400 == 0,
                "拒绝链接 {}",
                e.path().display()
            );
            if e.file_type()?.is_dir() {
                tree(&e.path())?
            }
        }
    }
    Ok(())
}
pub fn directory(p: &Path) -> Result<()> {
    local(p)?;
    fs::create_dir_all(p)?;
    Ok(())
}

#[cfg(test)]
mod tests;
