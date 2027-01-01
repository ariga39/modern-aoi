//! Replay the public x86 ABI in isolated stock and HD processes.
use super::*;
use std::{os::windows::ffi::OsStrExt, process::Command};
unsafe extern "system" fn echo(_: u32, _: u32, text: u32, _: u32, _: u32, _: u32, _: u32) -> u32 {
    text
}
#[test]
fn contextual_calls() {
    if std::env::var_os("ACV_TEXT_FIXTURE").is_none() {
        let tmp = tempfile::tempdir().unwrap();
        let map = tmp.path().join("map.tsv");
        std::fs::write(&map,concat!(
            "context\tsource\ttarget\ntest.box/a.txt\tはい\t同意\ntest.box/b.txt\tはい\t确认\nui\t戻る\t返回\n",
            "test.box/a.txt\t前半\\n後半\t整句\ntest.box/a.txt#100\tはい\t是的\ntest.box/a.txt#500\tはい\t收到\n",
            "test.box/a.txt#4706\t甲\\n乙\\n丙\t整句\\n下半\nui\tカード|詳細\t卡牌|说明\nui\t通常\t普通\nui\tはい\t确定\n",
            "ui\tガイド\t向导\nui\t建物前\t建筑前\nui\t星図帳\t星图册\nui\t説明\\n詳細\t说明\\n详情"
        )).unwrap();
        for (mode, probe) in [("0", "1"), ("1", "0"), ("1", "1")] {
            let status = Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "hooks::text_fixture::contextual_calls"])
                .env("ACV_TEXT_FIXTURE", "1")
                .env("MODERN_AOI_2X", mode)
                .env("MODERN_AOI_OFFSET_PROBE", probe)
                .env_remove("MODERN_AOI_HD_DIR")
                .env("MODERN_AOI_TEXT_MAP", &map)
                .status()
                .unwrap();
            assert!(status.success());
        }
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let diag = tmp.path().join("diag.tsv");
    diagnostics::start(
        File::options()
            .create(true)
            .append(true)
            .open(&diag)
            .unwrap(),
    );
    let main = unsafe { GetModuleHandleW(std::ptr::null()) };
    offset::init(main);
    let probe = hd() && std::env::var("MODERN_AOI_OFFSET_PROBE").unwrap() == "1";
    assert_eq!(offset::active(), probe);
    let file = tmp.path().join("box.vfs");
    let mut buf = [0u8; 124];
    buf[..16].copy_from_slice(b"A\0O\0I\0M\0Y\x000\x001\0\0\0");
    buf[19] = 2;
    for (i, key) in ["a.txt", "b.txt"].iter().enumerate() {
        let r = &mut buf[24 + i * 40..][..40];
        for (d, c) in r[..32]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(key.encode_utf16())
        {
            *d = c.to_le_bytes()
        }
        r[35] = 104 + i as u8 * 10;
        r[39] = 10;
    }
    buf[104..111].copy_from_slice(b"\x02\x88\x04\x6f\x30\x44\x30");
    let mut vf = vec![0u8; 65];
    vf[..8].copy_from_slice(b"VF\0\x02\x01\0\x17\0");
    vf[8] = 23;
    vf[12] = 189;
    vf[26] = 65;
    vf[30] = 124;
    vf[34] = 124;
    vf[39] = 9;
    vf[47..].copy_from_slice(b"t\0e\0s\0t\0.\0b\0o\0x\0\0\0");
    vf.extend_from_slice(&buf);
    std::fs::write(&file, vf).unwrap();
    let utf16 = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
    let name = utf16("test.box");
    opened(name.as_ptr() as _, 0, u32::MAX);
    let path = file
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    // Independent PE32 import tables. Each simulated caller has its own slots.
    assert!(modules().contains(&unsafe { GetModuleHandleW(std::ptr::null()) }));
    let mut a = imports(&[c"CreateFileW", c"CreateFileA", c"CloseHandle"]);
    // Preserve an import already redirected by another component.
    a[0x308..0x30c].copy_from_slice(&1u32.to_le_bytes());
    let b = imports(&[
        c"SetFilePointer",
        c"ReadFile",
        c"SetFilePointerEx",
        c"CloseHandle",
    ]);
    let before = (a.clone(), b.clone());
    unsafe {
        bind_files(&Imports::parse(a.as_ptr() as _, a.len() as _).unwrap());
        bind_files(&Imports::parse(b.as_ptr() as _, b.len() as _).unwrap());
    }
    macro_rules! import {
        ($image:ident,$index:expr,$module:ident) => {{
            let ptr = u32::from_le_bytes($image[0x300 + $index * 4..][..4].try_into().unwrap());
            assert_eq!(ptr, $module::invoke as *const () as u32);
            unsafe { std::mem::transmute::<u32, $module::Call>(ptr) }
        }};
    }
    assert_eq!(&a[0x308..0x30c], &1u32.to_le_bytes());
    let _create_a = import!(a, 1, file_create_a);
    let create = import!(a, 0, file_create);
    let seek = import!(b, 0, file_seek);
    let read = if probe {
        import!(b, 1, sampled_read)
    } else {
        import!(b, 1, file_read)
    };
    let seek_ex = import!(b, 2, file_seek_ex);
    let close = import!(b, 3, file_close);
    let h = unsafe { create(path.as_ptr() as _, 0x80000000, 1, 0, 3, 0, 0) };
    unsafe extern "system" fn echo_source(_: u32, src: u32) -> u32 {
        src
    }
    copy5::ORIGINAL.set(echo_source).unwrap();
    static GLOBAL: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn sprite(a: u32, b: u32, c: u32, d: u32, e: u32) -> u32 {
        a ^ b ^ c ^ d ^ e
    }
    sprite5::ORIGINAL.set(sprite).unwrap();
    let target = sprite5::target();
    assert_eq!(target == sprite5::invoke as *const () as usize, !probe);
    let call = unsafe { std::mem::transmute::<usize, sprite5::Call>(target) };
    let consume = |handle, n| {
        let mut bytes = [0u8; 128];
        let mut count = 0u32;
        assert_ne!(
            unsafe {
                read(
                    handle,
                    bytes.as_mut_ptr() as _,
                    n,
                    &mut count as *mut _ as _,
                    0,
                )
            },
            0
        );
        assert_eq!(count, n);
        if n == 10 {
            let src = bytes.as_ptr() as u32 + 3;
            let input = utf16("[f9S30e0u]はい");
            let p = input.as_ptr() as u32;
            let obj = Box::new([src + 1; 1]);
            let ptr = obj.as_ptr() as u32;
            GLOBAL.store(src + 2, Ordering::Relaxed);
            for _ in 0..34 {
                assert_eq!(unsafe { call(p, src, ptr, 0, 1) }, p ^ src ^ ptr ^ 1);
            }
            GLOBAL.store(0, Ordering::Relaxed);
            for _ in 0..70 {
                assert_eq!(unsafe { copy5::invoke(0, src) }, src);
            }
        }
    };
    assert_ne!(h, u32::MAX);
    full::ORIGINAL.set(echo).unwrap();
    piece::ORIGINAL.set(echo).unwrap();

    let mut kept = Vec::new();
    for (offset, target) in [(104, "同意"), (114, "确认")] {
        unsafe {
            assert_eq!(seek(h, 65, 0, 0), 65);
            consume(h, 104);
            if offset == 114 {
                assert_ne!(seek_ex(h, 10, 0, 0, 1), 0)
            }
            consume(h, 10);
            let active = script::current();
            assert!(matches!(active, script::Context::Entry(_)));
            if offset == 104 && hd() {
                vm::checked_end_pc_and_nested_routes();
                use vm::Route::*;
                let render = |route, s: &str| {
                    let input = utf16(s);
                    let p = vm::simulate(route, || {
                        piece::invoke(0, 0, input.as_ptr() as u32, 0, 0, 0, 0)
                    });
                    wide(p, 2048).unwrap()
                };
                assert_eq!(render(Replay, "はい"), "同意");
                let hits = &crate::counters::translation_hit_ui;
                let before = hits.load(Ordering::Relaxed);
                assert_eq!(render(Replay, "[f9S30e0u]ガイド"), "[f9S30e0u]ガイド");
                assert_eq!(render(Entry, "[f9S30e0u]ガイド"), "[f9S30e0u]ガイド");
                assert_eq!(render(Replay, "説明"), "説明");
                assert_eq!(render(Ui, "[s4c7e0r30]カード|詳細"), "[s4c7e0r30]卡牌|说明");
                assert_eq!(render(Ui, "[s5c7e0]建物前"), "[s5c7e0]建筑前");
                assert_eq!(render(Ui, "[s6c7e0]星図帳"), "[s6c7e0]星图册");
                assert_eq!(hits.load(Ordering::Relaxed), before + 3);
                assert_eq!(render(Dialogue(100), "はい"), "是的");
                assert_eq!(render(Replay, "[f9S30e0u]はい"), "[f9S30e0u]是的");
                assert_eq!(render(Dialogue(500), "はい"), "收到");
                assert_eq!(render(Replay, "はい"), "收到");
                assert_eq!(render(Entry, "はい"), "同意");
                assert_eq!(render(Dialogue(4706), "甲"), "整句");
                assert_eq!(render(Ui, "はい"), "确定");
                assert_eq!(render(Ui, "[s4r32]カード|詳細"), "[s4r32]卡牌|说明");
                assert_eq!(render(Ui, "[S22c7e0]通常"), "[S22c7e0]普通");
                assert_eq!(render(Replay, "はい"), "收到");
                assert_eq!(render(Dialogue(4706), "乙"), "下半");
                assert_eq!(render(Dialogue(4706), "[f9S30e0u]丙"), "[f9S30e0u]　");
                assert_eq!(render(Replay, "丙"), "　");
                assert_eq!(render(Dialogue(100), "不一致"), "不一致");
                assert_eq!(
                    render(Dialogue(4706), "[s4r32]カード|詳細"),
                    "[s4r32]カード|詳細"
                );
            }
            let agf = tmp.path().join("sample.agf");
            std::fs::write(&agf, b"sample").unwrap();
            let image = create(
                utf16(agf.to_str().unwrap()).as_ptr() as _,
                0x80000000,
                1,
                0,
                3,
                0,
                0,
            );
            consume(image, 6);
            close(image);
            opened(name.as_ptr() as _, 0, u32::MAX);
            let again = create(path.as_ptr() as _, 0x80000000, 1, 0, 3, 0, 0);
            consume(again, 65);
            consume(again, 104);
            close(again);
            assert_eq!(script::current(), active);
            if offset == 104 {
                for (input, target) in [
                    ("[f9s6e0u]前半", "[f9s6e0u]整句"),
                    ("[rs5]戻る", "[rs5]返回"),
                    ("[K2S1]後半", "[K2S1]　"),
                ] {
                    let text = utf16(input);
                    let p = text.as_ptr() as u32;
                    let out = vm::simulate(
                        if hd() && input.starts_with("[rs5]") {
                            vm::Route::Ui
                        } else {
                            vm::Route::Entry
                        },
                        || piece::invoke(0, 0, p, 0, 0, 0, 0),
                    );
                    if hd() {
                        kept.push((out, target.to_string()))
                    } else {
                        assert_eq!(out, p)
                    }
                }
                assert_eq!(
                    crate::counters::translation_hit_multiline.load(Ordering::Relaxed),
                    if hd() { 5 } else { 0 }
                );
                assert_eq!(
                    crate::counters::translation_suppressed_lines.load(Ordering::Relaxed),
                    2 * u32::from(hd())
                );
            }
            for (prefix, invoke) in [
                (
                    "[f9s6e0u]",
                    full::invoke as unsafe extern "system" fn(_, _, _, _, _, _, _) -> _,
                ),
                ("[f9S30e0u]", piece::invoke),
            ] {
                let input = utf16(&format!("{prefix}はい"));
                let p = input.as_ptr() as u32;
                let out = invoke(0, 0, p, 0, 0, 0, 0);
                if hd() {
                    kept.push((out, format!("{prefix}{target}")))
                } else {
                    assert_eq!(out, p)
                }
                let stale = utf16("いいえ");
                let p = stale.as_ptr() as u32;
                assert_eq!(invoke(0, 0, p, 0, 0, 0, 0), p);
            }
        }
    }
    for (ptr, s) in kept {
        assert_eq!(wide(ptr, 100), Some(s))
    }
    unsafe { seek(h, 169, 0, 0) };
    consume(h, 20);
    assert!(matches!(script::current(), script::Context::Ambiguous(_)));
    unsafe { close(h) };
    restore();
    let rows = std::fs::read_to_string(diag).unwrap();
    assert_eq!(
        rows.matches("translation_miss\ttest.box/a.txt\tいいえ\t")
            .count(),
        1
    );
    assert_eq!(
        rows.matches("translation_miss\ttest.box/b.txt\tいいえ\t")
            .count(),
        1
    );
    assert!(!rows.contains("translation_miss\tui\t"));
    assert!(rows.contains("script_read\ttest.box/a.txt"));
    assert!(rows.contains("iat_restored\tms="));
    if hd() {
        assert_eq!(
            rows.matches(
                "ptr_probe\t_AoiStringwCpy@8\tin_buf=true\toffset=3\tctx=test.box/a.txt\tcaller=acv"
            )
            .count(),
            64
        );
        assert_eq!(
            rows.matches("vm_miss\tctx=test.box/a.txt\treason=length_mismatch")
                .count(),
            1
        );
        assert!(rows.contains("active=(0x123400,501)\tobj=0x"));
        assert!(rows.contains("obj_buf=0x123400\tobj_len=500\tobj_pc=500"));
        assert!(rows.contains("ptr_probe\tReadFile\tin_buf=true\toffset=0"));
        assert!(rows.contains("ptr_probe\t_PGSVTDL_CreatePieceTextFull@28\tin_buf=false"));
        assert!(rows.contains(".exe+0x"));
    } else {
        assert!(!rows.contains("ptr_probe"))
    }
    assert_eq!(rows.matches("main_pe\t").count(), usize::from(probe));
    assert_eq!(
        rows.matches("offset_probe_call\t").count(),
        if probe { 32 } else { 0 }
    );
    if probe {
        let rva = &GLOBAL as *const _ as u32 - main as u32;
        assert!(rows.contains("expected=[3]\ttext=はい\theaders=[0]"));
        assert!(rows.contains("loc=esp+0x8\tdelta=3"));
        assert!(rows.contains("loc=esp+0xc->+0x0\tdelta=4"));
        assert!(rows.contains(&format!("loc=data+0x{rva:x}\tdelta=5")));
        for seq in 1..=32 {
            assert!(
                rows.matches(&format!("offset_probe_hit\tseq={seq}\t"))
                    .count()
                    < 128
            );
        }
    } else {
        assert!(!rows.contains("offset_probe_"))
    }
    assert_eq!((a, b), before);
    assert!(!script::tracked(h));
}

// One section with identical raw offsets and RVAs. Initialize each IAT
// slot with the actual kernel32 address, as the Windows loader would.
fn imports(names: &[&std::ffi::CStr]) -> Vec<u8> {
    let mut pe = vec![0u8; 1024];
    for (at, value) in [
        (0, 0x5a4du32),
        (60, 64),
        (64, 0x4550),
        (68, 0x1014c),
        (84, 224),
        (88, 0x10b),
        (88 + 56, 1024),
        (88 + 60, 512),
        (88 + 92, 16),
        (88 + 104, 512),
        (88 + 108, 40),
        (320, 512),
        (324, 512),
        (328, 512),
        (332, 512),
        (512, 0x280),
        (524, 0x240),
        (528, 0x300),
    ] {
        pe[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    pe[0x240..0x24d].copy_from_slice(b"kernel32.dll\0");
    for (i, name) in names.iter().enumerate() {
        let rva = 0x340 + i * 32;
        let bytes = name.to_bytes_with_nul();
        pe[rva + 2..][..bytes.len()].copy_from_slice(bytes);
        pe[0x280 + i * 4..][..4].copy_from_slice(&(rva as u32).to_le_bytes());
        let proc = unsafe {
            GetProcAddress(
                GetModuleHandleA(c"kernel32.dll".as_ptr().cast()),
                name.as_ptr().cast(),
            )
        }
        .unwrap();
        pe[0x300 + i * 4..][..4].copy_from_slice(&(proc as usize).to_le_bytes());
    }
    pe
}

#[test]
fn main_image_imports() {
    unsafe {
        let main = GetModuleHandleW(std::ptr::null());
        let data = Imports::loaded(main).unwrap();
        let kernel = GetModuleHandleW(windows_sys::w!("kernel32.dll"));
        for symbol in [c"ReadFile", c"CloseHandle"] {
            let slot = data.slot(b"KERNEL32.dll", symbol.to_bytes()).unwrap();
            let expected = GetProcAddress(kernel, symbol.as_ptr().cast()).unwrap();
            assert_eq!(
                super::read::<1>(slot as _),
                Some([expected as *const () as u32])
            );
        }
    }
}
#[test]
fn mapped_import_bounds() {
    let parse = |buf: &[u8]| Imports::parse(buf.as_ptr() as _, buf.len() as _);
    let pe = imports(&[c"ReadFile"]);
    assert!(!parse(&pe).unwrap().engine());
    for (at, value) in [
        (0, 0u32),
        (60, u32::MAX),
        (64, 0),
        (84, 96),
        (88, 0x20b),
        (144, 1025),
        (180, 1),
        (192, 1000),
        (196, 20),
        (524, 1024),
    ] {
        let mut bad = pe.clone();
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(parse(&bad).is_none(), "offset {at}");
    }
    for (at, value) in [
        (512, 1023u32),
        (528, 1024),
        (528, 769),
        (0x280, 1023),
        (0x280, 0x80000001),
    ] {
        let mut bad = pe.clone();
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(
            parse(&bad)
                .unwrap()
                .slot(b"kernel32.dll", b"ReadFile")
                .is_none()
        );
    }
    for name in [b"Ags4.dll", b"AGS5.DLL", b"Aoi4.dll", b"aoi5.dll"] {
        let mut other = pe.clone();
        other[0x240..0x248].copy_from_slice(name);
        other[0x248] = 0;
        assert!(parse(&other).unwrap().engine());
    }
}
