#[path = "../../aoi-core/tests/support/orbit.rs"]
mod orbit;
#[path = "synthetic.rs"]
mod synthetic;
use aoi_assets::vfs_mount::Mount;
use aoi_core::adapter::{Corpus, Result, TitleAdapter};
use std::{fs, io, path::Path, sync::Arc};

type FullReader = Arc<dyn Fn(&str, &str) -> io::Result<Vec<u8>> + Send + Sync>;
type PrefixReader = Arc<dyn Fn(&str, &str, usize) -> io::Result<(Vec<u8>, usize)> + Send + Sync>;

#[derive(Clone)]
pub struct Reader {
    pub full: FullReader,
    pub prefix: PrefixReader,
}

pub trait Game: Sync {
    fn name(&self) -> &str;
    fn mount(&self, root: &Path) -> io::Result<Mount>;
    fn corpus(&self) -> &Corpus;
    fn load(&self, mount: &Mount) -> Result<Box<dyn TitleAdapter>>;
}

impl<T: TitleAdapter + 'static> Game for aoi_core::adapter::TitleConfig<T> {
    fn name(&self) -> &str {
        self.name
    }
    fn mount(&self, root: &Path) -> io::Result<Mount> {
        (self.mount)(root)
    }
    fn corpus(&self) -> &Corpus {
        &self.corpus
    }
    fn load(&self, mount: &Mount) -> Result<Box<dyn TitleAdapter>> {
        Ok(Box::new((self.load)(mount)?))
    }
}

pub enum Title {
    Fixture(fn() -> Box<dyn TitleAdapter>),
    Game(&'static dyn Game),
}

pub static TITLES: &[(&str, Title)] = &[
    #[cfg(feature = "kaitou")]
    ("kaitou", Title::Game(&aoi_title_kaitou::CONFIG)),
    #[cfg(feature = "maken")]
    ("maken", Title::Game(&aoi_title_maken::CONFIG)),
    (
        "orbit",
        Title::Fixture(|| Box::<orbit::TestScriptTitle>::default()),
    ),
    (
        "synthetic",
        Title::Fixture(|| Box::<synthetic::SyntheticTitle>::default()),
    ),
];

pub fn detect_title(game_dir: &Path) -> Result<&'static str> {
    let mut detected = None;
    for &(id, ref entry) in TITLES {
        let Title::Game(game) = entry else { continue };
        let Ok(mount) = game.mount(game_dir) else {
            continue;
        };
        let markers = game.corpus().detection_markers;
        if markers.is_empty()
            || !markers
                .iter()
                .all(|&(archive, entry)| mount.origin(archive, entry).is_some())
        {
            continue;
        }
        if detected.replace(id).is_some() {
            return Err("multiple titles detected, specify title in modern-aoi.toml".into());
        }
    }
    detected.ok_or_else(|| "no supported title detected in game directory".into())
}

#[test]
fn detection_uses_only_archive_indexes() -> Result<()> {
    let root = std::env::temp_dir().join(format!("aoi-detect-{}", std::process::id()));
    fs::create_dir(&root)?;
    assert!(detect_title(&root).is_err());
    for &(id, ref title) in TITLES {
        let Title::Game(game) = title else { continue };
        let mut archives = std::collections::BTreeMap::<_, Vec<_>>::new();
        for &(archive, entry) in game.corpus().detection_markers {
            assert!(detect_title(&root).is_err());
            let entries = archives.entry(archive).or_default();
            entries.push(entry);
            // Empty payloads ensure detection reads only the index.
            let size = entries.len() * 23;
            let mut bytes = vec![0u8; 24 + size];
            bytes[..4].copy_from_slice(b"VF\0\x02");
            bytes[4..6].copy_from_slice(&(entries.len() as u16).to_le_bytes());
            bytes[6] = 23;
            bytes[8..12].copy_from_slice(&(size as u32).to_le_bytes());
            for (i, name) in entries.iter().enumerate() {
                let start = 16 + i * 23;
                let offset = (bytes.len() - 24 - size) / 2;
                bytes[start..start + 4].copy_from_slice(&(offset as u32).to_le_bytes());
                bytes.extend(name.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            }
            let end = bytes.len() as u32;
            bytes[12..16].copy_from_slice(&end.to_le_bytes());
            bytes[16 + size..20 + size]
                .copy_from_slice(&((end - 24 - size as u32) / 2).to_le_bytes());
            for record in bytes[16..16 + size].as_chunks_mut::<23>().0 {
                record[10..14].copy_from_slice(&end.to_le_bytes());
            }
            fs::write(root.join(format!("{archive}.vfs")), bytes)?;
        }
        assert_eq!(detect_title(&root)?, id);
        assert!(open(id, &root).is_err());
        for archive in archives.keys() {
            fs::remove_file(root.join(format!("{archive}.vfs")))?;
        }
    }
    fs::remove_dir(root)?;
    Ok(())
}

#[test]
fn fixtures_require_an_explicit_title() {
    assert!(detect_title(Path::new(env!("CARGO_MANIFEST_DIR"))).is_err());
    assert!(matches!(lookup("orbit"), Ok(Title::Fixture(_))));
}

pub fn lookup(title: &str) -> Result<&'static Title> {
    TITLES
        .iter()
        .find_map(|(id, entry)| (*id == title).then_some(entry))
        .ok_or_else(|| "unknown title".into())
}

pub fn open(title: &str, root: &Path) -> Result<(Box<dyn TitleAdapter>, Reader)> {
    match lookup(title)? {
        Title::Fixture(create) => {
            let root = root.to_owned();
            let path = move |archive: &str, entry: &str| {
                if [archive, entry].iter().any(|s| {
                    s.is_empty()
                        || s.starts_with('.')
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                }) {
                    return Err(io::Error::from(io::ErrorKind::InvalidInput));
                }
                Ok(root.join(archive).join(entry))
            };
            let full_path = path.clone();
            Ok((
                create(),
                Reader {
                    full: Arc::new(move |a, e| fs::read(full_path(a, e)?)),
                    prefix: Arc::new(move |a, e, max| {
                        use io::Read;
                        let mut file = fs::File::open(path(a, e)?)?;
                        let total =
                            usize::try_from(file.metadata()?.len()).map_err(io::Error::other)?;
                        let mut bytes = vec![0; total.min(max)];
                        file.read_exact(&mut bytes)?;
                        Ok((bytes, total))
                    }),
                },
            ))
        }
        Title::Game(config) => {
            let mount = Arc::new(config.mount(root)?);
            let full = mount.clone();
            Ok((
                config.load(&mount)?,
                Reader {
                    full: Arc::new(move |a, e| full.read(a, e)),
                    prefix: Arc::new(move |a, e, max| mount.read_prefix(a, e, max)),
                },
            ))
        }
    }
}
