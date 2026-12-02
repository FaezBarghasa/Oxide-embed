fn main() {
    #[cfg(target_os = "linux")]
    if let Ok(home) = std::env::var("HOME") {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{home}/.local/lib");
    }
}
