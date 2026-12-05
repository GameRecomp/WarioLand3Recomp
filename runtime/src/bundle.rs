// SPDX-License-Identifier: MIT
//! Files the converter appended to the program itself (Windows: one `.exe` holding the code, the
//! dump and the licences; `rc_convert::bundle` writes this format). After the program's own
//! bytes: the files, a directory (a `u32` count, then per file a `u16` name length, the name, a
//! `u64` offset from the file's start and a `u64` size) and a 16-byte trailer (the directory's
//! `u64` offset, then [`MAGIC`]); numbers little-endian.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The trailer's last eight bytes.
pub const MAGIC: &[u8; 8] = b"RCFILES\0";

/// The file `name` (as `data/WarioLand3.gbc`) appended to the running program, if it carries one.
pub fn own_file(name: &str) -> Option<Vec<u8>> {
    file_in(&std::env::current_exe().ok()?, name)
}

/// The file `name` appended to the program at `path`.
pub fn file_in(path: &Path, name: &str) -> Option<Vec<u8>> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.seek(SeekFrom::End(0)).ok()?;
    if len < 16 {
        return None;
    }
    let mut trailer = [0u8; 16];
    f.seek(SeekFrom::Start(len - 16)).ok()?;
    f.read_exact(&mut trailer).ok()?;
    if &trailer[8..] != MAGIC {
        return None;
    }
    let dir_at = u64::from_le_bytes(trailer[..8].try_into().ok()?);
    let dir_len = usize::try_from(len.checked_sub(16)?.checked_sub(dir_at)?).ok()?;
    let mut dir = vec![0u8; dir_len];
    f.seek(SeekFrom::Start(dir_at)).ok()?;
    f.read_exact(&mut dir).ok()?;
    let (offset, size) = find(&dir, name)?;
    if offset.checked_add(size)? > dir_at {
        return None;
    }
    let mut data = vec![0u8; usize::try_from(size).ok()?];
    f.seek(SeekFrom::Start(offset)).ok()?;
    f.read_exact(&mut data).ok()?;
    Some(data)
}

/// `name`'s offset and size in a directory.
fn find(dir: &[u8], name: &str) -> Option<(u64, u64)> {
    let count = u32::from_le_bytes(dir.get(..4)?.try_into().ok()?);
    let mut at = 4;
    for _ in 0..count {
        let len = u16::from_le_bytes(dir.get(at..at + 2)?.try_into().ok()?) as usize;
        let this = dir.get(at + 2..at + 2 + len)?;
        at += 2 + len;
        let offset = u64::from_le_bytes(dir.get(at..at + 8)?.try_into().ok()?);
        let size = u64::from_le_bytes(dir.get(at + 8..at + 16)?.try_into().ok()?);
        at += 16;
        if this == name.as_bytes() {
            return Some((offset, size));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_appended_to_a_program_is_read_back() {
        // A program, one file "data/x" = "abc", the directory and the trailer, as the converter
        // writes them.
        let mut b = b"MZ program".to_vec();
        let at = b.len() as u64;
        b.extend_from_slice(b"abc");
        let dir_at = b.len() as u64;
        b.extend_from_slice(&1u32.to_le_bytes());
        b.extend_from_slice(&6u16.to_le_bytes());
        b.extend_from_slice(b"data/x");
        b.extend_from_slice(&at.to_le_bytes());
        b.extend_from_slice(&3u64.to_le_bytes());
        b.extend_from_slice(&dir_at.to_le_bytes());
        b.extend_from_slice(MAGIC);
        let dir = std::env::temp_dir().join(format!("rc-bundle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("program.exe");
        std::fs::write(&path, &b).unwrap();
        assert_eq!(file_in(&path, "data/x").as_deref(), Some(&b"abc"[..]));
        assert_eq!(file_in(&path, "data/y"), None);
        std::fs::write(&path, b"MZ program").unwrap();
        assert_eq!(file_in(&path, "data/x"), None);
    }
}
