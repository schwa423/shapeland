// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// Usage: oracle <rel> [fine_tol]
// For every fill: renderer coverage vs exact_area on (a) the prepared segments and
// (b) the converted kurbo outline flattened at fine_tol px. Then an ideal
// exact-area composite of (b) compared with resvg and with the renderer.
use num_traits::ToPrimitive;
use spinext_core::{Renderer, Target, TileSize, Frame, Instance, Color, Rect, SurfaceSize, Segment};
use spinext_cpu::CpuRenderer;
use spinext_testkit::compare::compare_tolerant;
use spinext_testkit::corpus::{Item, SvgGroup};
use spinext_testkit::exact_area::{exact_area, FillRule as OR};
use spinext_testkit::scene;

fn coverage(r: &mut CpuRenderer, prepared: &spinext_core::PreparedFill, size: SurfaceSize) -> Vec<u8> {
    let id = r.rasterize(prepared).unwrap();
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.instances.push(Instance { raster: id, dx: 0, dy: 0, color: Color::WHITE, opacity: 255, clip: Rect::of_surface(size), group: 0 });
    let mut t = Target::new(size);
    r.render(&frame, TileSize::T8, &mut t).unwrap();
    r.release(id).unwrap();
    t.as_bytes().chunks_exact(4).map(|p| p[3]).collect()
}

/// Exact area of the closed polygons formed by directed segments, by trapezoids to x = x_left.
/// Computes only over window [x0, x0+w) x [y0, y0+h).
fn oracle_segments(segs: &[((f64,f64),(f64,f64))], rule: OR, x0: i64, y0: i64, w: u32, h: u32) -> Vec<f64> {
    let xl: f64 = -1.0;
    let polys: Vec<Vec<(f64,f64)>> = segs.iter().filter(|(a,b)| a.1 != b.1).map(|&(a,b)| {
        let (a,b) = ((a.0 - x0 as f64, a.1 - y0 as f64), (b.0 - x0 as f64, b.1 - y0 as f64));
        vec![a, b, (xl.min(b.0 - 1.0).min(a.0-1.0).min(-1.0), b.1), (xl.min(b.0-1.0).min(a.0-1.0).min(-1.0), a.1)]
    }).collect();
    // use a common left x for all, to keep the vertical edges collinear
    let left = polys.iter().flat_map(|p| p.iter().map(|q| q.0)).fold(-1.0f64, f64::min);
    let polys: Vec<Vec<(f64,f64)>> = polys.into_iter().map(|mut p| { p[2].0 = left; p[3].0 = left; p }).collect();
    let c = exact_area(&polys, rule, w, h).unwrap();
    c.areas().iter().map(|a| a.to_f64().unwrap()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rel = &args[1];
    let fine: f64 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(0.002);
    let only: Option<usize> = args.get(3).map(|s| s.parse().unwrap());
    let (s, reference) = probe::load(rel);
    let desc = scene::from_corpus(&s);
    let size = desc.frame.size;
    let (w, h) = (size.width as usize, size.height as usize);
    let mut r = CpuRenderer::new();
    let mut fine_cov: Vec<Vec<f64>> = Vec::new();
    let mut idx = 0usize;
    // collect corpus fills in order
    fn fills<'a>(g: &'a SvgGroup, out: &mut Vec<&'a spinext_testkit::corpus::SvgFill>) { for c in &g.children { match c { Item::Group(x) => fills(x, out), Item::Fill(f) => out.push(f) } } }
    let mut cf = Vec::new(); fills(&s.root, &mut cf);
    for (id, fill) in &desc.fills {
        let prepared = spinext_core::prepare(fill).unwrap();
        let cov = coverage(&mut r, &prepared, size);
        let rule = match fill.rule { spinext_core::FillRule::NonZero => OR::NonZero, spinext_core::FillRule::EvenOdd => OR::EvenOdd };
        let segs: Vec<((f64,f64),(f64,f64))> = prepared.segments.iter().map(|s: &Segment| ((s.x0 as f64/32.0, s.y0 as f64/32.0),(s.x1 as f64/32.0, s.y1 as f64/32.0))).collect();
        // window = bbox of segments clipped to surface
        let (mut bx0, mut by0, mut bx1, mut by1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(a,b) in &segs { for p in [a,b] { bx0=bx0.min(p.0); by0=by0.min(p.1); bx1=bx1.max(p.0); by1=by1.max(p.1);} }
        let mut fc = vec![0.0; w*h];
        if segs.is_empty() || only.is_some_and(|o| o != idx) { println!("fill {id}: {} segments, skipped", segs.len()); fine_cov.push(fc); idx += 1; continue; }
        let x0 = (bx0.floor() as i64 - 1).max(0); let y0 = (by0.floor() as i64 - 1).max(0);
        let x1 = (bx1.ceil() as i64 + 1).min(w as i64); let y1 = (by1.ceil() as i64 + 1).min(h as i64);
        if x1 <= x0 || y1 <= y0 { fine_cov.push(fc); idx += 1; continue; }
        let (ww, hh) = ((x1-x0) as u32, (y1-y0) as u32);
        let t = std::time::Instant::now();
        let a = oracle_segments(&segs, rule, x0, y0, ww, hh);
        // per pixel compare with R36 bound using n_c only (vertices are already on the grid)
        let mut max_err = 0.0f64; let mut max_at = (0,0,0u8,0.0); let mut over = 0; let mut over_list = vec![];
        for j in 0..hh as i64 { for i in 0..ww as i64 {
            let (px, py) = (x0 + i, y0 + j);
            let got = cov[(py as usize)*w + px as usize] as f64;
            let ideal = 255.0 * a[(j*ww as i64 + i) as usize];
            let err = (got - ideal).abs();
            let (sx0, sy0) = (px*32, py*32);
            let n_c = prepared.segments.iter().filter(|s| s.y0 != s.y1 && seg_meets(s, sx0, sy0, sx0+32, sy0+32)).count() as f64;
            let bound = 0.5 + 255.0 * n_c * 129.0/8192.0;
            if err > max_err { max_err = err; max_at = (px, py, got as u8, ideal); }
            if err > bound + 1e-9 {
                // R36 precondition check: integral of w over the pixel, from per-trapezoid exact areas.
                let iw = integral_w(&segs, px, py);
                let f = match rule { OR::NonZero => iw.abs().min(1.0), OR::EvenOdd => { let m = iw.abs() % 2.0; if m <= 1.0 { m } else { 2.0 - m } } };
                let e2 = (got - 255.0*f).abs();
                if e2 > bound + 1e-9 { over += 1; }
                if over_list.len() < 5 { over_list.push((px,py,got,ideal,n_c,iw,e2)); }
            }
        }}
        println!("fill {id}: {} segs, window {}x{} at ({x0},{y0}), oracle {:.1}s; prepared-polygon oracle: max |cov-255A| = {:.3} at {:?}; pixels over n_c bound: {over} {:?}", segs.len(), ww, hh, t.elapsed().as_secs_f64(), max_err, max_at, over_list);
        // fine flattening of the converted outline
        let mut polys: Vec<Vec<(f64,f64)>> = Vec::new();
        let mut cur: Vec<(f64,f64)> = Vec::new();
        kurbo::flatten(cf[idx].path.iter(), fine, |el| match el {
            kurbo::PathEl::MoveTo(p) => { if cur.len() > 1 { polys.push(std::mem::take(&mut cur)); } cur.clear(); cur.push((p.x - x0 as f64, p.y - y0 as f64)); }
            kurbo::PathEl::LineTo(p) => cur.push((p.x - x0 as f64, p.y - y0 as f64)),
            kurbo::PathEl::ClosePath => { if cur.len() > 1 { let st = cur[0]; polys.push(std::mem::take(&mut cur)); cur.push(st); } }
            _ => unreachable!(),
        });
        if cur.len() > 1 { polys.push(cur); }
        let nedges: usize = polys.iter().map(|p| p.len()).sum();
        let t = std::time::Instant::now();
        let fa = exact_area(&polys, rule, ww, hh).unwrap();
        let mut maxd = 0.0f64; let mut maxd_at = (0,0,0u8,0.0);
        for j in 0..hh as usize { for i in 0..ww as usize {
            let v = fa.areas()[j*ww as usize + i].to_f64().unwrap();
            let (px,py) = (x0 as usize + i, y0 as usize + j);
            fc[py*w+px] = v;
            let d = (cov[py*w+px] as f64 - 255.0*v).abs();
            if d > maxd { maxd = d; maxd_at = (px, py, cov[py*w+px], 255.0*v); }
        }}
        println!("        fine outline ({fine} px, {nedges} edges, {:.1}s): max |cov-255A| = {:.3} at {:?}", t.elapsed().as_secs_f64(), maxd, maxd_at);
        fine_cov.push(fc);
        idx += 1;
    }
    // ideal composite
    let mut k = 0usize;
    fn comp(g: &SvgGroup, cov: &[Vec<f64>], k: &mut usize, n: usize) -> Vec<[f64;4]> {
        let mut buf = vec![[0.0;4]; n];
        for c in &g.children {
            let (src, op): (Vec<[f64;4]>, f64) = match c {
                Item::Group(x) => (comp(x, cov, k, n), x.opacity as f64),
                Item::Fill(f) => {
                    let a = f.color[3] as f64/255.0 * f.opacity as f64;
                    let s = cov[*k].iter().map(|&c| { let al = c*a; [f.color[0] as f64/255.0*al, f.color[1] as f64/255.0*al, f.color[2] as f64/255.0*al, al] }).collect();
                    *k += 1; (s, 1.0)
                }
            };
            for (d, s) in buf.iter_mut().zip(&src) { let sa = s[3]*op; for ch in 0..4 { d[ch] = s[ch]*op + d[ch]*(1.0 - sa); } }
        }
        buf
    }
    let ideal = comp(&s.root, &fine_cov, &mut k, w*h);
    let bytes: Vec<u8> = ideal.iter().flat_map(|p| p.map(|v| (v*255.0).round().clamp(0.0,255.0) as u8)).collect();
    let img = spinext_testkit::compare::Image::new(w as u32, h as u32, &bytes);
    let actual = probe::render_desc(&desc);
    println!("ideal exact-area composite vs resvg: {}", compare_tolerant(img, &reference));
    println!("renderer vs ideal exact-area composite: {}", compare_tolerant(&actual, img));
    {
        let rb = &reference.data; let ab = actual.as_bytes();
        let px = |d: &[u8], i: usize| [d[4*i], d[4*i+1], d[4*i+2], d[4*i+3]];
        let diff = |a: [u8;4], b: [u8;4]| (0..4).map(|k| a[k].abs_diff(b[k])).max().unwrap();
        let interior = |i: usize| { let (x, y) = (i % w, i / w); let c = px(rb, i); for ny in y.saturating_sub(1)..=(y+1).min(h-1) { for nx in x.saturating_sub(1)..=(x+1).min(w-1) { if px(rb, ny*w+nx) != c { return false; } } } true };
        let bad = |a: [u8;4], i: usize| { let d = diff(a, px(rb, i)); if interior(i) { d > 3 } else { d > 32 } };
        let (mut only_r, mut only_i, mut both) = (0, 0, 0); let mut gaps = vec![];
        for i in 0..w*h { let (br, bi) = (bad(px(ab, i), i), bad(px(&bytes, i), i)); if br && bi { both += 1 } else if br { only_r += 1; gaps.push(diff(px(ab,i), px(&bytes,i))); } else if bi { only_i += 1; } }
        gaps.sort();
        println!("bad vs resvg: both {both}, renderer only {only_r} (renderer-ideal gaps {:?}), ideal only {only_i}", gaps);
    }
    if let Err(e) = spinext_testkit::compare::dump_images(std::path::Path::new("dump-ideal"), rel, img, &reference) { eprintln!("writing images to dump-ideal/: {e}"); }
}

fn integral_w(segs: &[((f64,f64),(f64,f64))], px: i64, py: i64) -> f64 {
    let left = segs.iter().flat_map(|(a,b)| [a.0,b.0]).fold(px as f64 - 1.0, f64::min) - 1.0;
    let mut sum = 0.0;
    for &(a,b) in segs {
        if a.1 == b.1 { continue; }
        let poly = vec![(a.0 - px as f64, a.1 - py as f64), (b.0 - px as f64, b.1 - py as f64), (left - px as f64, b.1 - py as f64), (left - px as f64, a.1 - py as f64)];
        let mut sh = 0.0; for k in 0..4 { let (p,q) = (poly[k], poly[(k+1)%4]); sh += p.0*q.1 - q.0*p.1; }
        let c = exact_area(&[poly], OR::NonZero, 1, 1).unwrap();
        sum += sh.signum() * c.areas()[0].to_f64().unwrap();
    }
    sum
}

fn seg_meets(s: &Segment, x0: i64, y0: i64, x1: i64, y1: i64) -> bool {
    // closed-square intersection test of segment with box (Liang-Barsky in f64; coords are small ints)
    let (ax, ay, bx, by) = (s.x0 as f64, s.y0 as f64, s.x1 as f64, s.y1 as f64);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let (dx, dy) = (bx-ax, by-ay);
    for (p, q) in [(-dx, ax - x0 as f64), (dx, x1 as f64 - ax), (-dy, ay - y0 as f64), (dy, y1 as f64 - ay)] {
        if p == 0.0 { if q < 0.0 { return false; } } else { let r = q/p; if p < 0.0 { if r > t1 { return false; } if r > t0 { t0 = r; } } else { if r < t0 { return false; } if r < t1 { t1 = r; } } }
    }
    true
}
