//! Read-only VF/VL mount. Split volumes are private to their logical archive.
use crate::{
    check, invalid,
    vf2::{Entry, Index},
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Result, Seek, SeekFrom},
    path::{Path, PathBuf},
};

fn normalize(s: &str) -> String {
    s.replace('\\', "/").to_lowercase()
}
fn safe(s: &str) -> bool {
    !s.contains([':', '\\', '\0']) && s.split('/').all(|p| !matches!(p, "" | "." | ".."))
}

#[derive(Clone)]
struct Source {
    path: PathBuf,
    entry: Entry,
}
type Archive = BTreeMap<String, Source>;
#[derive(Clone)]
pub struct Mount {
    archives: BTreeMap<String, Archive>,
    pub volumes: usize,
    pub lists: usize,
}
impl Mount {
    pub fn open(dir: &Path) -> Result<Self> {
        let mut physical = BTreeMap::new();
        let mut lists = BTreeMap::new();
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            let ext = path.extension().unwrap_or_default();
            let list = ext.eq_ignore_ascii_case("vfl");
            if !list && !ext.eq_ignore_ascii_case("vfs") {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(invalid)?
                .to_lowercase();
            let file = File::open(&path)?;
            let index = Index::read(&file, file.metadata()?.len())?;
            check(index.list == list)?;
            if list {
                check(lists.insert(stem, index.entries).is_none())?
            } else {
                let mut files = Archive::new();
                for entry in index.entries {
                    let key = normalize(&entry.name);
                    check(
                        safe(&key)
                            && files
                                .insert(
                                    key,
                                    Source {
                                        path: path.clone(),
                                        entry,
                                    },
                                )
                                .is_none(),
                    )?;
                }
                check(physical.insert(stem, files).is_none())?;
            }
        }
        let mut mount = Self {
            archives: BTreeMap::new(),
            volumes: physical.len(),
            lists: lists.len(),
        };
        for (stem, entries) in lists {
            let mut files = Archive::new();
            for entry in entries {
                let part = format!("{stem}{}", char::from(entry.volume).to_ascii_lowercase());
                let key = normalize(&entry.name);
                let src = physical
                    .get_mut(&part)
                    .and_then(|a| a.remove(&key))
                    .ok_or_else(invalid)?;
                check(src.entry == entry && files.insert(key, src).is_none())?;
            }
            mount.archives.insert(stem, files);
        }
        for (name, files) in physical {
            if files.is_empty() {
                continue;
            }
            check(
                files.values().all(|s| s.entry.volume == 0)
                    && mount.archives.insert(name, files).is_none(),
            )?;
        }
        Ok(mount)
    }
    pub fn with_overlay(mut self, archive: &str) -> Result<Self> {
        // Bind overlays once. An ambiguous leaf cannot identify a logical archive.
        if let Some(patch) = self.archives.remove(archive) {
            for (name, source) in &patch {
                let mut matches = self.archives.values_mut().filter_map(|a| a.get_mut(name));
                let base = matches.next().ok_or_else(invalid)?;
                check(matches.next().is_none())?;
                *base = source.clone();
            }
            self.archives.insert(archive.into(), patch);
        }
        Ok(self)
    }
    pub fn overlay_archives(&self, prefix: &str) -> Vec<&str> {
        let prefix = normalize(prefix);
        let mut patches: Vec<_> = self
            .archives
            .keys()
            .filter_map(|name| {
                let digits = name.strip_prefix(&prefix)?;
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let number = digits.trim_start_matches('0');
                Some((number.len(), number, name.as_str()))
            })
            .collect();
        patches.sort_unstable();
        patches.into_iter().map(|(_, _, name)| name).collect()
    }

    pub fn with_numeric_overlays(mut self, prefix: &str) -> Result<Self> {
        let names: Vec<_> = self
            .overlay_archives(prefix)
            .into_iter()
            .map(str::to_owned)
            .collect();
        // Only base archives participate in resolution, even for overlapping patches.
        let patches: Vec<_> = names
            .into_iter()
            .map(|name| self.archives.remove_entry(&name).unwrap())
            .collect();
        for (_, patch) in &patches {
            for (name, source) in patch {
                let mut matches = self.archives.values_mut().filter_map(|a| a.get_mut(name));
                let base = matches.next().ok_or_else(invalid)?;
                check(matches.next().is_none())?;
                *base = source.clone();
            }
        }
        self.archives.extend(patches);
        Ok(self)
    }

    /// Resolve a bare name in search order. The returned archive can be passed
    /// to read or origin, including for additions with no base archive.
    pub fn find_ordered<'a>(
        &self,
        order: impl IntoIterator<Item = &'a str>,
        name: &str,
    ) -> Option<&str> {
        let key = normalize(name);
        order.into_iter().find_map(|archive| {
            let (id, files) = self.archives.get_key_value(&normalize(archive))?;
            files.contains_key(&key).then_some(id.as_str())
        })
    }

    /// Apply numeric patches to the first registered base containing each name.
    /// Other namespaces and all patch archives retain their explicit identity.
    pub fn with_ordered_patches(mut self, prefix: &str, bases: &[&str]) -> Self {
        let patches: Vec<_> = self
            .overlay_archives(prefix)
            .into_iter()
            .map(str::to_owned)
            .collect();
        let bases: Vec<_> = bases.iter().map(|a| normalize(a)).collect();
        for patch in patches {
            let files = self.archives.remove(&patch).unwrap();
            for (name, source) in &files {
                for base in &bases {
                    if let Some(entry) = self.archives.get_mut(base).and_then(|a| a.get_mut(name)) {
                        *entry = source.clone();
                        break;
                    }
                }
            }
            self.archives.insert(patch, files);
        }
        self
    }

    pub fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.archives
            .iter()
            .flat_map(|(a, files)| files.keys().map(move |k| (a.as_str(), k.as_str())))
    }
    fn source(&self, archive: &str, entry: &str) -> Option<&Source> {
        self.archives
            .get(&normalize(archive))?
            .get(&normalize(entry))
    }
    pub fn origin(&self, archive: &str, entry: &str) -> Option<&Path> {
        Some(&self.source(archive, entry)?.path)
    }
    pub fn read(&self, archive: &str, entry: &str) -> Result<Vec<u8>> {
        Ok(self.read_prefix(archive, entry, usize::MAX)?.0)
    }
    pub fn read_prefix(
        &self,
        archive: &str,
        entry: &str,
        max_bytes: usize,
    ) -> Result<(Vec<u8>, usize)> {
        let src = self
            .source(archive, entry)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let mut file = File::open(&src.path)?;
        let (offset, len) = src.entry.extent();
        file.seek(SeekFrom::Start(offset.into()))?;
        let total = len as usize;
        let mut bytes = vec![0; total.min(max_bytes)];
        file.read_exact(&mut bytes)?;
        Ok((bytes, total))
    }
}

/// Index a pack manifest or loose archive/entry.png tree without touching source images.
pub struct Overrides(BTreeMap<(String, String), PathBuf>);
impl Overrides {
    pub fn open(root: &Path) -> Result<Self> {
        let mut out = Self(BTreeMap::new());
        let manifest = root.join("manifest.tsv");
        if manifest.try_exists()? {
            let text = fs::read_to_string(manifest)?;
            let mut rows = text.lines();
            let header: Vec<_> = rows.next().ok_or_else(invalid)?.split('\t').collect();
            let column = |key| header.iter().position(|&s| s == key).ok_or_else(invalid);
            let (a, e, f) = (column("archive")?, column("entry")?, column("file")?);
            for row in rows {
                let fields: Vec<_> = row.split('\t').collect();
                check(fields.len() == header.len() && safe(fields[f]))?;
                out.add(fields[a], fields[e], root.join(fields[f]))?;
            }
        } else {
            out.scan(root, root)?;
        }
        Ok(out)
    }
    fn scan(&mut self, root: &Path, dir: &Path) -> Result<()> {
        for item in fs::read_dir(dir)? {
            let item = item?;
            let path = item.path();
            if item.file_type()?.is_dir() {
                self.scan(root, &path)?
            } else if item.file_type()?.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
            {
                let key = normalize(
                    path.strip_prefix(root)
                        .map_err(|_| invalid())?
                        .to_str()
                        .ok_or_else(invalid)?,
                );
                let (archive, entry) = key.split_once('/').ok_or_else(invalid)?;
                self.add(archive, &entry[..entry.len() - 4], path)?;
            }
        }
        Ok(())
    }
    fn add(&mut self, a: &str, e: &str, path: PathBuf) -> Result<()> {
        let key = (normalize(a), normalize(e));
        check(
            safe(&key.0)
                && safe(&key.1)
                && path.is_file()
                && path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("png"))
                && self.0.insert(key, path).is_none(),
        )
    }
    pub fn resolve(&self, archive: &str, entry: &str) -> Option<&Path> {
        self.0
            .get(&(normalize(archive), normalize(entry)))
            .or_else(|| {
                normalize(entry)
                    .strip_suffix(".agf")
                    .and_then(|stem| self.0.get(&(normalize(archive), stem.into())))
            })
            .map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(list: bool, part: u8, value: u8) -> Vec<u8> {
        let mut b = vec![0; 51];
        b[..4].copy_from_slice(if list { b"VL\0\x02" } else { b"VF\0\x02" });
        b[4] = 1;
        b[6] = 23;
        b[8] = 23;
        b[26] = 51;
        b[30] = 1;
        b[34] = 1;
        b[38] = part;
        b[39] = 2;
        b[47] = b'x';
        if !list {
            b.push(value)
        }
        b[12] = b.len() as u8;
        b
    }
    #[test]
    fn prefix_read() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut bytes = fixture(false, 0, 1);
        bytes.extend([2, 3, 4]);
        bytes[12] = bytes.len() as u8;
        bytes[30] = 4;
        bytes[34] = 4;
        fs::write(tmp.path().join("test.vfs"), bytes)?;
        let mount = Mount::open(tmp.path())?;
        assert_eq!(mount.read_prefix("test", "x", 2)?, (vec![1, 2], 4));
        assert_eq!(mount.read_prefix("test", "x", 128)?, (vec![1, 2, 3, 4], 4));
        Ok(())
    }
    #[test]
    fn logical_mount() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("oneA.vfs"), fixture(false, b'A', 1))?;
        fs::write(dir.join("one.vfl"), fixture(true, b'A', 0))?;
        fs::write(dir.join("two.vfs"), fixture(false, 0, 2))?;
        let m = Mount::open(dir)?;
        assert_eq!(m.read("ONE", "x")?, [1]);
        assert_eq!(m.read("two", "X")?, [2]);
        assert!(m.read("oneA", "x").is_err());
        fs::write(dir.join("overlay.vfs"), fixture(false, 0, 3))?;
        assert!(Mount::open(dir)?.with_overlay("overlay").is_err());
        let mut other = fixture(false, 0, 2);
        other[47] = b'y';
        fs::write(dir.join("two.vfs"), other)?;
        let m = Mount::open(dir)?.with_overlay("overlay")?;
        assert_eq!(m.read("one", "x")?, [3]);
        assert_eq!(m.read("two", "y")?, [2]);
        assert!(m.read("missing", "x").is_err());
        fs::write(dir.join("one.vfl"), fixture(true, b'B', 0))?;
        assert!(Mount::open(dir).is_err());
        Ok(())
    }
    #[test]
    fn numeric_overlays() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        for (name, value) in [("base", 1), ("up9", 2), ("up10", 3)] {
            fs::write(dir.join(format!("{name}.vfs")), fixture(false, 0, value))?;
        }
        let m = Mount::open(dir)?.with_numeric_overlays("up")?;
        assert_eq!(m.overlay_archives("up"), ["up9", "up10"]);
        assert_eq!(m.read("base", "x")?, [3]);
        assert_eq!(m.read("up9", "x")?, [2]);
        fs::write(dir.join("upother.vfs"), fixture(false, 0, 4))?;
        assert!(Mount::open(dir)?.with_numeric_overlays("up").is_err());
        Ok(())
    }

    #[test]
    fn ordered_patches() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fs::write(dir.join("evA.vfs"), fixture(false, b'A', 1))?;
        fs::write(dir.join("ev.vfl"), fixture(true, b'A', 0))?;
        fs::write(dir.join("sam.vfs"), fixture(false, 0, 2))?;
        let m = Mount::open(dir)?;
        assert_eq!(m.origin("ev", "x"), Some(dir.join("evA.vfs").as_path()));
        assert_eq!(m.find_ordered(["sam", "ev"], "X"), Some("sam"));
        for (id, value) in [("up9", 3), ("up10", 4)] {
            fs::write(dir.join(format!("{id}.vfs")), fixture(false, 0, value))?;
        }
        let mut addition = fixture(false, 0, 5);
        addition[47] = b'y';
        fs::write(dir.join("up11.vfs"), addition)?;
        assert!(Mount::open(dir)?.with_numeric_overlays("up").is_err());
        let m = Mount::open(dir)?.with_ordered_patches("up", &["ev", "sam"]);
        assert_eq!(m.read("ev", "x")?, [4]);
        assert_eq!(m.origin("ev", "x"), m.origin("up10", "x"));
        assert_eq!(m.read("sam", "x")?, [2]);
        assert_eq!(m.read("up9", "x")?, [3]);
        let patch = m
            .find_ordered(m.overlay_archives("up").into_iter().rev(), "y")
            .unwrap();
        assert_eq!(patch, "up11");
        assert_eq!(m.read(patch, "y")?, [5]);
        assert!(m.origin("ev", "y").is_none());
        Ok(())
    }

    #[test]
    fn overrides() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fs::create_dir(dir.join("One"))?;
        let png = dir.join("One/X.agf.png");
        fs::write(&png, [])?;
        let index = Overrides::open(dir)?;
        assert_eq!(index.resolve("one", "x.agf"), Some(png.as_path()));
        assert!(index.resolve("two", "x.agf").is_none());
        fs::write(
            dir.join("manifest.tsv"),
            "archive\tentry\tfile\ntwo\tx.agf\tOne/X.agf.png\n",
        )?;
        assert_eq!(
            Overrides::open(dir)?.resolve("two", "X.agf"),
            Some(png.as_path())
        );
        Ok(())
    }
}
