fn main() {
    if std::env::var("TARGET").unwrap() != "i686-pc-windows-msvc" {
        return;
    }
    println!("cargo:rustc-check-cfg=cfg(context_probe)");
    if std::env::var_os("CARGO_FEATURE_CONTEXT_PROBE").is_some() {
        println!("cargo:rustc-cfg=context_probe");
    }
    let shader = include_bytes!("src/blit.hlsl");
    for (entry, target, name) in [(c"vs", c"vs_4_0", "vs.bin"), (c"ps", c"ps_4_0", "ps.bin")] {
        use windows::{Win32::Graphics::Direct3D::Fxc::D3DCompile, core::PCSTR};
        let mut code = None;
        unsafe {
            D3DCompile(
                shader.as_ptr().cast(),
                shader.len(),
                None,
                None,
                None,
                PCSTR(entry.as_ptr().cast()),
                PCSTR(target.as_ptr().cast()),
                0,
                0,
                &mut code,
                None,
            )
            .unwrap();
            let blob = code.unwrap();
            std::fs::write(
                std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join(name),
                std::slice::from_raw_parts(
                    blob.GetBufferPointer().cast::<u8>(),
                    blob.GetBufferSize(),
                ),
            )
            .unwrap();
        }
    }
    let mut def = String::from("EXPORTS\n trace_count\n");
    for (i, name) in include_str!("exports.txt").lines().enumerate() {
        let n = i + 1;
        let dest = match n {
            3 => "_hd_start@24".to_owned(),
            4 => "_hd_end@4".to_owned(),
            8 => "_hd_zoom@12".to_owned(),
            10 => "_hd_fullscreen@12".to_owned(),
            14 => "_hd_finish@4".to_owned(),
            15 => "_hd_adjust@28".to_owned(),
            16 => "_hd_refresh@12".to_owned(),
            17 => "_hd_clear@12".to_owned(),
            18 => "_hd_display@24".to_owned(),
            19 => "_hd_display2@32".to_owned(),
            20 => "_hd_move@16".to_owned(),
            21 => "_hd_view@16".to_owned(),
            22 => "_hd_blend@20".to_owned(),
            26 => "_hd_built@20".to_owned(),
            29 => "_hd_delete@4".to_owned(),
            30 => "_hd_copy_cell@24".to_owned(),
            31 => "_hd_clear_cell@12".to_owned(),
            37 => "_hd_font_cell@32".to_owned(),
            39 => "_hd_line_cell@24".to_owned(),
            40 => "_hd_roll_cell@28".to_owned(),
            41 => "_hd_zoom_cell@12".to_owned(),
            63 => "_hd_mouse@12".to_owned(),
            23 => "_trace_dc@4".to_owned(),
            27 => "_trace_cell@12".to_owned(),
            _ => format!("adm_backup.#{n}"),
        };
        def.push_str(&format!(" {name}={dest} @{n}\n"));
    }
    println!("cargo:rustc-check-cfg=cfg(adm40)");
    if std::env::var("CARGO_PKG_NAME").unwrap() == "adm40" {
        println!("cargo:rustc-cfg=adm40");
        def.push_str(" _ADM_DisplayScreen3@36=_hd_display3@36 @68\n");
    }
    let file = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("adm41.def");
    std::fs::write(&file, def).unwrap();
    println!("cargo:rustc-cdylib-link-arg=/DEF:{}", file.display());
}
