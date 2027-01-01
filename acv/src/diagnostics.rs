//! Keep event names and existing fields stable. The final column is elapsed time.
use std::{
    collections::HashSet,
    fs::File,
    io::Write,
    sync::{Mutex, OnceLock},
    time::Instant,
};

pub(crate) static LOG: OnceLock<Log> = OnceLock::new();
pub(crate) struct Log {
    file: Mutex<File>,
    start: Instant,
    seen: Mutex<HashSet<String>>,
}
impl Log {
    fn new(file: File) -> Self {
        Self {
            file: Mutex::new(file),
            start: Instant::now(),
            seen: Mutex::default(),
        }
    }
    fn write(&self, args: std::fmt::Arguments) {
        if let Ok(mut file) = self.file.lock() {
            let _ = writeln!(file, "{args}\tms={}", self.start.elapsed().as_millis());
        }
    }
    fn once(&self, row: String) {
        self.once_with(row, std::convert::identity)
    }
    pub(crate) fn once_with(&self, row: String, render: impl FnOnce(String) -> String) {
        if let Ok(mut seen) = self.seen.lock()
            && seen.insert(row.clone())
        {
            drop(seen);
            self.write(format_args!("{}", render(row)));
        }
    }
    fn flush(&self) {
        if let Ok(mut file) = self.file.lock() {
            let _ = file.flush();
        }
    }
}
pub(crate) fn elapsed() -> u128 {
    LOG.get().map_or(0, |l| l.start.elapsed().as_millis())
}
pub(crate) fn log(args: std::fmt::Arguments) {
    if let Some(logger) = LOG.get() {
        logger.write(args)
    }
}
pub(crate) fn flush() {
    if let Some(logger) = LOG.get() {
        logger.flush()
    }
}
pub(crate) fn hr(event: &str, value: i32) -> i32 {
    if value != 0 {
        log(format_args!("d3d_result\t{event}\thr=0x{value:08x}"))
    }
    value
}
pub(crate) fn field(s: &str) -> String {
    let s = if s.contains(":\\") || s.contains(":/") || s.starts_with("\\\\") {
        s.rsplit(['\\', '/']).next().unwrap_or("")
    } else {
        s
    };
    aoi_assets::context::escape(&s.replace('\r', " "))
}
fn text_row(event: &str, key: &str, raw: &str, count: Option<usize>) -> String {
    let mut row = format!("{event}\t{}\t{}", field(key), field(raw));
    if let Some(n) = count {
        row.push_str(&format!("\tcandidates={n}"))
    }
    row
}
pub(crate) fn text(event: &str, key: &str, raw: &str, count: Option<usize>) {
    if let Some(logger) = LOG.get() {
        let mut row = text_row(event, key, raw, count);
        if event == "translation_miss" {
            if let Some(caller) = crate::hooks::vm::caller() {
                row.push_str(&format!("\tcaller={caller}"))
            }
            logger.once(row)
        } else {
            logger.write(format_args!("{row}"))
        }
    }
}
pub(crate) fn texture(
    path: Option<&str>,
    size: (u32, u32),
    crc: Option<u32>,
    side: u32,
    rect: Option<[u32; 4]>,
) {
    if let Some(logger) = LOG.get() {
        logger.once(texture_row(path, size, crc, side, rect))
    }
}
fn texture_row(
    path: Option<&str>,
    (w, h): (u32, u32),
    crc: Option<u32>,
    side: u32,
    rect: Option<[u32; 4]>,
) -> String {
    let crc = crc.map_or_else(|| "unknown".into(), |v| format!("{v:08x}"));
    format!(
        "hd_miss_detail\t{}\t{w}\t{h}\t{crc}\t{side}\t{rect:?}",
        field(path.unwrap_or("none"))
    )
}
// A panic can occur while the log mutex is held. Use a separate append handle.
fn panic_row(mut file: &File, ms: u128, message: &str, location: &str) {
    let _ = writeln!(
        file,
        "panic\t{}\t{}\tms={ms}",
        field(message),
        field(location)
    );
    let _ = file.flush();
}
pub(crate) fn start(file: File) {
    let logger = Log::new(file);
    let start = logger.start;
    let panic_file = logger.file.lock().unwrap().try_clone();
    if LOG.set(logger).is_ok()
        && let Ok(file) = panic_file
    {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            panic_row(
                &file,
                start.elapsed().as_millis(),
                info.payload_as_str().unwrap_or("non-string panic"),
                &info.location().map(|l| l.to_string()).unwrap_or_default(),
            );
            previous(info);
        }));
    }
}
#[test]
fn hook_flushes_in_isolated_process() {
    if let Some(path) = std::env::var_os("ACV_PANIC_FIXTURE") {
        start(
            File::options()
                .append(true)
                .create(true)
                .open(path)
                .unwrap(),
        );
        let _guard = LOG.get().unwrap().file.lock().unwrap();
        assert!(std::panic::catch_unwind(|| panic!("synthetic failure")).is_err());
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panic.tsv");
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "diagnostics::hook_flushes_in_isolated_process"])
        .env("ACV_PANIC_FIXTURE", &path)
        .output()
        .unwrap();
    assert!(output.status.success());
    let row = std::fs::read_to_string(path).unwrap();
    assert!(
        row.starts_with("panic\tsynthetic failure\t")
            && row.contains("diagnostics.rs:")
            && row.contains("\tms=")
    );
}
#[test]
fn anomaly_rows_and_panic_flush() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("diag.tsv");
    let file = File::options()
        .create(true)
        .append(true)
        .open(&path)
        .unwrap();
    let log = Log::new(file.try_clone().unwrap());
    for _ in 0..3 {
        log.once(text_row("translation_miss", "b/e", "raw\tline\n", None));
        log.once(texture_row(
            Some("ev/a.agf"),
            (12, 8),
            Some(42),
            16,
            Some([0, 0, 12, 8]),
        ));
    }
    log.once(text_row("translation_miss", "b/f", "raw\tline\n", None));
    log.flush();
    panic_row(&file, 45, "broken\nmessage", "src/lib.rs:42");
    let s = std::fs::read_to_string(path).unwrap();
    assert_eq!(s.lines().count(), 4);
    assert!(s.contains("translation_miss\tb/e\traw\\tline\\n\tms="));
    assert!(s.contains("hd_miss_detail\tev/a.agf\t12\t8\t0000002a\t16"));
    assert!(s.contains("panic\tbroken\\nmessage\tsrc/lib.rs:42\tms=45"));
    assert!(text_row("context_ambiguous", "b/e", "x", Some(3)).ends_with("candidates=3"));
}
