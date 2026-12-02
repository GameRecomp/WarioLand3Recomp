// SPDX-License-Identifier: MIT
//! Run traces as the runtime writes them (`RC_TRACE=code`): `x`, `e`, `j` and `r` lines.

use crate::Loc;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Default)]
pub struct TraceData {
    /// Instructions executed.
    pub executed: BTreeSet<Loc>,
    /// Call, `rst` and interrupt targets.
    pub entries: BTreeSet<Loc>,
    /// `jp hl`: source and target.
    pub indirect: BTreeSet<(Loc, Loc)>,
    /// Returns that went elsewhere than to their call.
    pub odd_returns: BTreeSet<(Loc, Loc)>,
}

fn loc(s: &str) -> Result<Loc, String> {
    let (b, a) = s
        .split_once(':')
        .ok_or_else(|| format!("{s:?}: not bank:address"))?;
    let b = u16::from_str_radix(b, 16).map_err(|e| format!("{s:?}: {e}"))?;
    let a = u16::from_str_radix(a, 16).map_err(|e| format!("{s:?}: {e}"))?;
    Ok((b, a))
}

impl TraceData {
    /// Adds a trace file's lines (several traces add up).
    pub fn add_text(&mut self, text: &str) -> Result<(), String> {
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("line {}: {line:?}", n + 1);
            let mut parts = line.split_whitespace();
            let kind = parts.next().ok_or_else(bad)?;
            let a = loc(parts.next().ok_or_else(bad)?)?;
            match kind {
                "x" => {
                    self.executed.insert(a);
                }
                "e" => {
                    self.entries.insert(a);
                }
                "j" | "r" => {
                    if parts.next() != Some(">") {
                        return Err(bad());
                    }
                    let b = loc(parts.next().ok_or_else(bad)?)?;
                    if kind == "j" {
                        self.indirect.insert((a, b));
                    } else {
                        self.odd_returns.insert((a, b));
                    }
                }
                _ => return Err(bad()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_kind() {
        let mut t = TraceData::default();
        t.add_text(
            "# h\nx 00:0100\nx 05:4a3c\ne 05:4a3c\nj 00:0031 > 01:402b\nr 2b:4358 > 00:3a37\n",
        )
        .unwrap();
        assert_eq!(t.executed.len(), 2);
        assert!(t.entries.contains(&(5, 0x4a3c)));
        assert!(t.indirect.contains(&((0, 0x31), (1, 0x402b))));
        assert_eq!(t.odd_returns.len(), 1);
        assert!(t.add_text("q 00:0000").is_err());
    }
}
