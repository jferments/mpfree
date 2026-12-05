//! Release builds carry MPFree's programs for the MPC inside the creator, so
//! the creator is one file that works wherever it is put (on Windows, even
//! opened straight from its zip). Set `MPFREE_CREATOR_PROGRAMS` to the folder
//! of programs when building, and every file in it whose name is made of
//! `a-z`, `0-9` and `-` is embedded (`mpfree-stick`'s `PROGRAM_FILES`, which
//! the creator checks at run time are all there and are ARM programs, and
//! the free drum kits, `free-kits`, which the stick builder adds after
//! MPFree's own kits).
//! Without it, nothing is embedded, and the creator looks for a
//! `stick-programs` folder next to itself, as a developer's build always has.
//!
//! A Windows build with Microsoft's toolchain (the release's) also gets its
//! icon (`packaging/mpfree-installer.ico`) and version information, so
//! Explorer shows MPFree Installer's own mark and name.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=MPFREE_CREATOR_PROGRAMS");
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("embedded.rs");
    let mut code = String::from(
        "/// MPFree's programs for the MPC carried by this build (name, bytes).\n\
         pub const EMBEDDED: &[(&str, &[u8])] = &[\n",
    );
    if let Some(dir) = std::env::var_os("MPFREE_CREATOR_PROGRAMS") {
        let dir = std::fs::canonicalize(&dir).unwrap_or_else(|e| {
            panic!("MPFREE_CREATOR_PROGRAMS={}: {e}", Path::new(&dir).display())
        });
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files: Vec<(String, String)> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.expect("a folder entry"))
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let plain = !name.is_empty()
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
                plain.then(|| (name, e.path().to_str().expect("a UTF-8 path").to_string()))
            })
            .collect();
        files.sort();
        assert!(
            !files.is_empty(),
            "MPFREE_CREATOR_PROGRAMS={} holds no programs",
            dir.display()
        );
        for (name, path) in files {
            println!("cargo:rerun-if-changed={path}");
            code.push_str(&format!("    ({name:?}, include_bytes!({path:?})),\n"));
        }
    }
    code.push_str("];\n");
    std::fs::write(&out, code).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    windows_resources();
}

/// The .exe's icon and version information, compiled by MSVC's rc.exe (as
/// on GitHub's Windows runner). Other toolchains for Windows (CI's clippy
/// for windows-gnu, on Linux) build without them.
fn windows_resources() {
    let var = |k: &str| std::env::var(k).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    // CARGO_MANIFEST_DIR is a plain absolute path (canonicalize would give
    // Windows' \\?\ form, which rc.exe doesn't read).
    let icon = Path::new(&var("CARGO_MANIFEST_DIR"))
        .join("packaging")
        .join("mpfree-installer.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let version = var("CARGO_PKG_VERSION");
    let mut n: Vec<u16> = version.split('.').filter_map(|p| p.parse().ok()).collect();
    n.resize(4, 0);
    let rc = format!(
        "1 ICON \"{icon}\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {a},{b},{c},{d}\n\
         PRODUCTVERSION {a},{b},{c},{d}\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"040904B0\"\n\
             BEGIN\n\
               VALUE \"FileDescription\", \"MPFree Installer\"\n\
               VALUE \"ProductName\", \"MPFree Installer\"\n\
               VALUE \"FileVersion\", \"{version}\"\n\
               VALUE \"ProductVersion\", \"{version}\"\n\
               VALUE \"LegalCopyright\", \"MIT licence\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x409, 1200\n\
           END\n\
         END\n",
        icon = icon.display().to_string().replace('\\', "\\\\"),
        a = n[0],
        b = n[1],
        c = n[2],
        d = n[3],
    );
    let path =
        Path::new(&std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("mpfree-installer.rc");
    std::fs::write(&path, rc).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    embed_resource::compile(&path, embed_resource::NONE)
        .manifest_optional()
        .unwrap_or_else(|e| panic!("the .exe's icon: {e}"));
}
