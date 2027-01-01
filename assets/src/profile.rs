//! Validated PE-relative layout shared by the launcher and renderer proxies.
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptVm {
    pub main_timestamp: u32,
    pub main_size_of_image: u32,
    pub dialogue_caller_rva: u32,
    pub log_caller_rva: u32,
    pub vm_ptr_rva: u32,
    pub active_vm_offset: Option<u32>,
    pub buf_offset: u32,
    pub len_offset: u32,
    pub pc_offset: u32,
}

impl ScriptVm {
    pub fn valid(self) -> bool {
        let size = self.main_size_of_image;
        let fields = [self.buf_offset, self.len_offset, self.pc_offset];
        self.main_timestamp != 0
            && size.is_multiple_of(4096)
            && (0x1000..size).contains(&self.dialogue_caller_rva)
            && (0x1000..size).contains(&self.log_caller_rva)
            && self.dialogue_caller_rva != self.log_caller_rva
            && (0x1000..size).contains(&self.vm_ptr_rva)
            && self.vm_ptr_rva.is_multiple_of(4)
            && self
                .active_vm_offset
                .is_none_or(|n| n > 0 && n < 4096 && n.is_multiple_of(4))
            && fields
                .iter()
                .enumerate()
                .all(|(i, f)| f.is_multiple_of(4) && *f < 4096 && !fields[..i].contains(f))
    }
    pub fn encode(self) -> String {
        let mut wire = [
            self.main_timestamp,
            self.main_size_of_image,
            self.dialogue_caller_rva,
            self.log_caller_rva,
            self.vm_ptr_rva,
            self.buf_offset,
            self.len_offset,
            self.pc_offset,
        ]
        .map(|v| format!("{v:x}"))
        .join(":");
        if let Some(offset) = self.active_vm_offset {
            wire.push_str(&format!(":{offset:x}"));
        }
        wire
    }
    pub fn decode(s: &str) -> Option<Self> {
        let mut parts = s.split(':');
        let parse = |x: &str| {
            if x.len() > 8 || !x.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(x, 16).ok()
        };
        let mut next = || parse(parts.next()?);
        let v = Self {
            main_timestamp: next()?,
            main_size_of_image: next()?,
            dialogue_caller_rva: next()?,
            log_caller_rva: next()?,
            vm_ptr_rva: next()?,
            buf_offset: next()?,
            len_offset: next()?,
            pc_offset: next()?,
            active_vm_offset: match parts.next() {
                Some(x) => Some(parse(x)?),
                None => None,
            },
        };
        (parts.next().is_none() && v.valid()).then_some(v)
    }
}

#[test]
fn strict_vm_wire_format() {
    let s = "123:9000:1234:150e:5018:34:44:40";
    assert_eq!(ScriptVm::decode(s).unwrap().encode(), s);
    let nested = format!("{s}:20");
    assert_eq!(ScriptVm::decode(&nested).unwrap().encode(), nested);
    for bad in [
        format!("{s}:0"),
        format!("{s}:3"),
        format!("{s}:1000"),
        format!("{s}:20:20"),
        s.replace("5018", "9000"),
        s.replace("1234", "150e"),
        s.replace(":34", ":44"),
        s.replace(":40", ":41"),
        s.replace(":40", ":+40"),
    ] {
        assert!(ScriptVm::decode(&bad).is_none());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Module {
    pub name: String,
    pub timestamp: u32,
    pub image_size: u32,
}
impl Module {
    pub fn valid(&self) -> bool {
        self.timestamp != 0
            && self.image_size > 4096
            && self.image_size.is_multiple_of(4096)
            && self.name.len() <= 255
            && self.name.starts_with(|c: char| c.is_ascii_alphanumeric())
            && !self.name.ends_with('.')
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    }
    fn slot(&self, r: usize) -> bool {
        self.site(r) && r.is_multiple_of(4)
    }
    fn site(&self, r: usize) -> bool {
        (4096..self.image_size as usize).contains(&r)
    }
    /// # Safety
    /// The base must be null or a live PE32 module returned by the loader.
    pub unsafe fn matches(&self, base: *const u8) -> bool {
        if base.is_null() {
            return false;
        }
        unsafe {
            let pe = base.add(base.add(0x3c).cast::<u32>().read_unaligned() as usize);
            pe.add(8).cast::<u32>().read_unaligned() == self.timestamp
                && pe.add(0x50).cast::<u32>().read_unaligned() == self.image_size
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub filename: String,
    pub label: String,
}
impl Button {
    fn valid(&self) -> bool {
        self.filename
            .strip_prefix("170x90-")
            .and_then(|s| s.strip_suffix(".png"))
            .is_some_and(|h| h.len() == 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            && !self.label.trim().is_empty()
            && self.label.len() <= 256
            && !self.label.contains(['"', '\\'])
            && !self.label.chars().any(char::is_control)
    }
}

// The wire uses the same restricted key/value sections as the embedded probe fixtures.
// Only the launcher parses arbitrary TOML. Omitted slots are disabled.
type Fields<'a> = HashMap<&'a str, &'a str>;
fn number(s: &str) -> Option<u32> {
    let h = s.strip_prefix("0x")?;
    (h.len() <= 8 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(h, 16).ok())?
}
fn quoted(s: &str) -> Option<String> {
    Some(s.strip_prefix('"')?.strip_suffix('"')?.to_owned())
}
macro_rules! offsets {
    ($name:ident { $($field:ident),+ }) => {
        #[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $(pub $field: usize,)+
        }

        impl $name {
            fn write(&self, s: &mut String) {
                $(
                    if self.$field != 0 {
                        s.push_str(&format!("{} = {:#x}\n", stringify!($field), self.$field));
                    }
                )+
            }

            fn read(mut fields: Fields<'_>) -> Option<Self> {
                let value = Self {
                    $($field: match fields.remove(stringify!($field)) {
                        Some(s) => number(s)? as usize,
                        None => 0,
                    },)+
                };
                fields.is_empty().then_some(value)
            }

            fn count(&self) -> usize {
                [$(self.$field,)+].into_iter().filter(|&v| v != 0).count()
            }
        }
    };
}
offsets!(AgsSlots {
    client,
    font,
    text,
    message,
    image,
    draw,
    run,
    sprite,
    render_error,
    aoi_message,
    probe_text,
    play,
    stop,
    cursor,
    run_site,
    store,
    compare,
    alloc,
    free,
    strcmp,
    pair,
    movie,
    movie_site
});
offsets!(Imports {
    open,
    read,
    seek,
    close,
    alloc,
    free,
    copy,
    cat,
    get,
    last,
    strncpy,
    sprite,
    token,
    strcpy,
    message
});
offsets!(Sites {
    open,
    header,
    records,
    payload,
    seek,
    alloc,
    loaded,
    copy,
    append,
    append_alt,
    split,
    temporary,
    copied,
    token,
    glyph,
    glyph_alt
});
offsets!(ExtraSlots {
    message,
    image,
    bmp
});

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adm {
    pub game: String,
    pub engine: Module,
    pub scenario: Module,
    pub library: Option<Module>,
    pub ags: AgsSlots,
    pub imports: Imports,
    pub sites: Sites,
    #[serde(default)]
    pub extra: ExtraSlots,
    #[serde(default)]
    pub buttons: Vec<Button>,
}
impl Adm {
    pub fn valid(&self) -> bool {
        let a = &self.ags;
        let m = &self.imports;
        let c = &self.sites;
        let x = &self.extra;
        let mut slots = vec![a.client, a.font, a.text, a.message, a.image];
        let mut calls = vec![];
        let mut imports = vec![
            m.open, m.read, m.seek, m.close, m.alloc, m.free, m.copy, m.cat, m.get, m.last,
            m.sprite,
        ];
        let mut sites = vec![c.open, c.header, c.records, c.payload, c.seek, c.alloc];
        let mut extra = vec![];
        match self.game.as_str() {
            "dragon" => {
                slots.push(a.aoi_message);
                calls.extend([
                    a.draw,
                    a.run,
                    a.sprite,
                    a.render_error,
                    a.probe_text,
                    a.play,
                    a.stop,
                ]);
                imports.extend([m.strncpy, m.message]);
                sites.extend([c.loaded, c.copy, c.append, c.append_alt, c.split]);
                extra.push(x.message);
            }
            "green" | "sounan" => {
                slots.extend([a.cursor, a.alloc, a.free, a.strcmp]);
                calls.extend([a.run_site, a.store, a.compare]);
                imports.push(m.token);
                sites.extend([c.token, c.glyph]);
                if self.game == "green" {
                    calls.push(a.probe_text);
                    sites.extend([c.copy, c.append]);
                } else {
                    slots.extend([a.pair, a.movie]);
                    calls.push(a.movie_site);
                    imports.push(m.strcpy);
                    sites.extend([c.temporary, c.copied, c.glyph_alt]);
                    extra.extend([x.image, x.bmp]);
                }
            }
            _ => return false,
        }
        let unique = |v: &[usize]| v.iter().enumerate().all(|(i, r)| !v[..i].contains(r));
        self.engine.name.eq_ignore_ascii_case("AGS.dll")
            && self.engine.valid()
            && self.scenario.valid()
            && slots.len() + calls.len() == a.count()
            && unique(&slots)
            && unique(&calls)
            && slots.iter().all(|&r| self.engine.slot(r))
            && calls.iter().all(|&r| self.engine.site(r))
            && imports.len() == m.count()
            && unique(&imports)
            && imports.iter().all(|&r| self.scenario.slot(r))
            && sites.len() == c.count()
            && unique(&sites)
            && sites.iter().all(|&r| self.scenario.site(r))
            && extra.len() == x.count()
            && unique(&extra)
            && match &self.library {
                None => extra.is_empty(),
                Some(lib) => {
                    lib.valid()
                        && lib.name.eq_ignore_ascii_case(if self.game == "dragon" {
                            "AoiLib.dll"
                        } else {
                            "Agm.dll"
                        })
                        && !extra.is_empty()
                        && extra.iter().all(|&r| lib.slot(r))
                }
            }
            && (self.buttons.is_empty() || self.game == "dragon")
            && self.buttons.len() <= 32
            && self.buttons.iter().enumerate().all(|(i, b)| {
                b.valid()
                    && !self.buttons[..i]
                        .iter()
                        .any(|other| other.filename.eq_ignore_ascii_case(&b.filename))
            })
    }
    pub fn encode(&self) -> String {
        let mut s = format!("[adm]\ngame = \"{}\"\n", self.game);
        for (key, m) in [
            ("engine", Some(&self.engine)),
            ("scenario", Some(&self.scenario)),
            ("library", self.library.as_ref()),
        ] {
            if let Some(m) = m {
                s.push_str(&format!(
                    "[adm.{key}]\nname = \"{}\"\ntimestamp = {:#x}\nimage_size = {:#x}\n",
                    m.name, m.timestamp, m.image_size
                ));
            }
        }
        s.push_str("[adm.ags]\n");
        self.ags.write(&mut s);
        s.push_str("[adm.imports]\n");
        self.imports.write(&mut s);
        s.push_str("[adm.sites]\n");
        self.sites.write(&mut s);
        if self.library.is_some() {
            s.push_str("[adm.extra]\n");
            self.extra.write(&mut s);
        }
        for b in &self.buttons {
            s.push_str(&format!(
                "[[adm.buttons]]\nfilename = \"{}\"\nlabel = \"{}\"\n",
                b.filename, b.label
            ));
        }
        s
    }
    pub fn decode(s: &str) -> Option<Self> {
        let mut sections = HashMap::new();
        let mut buttons = Vec::new();
        let mut current = None;
        for line in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if line == "[[adm.buttons]]" {
                buttons.push(Fields::new());
                current = buttons.last_mut();
            } else if line.starts_with('[') {
                if sections.insert(line, Fields::new()).is_some() {
                    return None;
                }
                current = sections.get_mut(line);
            } else {
                let (k, v) = line.split_once('=')?;
                if current.as_deref_mut()?.insert(k.trim(), v.trim()).is_some() {
                    return None;
                }
            }
        }
        fn module(mut fields: Fields<'_>) -> Option<Module> {
            let m = Module {
                name: quoted(fields.remove("name")?)?,
                timestamp: number(fields.remove("timestamp")?)?,
                image_size: number(fields.remove("image_size")?)?,
            };
            fields.is_empty().then_some(m)
        }
        let mut header = sections.remove("[adm]")?;
        let v = Self {
            game: quoted(header.remove("game")?)?,
            engine: module(sections.remove("[adm.engine]")?)?,
            scenario: module(sections.remove("[adm.scenario]")?)?,
            library: match sections.remove("[adm.library]") {
                Some(f) => Some(module(f)?),
                None => None,
            },
            ags: AgsSlots::read(sections.remove("[adm.ags]")?)?,
            imports: Imports::read(sections.remove("[adm.imports]")?)?,
            sites: Sites::read(sections.remove("[adm.sites]")?)?,
            extra: ExtraSlots::read(sections.remove("[adm.extra]").unwrap_or_default())?,
            buttons: buttons
                .into_iter()
                .map(|mut f| {
                    let b = Button {
                        filename: quoted(f.remove("filename")?)?,
                        label: quoted(f.remove("label")?)?,
                    };
                    f.is_empty().then_some(b)
                })
                .collect::<Option<_>>()?,
        };
        (header.is_empty() && sections.is_empty() && v.valid()).then_some(v)
    }
}
#[test]
fn strict_adm_wire() {
    for data in [
        include_str!("../../profiles/dragon.toml"),
        include_str!("../../profiles/green.toml"),
        include_str!("../../profiles/sounan.toml"),
    ] {
        let layout = Adm::decode(&data[data.find("[adm]").unwrap()..]).unwrap();
        assert_eq!(Adm::decode(&layout.encode()), Some(layout.clone()));
        let wire = layout.encode();
        for invalid in [
            String::new(),
            format!("{wire}\n[unknown]"),
            wire.replace("font = ", "font = 0x1\nfont = "),
            wire.replace("timestamp = 0x", "timestamp = +"),
        ] {
            assert!(Adm::decode(&invalid).is_none());
        }
        let mut bad = layout;
        for change in [
            |v: &mut Adm| v.scenario.timestamp = 0,
            |v: &mut Adm| v.engine.image_size += 1,
            |v: &mut Adm| v.sites.open = v.scenario.image_size as usize,
            |v: &mut Adm| v.imports.read += 1,
            |v: &mut Adm| v.scenario.name = "../x".into(),
            |v: &mut Adm| v.game.clear(),
        ] {
            let mut v = bad.clone();
            change(&mut v);
            assert!(Adm::decode(&v.encode()).is_none());
        }
        if let Some(b) = bad.buttons.first_mut() {
            b.label.clear();
            assert!(Adm::decode(&bad.encode()).is_none());
            bad.buttons[0].label = "sample".into();
            bad.buttons[0].filename.clear();
            assert!(Adm::decode(&bad.encode()).is_none());
        }
    }
}
