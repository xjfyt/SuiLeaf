//! 只在 macOS 目标编译 AppKit 适配层。其余宿主无须安装 Xcode。
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn xcrun(tool: &str) -> Command {
    let mut cmd = Command::new("xcrun");
    cmd.args(["--sdk", "macosx", tool]);
    cmd
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-changed=src/macwindow/window.m");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");
    println!("cargo:rerun-if-env-changed=SDKROOT");
    let dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must provide OUT_DIR"));
    let object = dir.join("window.o");
    let library = dir.join("libsuileaf_macwindow.a");
    let (arch, minimum) = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => ("arm64", "11.0"),
        Ok("x86_64") => ("x86_64", "10.12"),
        _ => panic!("unsupported macOS architecture"),
    };
    let min = env::var("MACOSX_DEPLOYMENT_TARGET").unwrap_or_else(|_| minimum.into());
    let built = xcrun("clang")
        .args([
            "-arch",
            arch,
            "-fobjc-arc",
            "-fobjc-exceptions",
            "-Wall",
            "-Wextra",
            "-O2",
        ])
        .arg(format!("-mmacosx-version-min={min}"))
        .args(["-c", "src/macwindow/window.m", "-o"])
        .arg(&object)
        .status()
        .expect("macOS builds require the Xcode command line tools");
    assert!(built.success(), "failed to compile the AppKit bridge");
    let archived = xcrun("ar")
        .arg("rcs")
        .arg(library)
        .arg(object)
        .status()
        .expect("unable to run Apple ar");
    assert!(archived.success(), "failed to archive the AppKit bridge");
    println!("cargo:rustc-link-search=native={}", dir.display());
    println!("cargo:rustc-link-lib=static=suileaf_macwindow");
    // Rust 链接可执行文件时关闭默认运行库。AppKit 中的 @available
    // 需要与编译该桥接层的 Clang 配套的系统版本检查函数。
    let runtime = xcrun("clang")
        .arg("--print-file-name=libclang_rt.osx.a")
        .output()
        .expect("failed to locate the macOS Clang runtime");
    let path = String::from_utf8(runtime.stdout).expect("invalid Clang runtime path");
    let path = path.trim();
    assert!(
        runtime.status.success() && std::path::Path::new(path).is_file(),
        "the selected Xcode toolchain lacks libclang_rt.osx.a"
    );
    println!("cargo:rustc-link-arg={path}");
    for framework in ["AppKit", "Foundation", "QuartzCore"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
