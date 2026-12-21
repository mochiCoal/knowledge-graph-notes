fn main() {
    // 图标变化时重新编译 Windows 资源，避免增量构建沿用旧图标。
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
