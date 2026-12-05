// SPDX-License-Identifier: MIT
//! Files appended to a program (Windows: one `.exe` holding everything). The program file is
//! left as it is; after it come the files' bytes, a directory and a trailer. Windows loads a
//! program by its headers and ignores what follows the last section, and the program finds the
//! files by reading its own end (`rc_runtime::bundle`, which reads this format).
//!
//! The format, all numbers little-endian:
//!
//! - the files' bytes, one after another;
//! - the directory: a `u32` count, then per file a `u16` name length, the name (UTF-8), the
//!   file's `u64` offset from the start of the whole file and its `u64` size;
//! - the trailer, 16 bytes: the directory's `u64` offset, then [`MAGIC`].

/// The trailer's last eight bytes.
pub const MAGIC: &[u8; 8] = b"RCFILES\0";

/// `program` with `files` (name, bytes) appended.
pub fn append(program: &[u8], files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let total: usize = files.iter().map(|(_, d)| d.len()).sum();
    let mut out = Vec::with_capacity(program.len() + total + 1024);
    out.extend_from_slice(program);
    let mut dir = Vec::new();
    dir.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for (name, data) in files {
        let n = u16::try_from(name.len()).map_err(|_| format!("{name}: name too long"))?;
        dir.extend_from_slice(&n.to_le_bytes());
        dir.extend_from_slice(name.as_bytes());
        dir.extend_from_slice(&(out.len() as u64).to_le_bytes());
        dir.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);
    }
    let dir_at = out.len() as u64;
    out.extend_from_slice(&dir);
    out.extend_from_slice(&dir_at.to_le_bytes());
    out.extend_from_slice(MAGIC);
    Ok(out)
}

/// The files appended to `bytes` (name, bytes), when there are any.
pub fn read(bytes: &[u8]) -> Option<Vec<(String, &[u8])>> {
    let n = bytes.len();
    if n < 16 || &bytes[n - 8..] != MAGIC {
        return None;
    }
    let u64_at = |at: usize| -> Option<u64> {
        Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
    };
    let mut at = usize::try_from(u64_at(n - 16)?).ok()?;
    let count = u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?);
    at += 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let len = u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize;
        let name = std::str::from_utf8(bytes.get(at + 2..at + 2 + len)?).ok()?;
        at += 2 + len;
        let offset = usize::try_from(u64_at(at)?).ok()?;
        let size = usize::try_from(u64_at(at + 8)?).ok()?;
        at += 16;
        out.push((
            name.to_string(),
            bytes.get(offset..offset.checked_add(size)?)?,
        ));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_appended_to_a_program_come_back() {
        let exe = append(
            b"MZ program",
            &[("a.bin", b"code"), ("WarioLand3.gbc", b"")],
        )
        .unwrap();
        assert!(exe.starts_with(b"MZ program"));
        let files = read(&exe).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!((files[0].0.as_str(), files[0].1), ("a.bin", &b"code"[..]));
        assert_eq!(
            (files[1].0.as_str(), files[1].1),
            ("WarioLand3.gbc", &b""[..])
        );
        assert!(read(b"MZ program").is_none());
    }
}
