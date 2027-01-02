use super::*;
use aoi_core::blueprint::MediaId;
#[derive(Default)]
pub(super) struct Catalog {
    pub files: BTreeMap<String, String>,
    pub frames: BTreeMap<String, aoi_assets::spani::FrameList>,
    pub origins: BTreeMap<String, [f32; 2]>,
    pub music: BTreeMap<i32, String>,
    pub thumbnails: std::collections::BTreeSet<String>,
}

impl Catalog {
    pub fn load(m: &Mount) -> io::Result<Self> {
        let mut catalog = Self::default();
        for archive in m
            .overlay_archives("up")
            .into_iter()
            .rev()
            .chain(corpus::BASES.iter().copied())
        {
            for (_, name) in m.entries().filter(|(a, _)| *a == archive) {
                catalog
                    .files
                    .entry(name.to_owned())
                    .or_insert_with(|| archive.into());
            }
        }
        for (entry, archive) in &catalog.files {
            if entry.starts_with(['u', 'w'])
                && entry.ends_with(".agf")
                && m.origin("unit", entry).is_some()
            {
                let (prefix, len) = m.read_prefix(archive, entry, 128)?;
                let h = aoi_assets::agf::header_prefix(&prefix, len)?;
                let [w, height] = h.cell.map(|n| n as usize);
                let [x, y] = h.frame;
                let bad = || Error::new(InvalidData, "invalid unit grid");
                if w == 0
                    || height == 0
                    || x > h.width
                    || y > h.height
                    || !x.is_multiple_of(w)
                    || !y.is_multiple_of(height)
                {
                    return Err(bad());
                }
                let cols = (x / w).try_into().map_err(|_| bad())?;
                let rows = (y / height).try_into().map_err(|_| bad())?;
                catalog.frames.insert(
                    entry.clone(),
                    aoi_assets::spani::FrameList::grid(cols, rows)?,
                );
            }
        }
        for (a, n) in m.entries() {
            if a == "std" && n.ends_with(".agf") {
                let (prefix, total) = m.read_prefix(a, n, 128)?;
                catalog.origins.insert(
                    n.into(),
                    aoi_assets::agf::header_prefix(&prefix, total)?.origin,
                );
            }
            if a == "sam" {
                catalog.thumbnails.insert(n.into());
            }
            if a == "bgm" && n.ends_with(".asd") {
                let mut id = None;
                for line in std::str::from_utf8(&m.read(a, n)?)
                    .map_err(io::Error::other)?
                    .lines()
                    .map(str::trim)
                {
                    if let Some(s) = line
                        .strip_prefix("[ASTD_")
                        .and_then(|s| s.strip_suffix(']'))
                    {
                        id = Some(s.parse().map_err(io::Error::other)?);
                    } else if let Some(s) = line.strip_prefix("File = ") {
                        let file = s.to_ascii_lowercase();
                        if m.origin(a, &file).is_none() {
                            return Err(Error::new(InvalidData, "missing music file"));
                        }
                        catalog.music.insert(
                            id.take()
                                .ok_or(Error::new(InvalidData, "missing music id"))?,
                            file,
                        );
                    }
                }
            }
        }
        Ok(catalog)
    }
    pub fn motion(&self, id: &MediaId, reaction: bool) -> serde_json::Value {
        let frames = self.frames.get(&id.entry).map(|list| {
            let order = list.frames();
            if reaction {
                &order[order.len() / 2..]
            } else {
                order
            }
        });
        json!({"archive":id.archive,"entry":id.entry,"frames":frames})
    }

    pub fn sprite(&self, name: &str) -> Option<MediaId> {
        let entry = host::image(name);
        self.files
            .get(&entry)
            .map(|archive| screens::media(archive, &entry))
    }
    pub fn voice(&self, cue: &str) -> Option<String> {
        let stem = cue.strip_prefix('!').unwrap_or(cue).to_ascii_lowercase();
        let file = format!("{}.aog", stem.strip_suffix(".aog").unwrap_or(&stem));
        self.files.contains_key(&file).then_some(file)
    }
    pub fn route(&self, cmd: &mut AudioCmd) -> bool {
        match cmd.channel.as_str() {
            "se" => {
                let file = match cmd.cue.parse::<u32>() {
                    Ok(id) => format!("se{id:03}.wav"),
                    Err(_) => cmd.cue.to_ascii_lowercase(),
                };
                cmd.source = self.files.get(&file).cloned();
                cmd.cue = file;
                cmd.source.is_some()
            }
            "voice" => self.voice(&cmd.cue).is_some(),
            _ => true,
        }
    }
}
