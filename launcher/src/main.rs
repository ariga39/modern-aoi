#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod i18n;
mod ui;
use gpui_kit::{
    component::{Theme, ThemeMode},
    test::TestWindowExt,
    *,
};
use i18n::Lang;
use launcher::library::Library;
use launcher::paths::Paths;
use std::path::PathBuf;

fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    let smoke = args.get(1).is_some_and(|s| s == "--smoke-screenshot");
    if let Err(e) = start(smoke, &args[1..]) {
        if smoke {
            eprintln!("{e:#}");
        } else {
            rfd::MessageDialog::new()
                .set_title("启动失败")
                .set_description(format!("{e:#}"))
                .show();
        }
        std::process::exit(1)
    }
}
fn start(smoke: bool, args: &[std::ffi::OsString]) -> anyhow::Result<()> {
    let paths = Paths::current()?;
    launcher::profiles::initialize(&paths)?;
    let lang = if smoke {
        Lang::Zh
    } else {
        Lang::load(&paths.data)?
    };
    let mut lib = if smoke {
        Library::default()
    } else {
        Library::load(&paths)?
    };
    let mut parent = PathBuf::new();
    if smoke {
        anyhow::ensure!(args.len() >= 3, "请指定扫描目录和至少一个游戏目录");
        parent = PathBuf::from(&args[1]);
        for dir in &args[2..] {
            lib.add(&paths.resources, &PathBuf::from(dir))?;
        }
    }
    let out = paths.evidence();
    if smoke {
        launcher::tree(&out)?;
        launcher::directory(&out)?;
    }
    gpui_kit::application()
        .with_assets(assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1130.), px(760.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(640.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Modern Aoi".into()),
                    ..Default::default()
                }),
                show: !smoke,
                focus: !smoke,
                ..Default::default()
            };
            let task = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| ui::Launcher::new(paths, lang, lib, window, cx))
            });
            cx.spawn(async move |cx| {
                let (window, view) = task.await?;
                if smoke {
                    let result = async {
                        // Windows defers the initial placement for hidden windows.
                        window.update(cx, |_, w, _| -> anyhow::Result<()> {
                            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                            use windows_sys::Win32::UI::WindowsAndMessaging::*;
                            let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(w)
                                .map_err(|e| anyhow::anyhow!("{e}"))?
                                .as_raw()
                            else {
                                anyhow::bail!("需要 Windows 窗口")
                            };
                            let scale = w.scale_factor();
                            let ok = unsafe {
                                SetWindowPos(
                                    handle.hwnd.get() as _,
                                    std::ptr::null_mut(),
                                    0,
                                    0,
                                    (1130. * scale) as i32,
                                    (790. * scale) as i32,
                                    SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER,
                                )
                            };
                            anyhow::ensure!(ok != 0, "设置离屏窗口尺寸失败");
                            Ok(())
                        })??;
                        for name in [
                            "assets",
                            "translation",
                            "scan",
                            "en",
                            "ja",
                            "proxy-zh",
                            "proxy-en",
                            "proxy-ja",
                            "empty",
                        ] {
                            window.update(cx, |_, w, cx| {
                                view.update(cx, |v, cx| v.preview(name, &parent, w, cx))
                            })??;
                            for _ in 0..6 {
                                window.update(cx, |_, w, cx| {
                                    w.bounds_changed(cx);
                                    w.simulate_next_frame(cx);
                                    w.render_frame(cx);
                                })?;
                                cx.background_executor()
                                    .timer(std::time::Duration::from_millis(140))
                                    .await;
                            }
                            let frame = window.update(cx, |_, w, _| w.render_to_image())??;
                            anyhow::ensure!(
                                frame.width() > 800 && frame.height() > 500,
                                "离屏渲染尺寸过小"
                            );
                            anyhow::ensure!(frame.pixels().any(|p| p[0] < 100), "未绘制窗口内容");
                            frame.save(out.join(format!("{name}.png")))?;
                        }
                        anyhow::Ok(())
                    }
                    .await;
                    if let Err(e) = result {
                        let _ = std::fs::write(out.join("error.log"), format!("{e:#}"));
                        std::process::exit(1);
                    }
                    cx.update(|cx| cx.quit());
                }
                anyhow::Ok(())
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}
