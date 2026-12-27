// Build script: work out the version the binary reports (see
// emit_version), rasterize the logo for the system tray icon (all
// targets), and on Windows generate a multi-size ICO from it and embed it as the
// executable's icon resource so Explorer shows the Dopamisk logo on
// dopamisk.exe.
//
// The logo comes in two cuts, both drawn as SVG: assets/icon.svg, and
// assets/icon-small.svg, simplified and aligned to a 16 px grid, for sizes
// up to 32 px. The Linux tray shows assets/icon-tray.svg instead, the same
// pill in one light grey with the Z cut out, to sit with the other
// monochrome tray icons. The PNGs next to them are what gets built in;
// after editing an SVG, export them again:
//
//   rsvg-convert -w 512 assets/icon.svg -o assets/icon.png
//   rsvg-convert -w 1056 assets/icon-small.svg -o assets/icon-small.png
//   rsvg-convert -w 2112 assets/icon-tray.svg -o assets/icon-tray.png
//   rsvg-convert -w 96 assets/icon-clear.svg -o assets/icon-clear.png
//
// We do the PNG→ICO conversion in Rust (image + ico crates) so there's
// no external image tool required on the host. For the .res compile we
// look for `rc.exe` (MSVC native), `windres` (mingw), or `llvm-rc` /
// `llvm-rc-N` (LLVM / cargo-xwin setups). On Linux cross-builds with
// cargo-xwin the llvm-rc path is the usual one, since rc.exe isn't on
// $PATH.

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.png");
    println!("cargo:rerun-if-changed=assets/icon-small.png");
    println!("cargo:rerun-if-changed=assets/icon-tray.png");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=DOPAMISK_REQUIRE_ICON");

    emit_version();

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    generate_tray_icons(&out_dir);

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let ico_path = out_dir.join("dopamisk.ico");
    generate_ico(&ico_path);

    match compile_res(&out_dir, &ico_path) {
        Ok(res_path) => {
            // Tell rustc to pass the .res file to the linker; the PE
            // linker picks up ICON resources automatically.
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        // Releases set DOPAMISK_REQUIRE_ICON so they can't ship an .exe
        // without its icon; elsewhere a missing compiler is only a warning.
        Err(e) if std::env::var_os("DOPAMISK_REQUIRE_ICON").is_some() => {
            panic!("Could not embed the Windows .exe icon: {e}");
        }
        Err(e) => {
            println!(
                "cargo:warning=Could not embed Windows .exe icon: {}. \
                 Install rc.exe (MSVC), llvm-rc, or windres to enable.",
                e
            );
        }
    }
}

/// Set `DOPAMISK_VERSION` for the crate: the version the binary reports
/// and compares with the latest release. Releases are git tags (`v1.2.3`),
/// made by the release workflow, and Cargo.toml's version isn't kept in
/// step, so take the first of:
///
/// 1. `DOPAMISK_VERSION` from the environment: the release workflow sets
///    it, as it builds before creating the tag;
/// 2. the latest `v*` tag reachable from HEAD, for builds from a clone;
/// 3. Cargo.toml's version, for builds without git history.
fn emit_version() {
    println!("cargo:rerun-if-env-changed=DOPAMISK_VERSION");
    let version = std::env::var("DOPAMISK_VERSION")
        .ok()
        .map(|v| v.trim_start_matches('v').to_owned())
        .filter(|v| !v.is_empty())
        .or_else(latest_tag_version)
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    println!("cargo:rustc-env=DOPAMISK_VERSION={version}");
}

/// The version of the latest `v*` tag reachable from HEAD, without its
/// `v`, and a rerun of this script whenever tags change.
fn latest_tag_version() -> Option<String> {
    let git = |args: &[&str]| -> Option<String> {
        let out = Command::new("git").args(args).output().ok()?;
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let git_dir = PathBuf::from(git(&["rev-parse", "--git-common-dir"])?);
    for path in [git_dir.join("refs/tags"), git_dir.join("packed-refs")] {
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let tag = git(&["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"])?;
    Some(tag.trim_start_matches('v').to_owned())
}

/// Shrink `png` to `size` px square by averaging whole blocks of pixels.
/// Its side is a multiple of every size asked for, so each pixel comes out
/// exact, where Lanczos would add halos. Colours are weighted by their
/// alpha, so the transparent black around the mark doesn't darken its
/// edges.
fn downscale(png: &[u8], size: u32) -> image::RgbaImage {
    let src = image::load_from_memory(png)
        .expect("decode icon")
        .to_rgba8();
    let k = src.width() / size;
    assert_eq!(k * size, src.width(), "icon side not a multiple of {size}");
    image::RgbaImage::from_fn(size, size, |x, y| {
        let mut sum = [0u64; 4];
        for dy in 0..k {
            for dx in 0..k {
                let p = src.get_pixel(x * k + dx, y * k + dy).0;
                let a = u64::from(p[3]);
                for c in 0..3 {
                    sum[c] += u64::from(p[c]) * a;
                }
                sum[3] += a;
            }
        }
        let n = u64::from(k * k);
        let rgb = |c: usize| sum[c].checked_div(sum[3]).unwrap_or(0) as u8;
        image::Rgba([rgb(0), rgb(1), rgb(2), (sum[3] / n) as u8])
    })
}

/// The logo at `size` px square, from the cut drawn for that size.
fn logo(size: u32) -> image::RgbaImage {
    if size <= 32 {
        downscale(include_bytes!("assets/icon-small.png"), size)
    } else {
        image::load_from_memory(include_bytes!("assets/icon.png"))
            .expect("decode icon.png")
            .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
            .to_rgba8()
    }
}

/// Write the tray icons as raw RGBA, which keeps a PNG decoder out of the
/// tray code: `tray-<size>.rgba`, the grey mark for the Linux tray, and
/// `logo-32.rgba`, the colour logo for the Windows one, whose taskbar is
/// often light.
fn generate_tray_icons(out_dir: &Path) {
    let write = |name: String, img: image::RgbaImage| {
        std::fs::write(out_dir.join(name), img.into_raw()).expect("write tray icon");
    };
    for size in [16u32, 22, 24, 32, 64] {
        write(
            format!("tray-{size}.rgba"),
            downscale(include_bytes!("assets/icon-tray.png"), size),
        );
    }
    write("logo-32.rgba".into(), logo(32));
}

/// Generate `dopamisk.ico` with standard Windows icon sizes.
fn generate_ico(out: &Path) {
    let sizes: &[u32] = &[256, 128, 64, 48, 32, 16];
    let mut icon_dir = ico::IconDir::new(ico::ResourceType::Icon);
    for &size in sizes {
        let image = ico::IconImage::from_rgba_data(size, size, logo(size).into_raw());
        icon_dir.add_entry(ico::IconDirEntry::encode(&image).expect("encode ICO entry"));
    }

    let mut file = std::fs::File::create(out).expect("create ICO file");
    icon_dir.write(&mut file).expect("write ICO");
}

/// Compile a minimal .rc that references the icon into a .res. Returns
/// the path to the .res so the caller can hand it to the linker.
fn compile_res(out_dir: &Path, ico_path: &Path) -> Result<PathBuf, String> {
    let rc_path = out_dir.join("dopamisk.rc");
    let res_path = out_dir.join("dopamisk.res");

    // Resource compilers are picky about backslashes; escape them.
    let ico_rc_literal = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc_source = format!("1 ICON \"{}\"\n", ico_rc_literal);
    std::fs::write(&rc_path, rc_source).map_err(|e| format!("write .rc: {}", e))?;

    let tool =
        find_resource_compiler().ok_or_else(|| "no resource compiler found on PATH".to_string())?;

    // llvm-rc, rc.exe, and windres all accept different flag shapes.
    let mut cmd = Command::new(&tool);
    if tool.ends_with("windres") || tool.contains("windres") {
        cmd.args(["--input-format=rc", "--output-format=coff", "-i"])
            .arg(&rc_path)
            .arg("-o")
            .arg(&res_path);
    } else {
        // llvm-rc and rc.exe share the `/fo <out> <in>` flag form.
        cmd.arg("/fo").arg(&res_path).arg(&rc_path);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("invoke {}: {}", tool, e))?;
    if !output.status.success() {
        return Err(format!(
            "{} exited with status {}: {}",
            tool,
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(res_path)
}

/// Return the first resource compiler we find on PATH. Order is chosen
/// so native Windows builds prefer `rc.exe`, cross-builds from Linux
/// pick up `llvm-rc` or the versioned `llvm-rc-NN` apt package.
fn find_resource_compiler() -> Option<String> {
    const CANDIDATES: &[&str] = &[
        "rc.exe",
        "llvm-rc",
        "llvm-rc-20",
        "llvm-rc-19",
        "llvm-rc-18",
        "llvm-rc-17",
        "llvm-rc-16",
        "llvm-rc-15",
        "windres",
        "x86_64-w64-mingw32-windres",
    ];
    for candidate in CANDIDATES {
        if which(candidate) {
            return Some((*candidate).to_string());
        }
    }
    None
}

fn which(name: &str) -> bool {
    if let Ok(path) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for dir in path.split(sep) {
            let full = Path::new(dir).join(name);
            if full.is_file() {
                return true;
            }
            // Also try with .exe suffix on Windows hosts.
            if cfg!(windows) {
                let with_exe = full.with_extension("exe");
                if with_exe.is_file() {
                    return true;
                }
            }
        }
    }
    false
}
