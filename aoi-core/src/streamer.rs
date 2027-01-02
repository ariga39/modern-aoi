use aoi_assets::vfs_mount::Overrides;
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
#[derive(Default, Clone)]
pub struct StreamerPolicy {
    pub active: bool,
    pub policy_gen: u64,
    pub hide_notes: bool,
    pub sensitive: BTreeSet<String>,
    pub root: PathBuf,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Archive,
    File(PathBuf),
    Streamer(PathBuf),
    Placeholder,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioPolicy {
    Allow,
    Suppress,
}
impl StreamerPolicy {
    pub fn resolve_audio(&self, channel: &str, cue: &str) -> AudioPolicy {
        if self.active
            && (channel.eq_ignore_ascii_case("voice")
                || self.masked(&cue.to_lowercase())
                || self.masked(&format!("{channel}/{cue}").to_lowercase()))
        {
            AudioPolicy::Suppress
        } else {
            AudioPolicy::Allow
        }
    }
    pub fn toggle(&mut self, on: bool) -> bool {
        if self.active == on {
            return false;
        }
        self.active = on;
        self.policy_gen += 1;
        true
    }
    pub fn notes_hidden(&self) -> bool {
        self.active && self.hide_notes
    }
    pub fn masked(&self, id: &str) -> bool {
        self.active && self.sensitive.contains(id)
    }
    pub fn filter(&self, id: &str, translated: &str) -> String {
        if self.masked(id) {
            "[Hidden]".into()
        } else {
            translated.into()
        }
    }
    pub fn resolve(&self, a: &str, e: &str, hd: Option<&Overrides>) -> Source {
        if self.masked(&format!("{a}/{e}").to_lowercase()) {
            let safe = |s: &str| {
                Path::new(s).file_name().and_then(|f| f.to_str()) == Some(s)
                    && !s.contains([':', '/', '\\'])
            };
            if safe(a) && safe(e) {
                let dir = self.root.join("streamer").join(a);
                for path in [
                    dir.join(format!("{e}.png")),
                    dir.join(e).with_extension("png"),
                ] {
                    if path.is_file() {
                        return Source::Streamer(path);
                    }
                }
            }
            Source::Placeholder
        } else {
            hd.and_then(|h| h.resolve(a, e))
                .map_or(Source::Archive, |p| Source::File(p.into()))
        }
    }
}
#[test]
fn isolated() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("sample")).unwrap();
    std::fs::write(root.join("sample/a.agf.png"), []).unwrap();
    let hd = Overrides::open(root).unwrap();
    let mut p = StreamerPolicy {
        root: root.into(),
        ..Default::default()
    };
    p.sensitive.insert("sample/a.agf".into());
    assert!(matches!(
        p.resolve("sample", "a.agf", Some(&hd)),
        Source::File(_)
    ));
    assert!(p.toggle(true));
    assert!(!p.toggle(true));
    assert_eq!(p.resolve("sample", "a.agf", Some(&hd)), Source::Placeholder);
    assert_eq!(p.resolve("Sample", "A.AGF", Some(&hd)), Source::Placeholder);
    std::fs::create_dir_all(root.join("streamer/sample")).unwrap();
    std::fs::write(root.join("streamer/sample/a.png"), []).unwrap();
    assert!(matches!(
        p.resolve("sample", "a.agf", None),
        Source::Streamer(_)
    ));
    p.toggle(false);
    assert_eq!(p.policy_gen, 2);
}
