//! SystemAoi scenario directories, event string pools and renderer captures.
use crate::archive;
use encoding_rs::SHIFT_JIS;
use std::{
    collections::HashSet,
    fmt::Write,
    fs,
    io::{self, Error},
    path::Path,
};

#[derive(Clone, Copy)]
enum Format {
    Dragon,
    Green,
    Sounan,
}

fn cp932(bytes: &[u8]) -> io::Result<String> {
    let text = SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(bytes)
        .ok_or_else(|| Error::other("invalid CP932"))?;
    if text.chars().any(char::is_control) {
        return Err(Error::other("control character in TSV field"));
    }
    Ok(text.into_owned())
}
fn number(bytes: &[u8]) -> usize {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize
}
struct Entry<'a> {
    name: String,
    offset: usize,
    data: &'a [u8],
}
fn directory(data: &[u8]) -> io::Result<(Format, Vec<Entry<'_>>)> {
    let Some((header, data_body)) = data.split_at_checked(16) else {
        return Err(Error::other("short box header"));
    };
    let format = match &header[..8] {
        b"AOIBOX8\0" => Format::Dragon,
        b"AOIBX11\0" => Format::Green,
        b"AOIMY01\0" => Format::Sounan,
        _ => return Err(Error::other("unknown box format")),
    };
    let read = |s: &[u8]| {
        if matches!(format, Format::Sounan) {
            u32::from_be_bytes(s[..4].try_into().unwrap()) as usize
        } else {
            number(s)
        }
    };
    let count = read(&header[8..]);
    if count > data_body.len() / 24 {
        return Err(Error::other("truncated directory"));
    }
    let mut entries = Vec::with_capacity(count);
    for record in data_body[..count * 24].as_chunks::<24>().0 {
        let name = cp932(record[..16].split(|v| *v == 0).next().unwrap())?;
        let offset = read(&record[16..]);
        let len = read(&record[20..]);
        if offset < 16 + 24 * count {
            return Err(Error::other("overlapping directory"));
        }
        let body = data
            .get(offset..)
            .and_then(|b| b.get(..len))
            .ok_or_else(|| Error::other("invalid script range"))?;
        entries.push(Entry {
            name,
            offset,
            data: body,
        });
    }
    Ok((format, entries))
}

// Both event formats have a 16-byte header, a bytecode region and a counted
// pool. No scanning of instruction bytes or partial strings.
struct Event {
    fields: Vec<(usize, usize, String)>,
    pages: std::collections::HashMap<usize, usize>,
}
fn pool(format: Format, body: &[u8]) -> io::Result<Event> {
    let (signature, mask) = match format {
        Format::Dragon => (b"AOIEV8\0\0", 0x5f),
        Format::Green => (b"AOIEV\0\0\0", 0x5a),
        Format::Sounan => return Err(Error::other("AOIMY01 supports directory and captures only")),
    };
    let decoded: Vec<_> = body.iter().map(|v| v ^ mask).collect();
    if decoded.len() < 16 || &decoded[..8] != signature {
        return Err(Error::other("invalid event header"));
    }
    let code_len = number(&decoded[8..]);
    let count = number(&decoded[12..]);
    let mut rest = decoded[16..]
        .get(code_len..)
        .ok_or_else(|| Error::other("invalid bytecode length"))?;
    let mut strings = Vec::new();
    for id in 0..count {
        let offset = decoded.len() - rest.len();
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| Error::other("unterminated pool entry"))?;
        let raw = &rest[..end];
        rest = &rest[end + 1..];
        // Voice identifiers, resource names and VM tokens in these two editions
        // are ASCII. Retain whole Japanese fields, including names and choices.
        if !raw.is_ascii() {
            let text = cp932(raw)?;
            if !text.trim().is_empty() {
                strings.push((id, offset, text));
            }
        }
    }
    if !rest.is_empty() {
        return Err(Error::other("trailing pool bytes"));
    }
    Ok(Event {
        fields: strings,
        pages: page_ranges(&decoded[16..16 + code_len]),
    })
}

// Both formats encode a line as a pool operand followed by a page pause
// after the last line. A gap in either stream terminates the group.
fn page_ranges(code: &[u8]) -> std::collections::HashMap<usize, usize> {
    let mut ranges = std::collections::HashMap::new();
    let mut pos = 0;
    while pos < code.len() {
        let start = pos;
        let mut first = None;
        let mut count = 0;
        while let Some([0x30, 4, lo, hi, ..]) = code.get(pos..) {
            let id = u16::from_le_bytes([*lo, *hi]) as usize;
            if *first.get_or_insert(id) + count != id {
                break;
            }
            count += 1;
            pos += 4;
        }
        if count > 1 && code.get(pos) == Some(&0x31) {
            ranges.insert(first.unwrap(), count);
        }
        if start == pos {
            pos += 1
        }
    }
    ranges
}
#[test]
fn page_boundaries() {
    let pages = page_ranges(&[
        0x30, 4, 1, 0, 0x30, 4, 2, 0, 0x31, 0x30, 4, 3, 0, 0x31, 0x30, 4, 4, 0, 0x30, 4, 5, 0,
    ]);
    assert_eq!(pages.into_iter().collect::<Vec<_>>(), [(1, 2)]);
}

#[derive(Default)]
struct Template {
    seen: HashSet<String>,
    rows: String,
}
impl Template {
    fn insert(&mut self, text: &str) {
        if !text.trim().is_empty() && self.seen.insert(text.to_owned()) {
            writeln!(self.rows, "{text}\t").unwrap();
        }
    }
    fn merge(&mut self, path: &Path) -> io::Result<()> {
        let mut valid = false;
        for line in fs::read_to_string(path)?.lines() {
            let fields: Vec<_> = line.split('\t').collect();
            if let [
                "screen" | "cell_line" | "glyph_run",
                _,
                _,
                _,
                _,
                ..,
                source,
                _,
            ] = fields.as_slice()
                && !source.trim().is_empty()
            {
                valid = true;
                self.insert(source);
            }
        }
        if !valid {
            return Err(Error::other("no captured text"));
        }
        Ok(())
    }
}

pub fn extract(game: &Path, capture: &Path, out: &Path) -> io::Result<()> {
    export(game, out, &[capture], false)
}
pub fn extract_script(game: &Path, out: &Path, captures: &[&Path]) -> io::Result<()> {
    export(game, out, captures, true)
}
fn export(game: &Path, out: &Path, captures: &[&Path], scripts: bool) -> io::Result<()> {
    let bytes = fs::read(game.join("box.vfs"))?;
    let mut index = String::from("box\tentry\toffset\tlength\n");
    let mut lines = String::from("box\tentry\tstring_id\tbox_offset\tsource\n");
    let mut contexts = format!("{}\n", crate::context::HEADER);
    let mut template = Template::default();
    let mut unsupported = 0;
    for (group, data) in archive(&bytes)? {
        let (format, entries) = directory(data)?;
        for e in entries {
            writeln!(index, "{group}\t{}\t{}\t{}", e.name, e.offset, e.data.len()).unwrap();
            if !scripts {
                continue;
            }
            if matches!(format, Format::Sounan) {
                unsupported += 1;
                continue;
            }
            let Event { fields, pages } = pool(format, e.data)
                .map_err(|err| Error::other(format!("{group}/{}: {err}", e.name)))?;
            let mut next = 0;
            for (i, (id, offset, text)) in fields.iter().enumerate() {
                writeln!(
                    lines,
                    "{group}\t{}\t{id}\t{}\t{text}",
                    e.name,
                    e.offset + offset
                )
                .unwrap();
                if i < next {
                    continue;
                }
                let count = pages
                    .get(id)
                    .copied()
                    .filter(|&n| fields.get(i + n - 1).is_some_and(|v| v.0 == id + n - 1))
                    .unwrap_or(1);
                next = i + count;
                let key = if count == 1 {
                    format!("{group}/{}#{id}", e.name)
                } else {
                    format!("{group}/{}", e.name)
                };
                let source = fields[i..next]
                    .iter()
                    .map(|v| crate::context::escape(&v.2))
                    .collect::<Vec<_>>()
                    .join("\\n");
                writeln!(contexts, "{key}\t{source}\t").unwrap();
                template.insert(&source);
            }
        }
    }
    let unique = template.seen.len();
    for path in captures {
        template.merge(path)?;
    }
    fs::create_dir_all(out)?;
    fs::write(out.join("box-index.tsv"), &index)?;
    if scripts {
        fs::write(out.join("context-template.tsv"), contexts)?;
        fs::write(out.join("script.tsv"), &lines)?;
        if unsupported > 0 {
            eprintln!("AOIMY01: {unsupported} entries indexed only. No script text decoded.");
        }
    }
    fs::write(
        out.join(if scripts {
            "template.tsv"
        } else {
            "observed.tsv"
        }),
        template.rows,
    )?;
    println!(
        "{} script entries, {} Japanese fields, {unique} unique, {} new capture keys",
        index.lines().count() - 1,
        lines.lines().count() - 1,
        template.seen.len() - unique
    );
    if unsupported > 0 && captures.is_empty() {
        return Err(Error::other("AOIMY01 requires runtime captures"));
    }
    Ok(())
}

#[test]
fn directory_bounds() {
    let mut data = [0; 40];
    data[..8].copy_from_slice(b"AOIBOX8\0");
    data[8] = 1;
    data[32] = 40;
    assert!(directory(&data).is_ok());
    data[36] = 1;
    assert!(directory(&data).is_err());
    assert!(directory(&data[..39]).is_err());
    data[..8].copy_from_slice(b"AOIMY01\0");
    data[8..12].copy_from_slice(&1u32.to_be_bytes());
    data[32..36].copy_from_slice(&40u32.to_be_bytes());
    data[36] = 0;
    assert_eq!(directory(&data).unwrap().1[0].offset, 40);
}
#[test]
fn counted_pool() {
    for (format, header, mask) in [
        (Format::Dragon, b"AOIEV8\0\0", 95),
        (Format::Green, b"AOIEV\0\0\0", 90),
    ] {
        let mut event = header.to_vec();
        event.extend(4u32.to_le_bytes());
        event.extend(2u32.to_le_bytes());
        event.extend([0x30, 4, 1, 0]);
        event.extend(b"sprite.iph\0");
        event.extend(SHIFT_JIS.encode("　試験。").0.as_ref());
        event.push(0);
        for v in &mut event {
            *v ^= mask
        }
        assert_eq!(
            pool(format, &event).unwrap().fields,
            vec![(1, 31, "　試験。".to_string())]
        );
        event.push(mask);
        assert!(pool(format, &event).is_err());
        event.truncate(33);
        assert!(pool(format, &event).is_err());
    }
}
