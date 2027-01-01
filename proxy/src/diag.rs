//! Process-local opt-in diagnostics. No framebuffer pointers leave the game thread.
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

struct Stats {
    dir: PathBuf,
    backend: &'static str,
    counts: BTreeMap<&'static str, u64>,
    misses: BTreeSet<String>,
    clips: BTreeMap<(i32, i32, String, String), bool>,
    samples: BTreeSet<String>,
    text: String,
    last: Instant,
}

fn stats() -> Option<&'static Mutex<Stats>> {
    static STATE: OnceLock<Option<Mutex<Stats>>> = OnceLock::new();
    STATE
        .get_or_init(|| {
            let dir = PathBuf::from(std::env::var_os("MODERN_AOI_DIAG_DIR")?);
            fs::create_dir_all(&dir).ok()?;
            let mut counts = BTreeMap::new();
            for key in [
                "hd_hit",
                "hd_hit_by_path",
                "hd_hit_by_crc",
                "ipf_read_tracked",
                "script_box_opened",
                "script_entry_loaded",
                "context_resolved",
                "context_unresolved",
                "context_ambiguous",
                "translation_hit_context",
                "translation_hit_multiline",
                "translation_suppressed_lines",
                "translation_hit_ui",
                "translation_hit_legacy",
                "translation_stale_source",
                "hd_miss",
                "built_full_hit",
                "built_partial_hit",
                "built_miss",
                "fallback_1x_pixels",
                "hd_2x_pixels",
                "ext_text_calls",
                "ext_text_skipped",
                "copy_cell_calls",
                "clear_cell_calls",
                "line_cell_calls",
                "roll_cell_calls",
                "zoom_cell_calls",
                "set_font_cell_calls",
                "translation_hits",
                "translation_misses",
                "overflow",
            ] {
                counts.insert(key, 0);
            }
            Some(Mutex::new(Stats {
                dir,
                backend: "none",
                counts,
                misses: BTreeSet::new(),

                clips: BTreeMap::new(),
                samples: BTreeSet::new(),
                text: "path\tx\ty\twidth\theight\tcontext\tsource\trendered\n".into(),
                last: Instant::now(),
            }))
        })
        .as_ref()
}

fn update(f: impl FnOnce(&mut Stats)) {
    if let Some(s) = stats() {
        f(&mut s.lock().unwrap_or_else(|e| e.into_inner()))
    }
}
static REQUEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn capture_path() -> Option<PathBuf> {
    if REQUEST.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return Some(stats()?.lock().ok()?.dir.join("backbuffer"));
    }
    None
}
pub fn presented(gpu: bool) {
    update(|s| {
        let (backend, key) = if gpu {
            ("d3d11", "present_d3d11")
        } else {
            ("gdi", "present_gdi")
        };
        s.backend = backend;
        *s.counts.entry(key).or_default() += 1;
    })
}
pub fn count(key: &'static str) {
    add(key, 1)
}
pub fn window(hwnd: windows_sys::Win32::Foundation::HWND) {
    if let Some((vp, (w, h))) = crate::present::Viewport::client(hwnd) {
        update(|s| {
            for (name, v) in [
                ("client_width", w),
                ("client_height", h),
                ("viewport_width", vp.w as u32),
                ("viewport_height", vp.h as u32),
            ] {
                s.counts.insert(name, v.into());
            }
            s.counts
                .entry("max_client_width")
                .and_modify(|n| *n = (*n).max(w.into()))
                .or_insert(w.into());
        });
    }
}

pub fn add(key: &'static str, n: u64) {
    update(|s| *s.counts.entry(key).or_default() += n)
}
// AGS repeatedly submits the same line with an expanding typewriter clip.
// Count a line as overflow only while none of its observed clips has fit.
pub fn extent(x: i32, y: i32, rect: crate::canvas::Rect, text: &str, context: &str, clipped: bool) {
    update(|s| {
        if s.clips.len() >= 4096 {
            return;
        }
        let pending = s
            .clips
            .entry((x, y, text.to_owned(), context.to_owned()))
            .or_insert_with(|| {
                if clipped {
                    *s.counts.entry("overflow").or_default() += 1;
                }
                clipped
            });
        if *pending && !clipped {
            *pending = false;
            *s.counts.entry("overflow").or_default() -= 1;
            *s.counts.entry("resolved_clips").or_default() += 1;
        }
    });
    if clipped {
        contextual("clipped", x, y, rect, text, text, context);
    }
}
pub fn miss(name: &str) {
    update(|s| {
        if s.misses.len() < 40 {
            s.misses.insert(name.to_string());
        }
    })
}
pub fn text(path: &str, x: i32, y: i32, rect: crate::canvas::Rect, source: &str, rendered: &str) {
    contextual(path, x, y, rect, source, rendered, "ui")
}
pub fn contextual(
    path: &str,
    x: i32,
    y: i32,
    rect: crate::canvas::Rect,
    source: &str,
    rendered: &str,
    context: &str,
) {
    update(|s| {
        if s.samples.len() >= 4096 {
            return;
        }
        let clean = |t: &str| {
            t.replace('\t', "\\t")
                .replace('\r', "\\r")
                .replace('\n', "\\n")
        };
        let row = format!(
            "{path}\t{x}\t{y}\t{}\t{}\t{context}\t{}\t{}",
            rect.r - rect.l,
            rect.b - rect.t,
            clean(source),
            clean(rendered)
        );
        if s.samples.insert(row.clone()) {
            let _ = writeln!(s.text, "{row}");
        }
    })
}

fn write(dir: &Path, name: &str, content: &str) -> std::io::Result<()> {
    let tmp = dir.join(format!("{name}.tmp"));
    fs::write(&tmp, content)?;
    fs::rename(tmp, dir.join(name))
}
pub fn flush(force: bool) {
    update(|s| {
        if !force && s.last.elapsed() < Duration::from_secs(1) {
            return;
        }
        s.last = Instant::now();
        let mut report = String::from("metric\tvalue\n");
        for (key, n) in &s.counts {
            let _ = writeln!(report, "{key}\t{n}");
        }
        let _ = writeln!(report, "present_backend\t{}", s.backend);
        let hd = s.counts["hd_2x_pixels"];
        let total = hd + s.counts["fallback_1x_pixels"];
        let _ = writeln!(
            report,
            "hd_write_fraction\t{:.5}",
            hd as f64 / total.max(1) as f64
        );
        for name in &s.misses {
            let _ = writeln!(report, "miss\t{name}");
        }
        if let Err(e) = write(&s.dir, "diag.tsv", &report)
            .and_then(|_| write(&s.dir, "captured_text.tsv", &s.text))
        {
            crate::trace(format_args!("diagnostics: {e}"));
        }
    })
}

// A one-shot marker allows a matched pair even if a menu has stopped refreshing.
pub fn poll() {
    let Some(state) = stats() else { return };
    let dir = {
        let s = state.lock().unwrap_or_else(|e| e.into_inner());
        if s.last.elapsed() < Duration::from_secs(1) {
            return;
        }
        s.dir.clone()
    };
    flush(true);
    if dir.join("backbuffer").exists() {
        REQUEST.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let marker = dir.join("capture");
    if !marker.exists() {
        return;
    }
    if let Ok(guard) = crate::hooks::MAIN.try_lock()
        && let Some(c) = guard.as_ref()
    {
        let view = c.last_view;
        if !view.empty() && c.dump_pair(&dir, view).is_ok() {
            let _ = fs::remove_file(marker);
        }
    }
}

pub fn built(full: bool, n: u64) {
    if n > 0 {
        update(|s| {
            *s.counts
                .entry(if full {
                    "built_full_hit"
                } else {
                    "built_partial_hit"
                })
                .or_default() += 1;
            *s.counts.entry("fallback_1x_pixels").or_default() -= n;
            *s.counts.entry("hd_2x_pixels").or_default() += n;
        })
    }
}
