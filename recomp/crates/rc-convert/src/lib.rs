// SPDX-License-Identifier: MIT
//! Packages that run without a compiler, as TechnoMageRecomp's converter makes them: a shell
//! template (the program without lifted code, SDL3 linked in, built by CI for a system) with the
//! game's native code and the player's own cartridge image in its `data/`.
//!
//! - [`make_template`]: a shell and the targets it runs, as a template zip.
//! - [`template`]: read one.
//! - [`package`]: the template's files, `data/code-<target>.bin` for each target and the dump as
//!   `data/WarioLand3.gbc`: one `.exe` with the files appended (Windows, [`bundle`]), a zip
//!   (macOS's app bundle), an AppImage (Linux: one file holding everything), an APK (Android,
//!   signed), an IPA (iOS: the code inside the program, [`macho`]) or a homebrew program (the
//!   Switch: the code inside the program, the dump in its RomFS, [`nro`]).
//!
//! Nothing here touches the file system: the caller reads and writes, so the crate also runs on
//! the converter page in the browser. The zip, APK, SquashFS and Mach-O writers are
//! TechnoMageRecomp's (MIT).

pub mod apk;
pub mod bundle;
pub mod code;
pub mod macho;
pub mod nro;
pub mod section;
pub mod squashfs;
pub mod zip;

pub use rc_emit_native::Target;

pub type Error = String;

/// The program's name in packages, and the folder it sits in.
pub const STEM: &str = "WarioLand3";

/// The dump's name in a package's `data/` (where the shell looks for it).
pub const ROM_NAME: &str = "WarioLand3.gbc";

/// The repository's `platforms.json`: which systems are offered (macOS and iOS are switched off,
/// docs/PLAN.md decision log; their code stays, so switching them on is this file).
const PLATFORMS: &str = include_str!("../../../../platforms.json");

/// Whether packages are made for `system` (`"name": true` in `platforms.json`).
pub fn enabled(system: &str) -> bool {
    PLATFORMS
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').split_once(':'))
        .any(|(k, v)| k.trim().trim_matches('"') == system && v.trim() == "true")
}

fn check_enabled(system: &str) -> Result<(), Error> {
    if default_targets(system).is_some() && !enabled(system) {
        return Err(format!(
            "{system}: switched off (platforms.json; docs/PLAN.md, decision log)"
        ));
    }
    Ok(())
}

/// The systems a package can be made for (`platforms.json`), with the targets of their code.
pub fn default_targets(system: &str) -> Option<&'static [&'static str]> {
    match system {
        "windows" => Some(&["x86_64-windows"]),
        "windows-arm64" => Some(&["arm64-windows"]),
        "linux" => Some(&["x86_64-sysv"]),
        "linux-arm64" => Some(&["arm64-linux"]),
        // A universal shell: Apple silicon and Intel.
        "macos" => Some(&["arm64-apple", "x86_64-sysv"]),
        "ios" => Some(&["arm64-apple"]),
        "android" => Some(&["arm64-linux", "x86_64-sysv"]),
        // The Switch's AArch64 has Linux's calling convention, and the code calls nothing of the
        // system's: the Linux code runs as it is.
        "switch" => Some(&["arm64-linux"]),
        _ => None,
    }
}

/// What an AppImage template holds besides the shell: the AppImage runtime for its machine (the
/// type2-runtime's `runtime-<arch>`) and the icon (SVG).
pub struct AppImageParts<'a> {
    pub runtime: &'a [u8],
    pub icon_svg: &'a [u8],
}

/// Where an AppImage template keeps the runtime (outside the AppDir).
const APPIMAGE_RUNTIME: &str = "appimage/runtime";

/// The licences of what the shell is made of, in every template and so in every package
/// (`recomp licenses`).
pub const LICENSES_NAME: &str = "LICENSES.txt";

/// A template: the shell `shell_name` (its bytes), the targets it runs and `licenses` (as
/// [`LICENSES_NAME`] beside the program, in the app bundle, or in the APK's assets). With
/// `appimage` (Linux) the package becomes an AppImage; an Android shell is an APK already, an
/// iOS shell a Mach-O program with its code section, a Switch shell an `.nro` with its code
/// section (kept deflated in the template: the empty section is 16 MiB of zeros).
pub fn make_template(
    system: &str,
    shell_name: &str,
    shell: &[u8],
    appimage: Option<AppImageParts<'_>>,
    icons: &[(String, Vec<u8>)],
    licenses: &[u8],
) -> Result<Vec<u8>, Error> {
    check_enabled(system)?;
    let targets = default_targets(system).ok_or_else(|| format!("unknown system {system:?}"))?;
    let io = |e: std::io::Error| e.to_string();
    if system == "android" {
        // The shell is an APK (tools/build-android): its entries, and assets/data/ for the code
        // and the dump.
        let entries = zip::read_stored(shell)?;
        let mut z = zip::ZipWriter::new(Vec::new());
        for e in &entries {
            if e.is_dir {
                z.dir(&e.name).map_err(io)?;
            } else {
                z.file(&e.name, e.mode, &e.data).map_err(io)?;
            }
        }
        if !entries.iter().any(|e| e.name == "assets/") {
            z.dir("assets/").map_err(io)?;
        }
        z.file(&format!("assets/{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
        return finish_data(z, "assets/", targets);
    }
    let root = format!("{STEM}/");
    let mut z = zip::ZipWriter::new(Vec::new());
    if let Some(a) = &appimage {
        if !system.starts_with("linux") {
            return Err(format!("an AppImage is for Linux, not {system}"));
        }
        let id = STEM.to_ascii_lowercase();
        z.dir("appimage/").map_err(io)?;
        z.file(APPIMAGE_RUNTIME, 0o755, a.runtime).map_err(io)?;
        z.dir(&root).map_err(io)?;
        z.file(&format!("{root}AppRun"), 0o755, shell).map_err(io)?;
        let desktop = format!(
            "[Desktop Entry]\nType=Application\nName=Wario Land 3\n\
             Comment=Wario Land 3, recompiled from your own cartridge\n\
             Exec=AppRun\nIcon={id}\nCategories=Game;\nTerminal=false\n"
        );
        z.file(&format!("{root}{id}.desktop"), 0o644, desktop.as_bytes())
            .map_err(io)?;
        z.file(&format!("{root}{id}.svg"), 0o644, a.icon_svg)
            .map_err(io)?;
        z.file(&format!("{root}{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
    } else if system == "switch" {
        nro::code_space(shell)?;
        if !shell_name.ends_with(".nro") {
            return Err(format!("{shell_name}: a Switch shell is a .nro"));
        }
        z.dir(&root).map_err(io)?;
        z.file_deflated(&format!("{root}{shell_name}"), 0o644, shell)
            .map_err(io)?;
        z.file(&format!("{root}{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
    } else if system == "ios" {
        if macho::find_section(shell, macho::SEGMENT, macho::SECTION).is_none() {
            return Err("an iOS shell needs its code section (__TEXT,__rcode)".into());
        }
        let app = format!("Payload/{STEM}.app/");
        z.dir("Payload/").map_err(io)?;
        z.dir(&app).map_err(io)?;
        z.file(
            &format!("{app}Info.plist"),
            0o644,
            ios_info_plist(shell_name, !icons.is_empty()).as_bytes(),
        )
        .map_err(io)?;
        z.file(&format!("{app}{shell_name}"), 0o755, shell)
            .map_err(io)?;
        for (name, png) in icons {
            z.file(&format!("{app}{name}"), 0o644, png).map_err(io)?;
        }
        z.file(&format!("{app}{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
        return finish_data(z, &app, targets);
    } else if system == "macos" {
        let app = format!("{STEM}.app/");
        z.dir(&app).map_err(io)?;
        z.dir(&format!("{app}Contents/")).map_err(io)?;
        z.file(
            &format!("{app}Contents/Info.plist"),
            0o644,
            info_plist(shell_name).as_bytes(),
        )
        .map_err(io)?;
        let macos = format!("{app}Contents/MacOS/");
        z.dir(&macos).map_err(io)?;
        z.file(&format!("{macos}{shell_name}"), 0o755, shell)
            .map_err(io)?;
        let resources = format!("{app}Contents/Resources/");
        z.dir(&resources).map_err(io)?;
        z.file(&format!("{resources}{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
        return finish_data(z, &macos, targets);
    } else {
        z.dir(&root).map_err(io)?;
        z.file(&format!("{root}{shell_name}"), 0o755, shell)
            .map_err(io)?;
        z.file(&format!("{root}{LICENSES_NAME}"), 0o644, licenses)
            .map_err(io)?;
    }
    finish_data(z, &root, targets)
}

/// A template's `data/` below `root`, with the targets it runs.
fn finish_data(
    mut z: zip::ZipWriter<Vec<u8>>,
    root: &str,
    targets: &[&str],
) -> Result<Vec<u8>, Error> {
    let io = |e: std::io::Error| e.to_string();
    z.dir(&format!("{root}data/")).map_err(io)?;
    z.file(
        &format!("{root}data/targets"),
        0o644,
        format!("{}\n", targets.join(" ")).as_bytes(),
    )
    .map_err(io)?;
    z.finish().map_err(io)
}

fn info_plist(program: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{program}</string>
  <key>CFBundleIdentifier</key><string>io.github.gamerecomp.warioland3</string>
  <key>CFBundleName</key><string>Wario Land 3</string>
  <key>CFBundleDisplayName</key><string>Wario Land 3</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#,
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// The iOS app's icons (PNG names and sizes).
pub const IOS_ICON_SIZES: [(&str, u32); 4] = [
    ("AppIcon60x60@2x.png", 120),
    ("AppIcon60x60@3x.png", 180),
    ("AppIcon76x76@2x~ipad.png", 152),
    ("AppIcon83.5x83.5@2x~ipad.png", 167),
];

fn ios_info_plist(program: &str, icons: bool) -> String {
    let icons = if icons {
        "  <key>CFBundleIcons</key><dict><key>CFBundlePrimaryIcon</key><dict>\
         <key>CFBundleIconFiles</key><array><string>AppIcon60x60</string></array>\
         </dict></dict>\n  <key>CFBundleIcons~ipad</key><dict><key>CFBundlePrimaryIcon</key><dict>\
         <key>CFBundleIconFiles</key><array><string>AppIcon60x60</string>\
         <string>AppIcon76x76</string><string>AppIcon83.5x83.5</string></array>\
         </dict></dict>\n"
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{program}</string>
  <key>CFBundleIdentifier</key><string>io.github.gamerecomp.warioland3</string>
  <key>CFBundleName</key><string>Wario Land 3</string>
  <key>CFBundleDisplayName</key><string>Wario Land 3</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleSupportedPlatforms</key><array><string>iPhoneOS</string></array>
  <key>LSRequiresIPhoneOS</key><true/>
  <key>MinimumOSVersion</key><string>14.0</string>
  <key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
  <key>UIRequiredDeviceCapabilities</key><array><string>arm64</string></array>
  <key>UILaunchScreen</key><dict/>
  <key>UIRequiresFullScreen</key><true/>
  <key>UIStatusBarHidden</key><true/>
  <key>UISupportedInterfaceOrientations</key><array><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
  <key>UISupportedInterfaceOrientations~ipad</key><array><string>UIInterfaceOrientationLandscapeLeft</string><string>UIInterfaceOrientationLandscapeRight</string></array>
  <key>GCSupportsControllerUserInteraction</key><true/>
  <key>UIFileSharingEnabled</key><true/>
  <key>LSSupportsOpeningDocumentsInPlace</key><true/>
  <key>LSApplicationCategoryType</key><string>public.app-category.games</string>
{icons}</dict>
</plist>
"#,
        version = env!("CARGO_PKG_VERSION"),
    )
}

/// A read template.
#[derive(Debug)]
pub struct Template<'a> {
    pub entries: Vec<zip::StoredEntry<'a>>,
    /// The `data/` directory's path in the zip, ending in `/`.
    pub data: String,
    pub targets: Vec<Target>,
    pub apk: bool,
    pub appimage: bool,
    pub ios: bool,
    /// A Windows template: the package is its program with the files appended ([`bundle`]).
    pub exe: bool,
    /// A Switch template: the package is its program, the code and the dump inside ([`nro`]).
    pub nro: bool,
}

pub fn template(bytes: &[u8]) -> Result<Template<'_>, Error> {
    let entries = zip::read_stored(bytes)?;
    let data = entries
        .iter()
        .find(|e| e.is_dir && (e.name == "data/" || e.name.ends_with("/data/")))
        .map(|e| e.name.clone())
        .ok_or("shell template: no data/ directory")?;
    let list = entries
        .iter()
        .find(|e| e.name == format!("{data}targets"))
        .ok_or("shell template: no data/targets")?;
    let targets = String::from_utf8_lossy(&list.data)
        .split_whitespace()
        .map(|t| Target::from_name(t).ok_or_else(|| format!("shell template: target {t}")))
        .collect::<Result<Vec<_>, _>>()?;
    if targets.is_empty() {
        return Err("shell template: no targets".into());
    }
    let apk = entries.iter().any(|e| e.name == "AndroidManifest.xml");
    let appimage = entries.iter().any(|e| e.name == APPIMAGE_RUNTIME);
    let ios = data.starts_with("Payload/") && data.ends_with(".app/data/");
    let nro = !apk && !appimage && !ios && nro_program(&entries, &data).is_some();
    let exe = !apk && !appimage && !ios && !nro && exe_program(&entries, &data).is_some();
    Ok(Template {
        entries,
        data,
        targets,
        apk,
        appimage,
        ios,
        exe,
        nro,
    })
}

/// A template's Switch program: the `.nro` beside its `data/`.
fn nro_program<'e, 'a>(
    entries: &'e [zip::StoredEntry<'a>],
    data: &str,
) -> Option<&'e zip::StoredEntry<'a>> {
    let root = data.strip_suffix("data/")?;
    entries.iter().find(|e| {
        !e.is_dir
            && e.name.strip_prefix(root).is_some_and(|n| !n.contains('/'))
            && e.name.to_ascii_lowercase().ends_with(".nro")
    })
}

/// A template's Windows program: the `.exe` beside its `data/`.
fn exe_program<'e, 'a>(
    entries: &'e [zip::StoredEntry<'a>],
    data: &str,
) -> Option<&'e zip::StoredEntry<'a>> {
    let root = data.strip_suffix("data/")?;
    entries.iter().find(|e| {
        !e.is_dir
            && e.name.strip_prefix(root).is_some_and(|n| !n.contains('/'))
            && e.name.to_ascii_lowercase().ends_with(".exe")
    })
}

/// The package: the template's files (but `targets`), `data/code-<target>.bin` for each blob and
/// the dump as `data/WarioLand3.gbc`.
pub fn package(
    tpl: &Template<'_>,
    blobs: &[(Target, Vec<u8>)],
    rom: &[u8],
) -> Result<Vec<u8>, Error> {
    if tpl.ios {
        check_enabled("ios")?;
    }
    let io = |e: std::io::Error| e.to_string();
    let targets = format!("{}targets", tpl.data);
    let mut files: Vec<(String, &[u8])> = blobs
        .iter()
        .map(|(t, b)| (format!("{}code-{}.bin", tpl.data, t.name()), &b[..]))
        .collect();
    files.push((format!("{}{ROM_NAME}", tpl.data), rom));

    if tpl.appimage {
        return appimage(tpl, &files);
    }
    if tpl.exe {
        return exe(tpl, &files);
    }
    if tpl.nro {
        check_enabled("switch")?;
        let program = nro_program(&tpl.entries, &tpl.data).ok_or("Switch template: no program")?;
        let root = tpl.data.strip_suffix("data/").unwrap_or_default();
        let blobs_named: Vec<(String, &[u8])> = blobs
            .iter()
            .map(|(t, b)| (t.name().to_string(), &b[..]))
            .collect();
        // The RomFS: the dump and the licences, by their names beside the program.
        let mut inside: Vec<(&str, &[u8])> = vec![(ROM_NAME, rom)];
        for e in &tpl.entries {
            let name = e.name.strip_prefix(root).unwrap_or(&e.name);
            if !e.is_dir && e.name != program.name && !e.name.starts_with(&tpl.data) {
                inside.push((name, &e.data[..]));
            }
        }
        return nro::fill(&program.data, &blobs_named, &inside);
    }
    if tpl.ios {
        // The code goes into the program's own section (iOS runs only signed code).
        let program = tpl
            .entries
            .iter()
            .find(|e| {
                !e.is_dir
                    && e.name.starts_with("Payload/")
                    && e.mode & 0o111 != 0
                    && !e.name.ends_with(".png")
            })
            .ok_or("iOS template: no program")?;
        let blobs_named: Vec<(String, &[u8])> = blobs
            .iter()
            .map(|(t, b)| (t.name().to_string(), &b[..]))
            .collect();
        let filled = macho::fill(&program.data, &blobs_named)?;
        let mut z = zip::ZipWriter::new(Vec::new());
        for e in &tpl.entries {
            if e.name == targets {
                continue;
            }
            if e.is_dir {
                z.dir(&e.name).map_err(io)?;
            } else if e.name == program.name {
                z.file(&e.name, e.mode, &filled).map_err(io)?;
            } else {
                z.file(&e.name, e.mode, &e.data).map_err(io)?;
            }
        }
        z.file(&format!("{}{ROM_NAME}", tpl.data), 0o644, rom)
            .map_err(io)?;
        return z.finish().map_err(io);
    }
    if tpl.apk {
        let key = apk::ApkKey::builtin();
        let mut z = zip::ZipWriter::new(apk::Chunked::new(Vec::new()));
        for e in &tpl.entries {
            if e.is_dir || e.name == targets {
                continue;
            }
            z.file_aligned(&e.name, e.mode, &e.data, 4).map_err(io)?;
        }
        for (name, data) in &files {
            z.file_aligned(name, 0o644, data, 4).map_err(io)?;
        }
        return apk::finish(z, &key).map_err(io);
    }
    let mut z = zip::ZipWriter::new(Vec::new());
    for e in &tpl.entries {
        if e.name == targets {
            continue;
        }
        if e.is_dir {
            z.dir(&e.name).map_err(io)?;
        } else {
            z.file(&e.name, e.mode, &e.data).map_err(io)?;
        }
    }
    for (name, data) in &files {
        z.file(name, 0o644, data).map_err(io)?;
    }
    z.finish().map_err(io)
}

/// One Windows program: the template's `.exe` with the other files appended ([`bundle`]), named
/// by their paths beside the program (`data/code-<target>.bin`, `data/WarioLand3.gbc`,
/// `LICENSES.txt`).
fn exe(tpl: &Template<'_>, files: &[(String, &[u8])]) -> Result<Vec<u8>, Error> {
    let program = exe_program(&tpl.entries, &tpl.data).ok_or("Windows template: no program")?;
    let root = tpl.data.strip_suffix("data/").unwrap_or_default();
    let targets = format!("{}targets", tpl.data);
    let mut inside: Vec<(&str, &[u8])> = Vec::new();
    for e in &tpl.entries {
        if e.is_dir || e.name == targets || e.name == program.name {
            continue;
        }
        inside.push((e.name.strip_prefix(root).unwrap_or(&e.name), &e.data[..]));
    }
    for (name, data) in files {
        inside.push((name.strip_prefix(root).unwrap_or(name), data));
    }
    bundle::append(&program.data, &inside)
}

/// An AppImage: the runtime, then a SquashFS image of the AppDir (the template's files below its
/// root, the code and the dump).
fn appimage(tpl: &Template<'_>, files: &[(String, &[u8])]) -> Result<Vec<u8>, Error> {
    use squashfs::Node;
    use std::collections::BTreeMap;
    let io = |e: std::io::Error| e.to_string();
    let runtime = tpl
        .entries
        .iter()
        .find(|e| e.name == APPIMAGE_RUNTIME)
        .ok_or("AppImage template: no runtime")?;
    let root = tpl
        .data
        .trim_end_matches('/')
        .rsplit_once('/')
        .map_or(String::new(), |(r, _)| format!("{r}/"));
    let targets = format!("{}targets", tpl.data);
    let mut tree: BTreeMap<String, Node> = BTreeMap::new();
    let add_dirs = |tree: &mut BTreeMap<String, Node>, path: &str| {
        let mut at = String::new();
        for part in path.split('/').filter(|p| !p.is_empty()) {
            if !at.is_empty() {
                at.push('/');
            }
            at.push_str(part);
            tree.entry(at.clone()).or_insert(Node::Dir);
        }
    };
    let mut contents: Vec<(String, &[u8])> = Vec::new();
    for e in &tpl.entries {
        let Some(rel) = e.name.strip_prefix(&root) else {
            continue;
        };
        if e.name == targets || rel.is_empty() {
            continue;
        }
        if e.is_dir {
            add_dirs(&mut tree, rel);
        } else {
            if let Some((parent, _)) = rel.rsplit_once('/') {
                add_dirs(&mut tree, parent);
            }
            let mode = (e.mode & 0o777) as u16;
            tree.insert(
                rel.to_string(),
                Node::File {
                    size: e.data.len() as u64,
                    mode: if mode == 0 { 0o644 } else { mode },
                },
            );
            contents.push((rel.to_string(), &e.data[..]));
        }
    }
    for (name, data) in files {
        let rel = name.strip_prefix(&root).unwrap_or(name).to_string();
        if let Some((parent, _)) = rel.rsplit_once('/') {
            add_dirs(&mut tree, parent);
        }
        tree.insert(
            rel.clone(),
            Node::File {
                size: data.len() as u64,
                mode: 0o644,
            },
        );
        contents.push((rel, data));
    }
    let mut out = runtime.data.to_vec();
    let mut sq = squashfs::SquashWriter::new(&mut out, tree).map_err(io)?;
    for (path, data) in &contents {
        sq.file(path, data).map_err(io)?;
    }
    sq.finish().map_err(io)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_and_ios_are_off() {
        for on in [
            "windows",
            "windows-arm64",
            "linux",
            "linux-arm64",
            "android",
            "web",
            "switch",
        ] {
            assert!(enabled(on), "{on}");
        }
        for off in ["macos", "ios"] {
            assert!(!enabled(off), "{off}");
            assert!(make_template(off, "x", b"", None, &[], b"").is_err());
        }
    }

    #[test]
    fn a_zip_package_has_the_shell_the_code_and_the_dump() {
        let tpl_bytes = make_template(
            "linux",
            "warioland3",
            b"#!shell",
            None,
            &[],
            b"the licences",
        )
        .unwrap();
        let tpl = template(&tpl_bytes).unwrap();
        assert_eq!(tpl.targets, vec![Target::X64SysV]);
        let pkg = package(&tpl, &[(Target::X64SysV, vec![1, 2, 3])], b"ROM").unwrap();
        let entries = zip::read_stored(&pkg).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"WarioLand3/warioland3"));
        assert!(names.contains(&"WarioLand3/data/code-x86_64-sysv.bin"));
        assert!(names.contains(&"WarioLand3/data/WarioLand3.gbc"));
        assert!(!names.contains(&"WarioLand3/data/targets"));
        // The licences go with the program.
        let licences = entries
            .iter()
            .find(|e| e.name == "WarioLand3/LICENSES.txt")
            .expect("LICENSES.txt in the package");
        assert_eq!(&licences.data[..], b"the licences");
    }

    #[test]
    fn a_windows_package_is_one_program_with_everything_inside() {
        let tpl_bytes = make_template(
            "windows",
            "warioland3.exe",
            b"MZ shell",
            None,
            &[],
            b"the licences",
        )
        .unwrap();
        let tpl = template(&tpl_bytes).unwrap();
        assert!(tpl.exe);
        let pkg = package(&tpl, &[(Target::X64Windows, vec![1, 2, 3])], b"ROM").unwrap();
        assert!(pkg.starts_with(b"MZ shell"));
        let files = bundle::read(&pkg).unwrap();
        let get = |n: &str| files.iter().find(|(name, _)| name == n).map(|(_, d)| *d);
        assert_eq!(get("data/code-x86_64-windows.bin"), Some(&[1u8, 2, 3][..]));
        assert_eq!(get("data/WarioLand3.gbc"), Some(&b"ROM"[..]));
        assert_eq!(get("LICENSES.txt"), Some(&b"the licences"[..]));
        assert_eq!(files.len(), 3);
    }

    #[test]
    fn a_switch_package_is_one_program_with_everything_inside() {
        let shell = nro::tests::program(0x4000, 0x2000);
        assert!(make_template("switch", "warioland3", &shell, None, &[], b"x").is_err());
        let tpl_bytes = make_template(
            "switch",
            "warioland3.nro",
            &shell,
            None,
            &[],
            b"the licences",
        )
        .unwrap();
        let tpl = template(&tpl_bytes).unwrap();
        assert!(tpl.nro && !tpl.exe);
        assert_eq!(tpl.targets, vec![Target::Arm64Linux]);
        let pkg = package(&tpl, &[(Target::Arm64Linux, vec![1, 2, 3])], b"ROM").unwrap();
        let (at, size) = nro::code_space(&shell).unwrap();
        let section = &pkg[at..at + size];
        assert_eq!(&section[..8], section::MAGIC);
        assert_eq!(&section[12..23], b"arm64-linux");
        let fs = nro::romfs_of(&pkg).unwrap();
        assert_eq!(nro::romfs_file(fs, ROM_NAME), Some(&b"ROM"[..]));
        assert_eq!(
            nro::romfs_file(fs, LICENSES_NAME),
            Some(&b"the licences"[..])
        );
        // Not a Switch shell.
        assert!(make_template("switch", "warioland3.nro", b"MZ", None, &[], b"").is_err());
    }
}
