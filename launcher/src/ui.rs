use crate::i18n::Lang;
use anyhow::{Result, ensure};
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    prelude::FluentBuilder,
    *,
};
use launcher::{
    detect::{Engine, Support},
    paths::Paths,
};
use launcher::{
    library::{Backend, Game, Library},
    packs, runner, translations,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

const BG: u32 = 0x10131c;
const SIDE: u32 = 0x171b27;
const CARD: u32 = 0x1c2130;
const BORDER: u32 = 0x303749;
const MUTED: u32 = 0xa2acc2;
const LILAC: u32 = 0xb6adff;
const MINT: u32 = 0x6ce0ba;
const TEXT: u32 = 0xf0f2ff;
const AMBER: u32 = 0xffca72;
const TABS: [&str; 3] = ["高清素材", "翻译与字体", "代理与运行"];

struct Cover {
    path: PathBuf,
    image: Arc<Image>,
}
pub struct Launcher {
    paths: Paths,
    lang: Lang,
    covers: HashMap<String, Cover>,
    counts: HashMap<PathBuf, usize>,
    proxy_status: Result<bool, String>,
    lib: Library,
    index: usize,
    page: usize,
    search: Entity<InputState>,
    font: Entity<InputState>,
    processes: Vec<(String, u32)>,
    message: String,
    job: Option<packs::Task>,
    log: Vec<String>,
    stats: HashMap<PathBuf, packs::Stats>,
    verified: Option<PathBuf>,
    launching: bool,
    picker: Picker,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Add,
    Scan,
    Pack,
    Map,
}

// Keep the original action until its dialog finishes, including cancellation.
#[derive(Default)]
struct Picker(Option<Pick>);
impl Picker {
    // A queued click can arrive before Windows disables the owner. Keep
    // the selected game stable while a pack or map request is outstanding.
    fn accept(&mut self, action: &Action) -> bool {
        if self.0.is_some() {
            return false;
        }
        if let Action::Choose(kind) = action {
            self.0 = Some(*kind);
        }
        true
    }

    fn finish(&mut self, path: Option<PathBuf>) -> Option<Action> {
        let kind = self.0.take()?;
        Some(Action::Picked(kind, path?))
    }
}
#[derive(Clone)]
enum Action {
    Language(Lang),
    Choose(Pick),
    Picked(Pick, PathBuf),
    Select(usize),
    Tab(usize),
    Play,
    Mode(bool),
    Renderer(Backend),
    Fullscreen(bool),
    Open(PathBuf),
    Remove,
    Pack(Option<PathBuf>),
    Verify,
    Cancel,
    Map(Option<PathBuf>),
    Font(String),
    Custom,
    Capture,
    OpenCapture,
    Restore,
    Diagnostics,
}

fn open(p: &Path, l: Lang) -> Result<()> {
    ensure!(p.exists(), "{} · {}", l.t("尚未生成"), p.display());
    if p.is_dir() {
        Command::new("explorer.exe").arg(p).spawn()?;
    } else {
        ensure!(
            p.extension().is_some_and(|s| s.eq_ignore_ascii_case("tsv")),
            l.t("请选择 TSV 文件")
        );
        Command::new("notepad.exe").arg(p).spawn()?;
    }
    Ok(())
}
fn row() -> Div {
    div().flex().items_center().gap_3()
}
fn col() -> Div {
    div().flex().flex_col().gap_3()
}
fn muted(label: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(label.into())
}
fn heading(label: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(17.))
        .child(label.into())
}
fn card() -> Div {
    col()
        .bg(rgb(CARD))
        .border_1()
        .border_color(rgb(BORDER))
        .rounded_xl()
        .p_4()
        .flex_shrink_0()
}
fn pill(label: &'static str, experimental: bool) -> Div {
    div()
        .rounded_md()
        .px_2()
        .py_1()
        .text_size(px(12.))
        .text_color(rgb(if experimental { AMBER } else { MINT }))
        .bg(rgb(if experimental { 0x483421 } else { 0x1c3937 }))
        .child(label)
}
fn capability(g: &Game, l: Lang, full: bool) -> &'static str {
    match g.install.support() {
        Support::Verified if full => l.t("已验证 · 2× 高清 + 翻译"),
        Support::Verified => l.t("2× 高清 + 翻译"),
        Support::Experimental => l.t("实验性"),
        Support::Native => l.t("原生直启"),
    }
}
fn cover(covers: &HashMap<String, Cover>, g: &Game, w: f32) -> Div {
    let d = div()
        .w(px(w))
        .h(px(w * 0.75))
        .flex_shrink_0()
        .rounded_lg()
        .overflow_hidden()
        .bg(rgb(0x333552))
        .flex()
        .items_center()
        .justify_center();
    if let Some(p) = covers.get(&g.install.id) {
        d.child(
            img(p.image.clone())
                .size_full()
                .object_fit(ObjectFit::Cover),
        )
    } else {
        d.text_color(rgb(LILAC))
            .text_size(px(w * 0.36))
            .child(g.install.title.chars().next().unwrap_or('G').to_string())
    }
}
fn button(label: impl Into<SharedString>, a: Action, cx: &Context<Launcher>) -> Button {
    let s = label.into();
    Button::new(s.clone())
        .label(s)
        .on_click(cx.listener(move |v, _, w, cx| v.act(a.clone(), w, cx)))
}
fn choice(
    id: impl Into<ElementId>,
    active: bool,
    a: Action,
    cx: &Context<Launcher>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .rounded_lg()
        .px_3()
        .py_2()
        .cursor_pointer()
        .bg(rgb(if active { 0x343153 } else { 0x242b3b }))
        .text_color(rgb(if active { LILAC } else { MUTED }))
        .hover(|h| h.bg(rgb(0x383e55)).text_color(rgb(TEXT)))
        .on_click(cx.listener(move |v, _, w, cx| v.act(a.clone(), w, cx)))
}
impl Launcher {
    pub fn new(
        paths: Paths,
        l: Lang,
        lib: Library,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(w, cx).placeholder(l.t("搜索游戏")));
        let font = cx.new(|cx| InputState::new(w, cx).placeholder(l.t("输入自定义字体名称")));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        cx.spawn(async move |this, cx| {
            let mut tick = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                tick += 1;
                if this
                    .update(cx, |v, cx| {
                        if tick % 5 == 0
                            && let Ok(list) = runner::processes()
                            && list != v.processes
                        {
                            v.processes = list;
                            cx.notify();
                        }
                        if v.job.is_some() {
                            v.poll();
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        let mut v = Self {
            paths,
            lang: l,
            covers: HashMap::new(),
            counts: HashMap::new(),
            proxy_status: Ok(false),
            lib,
            index: 0,
            page: 0,
            search,
            font,
            processes: runner::processes().unwrap_or_default(),
            message: l.t("就绪").into(),
            job: None,
            log: vec![],
            stats: HashMap::new(),
            verified: None,
            launching: false,
            picker: Picker::default(),
        };
        v.refresh();
        v
    }
    fn refresh(&mut self) {
        self.stats.clear();
        self.counts.clear();
        let mut cached = std::mem::take(&mut self.covers);
        self.covers = self
            .lib
            .0
            .iter()
            .filter_map(|g| {
                let id = &g.install.id;
                let path = g.cover(&self.paths.data)?;
                let cover = if let Some(old) = cached.remove(id).filter(|old| old.path == path) {
                    old
                } else {
                    let bytes = std::fs::read(&path).ok()?;
                    Cover {
                        path,
                        image: Arc::new(Image::from_bytes(ImageFormat::Png, bytes)),
                    }
                };
                Some((id.clone(), cover))
            })
            .collect();
        if let Some(g) = self.lib.0.get(self.index) {
            if g.install.engine.proxy().is_some() {
                self.proxy_status = runner::patched(&g.install).map_err(|e| format!("{e:#}"));
            }
            for path in &g.maps {
                if let Ok(n) = translations::count(path) {
                    self.counts.insert(path.clone(), n);
                }
            }
            for path in &g.packs {
                if let Ok(stats) = packs::stats(path) {
                    self.stats.insert(path.clone(), stats);
                }
            }
        }
    }
    fn language(&mut self, l: Lang, w: &mut Window, cx: &mut Context<Self>) {
        self.lang = l;
        self.search
            .update(cx, |s, cx| s.set_placeholder(l.t("搜索游戏"), w, cx));
        self.font.update(cx, |s, cx| {
            s.set_placeholder(l.t("输入自定义字体名称"), w, cx)
        });
        self.message = l.t("就绪").into();
    }
    pub fn preview(
        &mut self,
        name: &str,
        parent: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match name {
            "proxy-zh" | "proxy-en" | "proxy-ja" => {
                self.page = 2;
                self.language(
                    match name {
                        "proxy-en" => Lang::En,
                        "proxy-ja" => Lang::Ja,
                        _ => Lang::Zh,
                    },
                    w,
                    cx,
                );
            }
            "translation" => self.page = 1,
            "scan" => {
                self.page = 2;
                let n = self.lib.scan(&self.paths.resources, parent)?;
                self.refresh();
                self.message = self.lang.scanned(n);
            }
            "en" => {
                self.page = 0;
                self.language(Lang::En, w, cx);
            }
            "ja" => {
                self.page = 1;
                self.language(Lang::Ja, w, cx);
            }
            "empty" => {
                self.lib.0.clear();
                self.language(Lang::Zh, w, cx);
            }
            _ => self.page = 0,
        }
        cx.notify();
        Ok(())
    }
    fn poll(&mut self) {
        let l = self.lang;
        let Some(task) = self.job.as_ref() else {
            return;
        };
        self.log.extend(task.log.try_iter());
        if self.log.len() > 8 {
            self.log.drain(..self.log.len() - 8);
        }
        if let Ok(result) = task.done.try_recv() {
            self.job = None;
            self.message = match result {
                Err(e) => l.t(&format!("{e:#}")).to_owned(),
                Ok(p) => {
                    self.verified = Some(p);
                    l.t("素材包校验通过").into()
                }
            };
            self.refresh();
        }
    }
    fn act(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) {
        if !self.picker.accept(&a) {
            return;
        }
        if let Err(e) = self.apply(a, w, cx) {
            self.message = format!(
                "{} · {}",
                self.lang.t("操作失败"),
                self.lang.t(&format!("{e:#}"))
            )
        }
        cx.notify()
    }
    fn apply(&mut self, a: Action, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        use self::Action::*;
        let l = self.lang;
        match a {
            Language(lang) => {
                lang.save(&self.paths.data)?;
                self.language(lang, w, cx);
                return Ok(());
            }
            Choose(kind) => {
                // rfd 0.17 runs async Windows dialogs on a dedicated STA.
                // Never run IFileDialog::Show inside the GPUI click callback.
                let dialog = rfd::AsyncFileDialog::new().set_parent(&*w);
                cx.spawn_in(w, async move |this, cx| {
                    let file = match kind {
                        Pick::Map => dialog.add_filter(l.t("译文"), &["tsv"]).pick_file().await,
                        _ => dialog.pick_folder().await,
                    };
                    let path = file.map(|f| f.path().to_owned());
                    let _ = cx.update(|w, cx| {
                        this.update(cx, |v, cx| {
                            if let Some(action) = v.picker.finish(path) {
                                v.act(action, w, cx);
                            }
                        })
                    });
                })
                .detach();
                return Ok(());
            }
            Picked(kind @ (Pick::Add | Pick::Scan), dir) => {
                if kind == Pick::Scan {
                    let n = self.lib.scan(&self.paths.resources, &dir)?;
                    self.message = l.scanned(n);
                } else {
                    self.index = self.lib.add(&self.paths.resources, &dir)?;
                    self.page = 0;
                    self.message = l.t("游戏已入库").into();
                }
                self.search.update(cx, |s, cx| s.set_value("", w, cx));
                self.refresh();
            }
            Select(i) => {
                self.index = i;
                self.page = 0;
                self.refresh();
                self.font.update(cx, |s, cx| s.set_value("", w, cx));
                return Ok(());
            }
            Tab(i) => {
                self.page = i;
                return Ok(());
            }
            Open(p) => return open(&p, l),
            Cancel => {
                if let Some(t) = &self.job {
                    t.cancel()
                }
                return Ok(());
            }
            _ => {
                let g = &mut self.lib.0[self.index];
                match a {
                    Play => {
                        ensure!(!self.launching, l.t("正在准备游戏"));
                        let paths = self.paths.clone();
                        let game = g.clone();
                        self.launching = true;
                        self.message = l.t("正在准备游戏…").into();
                        cx.spawn(async move |this, cx| {
                            let title = game.install.title.clone();
                            let result = cx
                                .background_executor()
                                .spawn(async move { runner::launch(&paths, &game, false) })
                                .await;
                            let _ = this.update(cx, |v, cx| {
                                v.launching = false;
                                v.message = match result {
                                    Ok(_) => {
                                        format!("{} · {}", v.lang.t("已启动"), v.lang.t(&title))
                                    }
                                    Err(e) => format!(
                                        "{} · {}",
                                        v.lang.t("启动失败"),
                                        v.lang.t(&format!("{e:#}"))
                                    ),
                                };
                                v.refresh();
                                v.processes = runner::processes().unwrap_or_default();
                                cx.notify()
                            });
                        })
                        .detach();
                        return Ok(());
                    }
                    Remove => {
                        ensure!(self.job.is_none(), l.t("请等待素材任务结束"));
                        self.lib.0.remove(self.index);
                        self.index = 0;
                        self.page = 0;
                        self.message = l.t("已从游戏库移除，游戏文件保持不变").into();
                        self.refresh()
                    }
                    Mode(hd) => {
                        g.hd = hd;
                        self.message = if hd {
                            l.t("已启用高清模式")
                        } else {
                            l.t("原版模式不加载翻译和诊断")
                        }
                        .into()
                    }
                    Pack(p) => {
                        g.pack = p;
                        g.hd |= g.install.verified;
                        self.refresh();
                    }
                    Picked(Pick::Pack, p) => {
                        let stats = packs::stats(&p)?;
                        ensure!(
                            stats.png > 0 && stats.manifest,
                            l.t("请选择包含 manifest.tsv 和 PNG 的目录")
                        );
                        if !g.packs.contains(&p) {
                            g.packs.push(p.clone())
                        }
                        g.pack = Some(p);
                        g.hd |= g.install.verified;
                        self.refresh();
                    }
                    Verify => {
                        ensure!(self.job.is_none(), l.t("已有任务在运行"));
                        self.log.clear();
                        self.verified = None;
                        self.job =
                            Some(packs::Task::start(self.paths.resources.clone(), g.clone()));
                        self.message = format!("{} · {}", l.t("正在处理"), l.t(&g.install.title));
                        return Ok(());
                    }
                    Picked(Pick::Map, p) => {
                        ensure!(translations::count(&p)? > 0, l.t("没有可用译文"));
                        if !g.maps.contains(&p) {
                            g.maps.push(p.clone())
                        }
                        g.map = Some(p);
                        self.refresh();
                    }
                    Map(p) => g.map = p,
                    Font(f) => g.font = f,
                    Custom => {
                        let value = self.font.read(cx).value().trim().to_owned();
                        ensure!(!value.is_empty(), l.t("请输入字体名称"));
                        g.font = value
                    }
                    Renderer(b) => g.backend = Some(b),
                    Fullscreen(on) => g.fullscreen = on,
                    Capture => g.capture = !g.capture,
                    OpenCapture => {
                        return open(
                            &self
                                .paths
                                .latest_session(&g.install.id)
                                .join("captured_text.tsv"),
                            l,
                        );
                    }
                    Diagnostics => {
                        let dir = self.paths.latest_session(&g.install.id);
                        launcher::directory(&dir)?;
                        return open(&dir, l);
                    }
                    Restore => {
                        runner::restore(&self.paths.data, &g.install)?;
                        self.refresh();
                        self.message = l.t("已还原原版 DLL").into();
                        return Ok(());
                    }
                    _ => unreachable!(),
                }
            }
        }
        self.lib.save(&self.paths)
    }
}

impl Launcher {
    fn sidebar(&self, cx: &Context<Self>) -> Div {
        let l = self.lang;
        let q = self.search.read(cx).value().to_lowercase();
        let mut list = div()
            .id("games")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_2();
        for (i, g) in self.lib.0.iter().enumerate() {
            let game = &g.install;
            if !format!(
                "{} {} {} {}",
                game.title,
                l.t(&game.title),
                game.id,
                game.exe
            )
            .to_lowercase()
            .contains(&q)
            {
                continue;
            }
            let active = runner::running(game, &self.processes);
            list = list.child(
                choice(("game", i), self.index == i, Action::Select(i), cx)
                    .flex_shrink_0()
                    .py_3()
                    .gap_3()
                    .when(i != self.index, |d| d.bg(rgb(SIDE)))
                    .child(cover(&self.covers, g, 52.))
                    .child(
                        col()
                            .gap_1()
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .text_color(rgb(TEXT))
                                    .child(l.t(&game.title).to_owned()),
                            )
                            .child(
                                muted(capability(g, l, false))
                                    .text_size(px(12.))
                                    .when(game.support() == Support::Experimental, |d| {
                                        d.text_color(rgb(AMBER))
                                    }),
                            ),
                    )
                    .child(div().rounded_full().size(px(7.)).bg(rgb(if active {
                        MINT
                    } else {
                        0x59617a
                    }))),
            );
        }
        col()
            .bg(rgb(SIDE))
            .w(px(266.))
            .flex_shrink_0()
            .h_full()
            .p_4()
            .gap_4()
            .child(
                row()
                    .py_2()
                    .child(
                        div()
                            .rounded_lg()
                            .px_2()
                            .py_1()
                            .text_color(rgb(BG))
                            .font_weight(FontWeight::BOLD)
                            .bg(rgb(LILAC))
                            .child("M"),
                    )
                    .child(heading("Modern Aoi").text_size(px(19.))),
            )
            .child(Input::new(&self.search).cleanable(true))
            .child(
                row()
                    .justify_between()
                    .child(muted(l.t("游戏库")))
                    .child(muted(self.lib.0.len().to_string())),
            )
            .child(list)
            .child(
                row().gap_1().justify_center().children(
                    [(Lang::Zh, "中"), (Lang::En, "EN"), (Lang::Ja, "日")]
                        .into_iter()
                        .map(|(lang, label)| {
                            choice(label, l == lang, Action::Language(lang), cx)
                                .text_size(px(12.))
                                .py_1()
                                .child(label)
                        }),
                ),
            )
            .child(
                row()
                    .justify_between()
                    .child(button(l.t("＋ 添加游戏"), Action::Choose(Pick::Add), cx))
                    .child(button(l.t("扫描目录"), Action::Choose(Pick::Scan), cx)),
            )
            .child(
                muted(format!(
                    "{} · {}",
                    l.t("非商用免费"),
                    env!("CARGO_PKG_REPOSITORY").trim_start_matches("https://")
                ))
                .font_family("Segoe UI")
                .text_size(px(if l == Lang::En { 9. } else { 10. }))
                .text_center()
                .whitespace_nowrap(),
            )
    }
    fn hero(&self, g: &Game, cx: &Context<Self>) -> Div {
        let l = self.lang;
        let i = &g.install;
        let active = runner::running(i, &self.processes);
        let mut info = col()
            .flex_1()
            .min_w_0()
            .gap_3()
            .child(
                row()
                    .child(pill(
                        capability(g, l, true),
                        i.support() == Support::Experimental,
                    ))
                    .child(muted(format!("{:?} · {}", i.engine, i.exe)).truncate()),
            )
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(29.))
                    .child(l.t(&i.title).to_owned()),
            )
            .child(muted(i.dir.display().to_string().replace('/', "\\")).truncate());
        if i.engine.proxy().is_some() {
            info = info.child(
                row()
                    .gap_1()
                    .child(choice("hd", g.hd, Action::Mode(true), cx).child(
                        if i.engine == Engine::AcvD3d9 {
                            "ACV 2×"
                        } else {
                            l.t("2× 高清")
                        },
                    ))
                    .child(choice("stock", !g.hd, Action::Mode(false), cx).child(l.t("原版 1×"))),
            );
        }
        if i.engine == Engine::AcvD3d9 && i.verified {
            info = info.child(muted(l.t("游戏中按 Alt+Enter 切换全屏")));
        } else if i.engine == Engine::AcvD3d9 {
            info = info.child(
                muted(l.t("实验性 ACV 2× 模式。按 Alt+Enter 切换无边框全屏。"))
                    .text_color(rgb(AMBER)),
            );
        } else if i.support() == Support::Experimental {
            info = info.child(
                muted(l.t(
                    "此版本未经验证。建议使用原版 1×。启用 2× 会替换 ADM，可能出现显示或输入异常。",
                ))
                .text_color(rgb(AMBER)),
            );
        }
        let play = div()
            .id("play")
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(MINT))
            .text_color(rgb(BG))
            .font_weight(FontWeight::BOLD)
            .h(px(42.))
            .w(px(140.))
            .rounded_lg()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0x91f4d3)))
            .child(if active {
                l.t("运行中")
            } else if self.launching {
                l.t("正在准备…")
            } else {
                l.t("▶  开始游戏")
            })
            .on_click(cx.listener(|v, _, w, cx| v.act(Action::Play, w, cx)));
        info = info.child(
            row()
                .flex_wrap()
                .gap_2()
                .mt_1()
                .child(play)
                .child(button(l.t("安装目录"), Action::Open(i.dir.clone()), cx).ghost())
                .child(button(l.t("从库移除"), Action::Remove, cx).ghost()),
        );
        row()
            .gap_6()
            .flex_shrink_0()
            .child(cover(&self.covers, g, 288.))
            .child(info)
    }
    fn assets(&self, g: &Game, cx: &Context<Self>) -> Div {
        let l = self.lang;
        let mut panel = card().child(
            row()
                .justify_between()
                .child(heading(l.t("素材包")))
                .child(button(l.t("＋ 添加素材包"), Action::Choose(Pick::Pack), cx)),
        );
        panel = panel.child(
            choice("no-pack", g.pack.is_none(), Action::Pack(None), cx).child(
                if g.install.engine == Engine::AcvD3d9 {
                    l.t("不挂载素材包 · 仅以 2× 渲染场景")
                } else {
                    l.t("不挂载素材包  ·  仅使用高清字体与翻译")
                },
            ),
        );
        for (n, path) in g.packs.iter().enumerate() {
            let selected = g.pack.as_ref() == Some(path);
            let valid = self.verified.as_ref() == Some(path);
            let info = match self.stats.get(path) {
                Some(s) => row()
                    .gap_2()
                    .flex_wrap()
                    .child(muted(format!(
                        "{} {} · {:.2} GB · {}",
                        s.png,
                        l.t("张 PNG"),
                        s.bytes as f64 / 1e9,
                        if s.manifest {
                            l.t("清单已就绪")
                        } else {
                            l.t("缺少清单")
                        }
                    )))
                    .child(
                        muted(if valid {
                            l.t("校验通过")
                        } else {
                            l.t("未校验")
                        })
                        .when(valid, |d| d.text_color(rgb(MINT))),
                    ),
                None => muted(l.t("目录不可用")),
            };
            panel = panel.child(
                choice(("pack", n), selected, Action::Pack(Some(path.clone())), cx)
                    .py_3()
                    .flex_shrink_0()
                    .child(if selected { "◉" } else { "○" })
                    .child(
                        col()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(TEXT))
                                    .child(path.display().to_string().replace('/', "\\")),
                            )
                            .child(info),
                    ),
            );
        }
        panel = panel.child(
            row()
                .child(button(l.t("校验素材包"), Action::Verify, cx))
                .when(self.job.is_some(), |d| {
                    d.child(button(l.t("取消任务"), Action::Cancel, cx))
                }),
        );
        col().child(panel).child(
            card()
                .gap_2()
                .child(heading(l.t("任务日志")))
                .when(self.log.is_empty(), |d| {
                    d.child(muted(l.t("暂无任务。校验进度会显示在这里。")))
                })
                .children(self.log.iter().map(|s| muted(l.t(s).to_owned()))),
        )
    }
    fn translation(&self, g: &Game, cx: &Context<Self>) -> Div {
        let l = self.lang;
        let mut maps = card()
            .gap_2()
            .child(
                row()
                    .justify_between()
                    .child(heading(l.t("游戏文本")))
                    .child(button(
                        l.t("＋ 添加译文 TSV"),
                        Action::Choose(Pick::Map),
                        cx,
                    )),
            )
            .child(
                choice("jp", g.map.is_none(), Action::Map(None), cx)
                    .child(l.t("原版日文（无翻译）")),
            );
        for (n, path) in g.maps.iter().enumerate() {
            let selected = g.map.as_ref() == Some(path);
            let count = self
                .counts
                .get(path)
                .map(|n| format!("{n} {}", l.t("条")))
                .unwrap_or_else(|| l.t("无法读取").into());
            maps = maps.child(
                row()
                    .child(
                        choice(("map", n), selected, Action::Map(Some(path.clone())), cx)
                            .min_w_0()
                            .flex_1()
                            .child(if selected { "◉" } else { "○" })
                            .child(
                                div().truncate().child(
                                    path.file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .to_string(),
                                ),
                            )
                            .child(muted(count)),
                    )
                    .when(selected, |d| {
                        d.child(button(l.t("打开文件"), Action::Open(path.clone()), cx))
                            .child(button(
                                l.t("所在目录"),
                                Action::Open(path.parent().unwrap_or(path).into()),
                                cx,
                            ))
                    }),
            );
        }
        let mut fonts = row().gap_2().flex_wrap();
        for f in translations::FONTS {
            fonts = fonts.child(
                choice(f, g.font == f, Action::Font(f.into()), cx)
                    .text_size(px(13.))
                    .child(f),
            );
        }

        col().child(maps).child(
            card()
                .gap_2()
                .child(
                    row()
                        .child(heading(l.t("渲染字体")))
                        .child(muted(g.font.clone())),
                )
                .child(fonts)
                .child(
                    row()
                        .child(div().flex_1().child(Input::new(&self.font)))
                        .child(button(l.t("应用字体"), Action::Custom, cx)),
                )
                .child(
                    row()
                        .justify_between()
                        .child(choice("capture", g.capture, Action::Capture, cx).child(
                            if g.capture {
                                l.t("诊断日志 · 开启")
                            } else {
                                l.t("诊断日志 · 关闭")
                            },
                        ))
                        .flex_wrap()
                        .child(button(l.t("打开捕获结果"), Action::OpenCapture, cx))
                        .child(button(l.t("诊断目录"), Action::Diagnostics, cx)),
                ),
        )
    }
    fn proxy(&self, g: &Game, cx: &Context<Self>) -> Div {
        let l = self.lang;
        let status = match &self.proxy_status {
            Ok(true) => l
                .t("已启用代理，原版已备份为 adm_backup.dll")
                .replace("adm_backup.dll", runner::backup_name(&g.install)),
            Ok(false) => l.t("原版").into(),
            Err(e) => format!("{} · {}", l.t("无法确认代理状态"), l.t(e)),
        };
        let acv = g.install.engine == Engine::AcvD3d9;
        let display = if acv {
            card()
                .child(heading("Direct3D 9"))
                .child(
                    row()
                        .child(
                            choice("windowed", !g.fullscreen, Action::Fullscreen(false), cx)
                                .child(l.t("窗口（可缩放）")),
                        )
                        .child(
                            choice("borderless", g.fullscreen, Action::Fullscreen(true), cx)
                                .child(l.t("无边框全屏")),
                        ),
                )
                .child(
                    row()
                        .child(choice("capture", g.capture, Action::Capture, cx).child(l.t(
                            if g.capture {
                                "诊断日志 · 开启"
                            } else {
                                "诊断日志 · 关闭"
                            },
                        )))
                        .child(button(l.t("诊断目录"), Action::Diagnostics, cx)),
                )
        } else {
            card()
                .child(
                    row()
                        .flex_wrap()
                        .justify_between()
                        .child(heading(l.t("2× 显示设置")))
                        .child(muted(l.t("游戏中按 Alt+Enter 切换全屏"))),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child(muted(l.t("呈现后端")).w(px(112.)))
                        .child(
                            choice(
                                "d3d11",
                                g.backend() == Backend::D3d11,
                                Action::Renderer(Backend::D3d11),
                                cx,
                            )
                            .child(
                                if g.recommended_backend() == Backend::D3d11 {
                                    l.t("D3D11（默认）")
                                } else {
                                    "D3D11"
                                },
                            ),
                        )
                        .child(
                            choice(
                                "gdi",
                                g.backend() == Backend::Gdi,
                                Action::Renderer(Backend::Gdi),
                                cx,
                            )
                            .child(
                                if g.recommended_backend() == Backend::Gdi {
                                    l.t("GDI（推荐）")
                                } else {
                                    l.t("GDI（兼容）")
                                },
                            ),
                        ),
                )
                .child(
                    row()
                        .flex_wrap()
                        .child(muted(l.t("显示模式")).w(px(112.)))
                        .child(
                            choice("windowed", !g.fullscreen, Action::Fullscreen(false), cx)
                                .child(l.t("窗口（可缩放）")),
                        )
                        .child(
                            choice("borderless", g.fullscreen, Action::Fullscreen(true), cx)
                                .child(l.t("无边框全屏")),
                        ),
                )
        };
        let instructions = if acv {
            l.t("安装前将备份 acv_d3d92.dll。还原前请先关闭游戏。")
        } else {
            l.t("首次以 2× 模式启动会在游戏目录备份并替换 ADM。还原前请先关闭游戏。")
        };
        let proxy = card()
            .child(heading(l.t("代理状态")))
            .child(muted(status))
            .child(muted(instructions))
            .child(
                row()
                    .child(button(l.t("还原原版 DLL"), Action::Restore, cx))
                    .child(button(
                        l.t("打开游戏目录"),
                        Action::Open(g.install.dir.clone()),
                        cx,
                    )),
            );
        col().child(display).child(proxy)
    }
}
impl Render for Launcher {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.lang;
        let mut body = div()
            .id("body")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .p_6();
        if let Some(g) = self.lib.0.get(self.index) {
            let mut content = col().gap_4().child(self.hero(g, cx));
            if g.install.engine.proxy().is_some() {
                content = content
                    .child(
                        row()
                            .flex_wrap()
                            .border_b_1()
                            .border_color(rgb(BORDER))
                            .pb_3()
                            .children(TABS.iter().enumerate().map(|(n, t)| {
                                choice(("tab", n), n == self.page, Action::Tab(n), cx).child(l.t(t))
                            }))
                            .when(!g.hd, |d| d.child(muted(l.t("切换到高清模式后启用翻译")))),
                    )
                    .child(match self.page {
                        0 => self.assets(g, cx),
                        1 => self.translation(g, cx),
                        _ => self.proxy(g, cx),
                    });
            } else {
                content = content.child(card().child(heading(l.t("原生直启"))).child(muted(
                    l.t("游戏将从安装目录启动，使用游戏本身的存档和显示设置。"),
                )))
            }
            body = body.child(content);
        } else {
            body = body.child(
                col()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_5()
                    .child(
                        div()
                            .text_size(px(28.))
                            .font_weight(FontWeight::BOLD)
                            .child(l.t("添加第一款游戏")),
                    )
                    .child(muted(l.t("选择游戏安装目录，或扫描父目录批量添加游戏。")))
                    .child(
                        row()
                            .child(
                                button(l.t("选择游戏目录"), Action::Choose(Pick::Add), cx)
                                    .primary(),
                            )
                            .child(button(l.t("批量扫描"), Action::Choose(Pick::Scan), cx)),
                    )
                    .child(muted(l.t("添加时会自动关联本地高清素材包和中文译文。"))),
            )
        }
        row()
            .gap_0()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .child(self.sidebar(cx))
            .child(
                col().gap_0().h_full().flex_1().min_w_0().child(body).child(
                    row()
                        .px_7()
                        .py_3()
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .child(div().bg(rgb(MINT)).size(px(7.)).rounded_full())
                        .child(muted(self.message.clone())),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, PathBuf, Pick, Picker};

    #[test]
    fn picker_serializes_requests_and_releases_on_cancel() {
        let mut picker = Picker::default();
        for kind in [Pick::Add, Pick::Scan, Pick::Pack, Pick::Map] {
            assert!(picker.accept(&Action::Choose(kind)));
            assert!(!picker.accept(&Action::Choose(Pick::Scan)));
            assert!(picker.finish(None).is_none());
            assert!(picker.accept(&Action::Choose(kind)));
            assert!(!picker.accept(&Action::Choose(Pick::Add)));
            assert!(!picker.accept(&Action::Select(1)));
            assert!(!picker.accept(&Action::Remove));
            let path = PathBuf::from("選択済み");
            assert!(
                matches!(picker.finish(Some(path.clone())), Some(Action::Picked(k, p)) if k == kind && p == path)
            );
            assert!(picker.finish(Some(path)).is_none());
        }
    }
}
