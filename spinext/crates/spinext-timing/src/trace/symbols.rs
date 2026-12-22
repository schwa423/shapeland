// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `symbol-diff` (design/021 section 8): the workspace's function symbols
//! that one of two binaries has and the other has not. Names only.
//!
//! The input is what `nm BIN` prints; a function symbol is one of type `t`
//! or `T`. The toolchain mangles Rust names by the v0 scheme (RFC 2603),
//! and no demangler is among the dependencies, so the rule is stated on
//! the mangled name: it is walked by the scheme's grammar, from after its
//! `_R` (Mach-O puts one more `_` before), and spelled out as below.
//! Matching a crate's name as text would not do: the crate that a generic
//! was instantiated in stands at a mangled name's end and is no part of
//! its demangled name; and a back reference is an offset into the name, so
//! that dropping a hash's characters alone would leave the offsets of two
//! equal names different.
//!
//! | Production | Spelled |
//! |---|---|
//! | `C` *dis* *ident*, a crate root | *ident*; the disambiguator (`s7LSQKR1XiKN_`) is the **hash**, dropped |
//! | `N` *ns* *path* *dis* *ident*, *ns* lower-case | *path*`::`*ident*, the disambiguator dropped |
//! | the same, *ns* `C` | *path*`::{closure#K}`, `K` the disambiguator: 0 without one, 1 for `s_`, 2 for `s0_` |
//! | the same, another upper-case *ns*, as `S` | *path*`::{S:`*ident*`#K}` |
//! | `M` *dis* *path* *type*, `X` *dis* *path* *type* *path*, `Y` *type* *path* | `<`*type*`>`, `<`*type*` as `*path*`>`, the same; the impl's own path dropped |
//! | `I` *path* *args* `E` | *path*`<`*args*`>`, separated by `, `; a lifetime dropped |
//! | `K` *type* *hex* `_`, a constant | `0x`*hex* (`-0x`*hex* after `n`); `Kp` is `_` |
//! | `B` *base-62* `_`, a back reference | what stands at that offset, spelled again |
//! | types | as Rust writes them (`u32`, `&T`, `&mut T`, `*const T`, `[T]`, `[T; 0x4]`, `(A, B)`, `fn(A) -> R`, `dyn A + B`), a binder or lifetime dropped, `unsafe ` and `extern "C" ` before an `fn`, an associated type of a `dyn` as `A[Name = T]` |
//! | after the path: the instantiating crate, then a suffix from `.` | dropped |
//!
//! A path component is an *ident*: its length in decimal, an optional `_`,
//! its characters (a `u` before the length, for punycode, is kept in front
//! of them).
//!
//! A symbol counts when a crate root spelled in its name is a workspace
//! crate's, one that begins `spinext_` or `shapeland_`, and none is
//! `spinext_trace`. A symbol that is not of the v0 scheme (a C name, a
//! legacy `_ZN` one) does not count. One that starts as v0 and does not
//! parse counts as it is when it contains `spinext_` or `shapeland_`, so
//! that nothing is hidden.

use std::collections::BTreeSet;
use std::process::Command;

use super::CmdResult;

/// The prefixes of the workspace's crates' names.
pub const WORKSPACE: [&str; 2] = ["spinext_", "shapeland_"];

/// The name of the mangled symbol `mangled` as the module spells it, with
/// its crate roots; `None` when it is not a v0 name or does not parse.
///
/// ```no_run
/// use spinext_timing::trace::symbols::spell;
/// let s = spell("__RNvNtCs1a_12spinext_core5frame4find").unwrap();
/// assert_eq!(s.name, "spinext_core::frame::find");
/// assert_eq!(s.crates.into_iter().collect::<Vec<_>>(), ["spinext_core"]);
/// ```
pub fn spell(mangled: &str) -> Option<Spelled> {
    let v0 = v0_name(mangled)?;
    if !v0.is_ascii() {
        return None;
    }
    let mut p = Parser {
        s: v0.as_bytes(),
        at: 0,
        depth: 0,
        spelled: 0,
        dropped: 0,
        crates: BTreeSet::new(),
    };
    let name = p.path()?;
    // The crate a generic was instantiated in, and the suffix.
    if p.peek().is_some_and(|c| c.is_ascii_uppercase()) {
        p.aside(Parser::path)?;
    }
    matches!(p.peek(), None | Some(b'.')).then_some(Spelled {
        name,
        crates: p.crates,
    })
}

/// What follows `_R` (`__R` in Mach-O) of a v0 name; `None` for another.
fn v0_name(mangled: &str) -> Option<&str> {
    mangled
        .strip_prefix("__R")
        .or_else(|| mangled.strip_prefix("_R"))
}

/// The deepest nesting of a name walked: back references make a short
/// name a deep one.
const MAX_DEPTH: usize = 256;
/// The most characters spelled for a name, the parts written again by
/// back references included.
const MAX_SPELLED: usize = 1 << 22;

/// The walk of a v0 name by the module's table; each method leaves `at`
/// after its production, `None` where the name is not of the scheme.
struct Parser<'a> {
    /// The name from after its `_R`.
    s: &'a [u8],
    at: usize,
    depth: usize,
    spelled: usize,
    /// Over 0 inside a part that is dropped: its crates do not count.
    dropped: usize,
    crates: BTreeSet<String>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.at += 1;
        Some(c)
    }

    fn eat(&mut self, c: u8) -> bool {
        let is = self.peek() == Some(c);
        self.at += usize::from(is);
        is
    }

    /// `f` one level deeper.
    fn nested(&mut self, f: impl FnOnce(&mut Self) -> Option<String>) -> Option<String> {
        if self.depth == MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let out = f(self);
        self.depth -= 1;
        let out = out?;
        self.spelled += out.len();
        (self.spelled <= MAX_SPELLED).then_some(out)
    }

    /// Walks a part that is dropped.
    fn aside(&mut self, f: impl FnOnce(&mut Self) -> Option<String>) -> Option<()> {
        self.dropped += 1;
        let out = f(self);
        self.dropped -= 1;
        out.map(|_| ())
    }

    /// `f` where the back reference after `B` points: before the `B`, so
    /// that every chain of them ends.
    fn back(&mut self, f: impl FnOnce(&mut Self) -> Option<String>) -> Option<String> {
        let b = self.at - 1;
        let to = usize::try_from(self.base_62()?).ok()?;
        if to >= b {
            return None;
        }
        let after = std::mem::replace(&mut self.at, to);
        let out = self.nested(f);
        self.at = after;
        out
    }

    /// `_` is 0, `0_` 1, `1_` 2.
    fn base_62(&mut self) -> Option<u64> {
        let mut n = 0u64;
        if self.eat(b'_') {
            return Some(0);
        }
        loop {
            let c = self.next()?;
            let d = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'z' => c - b'a' + 10,
                b'A'..=b'Z' => c - b'A' + 36,
                b'_' => return n.checked_add(1),
                _ => return None,
            };
            n = n.checked_mul(62)?.checked_add(u64::from(d))?;
        }
    }

    /// 0 without one, `s_` 1, `s0_` 2. A hash's may pass 64 bits: only
    /// its end matters, and its value is then the largest.
    fn disambiguator(&mut self) -> Option<u64> {
        if !self.eat(b's') {
            return Some(0);
        }
        let from = self.at;
        if let Some(n) = self.base_62() {
            return n.checked_add(1);
        }
        self.at = from;
        while self.peek()?.is_ascii_alphanumeric() {
            self.at += 1;
        }
        self.eat(b'_').then_some(u64::MAX)
    }

    /// An identifier without its disambiguator.
    fn ident(&mut self) -> Option<String> {
        let mut out = String::new();
        if self.eat(b'u') {
            out.push('u');
        }
        let mut n = usize::from(self.next().filter(u8::is_ascii_digit)? - b'0');
        while n > 0 && self.peek().is_some_and(|c| c.is_ascii_digit()) {
            n = n
                .checked_mul(10)?
                .checked_add(usize::from(self.next()? - b'0'))?;
        }
        self.eat(b'_');
        let end = self.at.checked_add(n)?;
        out.push_str(std::str::from_utf8(self.s.get(self.at..end)?).ok()?);
        self.at = end;
        Some(out)
    }

    fn path(&mut self) -> Option<String> {
        self.nested(|p| match p.next()? {
            b'C' => {
                p.disambiguator()?;
                let name = p.ident()?;
                if p.dropped == 0 {
                    p.crates.insert(name.clone());
                }
                Some(name)
            }
            b'N' => {
                let ns = p.next().filter(u8::is_ascii_alphabetic)?;
                let path = p.path()?;
                let k = p.disambiguator()?;
                let name = p.ident()?;
                Some(match ns {
                    b'C' => format!("{path}::{{closure#{k}}}"),
                    ns if ns.is_ascii_uppercase() => {
                        format!("{path}::{{{}:{name}#{k}}}", char::from(ns))
                    }
                    _ => format!("{path}::{name}"),
                })
            }
            c @ (b'M' | b'X' | b'Y') => {
                if c != b'Y' {
                    p.disambiguator()?;
                    p.aside(Parser::path)?;
                }
                let t = p.ty()?;
                Some(if c == b'M' {
                    format!("<{t}>")
                } else {
                    format!("<{t} as {}>", p.path()?)
                })
            }
            b'I' => {
                let path = p.path()?;
                Some(format!("{path}<{}>", p.args()?.join(", ")))
            }
            b'B' => p.back(Parser::path),
            _ => None,
        })
    }

    /// Generic arguments to their `E`, the lifetimes dropped.
    fn args(&mut self) -> Option<Vec<String>> {
        let mut out = Vec::new();
        while !self.eat(b'E') {
            if self.eat(b'L') {
                self.base_62()?;
            } else if self.eat(b'K') {
                out.push(self.constant()?);
            } else {
                out.push(self.ty()?);
            }
        }
        Some(out)
    }

    fn constant(&mut self) -> Option<String> {
        if self.eat(b'p') {
            return Some("_".into());
        }
        if self.eat(b'B') {
            return self.back(Parser::constant);
        }
        // The type of an integer, a `bool` or a `char`.
        basic(self.next()?)?;
        let sign = if self.eat(b'n') { "-" } else { "" };
        let from = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9' | b'a'..=b'f')) {
            self.at += 1;
        }
        let hex = std::str::from_utf8(&self.s[from..self.at]).ok()?;
        self.eat(b'_').then(|| format!("{sign}0x{hex}"))
    }

    /// A lifetime or a binder after its letter `c`, if there is one.
    fn skip(&mut self, c: u8) -> Option<()> {
        if self.eat(c) {
            self.base_62()?;
        }
        Some(())
    }

    fn ty(&mut self) -> Option<String> {
        self.nested(|p| {
            let c = p.next()?;
            if let Some(b) = basic(c) {
                return Some(b.into());
            }
            Some(match c {
                b'R' | b'Q' => {
                    p.skip(b'L')?;
                    let m = if c == b'Q' { "mut " } else { "" };
                    format!("&{m}{}", p.ty()?)
                }
                b'P' => format!("*const {}", p.ty()?),
                b'O' => format!("*mut {}", p.ty()?),
                b'S' => format!("[{}]", p.ty()?),
                b'A' => {
                    let t = p.ty()?;
                    format!("[{t}; {}]", p.constant()?)
                }
                b'T' => {
                    let mut of = Vec::new();
                    while !p.eat(b'E') {
                        of.push(p.ty()?);
                    }
                    let comma = if of.len() == 1 { "," } else { "" };
                    format!("({}{comma})", of.join(", "))
                }
                b'F' => p.function()?,
                b'D' => p.object()?,
                b'B' => p.back(Parser::ty)?,
                _ => {
                    p.at -= 1;
                    p.path()?
                }
            })
        })
    }

    /// A function pointer's type after its `F`.
    fn function(&mut self) -> Option<String> {
        self.skip(b'G')?;
        let mut out = String::new();
        if self.eat(b'U') {
            out.push_str("unsafe ");
        }
        if self.eat(b'K') {
            let abi = if self.eat(b'C') {
                "C".into()
            } else {
                self.ident()?.replace('_', "-")
            };
            out.push_str(&format!("extern \"{abi}\" "));
        }
        let mut of = Vec::new();
        while !self.eat(b'E') {
            of.push(self.ty()?);
        }
        out.push_str(&format!("fn({}) -> {}", of.join(", "), self.ty()?));
        Some(out)
    }

    /// A trait object's type after its `D`.
    fn object(&mut self) -> Option<String> {
        self.skip(b'G')?;
        let mut traits = Vec::new();
        while !self.eat(b'E') {
            let mut t = self.path()?;
            let mut of = Vec::new();
            while self.eat(b'p') {
                let name = self.ident()?;
                of.push(format!("{name} = {}", self.ty()?));
            }
            if !of.is_empty() {
                t.push_str(&format!("[{}]", of.join(", ")));
            }
            traits.push(t);
        }
        if !self.eat(b'L') {
            return None;
        }
        self.base_62()?;
        Some(format!("dyn {}", traits.join(" + ")))
    }
}

/// The type of one letter.
fn basic(c: u8) -> Option<&'static str> {
    Some(match c {
        b'a' => "i8",
        b'b' => "bool",
        b'c' => "char",
        b'd' => "f64",
        b'e' => "str",
        b'f' => "f32",
        b'h' => "u8",
        b'i' => "isize",
        b'j' => "usize",
        b'l' => "i32",
        b'm' => "u32",
        b'n' => "i128",
        b'o' => "u128",
        b'p' => "_",
        b's' => "i16",
        b't' => "u16",
        b'u' => "()",
        b'v' => "...",
        b'x' => "i64",
        b'y' => "u64",
        b'z' => "!",
        _ => return None,
    })
}

/// A symbol's name spelled out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelled {
    /// The name.
    pub name: String,
    /// The crate roots spelled in it.
    pub crates: BTreeSet<String>,
}

/// The names that count of the function symbols in `nm`, `nm`'s output.
pub fn names(nm: &str) -> BTreeSet<String> {
    let workspace = |c: &str| WORKSPACE.iter().any(|p| c.starts_with(p));
    let mut out = BTreeSet::new();
    for line in nm.lines() {
        let mut words = line.split_whitespace();
        // An undefined symbol has no address: its type is the first word.
        let (Some(_), Some("t" | "T"), Some(symbol)) = (words.next(), words.next(), words.next())
        else {
            continue;
        };
        if v0_name(symbol).is_none() {
            continue;
        }
        match spell(symbol) {
            Some(s) => {
                if s.crates.iter().any(|c| workspace(c)) && !s.crates.contains("spinext_trace") {
                    out.insert(s.name);
                }
            }
            None => {
                if WORKSPACE.iter().any(|p| symbol.contains(p)) {
                    out.insert(symbol.into());
                }
            }
        }
    }
    out
}

/// The difference of `nm`'s outputs for binaries A and B: a line `A only:
/// NAME` for each name A has and B has not, sorted, then `B only: NAME`
/// for the reverse; none when the names are the same.
pub fn symbol_diff(nm_a: &str, nm_b: &str) -> Vec<String> {
    difference(&names(nm_a), &names(nm_b))
}

fn difference(a: &BTreeSet<String>, b: &BTreeSet<String>) -> Vec<String> {
    let only = |side: &str, of: &BTreeSet<String>, other: &BTreeSet<String>| {
        of.difference(other)
            .map(|n| format!("{side} only: {n}"))
            .collect::<Vec<_>>()
    };
    let mut lines = only("A", a, b);
    lines.extend(only("B", b, a));
    lines
}

/// The subcommand: runs `nm` on `BIN_A` and `BIN_B` and gives
/// [`symbol_diff`]'s lines, none (and nothing printed) for no difference.
/// An error when `nm` fails or finds no symbol that counts in a binary (a
/// stripped one would compare equal to anything).
pub fn command(args: &[String]) -> CmdResult {
    let [a, b] = args else {
        return Err(super::bad_arguments("it takes two binaries".into()));
    };
    let of = |bin: &String| -> Result<BTreeSet<String>, String> {
        let out = Command::new("nm")
            .arg(bin)
            .output()
            .map_err(|e| format!("nm: {e}"))?;
        if !out.status.success() {
            let why = String::from_utf8_lossy(&out.stderr);
            return Err(format!("nm {bin}: {}", why.trim()));
        }
        let names = names(&String::from_utf8_lossy(&out.stdout));
        if names.is_empty() {
            return Err(format!("{bin}: no function symbol of the workspace's"));
        }
        Ok(names)
    };
    let (a, b) = (of(a).map_err(super::failed)?, of(b).map_err(super::failed)?);
    Ok(difference(&a, &b))
}
