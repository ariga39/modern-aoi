use crate::detect::Install;
use anyhow::{Result, ensure};

#[path = "../../acv/src/identity.rs"]
pub(crate) mod identity;
use identity::*;

pub const DLL: &str = "acv_d3d92";
pub const BACKUP: &str = "acv_d3d92_backup.dll";

pub fn is_proxy(bytes: &[u8]) -> Result<bool> {
    let pe = object::read::pe::PeFile32::parse(bytes)?;
    let exports = pe
        .export_table()?
        .ok_or_else(|| anyhow::anyhow!("Missing ACV exports"))?
        .exports()?;
    ensure!(
        exports.len() == 1
            && exports[0].ordinal.0 == 1
            && exports[0].name == Some(EXPORT)
            && exports[0].target.is_address(),
        "Unexpected ACV export table"
    );
    if ORIGINALS.contains(&digest(bytes).as_str()) {
        return Ok(false);
    }
    ensure!(
        bytes.windows(MARKER.len()).any(|s| s == MARKER),
        "Unrecognized ACV replacement"
    );
    Ok(true)
}

pub fn validate(game: &Install) -> Result<()> {
    ensure!(
        crate::detect::inspect(&game.dir).is_ok_and(|i| i.id == game.id
            && i.engine == crate::detect::Engine::AcvD3d9
            && i.exe == game.exe),
        "Unknown ACV installation"
    );
    Ok(())
}
