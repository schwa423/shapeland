// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sites held to `spinext/TRACE.md` (design/021 section 5, "Names"):
//! the literals of the macros in a crate's sources, and the file's rows.
//!
//! `TRACE.md`'s rows are those of its tables whose header is `| Crate |
//! Track | Path | Arguments |`: the category, the track, the path and the
//! arguments' names, each name in backquotes, the arguments separated by
//! commas (`-` for none). A counter's row has the track `counter`, its
//! name as the path and no arguments.

use std::collections::BTreeSet;

/// The track of a counter's row.
pub const COUNTER_TRACK: &str = "counter";

/// One row of `TRACE.md`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The category: the crate's name less `spinext-`.
    pub cat: String,
    /// The track.
    pub track: String,
    /// The path from the track's root, joined by `/`; a counter's name.
    pub path: String,
    /// The arguments' names, in the row's order.
    pub args: Vec<String>,
}

impl Row {
    /// The slice's own name: the path's last component.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }
}

/// The rows of `trace_md`'s tables. An error for a row of such a table
/// without four cells or with a cell not of the module's form.
pub fn rows(trace_md: &str) -> Result<Vec<Row>, String> {
    let cells = |line: &str| -> Option<Vec<String>> {
        let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
        Some(inner.split('|').map(|c| c.trim().to_string()).collect())
    };
    let quoted = |cell: &str| -> Option<String> {
        let name = cell.strip_prefix('`')?.strip_suffix('`')?;
        (!name.is_empty() && !name.contains('`')).then(|| name.to_string())
    };
    let mut out = Vec::new();
    let mut lines = trace_md.lines();
    while let Some(line) = lines.next() {
        if cells(line).is_none_or(|c| c != ["Crate", "Track", "Path", "Arguments"]) {
            continue;
        }
        // The rule under the header, then the rows up to another line.
        lines.next();
        for line in lines.by_ref() {
            let Some(c) = cells(line) else { break };
            let bad = || format!("not a row of TRACE.md: {line:?}");
            let [cat, track, path, args] = &c[..] else {
                return Err(bad());
            };
            let args = match args.as_str() {
                "-" => Some(Vec::new()),
                a => a.split(',').map(|a| quoted(a.trim())).collect(),
            };
            out.push(Row {
                cat: quoted(cat).ok_or_else(bad)?,
                track: quoted(track).ok_or_else(bad)?,
                path: quoted(path).ok_or_else(bad)?,
                args: args.ok_or_else(bad)?,
            });
        }
    }
    Ok(out)
}

/// The first argument of every `scope!` and `span!` call in the Rust
/// source `text`, bare or by a path (`spinext_trace::scope!`), with any
/// delimiter; not those in comments or in string and character literals.
/// An error for a call whose first argument is not a plain string
/// literal.
pub fn site_names(text: &str) -> Result<BTreeSet<String>, String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = skipped(rest) {
            rest = after;
        } else if c.is_alphanumeric() || c == '_' {
            let (word, after) = rest.split_at(
                rest.find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len()),
            );
            rest = after;
            if word != "scope" && word != "span" {
                continue;
            }
            let Some(call) = after.strip_prefix('!') else {
                continue;
            };
            let name = call
                .trim_start()
                .strip_prefix(['(', '[', '{'])
                .and_then(|a| a.trim_start().strip_prefix('"')?.split_once('"'))
                .filter(|(name, after)| {
                    !name.contains('\\') && after.trim_start().starts_with([',', ')', ']', '}'])
                });
            match name {
                Some((name, after)) => {
                    out.insert(name.to_string());
                    rest = after;
                }
                None => {
                    let line = after.lines().next().unwrap_or_default();
                    return Err(format!("{word}{line}: its name is not a string literal"));
                }
            }
        } else {
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(out)
}

/// What follows the comment, the string, raw string or character literal
/// that `s` starts with; `None` when it starts with none.
fn skipped(s: &str) -> Option<&str> {
    if s.starts_with("//") {
        return Some(s.find('\n').map_or("", |n| &s[n..]));
    }
    if s.starts_with("/*") {
        let (mut depth, mut at) = (0usize, 0);
        while at < s.len() {
            match &s.as_bytes()[at..] {
                [b'/', b'*', ..] => (depth, at) = (depth + 1, at + 2),
                [b'*', b'/', ..] => (depth, at) = (depth - 1, at + 2),
                _ => at += 1,
            }
            if depth == 0 {
                return Some(&s[at..]);
            }
        }
        return Some("");
    }
    if let Some(r) = s.strip_prefix('r').or_else(|| s.strip_prefix("br")) {
        let body = r.trim_start_matches('#');
        if let Some(body) = body.strip_prefix('"') {
            let end = format!("\"{}", "#".repeat(r.len() - body.len() - 1));
            return Some(body.find(&end).map_or("", |n| &body[n + end.len()..]));
        }
        return None;
    }
    if let Some(body) = s.strip_prefix('"') {
        return Some(after_quote(body, '"'));
    }
    if let Some(body) = s.strip_prefix('\'') {
        // A character, or a lifetime (no closing quote after one).
        let mut chars = body.chars();
        return match chars.next() {
            Some('\\') => Some(after_quote(body, '\'')),
            Some(_) => Some(chars.as_str().strip_prefix('\'').unwrap_or(body)),
            None => Some(""),
        };
    }
    None
}

/// What follows the first `quote` of `s` that no backslash precedes.
fn after_quote(s: &str, quote: char) -> &str {
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == quote {
            break;
        }
    }
    chars.as_str()
}
