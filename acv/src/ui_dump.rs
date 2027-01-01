//! One diagnostic pass over non-executable sections at the first text call.
use super::*;
use std::io::{self, BufWriter, Write};

pub(super) struct Section {
    pub rva: u32,
    pub len: u32,
    pub name: [u8; 8],
}
static SECTIONS: OnceLock<(u32, Vec<Section>)> = OnceLock::new();
pub(super) fn arm(base: u32, sections: Vec<Section>) {
    let _ = SECTIONS.set((base, sections));
}
pub(crate) fn once() {
    static DONE: OnceLock<()> = OnceLock::new();
    let Some((base, sections)) = SECTIONS.get() else {
        return;
    };
    DONE.get_or_init(|| {
        let Some(dir) = config::get().diag_dir.as_ref() else {
            return;
        };
        let err = unsafe { GetLastError() };
        match File::create(dir.join("ui_strings.tsv"))
            .and_then(|file| dump(*base, sections, BufWriter::new(file)))
        {
            Ok(rows) => log(format_args!(
                "ui_dump\tsections={}\trows={rows}",
                sections.len()
            )),
            Err(e) => log(format_args!("ui_dump\terror={:?}", e.kind())),
        }
        unsafe { SetLastError(err) }
    });
}

#[derive(Default)]
struct Run {
    units: Vec<u16>,
    japanese: bool,
    invalid: bool,
}
impl Run {
    fn push(&mut self, u: u16) -> Option<String> {
        if u == 0 {
            let text =
                (!self.invalid && self.japanese).then(|| String::from_utf16_lossy(&self.units));
            self.units.clear();
            self.invalid = false;
            self.japanese = false;
            return text
                .filter(|s| !s.contains(":\\") && !s.contains(":/") && !s.starts_with("\\\\"));
        }
        if self.invalid {
            return None;
        }
        match u {
            0x3040..=0x30ff | 0x4e00..=0x9fff | 0xff01..=0xff60 => self.japanese = true,
            0x20..=0x7e
            | 0x2010..=0x2027
            | 0x2030..=0x203b
            | 0x2190..=0x2199
            | 0x25a0..=0x266f
            | 0x3000..=0x303f
            | 0xff61..=0xff9f => (),
            _ => self.invalid = true,
        }
        if self.units.len() == 512 {
            self.invalid = true
        } else {
            self.units.push(u)
        }
        None
    }
}

fn dump(base: u32, sections: &[Section], mut out: impl Write) -> io::Result<usize> {
    writeln!(out, "rva\tsection\ttext")?;
    let mut seen = HashSet::new();
    let mut buf = [0u16; 4096];
    for section in sections {
        let name = String::from_utf8_lossy(&section.name);
        let name = diagnostics::field(name.trim_end_matches('\0'));
        let mut run = Run::default();
        let mut next = section.rva;
        let mut result = Ok(());
        visit(base, section.rva, section.len, false, |start, len| {
            let end = start + len;
            let mut pos = start + (start & 1);
            if start != next {
                run.invalid = true
            }
            while end - pos >= 2 && result.is_ok() {
                let n = buf.len().min(((end - pos) / 2) as usize);
                if !copy(base + pos, buf.as_mut_ptr().cast(), n * 2) {
                    run.invalid = true;
                    break;
                }
                for &u in &buf[..n] {
                    if let Some(s) = run.push(u) {
                        let rva = pos - 2 * s.encode_utf16().count() as u32;
                        if seen.insert(s.clone()) {
                            result = writeln!(
                                out,
                                "0x{rva:x}\t{name}\t{}",
                                aoi_assets::context::escape(&s)
                            );
                            if result.is_err() {
                                break;
                            }
                        }
                    }
                    pos += 2;
                }
            }
            next = pos;
        });
        result?;
    }
    out.flush()?;
    Ok(seen.len())
}

#[test]
fn only_terminated_japanese_data() {
    assert!(!data_section(0x60000000, b".code"));
    assert!(!data_section(0xc0000000, b".text"));
    assert!(data_section(0x40000000, b".rdata"));
    let text = format!(
        "ASCII\0カード|詳細\0カード|詳細\0\u{1}無効\0{}\0名\\前\0未完",
        "長".repeat(513)
    );
    let units: Vec<_> = text.encode_utf16().collect();
    let p = units.as_ptr() as u32;
    let base = region(p, false).unwrap().AllocationBase as u32;
    let mut out = vec![];
    let section = Section {
        rva: p - base,
        len: units.len() as u32 * 2,
        name: *b".rdata\0\0",
    };
    assert_eq!(dump(base, &[section], &mut out).unwrap(), 2);
    let t = String::from_utf8(out).unwrap();
    assert!(t.starts_with(&format!(
        "rva\tsection\ttext\n0x{:x}\t.rdata\tカード|詳細\n",
        p - base + 12
    )));
    assert!(t.ends_with("\t名\\\\前\n"));
}
