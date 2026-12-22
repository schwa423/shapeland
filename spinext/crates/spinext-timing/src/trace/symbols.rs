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
    let _ = mangled;
    todo!()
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
    let _ = nm;
    todo!()
}

/// The difference of `nm`'s outputs for binaries A and B: a line `A only:
/// NAME` for each name A has and B has not, sorted, then `B only: NAME`
/// for the reverse; none when the names are the same.
pub fn symbol_diff(nm_a: &str, nm_b: &str) -> Vec<String> {
    let _ = (nm_a, nm_b);
    todo!()
}

/// The subcommand: runs `nm` on `BIN_A` and `BIN_B` and gives
/// [`symbol_diff`]'s lines, none (and nothing printed) for no difference.
/// An error when `nm` fails or finds no symbol that counts in a binary (a
/// stripped one would compare equal to anything).
pub fn command(args: &[String]) -> CmdResult {
    let _ = args;
    todo!()
}
