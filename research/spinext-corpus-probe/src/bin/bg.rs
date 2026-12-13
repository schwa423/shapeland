// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

fn walk(g: &usvg::Group, d: usize) { println!("{}group transform={:?} abs={:?}", " ".repeat(d), g.transform(), g.abs_transform()); for n in g.children() { match n { usvg::Node::Group(c) => walk(c, d+1), usvg::Node::Path(p) => println!("{} path id='{}' abs_transform={:?} bbox={:?}", " ".repeat(d), p.id(), p.abs_transform(), p.data().bounds()), _ => {} } } }
fn main() {
    let rel = std::env::args().nth(1).unwrap();
    let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    walk(tree.root(), 0);
}
