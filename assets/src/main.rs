use aoi_assets::{archive, decode};
use std::{
    env, fs,
    io::{Error, ErrorKind, Result},
};
fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    use aoi_assets::hd::Operation::*;
    if let [cmd, game, out, rest @ ..] = args.as_slice()
        && matches!(
            cmd.as_str(),
            "export-agf" | "export-all" | "pack2x" | "pack2x-all" | "verify2x"
        )
    {
        let root = std::path::Path::new(game);
        let op = match (cmd.as_str(), rest) {
            ("export-all" | "export-agf", []) => Export,
            ("pack2x" | "pack2x-all", []) => Pack(None),
            ("pack2x" | "pack2x-all", [dir]) => Pack(Some(dir.as_ref())),
            ("verify2x", []) => Verify,
            _ => return Err(Error::other("Unexpected pack arguments")),
        };
        if cmd == "export-agf" || aoi_assets::vf2::detected(root)? {
            return aoi_assets::agf_pack::all(root, out.as_ref(), op);
        }
        if cmd == "pack2x" && rest.is_empty() {
            return aoi_assets::hd::pack(root, out.as_ref())
                .map_err(|e| Error::other(e.to_string()));
        }
        return aoi_assets::hd::all(root, out.as_ref(), op);
    }
    if let [cmd, dirs @ ..] = args.as_slice()
        && cmd == "verify-vf2"
        && !dirs.is_empty()
    {
        let mut total = (0, 0);
        for dir in dirs {
            let path = std::path::Path::new(dir);
            let (v, l) =
                aoi_assets::vf2::verify(path).map_err(|e| Error::other(format!("{dir}: {e}")))?;
            if v == 0 {
                return Err(Error::other("No volumes"));
            }
            println!(
                "{:?}: {v} VFS, {l} VFL",
                path.file_name().unwrap_or_default()
            );
            total.0 += v;
            total.1 += l;
        }
        println!("Total: {} VFS, {} VFL", total.0, total.1);
        return Ok(());
    }
    if let [cmd, game, capture, out] = args.as_slice()
        && cmd == "extract-text"
    {
        return aoi_assets::script::extract(game.as_ref(), capture.as_ref(), out.as_ref());
    }
    if let [cmd, game, out, captures @ ..] = args.as_slice()
        && cmd == "extract-script"
    {
        let paths: Vec<_> = captures.iter().map(std::path::Path::new).collect();
        return aoi_assets::script::extract_script(game.as_ref(), out.as_ref(), &paths);
    }
    if matches!(
        args.first().map(String::as_str),
        Some("extract-script" | "extract-text")
    ) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "usage: aoi-assets extract-script GAME OUT_DIR [CAPTURE ...] or extract-text GAME CAPTURE OUT_DIR",
        ));
    }
    let bytes;
    let (data, out) = match args.as_slice() {
        [file, out] => {
            bytes = fs::read(file)?;
            (bytes.as_slice(), out)
        }
        [file, name, out] => {
            bytes = fs::read(file)?;
            let (_, entry) = archive(&bytes)?
                .into_iter()
                .find(|(n, _)| n.eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    Error::new(ErrorKind::NotFound, format!("missing VFS entry {name}"))
                })?;
            (entry, out)
        }
        _ => {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "usage: aoi-assets FILE [VFS_ENTRY] OUT.png or aoi-assets pack2x GAME OUT_DIR",
            ));
        }
    };
    let img = decode(data)?;
    img.write_png(fs::File::create_new(out)?)?;
    println!(
        "{}x{} origin={:?} tile={:?} key={:x?} transparent={} high_bit={} -> {}",
        img.width,
        img.height,
        img.origin,
        img.tile,
        img.key,
        img.pixels
            .iter()
            .filter(|&&p| Some(p & 0x7fff) == img.key)
            .count(),
        img.pixels.iter().filter(|&&p| p >= 32768).count(),
        out
    );
    Ok(())
}
