use crate::{Image, archive, decode};
pub use image::{Rgba, RgbaImage};
use std::{fs, path::Path};

// The runtime key and placement can change without changing the source art.
pub fn texture_name(w: usize, h: usize, pixels: &[u16]) -> String {
    let crc = crc32fast::hash(bytemuck::cast_slice(pixels));
    format!("{w}x{h}-{crc:08x}.png")
}

pub fn load_png(path: &Path, w: usize, h: usize) -> image::ImageResult<RgbaImage> {
    let reader = image::io::Reader::open(path)?;
    if reader.into_dimensions()? != (w as u32, h as u32) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "unexpected PNG dimensions",
        )
        .into());
    }
    Ok(image::open(path)?.into_rgba8())
}

pub fn rgb555(pixel: u16) -> u32 {
    let p = u32::from(pixel);
    let c = |n: u32| ((p >> n) & 31) * 255 / 31;
    (c(10) << 16) | (c(5) << 8) | c(0)
}

// Resample coverage separately so the key color cannot bleed into edges.
// Store opaque RGB even at keyed coordinates: the caller may disable the key.
fn upscale(img: &Image) -> RgbaImage {
    let w = img.width as u32;
    let h = img.height as u32;
    let mut source = RgbaImage::new(w, h);
    for (out, &p) in source.pixels_mut().zip(&img.pixels) {
        if Some(p & 0x7fff) != img.key {
            let [_, r, g, b] = rgb555(p).to_be_bytes();
            *out = Rgba([r, g, b, 255]);
        }
    }
    let mut hd =
        image::imageops::resize(&source, w * 2, h * 2, image::imageops::FilterType::Lanczos3);
    for (x, y, out) in hd.enumerate_pixels_mut() {
        let p = img.pixels[(y / 2) as usize * img.width + (x / 2) as usize];
        if Some(p & 0x7fff) == img.key || out[3] == 0 {
            let [_, r, g, b] = rgb555(p).to_be_bytes();
            *out = Rgba([r, g, b, 255]);
        } else {
            let a = u32::from(out[3]);
            for channel in &mut out.0[..3] {
                *channel = (u32::from(*channel) * 255 / a).min(255) as u8;
            }
            out[3] = 255;
        }
    }
    hd
}

pub fn pack(game: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(out)?;
    let mut manifest = String::new();
    for (vfs, name) in [
        ("ev", "ev001a0.iph"),
        ("st", "ta01a00.iph"),
        ("chip", "buil00a.iph"),
    ] {
        let bytes = fs::read(game.join(format!("{vfs}.vfs")))?;
        let (_, data) = archive(&bytes)?
            .into_iter()
            .find(|e| e.0 == name)
            .ok_or_else(|| format!("missing {name}"))?;
        let img = decode(data)?;
        let file = texture_name(img.width, img.height, &img.pixels);
        let path = out.join(&file);
        if !path.exists() {
            upscale(&img).save(&path)?;
        }
        load_png(&path, img.width * 2, img.height * 2)?;
        manifest.push_str(&format!("{name}\t{file}\n"));
    }
    fs::write(out.join("index.tsv"), &manifest)?;
    print!("{manifest}");
    Ok(())
}

pub fn save_frame(path: &Path, w: usize, frame: &[u32]) -> image::ImageResult<()> {
    let mut rgba = RgbaImage::new(w as u32, (frame.len() / w) as u32);
    for (dst, src) in rgba.pixels_mut().zip(frame) {
        let [_, r, g, b] = src.to_be_bytes();
        *dst = Rgba([r, g, b, 255]);
    }
    rgba.save(path)
}

pub fn save_bgra(path: &Path, w: u32, h: u32, bgra: &[u8]) -> image::ImageResult<()> {
    if w == 0
        || h == 0
        || (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(bgra.len())
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid BGRA frame dimensions",
        )
        .into());
    }
    let mut rgba = RgbaImage::new(w, h);
    for (dst, src) in rgba.pixels_mut().zip(bgra.as_chunks::<4>().0) {
        *dst = Rgba([src[2], src[1], src[0], 255]);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.part", std::process::id()));
    let file = fs::File::create_new(&tmp)?;
    let result = (|| {
        let mut writer = io::BufWriter::new(file);
        rgba.write_to(&mut writer, image::ImageFormat::Png)?;
        io::Write::flush(&mut writer)?;
        drop(writer);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

use std::{
    collections::HashSet,
    io::{self, Error},
    sync::Mutex,
    thread,
};

fn build_one(img: &Image, path: &Path, external: Option<&Path>) -> io::Result<()> {
    if let Some(file) = external.filter(|f| f.exists()) {
        load_png(file, img.width * 2, img.height * 2)
            .map_err(|e| Error::other(format!("{}: {e}", file.display())))?;
        if path.is_file() && fs::read(file)? == fs::read(path)? {
            return Ok(());
        }
        let tmp = path.with_extension("part");
        fs::copy(file, &tmp)?;
        return fs::rename(tmp, path);
    }
    if path.exists() {
        load_png(path, img.width * 2, img.height * 2).map_err(Error::other)?;
        return Ok(());
    }
    let tmp = path.with_extension("part");
    upscale(img)
        .save_with_format(&tmp, image::ImageFormat::Png)
        .map_err(Error::other)?;
    fs::rename(tmp, path)
}

#[derive(Clone, Copy)]
pub enum Operation<'a> {
    Export,
    Pack(Option<&'a Path>),
    Verify,
}

pub fn images(buf: &[u8]) -> io::Result<Vec<(String, &[u8])>> {
    Ok(archive(buf)?
        .into_iter()
        .filter(|(name, data)| {
            !data.is_empty()
                && name.rsplit_once('.').is_some_and(|(_, ext)| {
                    ext.eq_ignore_ascii_case("iph") || ext.eq_ignore_ascii_case("bmp")
                })
        })
        .collect())
}

pub fn archives(game: &Path) -> io::Result<Vec<std::path::PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(game)? {
        let p = entry?.path();
        if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("vfs")) && p.is_file() {
            use std::io::Read;
            let mut magic = [0; 4];
            if fs::File::open(&p)?.read_exact(&mut magic).is_ok() && magic == *b"VF\x01\x01" {
                paths.push(p);
            }
        }
    }
    // Preserve the published Dragon manifest order.
    paths.sort_by_key(|p| {
        (
            ["ev", "st", "chip", "map", "ani", "etc"]
                .iter()
                .position(|&x| p.file_stem() == Some(x.as_ref()))
                .unwrap_or(6),
            p.clone(),
        )
    });
    Ok(paths)
}

pub fn all(game: &Path, out: &Path, mode: Operation<'_>) -> io::Result<()> {
    if let Operation::Pack(Some(dir)) = mode
        && !dir.is_dir()
    {
        return Err(Error::other("external PNG directory not found"));
    }
    if !matches!(mode, Operation::Verify) {
        fs::create_dir_all(out)?;
    }
    let workers = thread::available_parallelism()?.get().min(8);
    let seen = Mutex::new(HashSet::new());
    let mut manifest =
        String::from("archive\tentry\twidth\theight\tx\ty\tframe_w\tframe_h\tkey\tfile\n");
    for path in archives(game)? {
        let group = path.file_stem().unwrap().to_string_lossy();
        let group = group.as_ref();
        let buf = fs::read(&path)?;
        let entries = images(&buf)?;
        if entries.is_empty() {
            continue;
        }
        let mut rows = thread::scope(|scope| -> io::Result<Vec<String>> {
            let mut tasks = Vec::new();
            for chunk in entries.chunks(entries.len().div_ceil(workers).max(1)) {
                let seen = &seen;
                tasks.push(scope.spawn(move || -> io::Result<Vec<String>> {
                    let mut rows = Vec::new();
                    for (name, bytes) in chunk {
                        if bytes.is_empty() {
                            continue;
                        }
                        let img = decode(bytes)
                            .map_err(|e| Error::other(format!("{group}/{name}: {e}")))?;
                        let file = texture_name(img.width, img.height, &img.pixels);
                        let key = img
                            .key
                            .map_or_else(|| "none".into(), |k| format!("{k:04x}"));
                        rows.push(format!(
                            "{group}\t{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{key}\t{file}\n",
                            img.width,
                            img.height,
                            img.origin[0],
                            img.origin[1],
                            img.tile[0],
                            img.tile[1]
                        ));
                        if !seen.lock().unwrap().insert(file.clone()) {
                            continue;
                        }
                        let path = out.join(&file);
                        match mode {
                            Operation::Verify => {
                                load_png(&path, img.width * 2, img.height * 2)
                                    .map_err(|e| Error::other(format!("{file}: {e}")))?;
                            }
                            Operation::Pack(external) => {
                                let input = external.map(|d| d.join(file));
                                build_one(&img, &path, input.as_deref())?;
                            }
                            Operation::Export => {
                                let tmp = path.with_extension("part");
                                img.write_png(fs::File::create(&tmp)?)?;
                                fs::rename(tmp, path)?;
                            }
                        }
                    }
                    Ok(rows)
                }))
            }
            let mut rows = Vec::new();
            for task in tasks {
                rows.extend(task.join().unwrap()?);
            }
            Ok(rows)
        })?;
        rows.sort();
        println!("{group}: {} images", rows.len());
        for row in rows {
            manifest.push_str(&row)
        }
    }
    let index = out.join("manifest.tsv");
    let seen = seen.into_inner().unwrap();
    if seen.is_empty() {
        return Err(Error::other("no images found"));
    }
    if matches!(mode, Operation::Verify) {
        if fs::read_to_string(index)? != manifest {
            return Err(Error::other("manifest differs from game archives"));
        }
        for entry in fs::read_dir(out)? {
            let name = entry?.file_name();
            let name = name.to_string_lossy();
            if name.to_ascii_lowercase().ends_with(".png") && !seen.contains(name.as_ref()) {
                return Err(Error::other(format!("unindexed PNG: {name}")));
            }
        }
    } else {
        fs::write(index, manifest)?;
    }
    println!("{} unique PNGs, {workers} workers", seen.len());
    Ok(())
}
