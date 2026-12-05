// SPDX-License-Identifier: MIT
//! `recomp licenses`: the licences of what a program of ours is made of, for its packages (the
//! templates carry them as `LICENSES.txt`) and the page. Run in the repository: the crates come
//! from `cargo metadata` (every feature, every platform, the normal dependencies of the given
//! packages, so a little more than one build links), their texts from the files beside their
//! manifests (`LICENSE*`, `COPYING*`, `NOTICE*`, ...). Texts shared by several crates (the
//! Apache licence, say) are written once, with the crates that use them.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

const PROJECT: &str = include_str!("../../../../LICENSE");
const OMNISCALE: &str = include_str!("../../../../LICENSES/OmniScale.txt");
const FONT: &str = include_str!("../../../../LICENSES/MPLUSRounded1c.txt");
const SOUNDFONT: &str = include_str!("../../../../LICENSES/GeneralUser-GS.txt");
/// What the Switch program links besides the crates: the Switch's system libraries (devkitPro).
const SWITCH: &str = include_str!("../../../../LICENSES/Switch.txt");
/// The licence texts of crates that carry none in their package (copied from their repositories).
const CRATE_TEXTS: &[(&str, &str)] = &[(
    "rustysynth",
    include_str!("../../../../LICENSES/rustysynth.txt"),
)];

/// The licences text for the workspace packages `roots` (and what they depend on).
pub fn text(roots: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--all-features",
            "--locked",
        ])
        .output()
        .map_err(|e| format!("cargo metadata: {e} (run in the repository)"))?;
    if !out.status.success() {
        return Err(format!(
            "cargo metadata: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let meta: Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let packages: HashMap<&str, &Value> = meta["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?
        .iter()
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect();
    let nodes: HashMap<&str, &Value> = meta["resolve"]["nodes"]
        .as_array()
        .ok_or("cargo metadata: no resolve")?
        .iter()
        .filter_map(|n| Some((n["id"].as_str()?, n)))
        .collect();
    let workspace: BTreeSet<&str> = meta["workspace_members"]
        .as_array()
        .ok_or("cargo metadata: no workspace members")?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // From the roots along normal dependencies (not build scripts' or tests').
    let mut todo: Vec<&str> = packages
        .iter()
        .filter(|(id, p)| {
            workspace.contains(*id) && roots.contains(&p["name"].as_str().unwrap_or(""))
        })
        .map(|(id, _)| *id)
        .collect();
    if todo.len() != roots.len() {
        return Err(format!(
            "licenses: not all of {roots:?} are packages of the workspace"
        ));
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        for d in nodes
            .get(id)
            .and_then(|n| n["deps"].as_array())
            .into_iter()
            .flatten()
        {
            let normal = d["dep_kinds"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k["kind"].is_null()));
            let Some(pkg) = d["pkg"].as_str() else {
                continue;
            };
            if normal {
                todo.push(pkg);
            } else if d["name"].as_str().is_some_and(|n| n.ends_with("_src")) {
                // A library's source a build script compiles in (sdl3-src for SDL3, linked
                // statically): its licence goes with the program, not what it needs to build.
                seen.insert(pkg);
            }
        }
    }
    // Each third-party crate's licence and texts; the same text once.
    let mut crates: BTreeMap<String, String> = BTreeMap::new();
    // By the text with its white space made single spaces (copies of one licence differ in it),
    // the first copy's own text, and the crates.
    let mut texts: BTreeMap<String, (String, BTreeSet<String>)> = BTreeMap::new();
    for id in seen.iter().filter(|id| !workspace.contains(*id)) {
        let p = packages[id];
        let name = format!(
            "{} {}",
            p["name"].as_str().unwrap_or("?"),
            p["version"].as_str().unwrap_or("?")
        );
        let licence = p["license"].as_str().unwrap_or("see its files").to_string();
        let dir = Path::new(p["manifest_path"].as_str().unwrap_or("")).parent();
        let crate_name = p["name"].as_str().unwrap_or("");
        // A crate that carries a library's source (`-src`, `-sys`): its folders' licences too.
        let library = crate_name.ends_with("-src") || crate_name.ends_with("-sys");
        let mut files = dir.map(licence_files).unwrap_or_default();
        if library {
            for sub in dir
                .and_then(|d| std::fs::read_dir(d).ok())
                .into_iter()
                .flatten()
                .flatten()
            {
                if sub.path().is_dir() {
                    files.extend(licence_files(&sub.path()));
                }
            }
        }
        if files.is_empty() {
            files.extend(
                CRATE_TEXTS
                    .iter()
                    .filter(|(n, _)| *n == crate_name)
                    .map(|(_, t)| t.to_string()),
            );
        }
        let mut found = false;
        for t in files {
            let key = t.split_whitespace().collect::<Vec<_>>().join(" ");
            texts
                .entry(key)
                .or_insert_with(|| (t, BTreeSet::new()))
                .1
                .insert(name.clone());
            found = true;
        }
        let licence = if found {
            licence
        } else {
            format!("{licence} (no licence file in the crate: the licence's standard text)")
        };
        crates.insert(name, licence);
    }
    let mut s = String::new();
    s.push_str(
        "WarioLand3Recomp: the licences of what this program is made of\n\
         ==============================================================\n\n\
         The program is WarioLand3Recomp's (MIT, part 1), with code ported from SameBoy (part 2),\n\
         the font M PLUS Rounded 1c (part 3), the SoundFont GeneralUser GS (part 4) and the Rust\n\
         crates and libraries listed in part 5\n\
         (SDL3 among them, as sdl3-src). The game itself is not part of it: it comes from your own\n\
         cartridge dump.\n\n",
    );
    s.push_str("1. WarioLand3Recomp\n-------------------\n\n");
    s.push_str(PROJECT.trim_end());
    s.push_str("\n\n2. OmniScale (SameBoy)\n----------------------\n\n");
    s.push_str(OMNISCALE.trim_end());
    s.push_str("\n\n3. M PLUS Rounded 1c\n--------------------\n\n");
    s.push_str(FONT.trim_end());
    s.push_str(
        "\n\n4. GeneralUser GS (the built-in SoundFont, cut down to the instruments the music plays)\n\
         ------------------------------------------------------------------------------------\n\n",
    );
    s.push_str(SOUNDFONT.trim_end());
    s.push_str(&format!(
        "\n\n5. Crates and libraries ({})\n----------------------------\n\n",
        crates.len()
    ));
    for (name, licence) in &crates {
        s.push_str(&format!("{name}: {licence}\n"));
    }
    for (i, (text, users)) in texts.values().enumerate() {
        s.push_str(&format!(
            "\n4.{} Used by: {}\n{}\n\n{}\n",
            i + 1,
            users.iter().cloned().collect::<Vec<_>>().join(", "),
            "-".repeat(60),
            text.trim_end()
        ));
    }
    Ok(s)
}

/// Part 6 for the Switch's template: the system libraries its program links (libnx, newlib,
/// Mesa, the GCC runtime, SDL3's Switch backend).
pub fn switch() -> String {
    format!(
        "\n6. The Switch's system libraries\n--------------------------------\n\n{}\n",
        SWITCH.trim_end()
    )
}

/// The texts of a crate's licence files, line ends made `\n`.
fn licence_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| {
            let u = n.to_ascii_uppercase();
            [
                "LICENSE",
                "LICENCE",
                "COPYING",
                "NOTICE",
                "COPYRIGHT",
                "UNLICENSE",
            ]
            .iter()
            .any(|p| u.starts_with(p))
        })
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|n| std::fs::read_to_string(dir.join(n)).ok())
        .map(|t| t.replace("\r\n", "\n"))
        .collect()
}
