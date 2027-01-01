use crate::{
    detect::{Install, inspect},
    directory, gen2,
    library::{Backend, Game},
    local, packs,
    paths::Paths,
    translations, tree,
};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsStr,
    fs::{self, File},
    os::windows::ffi::OsStrExt,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::Diagnostics::ToolHelp::*,
};

pub(crate) fn hidden(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.creation_flags(0x08000000);
    cmd
}
pub fn processes() -> Result<Vec<(String, u32)>> {
    let mut names = vec![];
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        ensure!(snap != INVALID_HANDLE_VALUE, "无法检查运行中的游戏");
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let n = e
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(e.szExeFile.len());
            names.push((
                String::from_utf16_lossy(&e.szExeFile[..n]).to_lowercase(),
                e.th32ProcessID,
            ));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    ensure!(!names.is_empty(), "无法检查运行中的游戏");
    Ok(names)
}
fn process_image(pid: u32) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Threading::*;
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(h);
        (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&path[..len as usize])))
    }
}
pub fn running(g: &Install, names: &[(String, u32)]) -> bool {
    let exe = g.exe.to_lowercase();
    let stem = exe.trim_end_matches(".exe");
    let mut candidates = vec![
        exe.clone(),
        format!("{stem}.bin"),
        format!("{stem}.bin.exe"),
        format!("{stem}.log"),
        format!("{stem}.log.exe"),
    ];
    if g.engine == crate::detect::Engine::AcvD3d9 {
        candidates.push(format!("{}.bin", stem.trim_end_matches("dl")));
    }
    for suffix in [".bin", ".bin.exe", ".exe", ".log", ".log.exe"] {
        candidates.push(format!("{}{suffix}", g.id));
    }
    candidates.push("main.bin".into());
    names.iter().any(|(n, pid)| {
        candidates.contains(n)
            && process_image(*pid)
                .and_then(|p| Some((p.parent()?.canonicalize().ok()?, g.dir.canonicalize().ok()?)))
                .is_none_or(|(a, b)| a == b)
    })
}
fn guard(run: &Path, g: &Install) -> Result<File> {
    let current = inspect(&g.dir)?;
    ensure!(
        current.id == g.id
            && current.engine == g.engine
            && current.exe == g.exe
            && current.edition == g.edition
            && current.verified == g.verified,
        "安装信息已变化，请重新添加游戏"
    );
    directory(run)?;
    let path = run.join(format!("{}.lock", g.id));
    local(&path)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.try_lock().context("游戏正在部署")?;
    ensure!(!running(g, &processes()?), "请先关闭正在运行的游戏");
    Ok(file)
}

const BACKUP: &str = "adm_backup.dll";
pub fn backup_name(g: &Install) -> &'static str {
    if g.engine == crate::detect::Engine::AcvD3d9 {
        gen2::BACKUP
    } else {
        BACKUP
    }
}

fn is_proxy(data: &[u8], adm: &str) -> Result<bool> {
    if adm == gen2::DLL {
        return gen2::is_proxy(data);
    }
    let pe = object::read::pe::PeFile32::parse(data).context("需要 32 位 ADM DLL")?;
    // The original ADM linker left VirtualSize zero. Match the Windows loader
    // for these sections in the parser's private buffer only.
    let mut image = std::borrow::Cow::Borrowed(data);
    for section in pe.section_table().iter() {
        if section.virtual_size.get(object::LittleEndian) == 0 {
            let offset = std::ptr::addr_of!(section.virtual_size) as usize - data.as_ptr() as usize;
            image.to_mut()[offset..offset + 4].copy_from_slice(
                &section
                    .size_of_raw_data
                    .get(object::LittleEndian)
                    .to_le_bytes(),
            );
        }
    }
    let pe = object::read::pe::PeFile32::parse(image.as_ref())?;
    let exports = pe.export_table()?.context("缺少 DLL 导出表")?.exports()?;
    let has = |name: &[u8]| exports.iter().any(|e| e.name == Some(name));
    ensure!(
        has(b"_ADM_Start@24") && has(b"_ADM_DisplayScreen3@36") == (adm == "adm40"),
        "ADM 版本不匹配"
    );
    let mut linked = false;
    if let Some(imports) = pe.import_table()? {
        for entry in imports.descriptors()? {
            let name = imports.name(entry?.name.get(object::LittleEndian))?;
            linked |= name.eq_ignore_ascii_case(BACKUP.as_bytes());
        }
    }
    let proxy = has(b"trace_count");
    ensure!(
        linked == proxy && (proxy || exports.iter().all(|e| e.target.is_address())),
        "无法确认 DLL 来源，已停止操作"
    );
    Ok(proxy)
}
fn paths(g: &Install) -> Result<(PathBuf, PathBuf)> {
    let adm = g.engine.proxy().context("原生游戏无需代理")?;
    let dll = g.dir.join(format!("{adm}.dll"));
    let backup = g.dir.join(backup_name(g));
    local(&dll)?;
    local(&backup)?;
    Ok((dll, backup))
}
pub fn patched(g: &Install) -> Result<bool> {
    let (dll, backup) = paths(g)?;
    let adm = g.engine.proxy().unwrap();
    if adm == gen2::DLL {
        gen2::validate(g)?
    }
    let proxy = is_proxy(&fs::read(dll)?, adm)?;
    ensure!(
        proxy == backup.try_exists()?,
        "代理与备份状态不一致，请检查游戏目录"
    );
    if proxy {
        ensure!(!is_proxy(&fs::read(backup)?, adm)?, "备份不是原版 DLL");
    }
    Ok(proxy)
}
fn move_new(src: &Path, dst: &Path) -> Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    // Unlike std::fs::rename on Windows, MoveFileW never replaces an existing backup.
    if unsafe { MoveFileW(wide(src).as_ptr(), wide(dst).as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
fn proxy_bytes(root: &Path, adm: &str) -> Result<Vec<u8>> {
    let file = format!("{adm}.dll");
    let sibling = std::env::current_exe()?.with_file_name(&file);
    let target = "i686-pc-windows-msvc";
    let path = if sibling.try_exists()? {
        sibling
    } else {
        let path = root.join(format!("target/{target}/release/{file}"));
        if !path.try_exists()? && root.join("Cargo.toml").is_file() {
            let status = hidden("cargo")
                .current_dir(root)
                .args([
                    "build",
                    "--locked",
                    "--release",
                    "-p",
                    if adm == gen2::DLL { "acv" } else { adm },
                    "--target",
                    target,
                ])
                .status()?;
            ensure!(status.success(), "无法编译 x86 代理");
        }
        path
    };
    local(&path)?;
    let data = fs::read(&path).with_context(|| format!("请将预编译的 {file} 放到启动器旁"))?;
    ensure!(is_proxy(&data, adm)?, "未找到匹配的代理 DLL");
    Ok(data)
}
fn swap_acv(
    original: tempfile::NamedTempFile,
    staging: tempfile::NamedTempFile,
    dll: &Path,
    backup: &Path,
) -> Result<()> {
    original.persist_noclobber(backup)?;
    if let Err(error) = staging.persist(dll) {
        fs::remove_file(backup)?;
        return Err(error.into());
    }
    Ok(())
}
fn install(g: &Install, data: &[u8]) -> Result<()> {
    use std::io::Write;
    let (dll, backup) = paths(g)?;
    let installed = patched(g)?;
    if installed && fs::read(&dll)? == data {
        return Ok(());
    }
    let mut staging = tempfile::NamedTempFile::new_in(&g.dir)?;
    staging.write_all(data)?;
    staging.as_file().sync_all()?;
    ensure!(!running(g, &processes()?), "请先关闭游戏");
    if installed {
        staging.persist(dll)?;
    } else if g.engine == crate::detect::Engine::AcvD3d9 {
        // Create an exclusive backup first. The live name remains present
        // until the same-directory atomic replacement succeeds.
        ensure!(gen2::is_proxy(data)?, "Invalid ACV proxy");
        let mut original = tempfile::NamedTempFile::new_in(&g.dir)?;
        std::io::copy(&mut File::open(&dll)?, &mut original)?;
        original.as_file().sync_all()?;
        ensure!(!running(g, &processes()?), "请先关闭游戏");
        swap_acv(original, staging, &dll, &backup)?;
    } else {
        move_new(&dll, &backup)?;
        if let Err(e) = staging.persist_noclobber(&dll) {
            move_new(&backup, &dll).context("无法回滚，请保留 adm_backup.dll")?;
            return Err(e.into());
        }
    }
    Ok(())
}
pub fn restore(data: &Path, g: &Install) -> Result<()> {
    let _lock = guard(data, g)?;
    ensure!(patched(g)?, "当前已是原版");
    let (dll, backup) = paths(g)?;
    ensure!(!running(g, &processes()?), "请先关闭游戏");
    fs::rename(backup, dll)?;
    Ok(())
}
// Launcher preferences take precedence over inherited process settings.
pub(crate) fn display_env(cmd: &mut Command, g: &Game) {
    cmd.env_remove("MODERN_AOI_ADM");
    if let Some(profile) = crate::profiles::find(&g.install.id)
        && profile.engine == g.install.engine
        && let Some(layout) = &profile.adm
    {
        cmd.env("MODERN_AOI_ADM", layout.encode());
    }
    if g.install.engine == crate::detect::Engine::AcvD3d9 {
        if let Some(profile) = crate::profiles::find(&g.install.id) {
            cmd.env(
                "MODERN_AOI_DIALOGUE_SCALE",
                profile.dialogue_scale.unwrap_or(118).to_string(),
            );
            if let Some(vm) = profile.script_vm {
                cmd.env("MODERN_AOI_SCRIPT_VM", vm.encode());
            }
            if let Some(tags) = &profile.dialogue_tags {
                cmd.env("MODERN_AOI_DIALOGUE_TAGS", tags.join(","));
            }
        }
        // ACV loads after the first HWND. Request DPI awareness at process startup.
        let mut layers = std::env::var_os("__COMPAT_LAYER").unwrap_or_default();
        if !layers.is_empty() {
            layers.push(" ")
        }
        layers.push("HIGHDPIAWARE");
        cmd.env("__COMPAT_LAYER", layers);
        cmd.env("MODERN_AOI_2X", "1").env(
            "MODERN_AOI_FULLSCREEN",
            if g.fullscreen { "1" } else { "0" },
        );
        return;
    }
    cmd.env(
        "MODERN_AOI_BACKEND",
        match g.backend() {
            Backend::D3d11 => "d3d11",
            Backend::Gdi => "gdi",
        },
    )
    .env(
        "MODERN_AOI_FULLSCREEN",
        if g.fullscreen { "1" } else { "0" },
    );
}

pub(crate) fn language_env(cmd: &mut Command, g: &Game) -> Result<()> {
    if let Some(t) = &g.map {
        translations::count(t)?;
        if g.install.engine == crate::detect::Engine::AcvD3d9 {
            ensure!(
                aoi_assets::context::Table::parse(&fs::read_to_string(t)?).contextual,
                "ACV requires a contextual TSV"
            );
        }
        cmd.env("MODERN_AOI_TEXT_MAP", t);
    }
    cmd.env("MODERN_AOI_FONT", &g.font);
    Ok(())
}

pub(crate) fn proxy_env(cmd: &mut Command, g: &Game, paths: &Paths) -> Result<()> {
    let i = &g.install;
    if i.engine == crate::detect::Engine::AcvD3d9 {
        // Empty values explicitly disable standalone settings until selected below.
        cmd.env("MODERN_AOI_TEXT_MAP", "")
            .env("MODERN_AOI_DIAG_DIR", "");
        if !g.hd {
            cmd.env("MODERN_AOI_2X", "0");
            return Ok(());
        }
    }
    language_env(cmd, g)?;
    display_env(cmd, g);
    if g.capture {
        let diag = paths.session(g)?;
        cmd.env("MODERN_AOI_DIAG_DIR", diag);
        if i.engine == crate::detect::Engine::AcvD3d9 {
            for flag in ["MODERN_AOI_OFFSET_PROBE", "MODERN_AOI_UI_DUMP"] {
                if std::env::var(flag).as_deref() == Ok("1") {
                    cmd.env(flag, "1");
                }
            }
        }
    }
    Ok(())
}

pub fn launch(paths: &Paths, g: &Game, dump: bool) -> Result<Child> {
    let i = &g.install;
    let root = &paths.resources;
    let _lock = guard(&paths.data, i)?;
    ensure!(
        !dump || (g.hd && i.engine.proxy().is_some() && i.dir.starts_with(root.join("target"))),
        "抓帧仅限 target 下的高清测试副本"
    );
    let mut cmd = Command::new(i.dir.join(&i.exe));
    cmd.current_dir(&i.dir);
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy()
            .to_uppercase()
            .starts_with("MODERN_AOI_")
        {
            cmd.env_remove(k);
        }
    }
    if let Some(adm) = i.engine.proxy() {
        if g.hd {
            let pack = if let Some(path) = &g.pack {
                tree(path)?;
                let stats = packs::stats(path)?;
                ensure!(
                    stats.manifest && stats.png > 0 && i.expected.is_none_or(|v| v == stats.png),
                    "素材包不完整，请校验或取消挂载"
                );
                path.clone()
            } else {
                let empty = paths.data.join("empty");
                directory(&empty)?;
                ensure!(
                    fs::read_dir(&empty)?.next().is_none(),
                    "请清空数据目录下的 empty 文件夹"
                );
                empty
            };
            proxy_env(&mut cmd, g, paths)?;
            cmd.env("MODERN_AOI_HD_DIR", pack)
                .env("MODERN_AOI_CACHE_MB", "256");
            install(i, &proxy_bytes(root, adm)?)?;
        } else if patched(i)? && i.engine == crate::detect::Engine::AcvD3d9 {
            proxy_env(&mut cmd, g, paths)?;
        }
    }
    if dump {
        let out = paths.evidence();
        tree(&out)?;
        directory(&out)?;
        cmd.env("MODERN_AOI_DUMP_DIR", out)
            .env("MODERN_AOI_DUMP_FRAME", "154");
    }
    Ok(cmd.spawn()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn acv_profiles() -> impl Iterator<Item = &'static crate::profiles::Profile> {
        crate::profiles::all()
            .iter()
            .filter(|p| p.engine == crate::detect::Engine::AcvD3d9)
    }
    #[test]
    fn gen2_profiles_fail_closed() {
        for p in acv_profiles() {
            let exe = p.exe.as_str();
            let ags = p.editions[0].ags_dll.as_str();
            let temp = tempfile::tempdir().unwrap();
            for file in [
                exe,
                ags,
                "acv_d3d92.dll",
                "dinput8.dll",
                "fontfix.ini",
                "old.bak",
            ] {
                fs::write(temp.path().join(file), file).unwrap();
            }
            let game = inspect(temp.path()).unwrap();
            assert!(game.engine.proxy().is_none());
        }
    }

    #[test]
    #[ignore = "Requires MODERN_AOI_GAMES_ROOT and a release x86 proxy"]
    fn gen2_round_trip() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("MODERN_AOI_GAMES_ROOT").unwrap());
        let proxy = fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/i686-pc-windows-msvc/release/acv_d3d92.dll"),
        )?;
        ensure!(gen2::is_proxy(&proxy)?);
        for p in acv_profiles() {
            let (exe, id, title, ags) = (
                p.exe.as_str(),
                p.id.as_str(),
                p.title.as_str(),
                p.editions[0].ags_dll.as_str(),
            );
            let source = root.join(id);
            let original = inspect(&source)?;
            assert_eq!(original.engine, crate::detect::Engine::AcvD3d9);
            assert_eq!(original.title, title);
            let verified = !p.editions[0].certified_files.is_empty();
            let expected = if verified {
                crate::detect::Support::Verified
            } else {
                crate::detect::Support::Experimental
            };
            assert_eq!(original.support(), expected);
            let temp = tempfile::tempdir()?;
            let dir = temp.path();
            for file in [exe, ags, "acv_d3d92.dll"] {
                fs::copy(source.join(file), dir.join(file))?;
            }
            assert!(!inspect(dir)?.verified);
            for file in &p.editions[0].certified_files {
                let name = &file.name;
                fs::copy(source.join(name), dir.join(name))?;
            }
            if verified {
                fs::write(dir.join("PgsvTd.dll"), b"altered")?;
                assert_eq!(
                    inspect(dir)?.support(),
                    crate::detect::Support::Experimental
                );
                fs::copy(source.join("PgsvTd.dll"), dir.join("PgsvTd.dll"))?;
            }
            let personal = [
                "dinput8.dll",
                "fontfix.ini",
                "fontfix.before.ini",
                "Ags5.dll.orig.bak",
            ];
            for name in personal {
                fs::write(dir.join(name), name)?;
            }
            let stem = crate::profiles::pack_name(id);
            let pack = dir.join(format!("packs/{stem}-2x"));
            let map = dir.join(format!("translations/{stem}-opening-zh.tsv"));
            fs::create_dir_all(&pack)?;
            fs::create_dir_all(map.parent().unwrap())?;
            fs::write(&map, b"context\tsource\ttarget\n")?;
            let mut library = crate::library::Library::default();
            let index = library.add(dir, dir)?;
            assert_eq!(library.0[index].pack.as_ref(), Some(&pack));
            assert_eq!(library.0[index].map.as_ref(), Some(&map));
            assert_eq!(library.0[index].hd, verified);
            let game = inspect(dir)?;
            let (dll, bak) = paths(&game)?;
            let stock = fs::read(&dll)?;
            fs::write(&bak, b"existing")?;
            assert!(install(&game, &proxy).is_err());
            assert_eq!(fs::read(&bak)?, b"existing");
            fs::remove_file(&bak)?;
            install(&game, &proxy)?;
            install(&game, &proxy)?;
            assert!(patched(&game)?);
            assert_eq!(inspect(dir)?.support(), expected);
            assert_eq!(fs::read(&bak)?, stock);
            assert_eq!(fs::read(&dll)?, proxy);
            restore(&dir.join("locks"), &game)?;
            assert_eq!(fs::read(&dll)?, stock);
            assert!(!bak.exists());
            for file in personal {
                assert_eq!(fs::read_to_string(dir.join(file))?, file);
            }
        }
        Ok(())
    }
    #[test]
    fn sharing_violation_preserves_live_image() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir()?;
        let dll = tmp.path().join("proxy.dll");
        let backup = tmp.path().join("original.dll");
        let stock = crate::tests::ags_header(1, 1024);
        fs::write(&dll, &stock)?;
        let original = tempfile::NamedTempFile::new_in(tmp.path())?;
        let staged = tempfile::NamedTempFile::new_in(tmp.path())?;
        fs::write(original.path(), &stock)?;
        fs::write(staged.path(), crate::tests::ags_header(2, 2048))?;
        let _busy = File::options().read(true).share_mode(1).open(&dll)?;
        // Opening for write reports sharing violation. MoveFileEx may instead
        // report access denied when the destination denies delete sharing.
        assert_eq!(
            File::options()
                .write(true)
                .open(&dll)
                .unwrap_err()
                .raw_os_error(),
            Some(32)
        );
        let e = swap_acv(original, staged, &dll, &backup).unwrap_err();
        assert!(matches!(
            e.downcast_ref::<tempfile::PersistError>()
                .unwrap()
                .error
                .raw_os_error(),
            Some(5 | 32)
        ));
        assert!(!backup.exists());
        assert_eq!(fs::read(dll)?, stock);
        Ok(())
    }
    #[test]
    fn backup_never_overwrites_an_existing_file() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("adm41.dll");
        let bak = temp.path().join(BACKUP);
        fs::write(&src, b"original").unwrap();
        move_new(&src, &bak).unwrap();
        fs::write(&src, b"proxy").unwrap();
        assert!(move_new(&src, &bak).is_err());
        assert_eq!(fs::read(&src).unwrap(), b"proxy");
        assert_eq!(fs::read(&bak).unwrap(), b"original");
    }
}
