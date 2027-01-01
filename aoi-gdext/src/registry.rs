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
        let corpus = game.corpus();
        if corpus
            .linear_script
            .is_some_and(|file| mount.origin(corpus.scripts, file).is_none())
            || game.load(&mount).is_err()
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
