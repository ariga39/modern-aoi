use aoi_assets::{
    agf::{decode, header, header_prefix},
    agf_pack::all,
    hd::Operation::*,
};
use std::fs;

fn put(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes())
}

fn image(version: u32, w: u32, h: u32, words: &[u32]) -> Vec<u8> {
    let start = if version == 1 { 116 } else { 128 };
    let mut b = vec![0; start];
    b[..4].copy_from_slice(b"AGF\0");
    put(&mut b, 4, version);
    put(&mut b, 12, if version == 1 { 116 } else { 24 });
    if version == 2 {
        put(&mut b, 16, 128);
        put(&mut b, 88, 1);
    }
    put(&mut b, 24, if version == 1 { 92 } else { 100 });
    for offset in [28, 36] {
        put(&mut b, offset, w);
        put(&mut b, offset + 4, h)
    }
    put(&mut b, 44, (-3.5f32).to_bits());
    for x in words {
        b.extend(x.to_le_bytes())
    }
    let size = b.len() as u32;
    put(&mut b, 8, size);
    b
}

#[test]
fn commands_and_overlap() {
    let b = image(1, 12, 1, &[0x201, 1, 2, 0x202, 3, 0x20203, 4, 5, 0x400204]);
    let img = decode(&b).unwrap();
    assert_eq!(img.origin, [-3.5, 0.]);
    assert_eq!(
        img.bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| v[0])
            .collect::<Vec<_>>(),
        [1, 2, 3, 3, 4, 5, 4, 5, 4, 5, 0, 0]
    );
}

#[test]
fn tile_padding_and_placement() {
    let mut b = image(
        2,
        4,
        2,
        &[
            0, 0x415247, 0, 0, 1, 0, 4, 2, 44, 36, 0, 0x801, 1, 2, 3, 99, 4, 5, 6, 99,
        ],
    );
    put(&mut b, 84, 1);
    assert_eq!(
        decode(&b)
            .unwrap()
            .bgra
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| v[0])
            .collect::<Vec<_>>(),
        [0, 1, 2, 3, 0, 4, 5, 6]
    );
    put(&mut b, 128 + 24, 5);
    assert!(decode(&b).is_err());
}

#[test]
fn reject_malformed_commands_and_headers() {
    let mut b = image(1, 4, 1, &[0x402, 42]);
    for n in 0..b.len() {
        assert!(decode(&b[..n]).is_err())
    }
    for cmd in [0, 0x105, 0x401, 0x502, 0x202, 0x100104, 0xfffffe03] {
        put(&mut b, 116, cmd);
        assert!(decode(&b).is_err());
    }
    put(&mut b, 28, u32::MAX);
    put(&mut b, 32, u32::MAX);
    assert!(decode(&b).is_err());
}

fn delta(name: &str) -> Vec<u8> {
    let mut b = image(2, 4, 1, &[0x401, 0, 0x010203, 0, 0xff00ff00]);
    put(&mut b, 84, 0x80000010);
    put(&mut b, 108, 20);
    for c in name.encode_utf16().chain([0]) {
        b.extend(c.to_le_bytes())
    }
    let size = b.len() as u32;
    put(&mut b, 8, size);
    b
}

fn archive(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let table = entries.len() * 23;
    let mut b = vec![0; 24 + table];
    b[..4].copy_from_slice(b"VF\0\x02");
    b[4] = entries.len() as u8;
    b[6] = 23;
    put(&mut b, 8, table as u32);
    let mut units = 0;
    for (i, (name, _)) in entries.iter().enumerate() {
        put(&mut b, 16 + 23 * i, units);
        for ch in name.encode_utf16().chain([0]) {
            b.extend(ch.to_le_bytes());
            units += 1;
        }
    }
    put(&mut b, 16 + table, units);
    for (i, (_, data)) in entries.iter().enumerate() {
        let pos = b.len() as u32;
        put(&mut b, 26 + 23 * i, pos);
        for off in [30, 34] {
            put(&mut b, off + 23 * i, data.len() as u32);
        }
        b.extend(data);
    }
    let len = b.len() as u32;
    put(&mut b, 12, len);
    b
}

#[test]
fn path_crc_synthesis_alpha_and_verification() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path();
    let out = game.join("output");
    let base = image(1, 4, 1, &[0x402, 0xffff0000]);
    let file = game.join("EV.vfs");
    fs::write(
        &file,
        archive(&[("Sub\\Alt.AGF", delta("Base.agf")), ("BASE.AGF", base)]),
    )
    .unwrap();
    all(game, &out, Export).unwrap();
    let manifest = fs::read_to_string(out.join("manifest.tsv")).unwrap();
    let row = manifest
        .lines()
        .find(|row| row.contains("ev/sub/alt.agf"))
        .unwrap();
    let expected = [0xffff0000u32, 0x00010203, 0xffff0000, 0xff00ff00]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    assert!(row.contains(&format!(
        "\t{:08x}\ttrue\tbase.agf\t",
        crc32fast::hash(&expected)
    )));
    let png = out.join(row.split('\t').next_back().unwrap());
    let original = image::open(&png).unwrap().into_rgba8();
    assert_eq!(original[(1, 0)].0, [1, 2, 3, 0]);
    all(game, &out, Pack(None)).unwrap();
    all(game, &out, Verify).unwrap();
    let index = out.join("manifest.tsv");
    fs::write(
        &index,
        manifest.replace("ev/sub/alt.agf", "ev/sub/moved.agf"),
    )
    .unwrap();
    assert!(all(game, &out, Verify).is_err());
    fs::write(&index, &manifest).unwrap();
    let extra = out.join("extra.png");
    fs::copy(&png, &extra).unwrap();
    assert!(all(game, &out, Verify).is_err());
    fs::remove_file(extra).unwrap();
    let mut scaled = image::open(&png).unwrap().into_rgba8();
    assert_eq!(scaled[(1, 0)].0, [255, 0, 0, 191]);
    assert_eq!(scaled[(2, 0)].0, [255, 0, 0, 64]);
    scaled[(1, 0)][3] = 192;
    scaled.save(&png).unwrap();
    assert!(all(game, &out, Verify).is_err());
    original.save(&png).unwrap();
    assert!(all(game, &out, Verify).is_err());
    fs::write(&file, archive(&[("loop.agf", delta("loop.agf"))])).unwrap();
    assert!(all(game, &out, Export).is_err());
}

#[test]
fn split_volume_lookup_and_missing_base() {
    let tmp = tempfile::tempdir().unwrap();
    let game = tmp.path();
    let mut a = archive(&[("base.agf", image(1, 4, 1, &[0x402, 0xff222222]))]);
    let mut b = archive(&[("delta.agf", delta("base.agf"))]);
    a[38] = b'A';
    b[38] = b'B';
    fs::write(game.join("evA.vfs"), &a).unwrap();
    fs::write(game.join("evB.vfs"), &b).unwrap();
    let mut list = archive(&[("base.agf", vec![]), ("delta.agf", vec![])]);
    list[1] = b'L';
    list[26..39].copy_from_slice(&a[26..39]);
    list[49..62].copy_from_slice(&b[26..39]);
    fs::write(game.join("ev.vfl"), &list).unwrap();
    let out = game.join("export");
    all(game, &out, Export).unwrap();
    let manifest = fs::read_to_string(out.join("manifest.tsv")).unwrap();
    assert!(manifest.contains("ev/delta.agf"));
    list[61] = b'C';
    fs::write(game.join("ev.vfl"), &list).unwrap();
    assert!(all(game, &out, Export).is_err());
}

#[test]
fn metadata_without_payload() {
    for (version, min) in [(1, 116), (2, 124)] {
        let b = image(version, 3, 2, &[0x602, 7]);
        let raster = decode(&b).unwrap();
        let h = header(&b).unwrap();
        assert_eq!(h, header_prefix(&b[..min], b.len()).unwrap());
        assert_eq!(
            (h.version, h.width, h.height, h.frame, h.origin),
            (
                raster.version,
                raster.width,
                raster.height,
                raster.frame,
                raster.origin
            )
        );
        assert_eq!(h.start, b.len() - 8);
        assert!(header(&b[..min]).is_err());
        assert!(header_prefix(&b[..min - 1], b.len()).is_err());
        let offset = if version == 1 { 12 } else { 16 };
        for (at, value) in [
            (0, 0),
            (4, 3),
            (24, 0),
            (28, 0),
            (32, 0),
            (28, u32::MAX),
            (offset, min as u32 - 1),
            (offset, b.len() as u32 + 1),
        ] {
            let mut bad = b.clone();
            put(&mut bad, at, value);
            assert!(header(&bad).is_err());
            assert!(header_prefix(&bad[..min], bad.len()).is_err());
        }
    }
}
