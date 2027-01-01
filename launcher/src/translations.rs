use anyhow::{Result, ensure};
use std::{fs, path::Path};
pub const FONTS: [&str; 4] = [
    "Source Han Sans",
    "Source Han Sans SC",
    "Microsoft YaHei UI",
    "Yu Gothic UI",
];
pub fn count(path: &Path) -> Result<usize> {
    crate::local(path)?;
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("tsv")),
        "请选择 TSV 文件"
    );
    let data = fs::read_to_string(path)?;
    let t = aoi_assets::context::Table::parse(&data);
    if t.contextual {
        ensure!(
            t.invalid == 0 && t.conflicts == 0,
            "上下文译文表格式错误或键冲突"
        );
    }
    Ok(t.count())
}

fn preferred(mut installed: impl FnMut(&str) -> bool) -> &'static str {
    [FONTS[0], FONTS[2], FONTS[3]]
        .into_iter()
        .find(|name| installed(name))
        .unwrap_or(FONTS[3])
}
pub fn default_font() -> &'static str {
    use std::{ptr::null_mut, sync::OnceLock};
    use windows_sys::Win32::Graphics::Gdi::*;
    static FONT: OnceLock<&str> = OnceLock::new();
    unsafe extern "system" fn found(
        _: *const LOGFONTW,
        _: *const TEXTMETRICW,
        _: u32,
        data: isize,
    ) -> i32 {
        // Enumeration is synchronous and stops on the first matching family.
        unsafe {
            *(data as *mut bool) = true;
        }
        0
    }
    FONT.get_or_init(|| unsafe {
        let dc = GetDC(null_mut());
        if dc.is_null() {
            return FONTS[2];
        }
        let selected = preferred(|name| {
            let mut font = LOGFONTW {
                lfCharSet: DEFAULT_CHARSET,
                ..Default::default()
            };
            for (unit, ch) in font.lfFaceName.iter_mut().zip(name.encode_utf16()) {
                *unit = ch;
            }
            let mut available = false;
            EnumFontFamiliesExW(
                dc,
                &font,
                Some(found),
                std::ptr::addr_of_mut!(available) as isize,
                0,
            );
            available
        });
        ReleaseDC(null_mut(), dc);
        selected
    })
}
#[test]
fn font_preference() {
    assert_eq!(preferred(|_| true), FONTS[0]);
    assert_eq!(preferred(|s| s != FONTS[0]), FONTS[2]);
    assert_eq!(preferred(|s| s == FONTS[3]), FONTS[3]);
}
