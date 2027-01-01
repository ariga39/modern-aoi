use crate::{detect::*, library::*, packs, paths::Paths, profiles, runner, translations};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture(root: &Path, exe: &str, dll: &str) -> PathBuf {
    let dir = root.join(exe.trim_end_matches(".exe"));
    fs::create_dir(&dir).unwrap();
    for file in [exe, dll, "AgS.dll", "etc.vfs", "setup.exe"] {
        fs::write(dir.join(file), file).unwrap()
    }
    dir
}
#[test]
fn multiline_maps_count_messages() {
    let dir = tempfile::tempdir().unwrap();
    let map = dir.path().join("lines.tsv");
    fs::write(
        &map,
        "context\tsource\ttarget\nb/e\ta\\nb\tA\\nB\nb/e\ta\\nc\tA\\nC\nb/e\ta\\nc\tA\\nC",
    )
    .unwrap();
    assert_eq!(translations::count(&map).unwrap(), 2);
    fs::write(&map, "context\tsource\ttarget\nb/e\ta\\nb\tA\\nB\\nC").unwrap();
    assert!(translations::count(&map).is_err());
}
#[test]
fn template_and_local_maps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("translations");
    let example = root.join("example.tsv");
    assert!(
        fs::read_to_string(&example)
            .unwrap()
            .starts_with("context\tsource\ttarget")
    );
    assert_eq!(translations::count(&example).unwrap(), 4);
    let tmp = tempfile::tempdir().unwrap();
    let map = tmp.path().join("local.tsv");
    fs::write(&map, "context\tsource\ttarget\nui\tx\tA\nb/e\tx\tB").unwrap();
    assert_eq!(translations::count(&map).unwrap(), 2);
    fs::write(&map, "x\tA").unwrap();
    assert_eq!(translations::count(&map).unwrap(), 1);
}

#[test]
fn detect_profiles_and_process_aliases() {
    let tmp = tempfile::tempdir().unwrap();
    let adm = profiles::all().iter().filter(|p| p.adm.is_some()).map(|p| {
        (
            p.exe.as_str(),
            if p.engine == Engine::Adm41 {
                "adm41.dll"
            } else {
                "adm40.dll"
            },
            p.id.as_str(),
            p.engine,
        )
    });
    for (exe, dll, id, engine) in adm.chain([
        ("direct.exe", "d3d9.dll", "", Engine::D3D9),
        ("normal.exe", "test.dll", "", Engine::Native),
    ]) {
        let g = inspect(&fixture(tmp.path(), exe, dll)).unwrap();
        assert_eq!(g.engine, engine);
        assert_eq!(g.exe, exe);
        assert!(g.ags && g.vfs == 1);
        if !id.is_empty() {
            assert_eq!(g.id, id);
            assert!(runner::running(&g, &[(format!("{id}.bin"), 0)]));
        }
    }
}
#[test]
fn library_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = fixture(root, "sample.exe", "adm41.dll");
    let id = inspect(&dir).unwrap().id;
    fs::create_dir_all(root.join(format!("packs/{id}-2x"))).unwrap();
    fs::create_dir(root.join("translations")).unwrap();
    fs::write(
        root.join(format!("translations/{id}-opening-zh.tsv")),
        "a\tb",
    )
    .unwrap();
    let paths = Paths::resolve(root, None).unwrap();
    let mut lib = Library::load(&paths).unwrap();
    assert!(lib.0.is_empty());
    assert_eq!(lib.scan(root, root).unwrap(), 1);
    assert_eq!(lib.add(root, &dir).unwrap(), 0);
    assert!(!lib.0[0].hd && lib.0[0].map.is_some());
    assert_eq!(lib.0[0].install.support(), Support::Experimental);
    lib.0[0].map = None;
    lib.0[0].pack = None;
    lib.save(&paths).unwrap();
    let lib = Library::load(&paths).unwrap();
    assert!(lib.0[0].map.is_none() && lib.0[0].pack.is_none());
    assert_eq!(lib.0.len(), 1);
}
#[test]
fn display_preferences_upgrade_and_launch() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths::resolve(root, None).unwrap();
    let mut lib = Library::default();
    for exe in ["sample.exe", "sample_b.exe"] {
        lib.add(root, &fixture(root, exe, "adm41.dll")).unwrap();
    }
    let mut old = serde_json::to_value(&lib).unwrap();
    for game in old.as_array_mut().unwrap() {
        let fields = game.as_object_mut().unwrap();
        fields.remove("backend");
        fields.remove("fullscreen");
    }
    fs::write(
        paths.data.join("launcher-library.json"),
        serde_json::to_vec(&old).unwrap(),
    )
    .unwrap();
    let mut lib = Library::load(&paths).unwrap();
    assert_eq!(lib.0[0].backend(), Backend::D3d11);
    assert!(!lib.0[0].fullscreen);
    lib.0[0].backend = Some(Backend::Gdi);
    lib.0[0].fullscreen = true;
    lib.save(&paths).unwrap();
    let saved = Library::load(&paths).unwrap();
    for (g, (backend, fullscreen)) in saved.0.iter().zip([("gdi", "1"), ("d3d11", "0")]) {
        let mut cmd = std::process::Command::new("unused");
        cmd.env("MODERN_AOI_BACKEND", "external");
        runner::display_env(&mut cmd, g);
        let env = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            env[std::ffi::OsStr::new("MODERN_AOI_BACKEND")],
            Some(backend.as_ref())
        );
        assert_eq!(
            env[std::ffi::OsStr::new("MODERN_AOI_FULLSCREEN")],
            Some(fullscreen.as_ref())
        );
    }
}
#[test]
fn adm40_defaults_to_gdi_and_respects_saved_d3d11() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths::resolve(root, None).unwrap();
    let mut lib = Library::default();
    lib.add(root, &fixture(root, "sample.exe", "adm40.dll"))
        .unwrap();
    assert_eq!(lib.0[0].backend(), Backend::Gdi);
    for (choice, expected) in [
        (None, "gdi"),
        (Some(Backend::D3d11), "d3d11"),
        (Some(Backend::Gdi), "gdi"),
    ] {
        lib.0[0].backend = choice;
        lib.save(&paths).unwrap();
        let saved = Library::load(&paths).unwrap();
        let mut cmd = std::process::Command::new("unused");
        runner::display_env(&mut cmd, &saved.0[0]);
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "MODERN_AOI_BACKEND" && v == Some(expected.as_ref()))
        );
    }
}
#[test]
fn map_matches_proxy() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path().join("opening.tsv");
    fs::write(&p, "\u{feff}あ\t好\nあ\t新\n\tbad\nx\ty\tz\nno\nb\t\n").unwrap();
    assert_eq!(translations::count(&p).unwrap(), 2);
    fs::write(
        &p,
        "context\tsource\ttarget\nb/a#1@7\tx\t甲\nb/b#1\tx\t乙\nui\tx\t丙",
    )
    .unwrap();
    assert_eq!(translations::count(&p).unwrap(), 3);
    for bad in ["b#1\tx\t甲", "b/a#1\tx\t甲\nb/a#1\ty\t乙"] {
        fs::write(&p, format!("context\tsource\ttarget\n{bad}")).unwrap();
        assert!(translations::count(&p).is_err());
    }
}
#[test]
fn pack_stats() {
    let tmp = tempfile::tempdir().unwrap();
    let p = tmp.path();
    fs::write(p.join("a.PNG"), "123").unwrap();
    assert!(!packs::stats(p).unwrap().manifest);
    fs::write(p.join("manifest.tsv"), "header").unwrap();
    let s = packs::stats(p).unwrap();
    assert!(s.manifest);
    assert_eq!((s.png, s.bytes), (1, 3));
}
#[test]
fn refuses_unknown_dll_and_existing_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = fixture(root, "sample.exe", "adm41.dll");
    let g = inspect(&dir).unwrap();
    let backup = dir.join("adm_backup.dll");
    fs::write(&backup, "keep").unwrap();
    assert!(runner::restore(root, &g).is_err());
    assert_eq!(fs::read_to_string(backup).unwrap(), "keep");
    assert_eq!(
        fs::read_to_string(dir.join("adm41.dll")).unwrap(),
        "adm41.dll"
    );
}
#[test]
fn rejects_junctions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let dir = fixture(root, "sample.exe", "adm41.dll");
    let save = dir.join("sample.sav");
    fs::create_dir(&save).unwrap();
    let g = inspect(&dir).unwrap();
    let linked = dir.join("adm_backup.dll");
    let status=runner::hidden("powershell.exe").args(["-NoProfile","-Command","New-Item -ItemType Junction -Path $env:TEST_LINK -Target $env:TEST_SAVE -ErrorAction Stop | Out-Null"]).env("TEST_LINK",&linked).env("TEST_SAVE",&save).status().unwrap();
    assert!(status.success());
    assert!(runner::restore(root, &g).is_err());
    assert!(crate::local(&linked.join("new")).is_err());
}

#[test]
fn portable_data_and_read_only_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("portable");
    let local = tmp.path().join("appdata");
    fs::create_dir(&dir).unwrap();
    let portable = Paths::resolve(&dir, Some(local.clone())).unwrap();
    assert_eq!(portable.resources, dir);
    assert_eq!(portable.data, dir.join("data"));
    // A file in place of the directory makes the write probe fail even as admin.
    fs::remove_dir(&portable.data).unwrap();
    fs::write(&portable.data, b"keep").unwrap();
    let fallback = Paths::resolve(&dir, Some(local.clone())).unwrap();
    assert_eq!(fallback.resources, dir);
    assert_eq!(fallback.data, local.join("modern-aoi"));
    Library::default().save(&fallback).unwrap();
    assert!(fallback.data.join("launcher-library.json").is_file());
    assert_eq!(fs::read(portable.data).unwrap(), b"keep");
    assert!(Paths::resolve(&dir, None).is_err());
}

#[test]
fn checkout_uses_run() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path();
    fs::create_dir(repo.join("launcher")).unwrap();
    fs::write(repo.join("launcher/Cargo.toml"), "").unwrap();
    let paths = Paths::resolve(&repo.join("target/release"), None).unwrap();
    assert_eq!(paths.resources, repo);
    assert_eq!(paths.diagnostics("green"), repo.join("run/green-diag"));
    assert_eq!(paths.evidence(), repo.join("target/launcher-evidence"));
}

// A minimal PE32 header with the same two fields the proxy checks in memory.
pub(crate) fn ags_header(stamp: u32, size: u32) -> Vec<u8> {
    let mut header = vec![0u8; 512];
    header[..2].copy_from_slice(b"MZ");
    header[0x3c] = 0x80;
    let nt = &mut header[0x80..];
    nt[..4].copy_from_slice(b"PE\0\0");
    nt[4..6].copy_from_slice(&0x14cu16.to_le_bytes());
    nt[8..12].copy_from_slice(&stamp.to_le_bytes());
    nt[20] = 224;
    nt[24..26].copy_from_slice(&0x10bu16.to_le_bytes());
    nt[0x50..0x54].copy_from_slice(&size.to_le_bytes());
    header
}
#[test]
fn verified_profiles_require_both_ags_fields_and_matching_adm() {
    let tmp = tempfile::tempdir().unwrap();
    for p in profiles::all().iter().filter(|p| p.adm.is_some()) {
        let exe = p.exe.as_str();
        let dll = if p.engine == Engine::Adm41 {
            "adm41.dll"
        } else {
            "adm40.dll"
        };
        let edition = &p.editions[0];
        let (stamp, size) = (
            edition.ags_timestamp.unwrap(),
            edition.ags_image_size.unwrap(),
        );
        let dir = fixture(tmp.path(), exe, dll);
        for (t, s, expected) in [
            (stamp, size + 1, Support::Experimental),
            (stamp + 1, size, Support::Experimental),
            (stamp, size, Support::Verified),
        ] {
            let header = ags_header(t, s);
            let layout = p.adm.as_ref().unwrap();
            assert_eq!(
                unsafe { layout.engine.matches(header.as_ptr()) },
                expected == Support::Verified
            );
            fs::write(dir.join("AGS.dll"), header).unwrap();
            assert_eq!(inspect(&dir).unwrap().support(), expected);
        }
        let mut lib = Library::default();
        lib.add(tmp.path(), &dir).unwrap();
        let mut cmd = std::process::Command::new("unused");
        runner::display_env(&mut cmd, &lib.0[0]);
        let wire = cmd
            .get_envs()
            .find(|(k, _)| *k == "MODERN_AOI_ADM")
            .unwrap()
            .1
            .unwrap()
            .to_str()
            .unwrap();
        assert_eq!(aoi_assets::profile::Adm::decode(wire), p.adm);
        fs::rename(
            dir.join(dll),
            dir.join(if dll == "adm41.dll" {
                "adm40.dll"
            } else {
                "adm41.dll"
            }),
        )
        .unwrap();
        assert_eq!(inspect(&dir).unwrap().support(), Support::Experimental);
    }
    let dir = fixture(tmp.path(), "plain.exe", "d3d9.dll");
    assert_eq!(inspect(&dir).unwrap().support(), Support::Native);
}
#[test]
fn changed_installation_loses_hd_on_reload() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths::resolve(root, None).unwrap();
    let profile = profiles::find("dragon").unwrap();
    let edition = &profile.editions[0];
    let dir = fixture(root, &profile.exe, "adm41.dll");
    fs::create_dir_all(root.join(format!("packs/{}-2x", profile.pack_name))).unwrap();
    fs::write(
        dir.join("AGS.dll"),
        ags_header(
            edition.ags_timestamp.unwrap(),
            edition.ags_image_size.unwrap(),
        ),
    )
    .unwrap();
    let mut lib = Library::default();
    lib.add(root, &dir).unwrap();
    assert!(lib.0[0].hd);
    lib.save(&paths).unwrap();
    fs::write(dir.join("AGS.dll"), "unknown").unwrap();
    let game = &Library::load(&paths).unwrap().0[0];
    assert_eq!(game.install.support(), Support::Experimental);
    assert!(!game.hd);
}

#[test]
fn acv_packs_and_display() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let mut lib = Library::default();
    let game = fixture(root, "sample.exe", "adm41.dll");
    lib.add(root, &game).unwrap();
    let g = &mut lib.0[0];
    g.install.engine = Engine::AcvD3d9;
    for profile in profiles::all()
        .iter()
        .filter(|p| p.engine == Engine::AcvD3d9 && !p.editions[0].certified_files.is_empty())
    {
        let (id, pack) = (profile.id.as_str(), profile.pack_name.as_str());
        g.install.id = id.into();
        let path = root.join(format!("packs/{pack}-2x"));
        fs::create_dir_all(&path).unwrap();
        let map = root.join(format!("translations/{pack}-opening-zh.tsv"));
        fs::create_dir_all(map.parent().unwrap()).unwrap();
        fs::write(&map, "context\tsource\ttarget\nui\tX\tY").unwrap();
        g.discover(root).unwrap();
        assert!(g.maps.contains(&map));
        g.map = Some(map.clone());
        assert!(g.packs.contains(&path));
        assert_eq!(g.install.support(), Support::Experimental);
        g.fullscreen = true;
        let mut cmd = std::process::Command::new("unused");
        runner::display_env(&mut cmd, g);
        runner::language_env(&mut cmd, g).unwrap();
        let env = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            env[std::ffi::OsStr::new("MODERN_AOI_TEXT_MAP")],
            Some(map.as_os_str())
        );
        assert_eq!(
            env[std::ffi::OsStr::new("MODERN_AOI_FONT")],
            Some(g.font.as_ref())
        );
        assert_eq!(
            env.get(std::ffi::OsStr::new("MODERN_AOI_SCRIPT_VM"))
                .copied()
                .flatten(),
            profile
                .script_vm
                .map(|vm| vm.encode())
                .as_deref()
                .map(std::ffi::OsStr::new)
        );
        assert_eq!(
            env[std::ffi::OsStr::new("MODERN_AOI_DIALOGUE_SCALE")],
            Some("118".as_ref())
        );
        for key in ["MODERN_AOI_FULLSCREEN", "MODERN_AOI_2X"] {
            assert_eq!(env[std::ffi::OsStr::new(key)], Some("1".as_ref()));
        }
        assert!(!env.contains_key(std::ffi::OsStr::new("MODERN_AOI_BACKEND")));
        assert!(
            env[std::ffi::OsStr::new("__COMPAT_LAYER")]
                .unwrap()
                .to_string_lossy()
                .ends_with("HIGHDPIAWARE")
        );
    }
}

#[test]
fn separate_diagnostic_sessions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths::resolve(root, None).unwrap();
    let mut lib = Library::default();
    lib.add(root, &fixture(root, "sample.exe", "adm41.dll"))
        .unwrap();
    lib.0[0].capture = true;
    lib.save(&paths).unwrap();
    let mut lib = Library::load(&paths).unwrap();
    let g = &mut lib.0[0];
    assert!(g.capture);
    g.install.id = "kaitou".into();
    g.install.engine = Engine::AcvD3d9;
    g.install.edition = Some("Standard".into());
    g.map = Some(root.join("private/sample.tsv"));
    let a = paths.session(g).unwrap();
    let b = paths.session(g).unwrap();
    assert_ne!(a, b);
    assert_eq!(paths.latest_session("kaitou"), b);
    let meta = fs::read_to_string(b.join("session-meta.tsv")).unwrap();
    for s in [
        "edition\tStandard",
        "backend\td3d9",
        "dialogue_scale\t118",
        "text_map\tsample.tsv",
    ] {
        assert!(meta.contains(s))
    }
    assert!(!meta.contains("private"));
}

#[test]
fn acv_launch_choices_override_local_settings() {
    use std::ffi::OsStr;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let paths = Paths::resolve(root, None).unwrap();
    let mut lib = Library::default();
    let dir = fixture(root, "sample.exe", "adm41.dll");
    lib.add(root, &dir).unwrap();
    let g = &mut lib.0[0];
    g.install.id = "kaitou".into();
    g.install.engine = Engine::AcvD3d9;
    let local = dir.join("modern-aoi.toml");
    let map = root.join("selected.tsv");
    fs::write(&map, "context\tsource\ttarget\nui\tx\tA").unwrap();
    let check = |g: &mut Game, hd: bool, translated: bool, capture: bool| {
        g.hd = hd;
        g.map = translated.then(|| map.clone());
        g.capture = capture;
        let mut cmd = std::process::Command::new("unused");
        runner::proxy_env(&mut cmd, g, &paths).unwrap();
        let env = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
        let value = |key: &str| env[OsStr::new(key)].unwrap();
        assert_eq!(value("MODERN_AOI_2X"), if hd { "1" } else { "0" });
        assert_eq!(
            value("MODERN_AOI_TEXT_MAP"),
            if hd && translated {
                map.as_os_str()
            } else {
                OsStr::new("")
            }
        );
        let diag = value("MODERN_AOI_DIAG_DIR");
        if hd && capture {
            assert_eq!(Path::new(diag), paths.latest_session("kaitou"));
        } else {
            assert!(diag.is_empty());
        }
    };
    check(g, false, true, true);
    fs::write(&local, "scale=2\ntext_map='local.tsv'\ndiag_dir='logs'").unwrap();
    check(g, false, true, true);
    for translated in [false, true] {
        for capture in [false, true] {
            check(g, true, translated, capture);
        }
    }
}

#[test]
fn surviving_main_process_is_directory_scoped() {
    if std::env::var_os("AOI_TEST_CHILD").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(15));
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let root = temp.path().join(name);
        fs::create_dir(&root).unwrap();
        let mut game = inspect(&fixture(&root, "sample.exe", "adm41.dll")).unwrap();
        game.dir = root;
        game
    };
    let game = make("game");
    let other = make("game-clean");
    let child = game.dir.join("main.bin");
    fs::copy(std::env::current_exe().unwrap(), &child).unwrap();
    let mut process = runner::hidden(&child)
        .env("AOI_TEST_CHILD", "1")
        .arg("surviving_main_process_is_directory_scoped")
        .spawn()
        .unwrap();
    let list = runner::processes().unwrap();
    let active = runner::running(&game, &list);
    let collision = runner::running(&other, &list);
    process.kill().unwrap();
    process.wait().unwrap();
    assert!(active && !collision);
}
