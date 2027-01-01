use aoi_assets::hd::{RgbaImage, load_png};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

pub fn resource_key(path: &str) -> String {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    let mut parts = path.rsplit('/');
    let leaf = parts.next().unwrap_or_default();
    let name = leaf
        .strip_suffix(".iph")
        .or_else(|| leaf.strip_suffix(".ipf"))
        .or_else(|| leaf.strip_suffix(".bmp"))
        .unwrap_or(leaf);
    match parts.next() {
        Some(dir) => format!("{}/{name}", dir.trim_end_matches(".vfs")),
        None => name.to_owned(),
    }
}

#[derive(PartialEq)]
struct Indexed {
    width: usize,
    height: usize,
    file: String,
}
pub struct Cache {
    dir: PathBuf,
    files: HashSet<String>,
    paths: HashMap<String, Option<Indexed>>,
    resident: HashMap<String, (Arc<RgbaImage>, u64)>,
    budget: usize,
    pub bytes: usize,
    pub hits: u64,
    pub loads: u64,
    pub evictions: u64,
}

impl Cache {
    pub fn open(dir: &Path, budget: usize) -> std::io::Result<Self> {
        let mut files = HashSet::new();
        for entry in std::fs::read_dir(dir)? {
            if let Ok(name) = entry?.file_name().into_string()
                && name.ends_with(".png")
            {
                files.insert(name);
            }
        }
        let mut paths = HashMap::new();
        if let Ok(data) = std::fs::read_to_string(dir.join("manifest.tsv")) {
            for row in data.lines().skip(1) {
                let fields: Vec<_> = row.split('\t').collect();
                if let [archive, entry, w, h, _, _, _, _, _, file] = fields.as_slice()
                    && let (Ok(width), Ok(height)) = (w.parse(), h.parse())
                    && files.contains(*file)
                {
                    let key = resource_key(&format!("{archive}/{entry}"));
                    let value = Indexed {
                        width,
                        height,
                        file: file.to_string(),
                    };
                    paths
                        .entry(key)
                        .and_modify(|old: &mut Option<Indexed>| {
                            if old.as_ref() != Some(&value) {
                                *old = None;
                            }
                        })
                        .or_insert(Some(value));
                }
            }
        }
        Ok(Self {
            paths,
            dir: dir.into(),
            files,
            resident: HashMap::new(),
            budget,
            bytes: 0,
            hits: 0,
            loads: 0,
            evictions: 0,
        })
    }
    pub fn indexed(&self, path: &str, w: usize, h: usize) -> Option<&str> {
        let index = self.paths.get(path)?.as_ref()?;
        ((index.width, index.height) == (w, h)).then_some(index.file.as_str())
    }
    pub fn get(&mut self, name: &str, w: usize, h: usize) -> Option<Arc<RgbaImage>> {
        if let Some((img, stamp)) = self.resident.get_mut(name) {
            if img.dimensions() != (w as u32, h as u32) {
                return None;
            }
            self.hits += 1;
            *stamp = self.hits + self.loads;
            return Some(img.clone());
        }
        if !self.files.contains(name) {
            return None;
        }
        // Evict before decoding to keep the resident RGBA payload bounded.
        let size = w.checked_mul(h)?.checked_mul(4)?;
        if size > self.budget {
            return None;
        }
        while self.bytes > self.budget - size {
            let victim = self
                .resident
                .iter()
                .min_by_key(|(_, (_, stamp))| stamp)?
                .0
                .clone();
            let (img, _) = self.resident.remove(&victim)?;
            self.bytes -= img.as_raw().len();
            self.evictions += 1;
        }
        let img = match load_png(&self.dir.join(name), w, h) {
            Ok(i) => Arc::new(i),
            Err(e) => {
                crate::trace(format_args!("invalid texture {name}: {e}"));
                self.files.remove(name);
                return None;
            }
        };
        self.bytes += size;
        self.loads += 1;
        self.resident
            .insert(name.into(), (img.clone(), self.hits + self.loads));
        Some(img)
    }
}

#[test]
fn evicts_least_recent_and_reloads() {
    let root = std::env::temp_dir().join(format!("modern-aoi-cache-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    for key in ["a.png", "b.png", "c.png"] {
        RgbaImage::new(2, 2).save(root.join(key)).unwrap();
    }
    let mut cache = Cache::open(&root, 32).unwrap();
    for key in ["a.png", "b.png", "a.png", "c.png", "b.png"] {
        cache.get(key, 2, 2).unwrap();
        assert!(cache.bytes <= 32);
    }
    assert_eq!((cache.loads, cache.hits, cache.evictions), (4, 1, 2));
    assert!(!cache.resident.contains_key("a.png"));
    assert!(cache.get("a.png", 8, 8).is_none());
    for key in ["a.png", "b.png", "c.png"] {
        std::fs::remove_file(root.join(key)).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
}

#[test]
fn path_identity_is_independent_of_pixels() {
    let root = std::env::temp_dir().join(format!("modern-aoi-index-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut rows = String::from("header\n");
    for (group, entry, file) in [
        ("ev", "a.iph", "one.png"),
        ("st", "a.iph", "two.png"),
        ("ev", "b.iph", "one.png"),
        ("ev", "B.bmp", "two.png"),
    ] {
        RgbaImage::new(2, 2).save(root.join(file)).unwrap();
        rows.push_str(&format!(
            "{group}\t{entry}\t1\t1\t0\t0\t1\t1\tnone\t{file}\n"
        ));
    }
    std::fs::write(root.join("manifest.tsv"), rows).unwrap();
    let index = Cache::open(&root, 16).unwrap();
    assert_eq!(
        index.indexed(&resource_key(r".\EV.vfs\A.IPH"), 1, 1),
        Some("one.png")
    );
    assert_eq!(index.indexed("st/a", 1, 1), Some("two.png"));
    for (key, width) in [("ev/a", 2), ("ev/b", 1), ("etc/a", 1)] {
        assert!(index.indexed(key, width, 1).is_none());
    }
    for name in ["one.png", "two.png", "manifest.tsv"] {
        std::fs::remove_file(root.join(name)).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
}
