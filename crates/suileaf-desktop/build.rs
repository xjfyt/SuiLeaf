//! 只在 macOS 目标编译 AppKit 和本机身份验证适配层。其余宿主无须安装 Xcode。
use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn xcrun(tool: &str) -> Command {
    let mut cmd = Command::new("xcrun");
    cmd.args(["--sdk", "macosx", tool]);
    cmd
}

fn apple_path(mut command: Command) -> PathBuf {
    let result = command.output().expect("cannot locate Apple SDK tools");
    assert!(result.status.success(), "missing Apple SDK or toolchain");
    PathBuf::from(
        String::from_utf8(result.stdout)
            .expect("invalid Xcode path")
            .trim(),
    )
}

// HPKE 使用系统版 CryptoKit。Intel 版需兼容没有 Swift 运行时的旧系统，
// 因此在 C 层检查 macOS 版本，Swift 动态库也只使用弱链接。
fn compile_auth(dir: &Path, arch: &str, min: &str) -> [PathBuf; 2] {
    let swift = "src/device_auth/touch.swift";
    let guard = "src/device_auth/availability.c";
    for source in [swift, guard] {
        println!("cargo:rerun-if-changed={source}");
    }
    let sdk = apple_path(xcrun("--show-sdk-path"));
    let mut find = xcrun("--find");
    find.arg("swiftc");
    let compiler = apple_path(find);
    let toolchain = compiler
        .parent()
        .and_then(Path::parent)
        .expect("missing Swift toolchain");
    let target = format!("{arch}-apple-macosx{min}");
    let auth = dir.join("touch.o");
    let available = dir.join("availability.o");
    let built = xcrun("clang")
        .args(["-target", &target, "-O2", "-c", guard, "-o"])
        .arg(&available)
        .status()
        .expect("cannot compile macOS availability guard");
    assert!(
        built.success(),
        "failed to compile macOS availability guard"
    );
    let built = xcrun("swiftc")
        .args([
            "-target",
            &target,
            "-parse-as-library",
            "-emit-object",
            "-O",
            "-module-name",
            "SuiLeafTouch",
            swift,
            "-o",
        ])
        .arg(&auth)
        .status()
        .expect("cannot compile Touch ID bridge");
    assert!(built.success(), "Touch ID requires a macOS 14 or newer SDK");
    for path in [
        sdk.join("usr/lib/swift"),
        toolchain.join("lib/swift/macosx"),
    ] {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    if arch == "x86_64" {
        println!(
            "cargo:rustc-link-arg=-Wl,-weak-lswiftCore,-weak-lswiftFoundation,-rpath,/usr/lib/swift"
        );
    }
    [auth, available]
}

fn windows_sdk_rc() -> PathBuf {
    if let Some(rc) = env::var_os("RC") {
        return rc.into();
    }
    // 在未打开 VS 开发者命令行的 Windows 主机上，SDK 编译器可能不在 PATH。
    let host = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    if let Some(programs) = env::var_os("ProgramFiles(x86)") {
        let sdk = PathBuf::from(programs).join("Windows Kits/10/bin");
        if let Ok(versions) = std::fs::read_dir(sdk) {
            let rc = versions
                .flatten()
                .map(|item| item.path().join(host).join("rc.exe"))
                .filter(|path| path.is_file())
                .max();
            if let Some(rc) = rc {
                return rc;
            }
        }
    }
    "rc.exe".into()
}

fn windows_icon() {
    // 桌面打包脚本提供解释器。普通 cargo build / test 不要求 Python 或资源编译器。
    println!("cargo:rerun-if-env-changed=SUILEAF_ICON_PYTHON");
    let Some(python) = env::var_os("SUILEAF_ICON_PYTHON") else {
        return;
    };
    let generator = "../../scripts/desktop_icons.py";
    println!("cargo:rerun-if-changed={generator}");
    println!("cargo:rerun-if-changed=../../packaging/assets/suileaf.svg");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WINDRES");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must provide OUT_DIR"));
    let ico = Command::new(python)
        .args(["-I", "-B", generator, "--windows-ico"])
        .stderr(std::process::Stdio::inherit())
        .output()
        .expect("Windows icon generation requires Python 3.9+");
    assert!(
        ico.status.success() && ico.stdout.starts_with(&[0, 0, 1, 0]),
        "failed to render Windows icon"
    );
    std::fs::write(out.join("SuiLeaf.ico"), ico.stdout).expect("cannot stage Windows icon");
    // 资源文件仅引用工作目录内的固定文件名，适用于含空格或中文的项目路径。
    std::fs::write(out.join("icon.rc"), b"1 ICON \"SuiLeaf.ico\"\r\n")
        .expect("cannot write Windows resource script");
    let (mut compiler, resource) = if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let mut rc = Command::new(windows_sdk_rc());
        rc.args(["/nologo", "/foicon.res", "icon.rc"]);
        (rc, "icon.res")
    } else {
        let mut rc = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        rc.args(["-J", "rc", "-O", "coff", "-i", "icon.rc", "-o", "icon.o"]);
        (rc, "icon.o")
    };
    let status = compiler
        .current_dir(&out)
        .status()
        .expect("Windows requires SDK rc.exe (MSVC) or windres (GNU)");
    assert!(status.success(), "failed to compile Windows icon resource");
    println!(
        "cargo:rustc-link-arg-bin=suileaf={}",
        out.join(resource).display()
    );
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        return windows_icon();
    }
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
    let auth = compile_auth(&dir, arch, &min);
    let archived = xcrun("ar")
        .arg("rcs")
        .arg(library)
        .arg(object)
        .args(auth)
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
