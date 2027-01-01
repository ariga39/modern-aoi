use crate::{library::Game, runner::hidden};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::Duration,
};

#[derive(Default, Clone)]
pub struct Stats {
    pub png: usize,
    pub bytes: u64,
    pub manifest: bool,
}
pub fn stats(dir: &Path) -> Result<Stats> {
    crate::local(dir)?;
    let mut s = Stats::default();
    for entry in fs::read_dir(dir)? {
        let e = entry?;
        if !e.file_type()?.is_file() {
            continue;
        }
        if e.path()
            .extension()
            .is_some_and(|v| v.eq_ignore_ascii_case("png"))
        {
            s.png += 1;
            s.bytes += e.metadata()?.len()
        }
        if e.file_name() == "manifest.tsv" {
            s.manifest = e.metadata()?.len() > 0
        }
    }
    Ok(s)
}
pub fn cover(dir: &Path, out: &Path) -> Result<()> {
    let index = fs::read_to_string(dir.join("manifest.tsv"))?;
    let mut choices = vec![];
    for row in index.lines() {
        let cols: Vec<_> = row.split('\t').collect();
        if let [_, name, w, h, .., file] = cols.as_slice() {
            let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else {
                continue;
            };
            let n = name.to_ascii_lowercase();
            let title = n.starts_with("tit_") || n.starts_with("title");
            if (title || n.starts_with("bg"))
                && w >= 600
                && h >= 400
                && w > h
                && Path::new(file).file_name().is_some_and(|f| f == *file)
            {
                choices.push((!title, dir.join(file)));
            }
        }
    }
    choices.sort_by_key(|x| x.0);
    let src = choices.iter().find(|x| x.1.is_file()).context("无标题图")?;
    crate::local(&src.1)?;
    crate::directory(out.parent().unwrap())?;
    crate::local(out)?;
    let img = image::open(&src.1)?.thumbnail(800, 600);
    let mut tmp = tempfile::NamedTempFile::new_in(out.parent().unwrap())?;
    img.write_to(&mut tmp, image::ImageFormat::Png)?;
    tmp.persist(out)?;
    Ok(())
}

pub struct Task {
    cancel: Arc<AtomicBool>,
    pub log: Receiver<String>,
    pub done: Receiver<Result<PathBuf>>,
}
impl Task {
    pub fn start(root: PathBuf, g: Game) -> Self {
        let (tx, log) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            let _ = finish.send(work(&root, &g, &flag, &tx));
        });
        Self { cancel, log, done }
    }
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release)
    }
}
impl Drop for Task {
    fn drop(&mut self) {
        self.cancel()
    }
}
fn step(cmd: &mut Command, label: &str, cancel: &AtomicBool, tx: &Sender<String>) -> Result<()> {
    ensure!(!cancel.load(Ordering::Acquire), "已取消");
    let _ = tx.send(label.into());
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("无法启动{label}"))?;
    let readers: [Box<dyn std::io::Read + Send>; 2] = [
        Box::new(child.stdout.take().unwrap()),
        Box::new(child.stderr.take().unwrap()),
    ];
    for reader in readers {
        let tx = tx.clone();
        thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
    }
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.success(), "{label}失败 ({status})");
            return Ok(());
        }
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            child.wait()?;
            anyhow::bail!("已取消")
        }
        thread::sleep(Duration::from_millis(150))
    }
}
fn work(root: &Path, g: &Game, flag: &AtomicBool, tx: &Sender<String>) -> Result<PathBuf> {
    let game = &g.install;
    ensure!(
        crate::detect::inspect(&game.dir)?.id == game.id,
        "游戏目录已变化"
    );
    let pack = g.pack.as_ref().context("请先选择素材包")?;
    crate::tree(pack)?;
    let sibling = std::env::current_exe()?.with_file_name("aoi-assets.exe");
    let assets = if sibling.try_exists()? {
        sibling
    } else {
        root.join("target/release/aoi-assets.exe")
    };
    if !assets.try_exists()? {
        ensure!(
            root.join("Cargo.toml").is_file(),
            "请将 aoi-assets.exe 放在启动器旁"
        );
        step(
            hidden("cargo").current_dir(root).args([
                "build",
                "--release",
                "--locked",
                "-p",
                "aoi-assets",
            ]),
            "编译素材工具",
            flag,
            tx,
        )?;
    }
    step(
        hidden(&assets)
            .current_dir(root)
            .arg("verify2x")
            .arg(&game.dir)
            .arg(pack),
        "校验素材包",
        flag,
        tx,
    )?;
    Ok(pack.clone())
}
