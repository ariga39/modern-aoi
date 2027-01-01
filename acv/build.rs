fn main() {
    if std::env::var("TARGET").unwrap() == "i686-pc-windows-msvc" {
        let file = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("acv.def");
        std::fs::write(
            &file,
            "EXPORTS\n ?PGSVINTERFACE@@YGKHKKKKK@Z=acv_entry @1\n",
        )
        .unwrap();
        println!("cargo:rustc-cdylib-link-arg=/DEF:{}", file.display());
        let slots = (0..119)
            .map(|i| format!("pass::<{i}> as *const () as usize,"))
            .collect::<String>();
        std::fs::write(file.with_file_name("slots.rs"), format!("[{slots}]")).unwrap();
    }
}
