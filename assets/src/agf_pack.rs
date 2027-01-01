//! AGF source PNGs and 2x packs share one path-first manifest.
use crate::{
    agf,
    hd::{self, Operation},
    invalid,
};
use image::{Rgba, RgbaImage};
use std::{
    collections::HashSet,
    fmt::Write,
    fs,
    io::{Error, Result},
    path::Path,
};

fn neighbors(i: u32, max: u32) -> (u32, u32) {
    let p = i / 2;
    (
        p,
        if i % 2 == 0 {
            p.saturating_sub(1)
        } else {
            (p + 1).min(max - 1)
        },
    )
}

// Pixel-center 2x bilinear weights. Round coverage only once (also used in upscale.py).
fn taps(src: &RgbaImage, x: u32, y: u32) -> [(Rgba<u8>, u32); 4] {
    let (a, b) = neighbors(x, src.width());
    let (c, d) = neighbors(y, src.height());
    [
        (src[(a, c)], 9),
        (src[(b, c)], 3),
        (src[(a, d)], 3),
        (src[(b, d)], 1),
    ]
}
fn upscale(src: &RgbaImage) -> RgbaImage {
    RgbaImage::from_fn(src.width() * 2, src.height() * 2, |x, y| {
        let mut rgb = [0u32; 3];
        let mut sum = 0;
        for (p, weight) in taps(src, x, y) {
            let a = weight * u32::from(p[3]);
            sum += a;
            for i in 0..3 {
                rgb[i] += a * u32::from(p[i])
            }
        }
        if sum == 0 {
            return src[(x / 2, y / 2)];
        }
        let [r, g, b] = rgb.map(|c| ((c + sum / 2) / sum) as u8);
        Rgba([r, g, b, ((sum + 8) / 16) as u8])
    })
}

fn verify(src: &RgbaImage, path: &Path) -> Result<()> {
    let hd = hd::load_png(
        path,
        (src.width() * 2) as usize,
        (src.height() * 2) as usize,
    )
    .map_err(Error::other)?;
    for (x, y, p) in hd.enumerate_pixels() {
        let sum: u32 = taps(src, x, y)
            .iter()
            .map(|(q, w)| u32::from(q[3]) * w)
            .sum();
        if u32::from(p[3]) != (sum + 8) / 16 {
            return Err(Error::other(format!(
                "{}: wrong coverage at {x},{y}",
                path.display()
            )));
        }
    }
    Ok(())
}

pub fn all(game: &Path, out: &Path, op: Operation<'_>) -> Result<()> {
    let mut manifest = String::from(
        "archive\tentry\twidth\theight\tx\ty\tframe_w\tframe_h\tkey\tpath\tversion\tcrc32\talpha\treference\tfile\n",
    );
    let mut files = HashSet::new();
    if !matches!(op, Operation::Verify) {
        fs::create_dir_all(out)?
    }
    agf::visit(game, |group, name, _, mut image, base| {
        if let Some(base) = base {
            image.synthesize(base)?
        }
        let (w, h) = (image.width, image.height);
        let crc = crc32fast::hash(&image.bgra);
        let alpha = image.bgra.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
        let [x, y] = image.origin;
        let [fw, fh] = image.frame;
        let file = format!("{w}x{h}-{crc:08x}.png");
        let version = image.version;
        let reference = image.reference.as_deref().unwrap_or("");
        writeln!(manifest,
            "{group}\t{name}\t{w}\t{h}\t{x}\t{y}\t{fw}\t{fh}\tnone\t{group}/{name}\t{version}\t{crc:08x}\t{alpha}\t{reference}\t{file}"
        ).unwrap();
        if !files.insert(file.clone()) {
            return Ok(());
        }
        let path = out.join(&file);
        for pixel in image.bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2)
        }
        let src = RgbaImage::from_raw(w as u32, h as u32, image.bgra).ok_or_else(invalid)?;
        let tmp = path.with_extension("part");
        match op {
            Operation::Verify => return verify(&src, &path),
            Operation::Export => src
                .save_with_format(&tmp, image::ImageFormat::Png)
                .map_err(Error::other)?,
            Operation::Pack(None) => upscale(&src)
                .save_with_format(&tmp, image::ImageFormat::Png)
                .map_err(Error::other)?,
            Operation::Pack(Some(dir)) => {
                let input = dir.join(file);
                verify(&src, &input)?;
                fs::copy(input, &tmp)?;
            }
        }
        fs::rename(tmp, path)
    })?;
    if files.is_empty() {
        return Err(Error::other("No AGF images"));
    }
    let index = out.join("manifest.tsv");
    if matches!(op, Operation::Verify) {
        if fs::read_to_string(index)? != manifest {
            return Err(Error::other("Manifest differs from AGF sources"));
        }
        for item in fs::read_dir(out)? {
            let name = item?.file_name();
            let name = name.to_string_lossy();
            if name.to_ascii_lowercase().ends_with(".png") && !files.contains(name.as_ref()) {
                return Err(Error::other(format!("Unindexed PNG: {name}")));
            }
        }
    } else {
        let tmp = out.join("manifest.part");
        fs::write(&tmp, &manifest)?;
        fs::rename(tmp, index)?;
    }
    println!(
        "{} AGF entries, {} distinct PNGs",
        manifest.lines().count() - 1,
        files.len()
    );
    Ok(())
}
