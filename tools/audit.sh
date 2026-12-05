#!/usr/bin/env bash
# SPDX-License-Identifier: MIT
#
# Repository audit, run by the pre-commit hook and by CI.
#   tools/audit.sh            check all tracked files
#   tools/audit.sh --staged   check the files staged for commit (pre-commit hook)
#
# Checks: no stray file names, no game files or generated code, no large files, no C or C++ sources (our code is
# Rust only; SDL3 comes from its crates), SPDX headers on sources, no absolute home paths.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

mode=${1:-all}
case "$mode" in
  # NUL-separated: git would quote unusual names, and a quoted name is no file to check.
  all) mapfile -d '' -t files < <(git ls-files -z) ;;
  --staged) mapfile -d '' -t files < <(git diff --cached --name-only -z --diff-filter=ACMR) ;;
  *) echo "usage: $0 [--staged]" >&2; exit 2 ;;
esac

fail=0
err() { echo "audit: $*" >&2; fail=1; }

# Cartridge dumps, saves, archives and binaries, SoundFonts and recordings of the music: never
# committed, whatever their path.
forbidden_ext='gb|gbc|cgb|sgb|sav|srm|rtc|state|ss[0-9]|zip|7z|rar|gz|xz|bin|rom|exe|dll|so|dylib|apk|ipa|wasm|pdf|sf2|sf3|mid|midi|wav'
max_size=$((512 * 1024))

# The one SoundFont committed: the built-in instruments cut out of GeneralUser GS (its licence
# allows changing and passing it on; docs/DEVELOPMENT.md "Music by instruments"), held to its
# checksum so that no other one takes its place.
soundfont=assets/music/GeneralUser-GS-subset.sf2
soundfont_sha=7daaf462b4a83e3cdd32f8c9bf95c64821da523579dcdccb71b5af9658423d8a

for f in "${files[@]}"; do
  if [[ "$f" == "$soundfont" ]]; then
    [[ -f "$f" ]] || continue
    sum=$(sha256sum "$f" | cut -d' ' -f1)
    [[ "$sum" == "$soundfont_sha" ]] || err "$f: SHA-256 $sum, not the pinned $soundfont_sha (made again? update both)"
    continue
  fi
  if [[ "$f" =~ [[:cntrl:]] ]]; then
    err "$(printf '%q' "$f"): a control character in the file name (a stray file?)"
    continue
  fi
  [[ -f "$f" ]] || continue
  case "$f" in
    orig/*|generated/*|traces/*|build/*|out/*|*/target/*) err "$f: inside a git-ignored area (game files / build output)"; continue ;;
  esac
  ext=${f##*.}
  ext=${ext,,}
  if [[ "$f" == *.* && "$ext" =~ ^($forbidden_ext)$ ]]; then
    err "$f: file type .$ext is not allowed (game data or binaries)"
  fi
  if [[ "$ext" =~ ^(c|h|cc|cpp|cxx|hpp|hh|m|mm|s|asm|java|kt)$ ]]; then
    err "$f: C, C++, Objective-C, assembly or Java source (the project is Rust only, docs/PLAN.md decision log)"
  fi
  size=$(wc -c < "$f")
  if (( size > max_size )); then
    err "$f: $size bytes (limit $max_size)"
  fi

  needs_spdx=0
  case "$f" in
    *.rs|*.toml|*.sh|*.py|*.yml|*.yaml|*.js|*.mjs) needs_spdx=1 ;;
    tools/hooks/*) needs_spdx=1 ;;
  esac
  if (( needs_spdx )) && ! head -n 5 "$f" | grep -q 'SPDX-License-Identifier: MIT'; then
    err "$f: missing 'SPDX-License-Identifier: MIT' in the first 5 lines"
  fi

  # Absolute paths of a developer machine. This script is exempt (it contains the patterns).
  if [[ "$f" != tools/audit.sh ]] && grep -IqE '/home/[a-z][a-z0-9_-]*/|/Users/[A-Za-z][A-Za-z0-9_-]*/|[Cc]:\\Users\\' "$f"; then
    err "$f: contains an absolute home directory path"
  fi
done

if (( fail )); then
  echo "audit: FAILED (see CONTRIBUTING.md)" >&2
  exit 1
fi
echo "audit: ${#files[@]} files ok"
