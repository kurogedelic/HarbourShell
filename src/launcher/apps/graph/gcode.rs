//! Strokes and G-code: the curves of a function / polar / parametric plot as pen strokes (lists of
//! points in the plane), and those strokes as a G-code file for a pen plotter.
//!
//! The view's square (its centre and `span` on the shorter side, the way the canvas shows it) is
//! the sheet: scaled to `SHEET_MM` on its longer side, origin at the sheet's lower left. Segments
//! are clipped to it, so a curve that leaves the view stops at the edge. Pen up / down is a Z move
//! (`Z_UP` / `Z_DOWN`), the usual way a hobby plotter lifts its pen.

use super::doc::{Doc, Mode};

/// Side of the sheet's longer edge, in millimetres.
pub const SHEET_MM: f64 = 100.0;
/// Pen heights (mm) and speeds (mm/min).
const Z_UP: f64 = 3.0;
const Z_DOWN: f64 = 0.0;
const FEED: f64 = 1500.0;
const TRAVEL: f64 = 4000.0;
/// Points closer to the line than this (mm) are dropped.
const TOLERANCE: f64 = 0.03;

/// A stroke: points in plane units.
pub type Stroke = Vec<(f64, f64)>;

/// The curves of `doc` (only the visible formulas of a function plot) as strokes, over a canvas of
/// `w` x `h` pixels (it sets how fine the sampling is and which part of the plane is the sheet).
/// None for a mode that is not a curve.
pub fn strokes(doc: &Doc, t: f64, w: usize, h: usize) -> Option<Result<Vec<Stroke>, String>> {
    if !matches!(doc.mode, Mode::Function | Mode::Polar | Mode::Parametric) {
        return None;
    }
    let progs = match doc.compile() {
        Ok(p) => p,
        Err((_, e)) => return Some(Err(e.to_string())),
    };
    let (w, h) = (w.max(2), h.max(2));
    let side = w.min(h) as f64;
    let (half_w, half_h) = (doc.view.span * w as f64 / side / 2.0, doc.view.span * h as f64 / side / 2.0);
    let (x0, x1, y0, y1) = (doc.view.cx - half_w, doc.view.cx + half_w, doc.view.cy - half_h, doc.view.cy + half_h);
    let mut vars = doc.base_vars(t);
    let turns = doc.setting("turns").round().clamp(1.0, 40.0);
    let mut raw: Vec<Stroke> = Vec::new();
    let mut run = |points: &mut dyn Iterator<Item = Option<(f64, f64)>>| {
        let mut cur: Stroke = Vec::new();
        for p in points {
            match p {
                Some(p) => cur.push(p),
                None => {
                    if cur.len() > 1 {
                        raw.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                }
            }
        }
        if cur.len() > 1 {
            raw.push(cur);
        }
    };
    match doc.mode {
        Mode::Function => {
            let n = w * 3;
            for i in doc.visible() {
                let mut pts = (0..=n).map(|k| {
                    let x = x0 + (x1 - x0) * k as f64 / n as f64;
                    vars[0] = x;
                    let y = progs[i].eval(&vars, doc.seed);
                    (y.is_finite() && (y - doc.view.cy).abs() < 1e6).then_some((x, y))
                });
                run(&mut pts);
            }
        }
        Mode::Polar => {
            let n = (1200.0 * turns + 400.0).min(40_000.0) as usize;
            let mut pts = (0..=n).map(|k| {
                let th = k as f64 / n as f64 * turns * std::f64::consts::TAU;
                vars[3] = th;
                let r = progs[0].eval(&vars, doc.seed);
                r.is_finite().then(|| (r * th.cos(), r * th.sin()))
            });
            run(&mut pts);
        }
        _ => {
            let n = (1200.0 * turns + 400.0).min(40_000.0) as usize;
            let mut pts = (0..=n).map(|k| {
                vars[4] = k as f64 / n as f64 * turns * std::f64::consts::TAU;
                let (x, y) = (progs[0].eval(&vars, doc.seed), progs[1].eval(&vars, doc.seed));
                (x.is_finite() && y.is_finite()).then_some((x, y))
            });
            run(&mut pts);
        }
    }
    // Clip every segment to the sheet; a stroke continues while its segments join up.
    let mut out: Vec<Stroke> = Vec::new();
    for s in raw {
        let mut cur: Stroke = Vec::new();
        for pair in s.windows(2) {
            match clip(pair[0], pair[1], (x0, y0, x1, y1)) {
                Some((a, b)) => {
                    if cur.last().is_none_or(|l| (l.0 - a.0).abs() > 1e-12 || (l.1 - a.1).abs() > 1e-12) {
                        if cur.len() > 1 {
                            out.push(std::mem::take(&mut cur));
                        }
                        cur.clear();
                        cur.push(a);
                    }
                    cur.push(b);
                }
                None => {
                    if cur.len() > 1 {
                        out.push(std::mem::take(&mut cur));
                    }
                    cur.clear();
                }
            }
        }
        if cur.len() > 1 {
            out.push(cur);
        }
    }
    Some(Ok(out))
}

/// Liang-Barsky: the part of segment a-b inside the rectangle (x0, y0, x1, y1), if any.
fn clip(a: (f64, f64), b: (f64, f64), (x0, y0, x1, y1): (f64, f64, f64, f64)) -> Option<((f64, f64), (f64, f64))> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, a.0 - x0), (dx, x1 - a.0), (-dy, a.1 - y0), (dy, y1 - a.1)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }
    Some(((a.0 + t0 * dx, a.1 + t0 * dy), (a.0 + t1 * dx, a.1 + t1 * dy)))
}

/// Douglas-Peucker: the points that keep the line within `tol` of the original.
fn simplify(pts: &[(f64, f64)], tol: f64) -> Vec<(f64, f64)> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy);
    let dist = |p: (f64, f64)| if len == 0.0 { (p.0 - a.0).hypot(p.1 - a.1) } else { ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / len };
    let (mut worst, mut at) = (0.0, 0);
    for (i, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = dist(*p);
        if d > worst {
            (worst, at) = (d, i);
        }
    }
    if worst <= tol {
        return vec![a, b];
    }
    let mut left = simplify(&pts[..=at], tol);
    let right = simplify(&pts[at..], tol);
    left.pop();
    left.extend(right);
    left
}

/// The G-code for strokes over the view of `doc` (see the module doc), with the title in a comment.
/// Strokes are ordered greedily so the pen travels little between them.
pub fn to_gcode(doc: &Doc, strokes: &[Stroke], w: usize, h: usize) -> String {
    let (w, h) = (w.max(2) as f64, h.max(2) as f64);
    let side = w.min(h);
    let mm_per_unit = SHEET_MM / (doc.view.span * w.max(h) / side);
    let (half_w, half_h) = (doc.view.span * w / side / 2.0, doc.view.span * h / side / 2.0);
    let to_mm = |p: (f64, f64)| ((p.0 - (doc.view.cx - half_w)) * mm_per_unit, (p.1 - (doc.view.cy - half_h)) * mm_per_unit);
    let mut todo: Vec<Vec<(f64, f64)>> = strokes.iter().map(|s| simplify(&s.iter().map(|p| to_mm(*p)).collect::<Vec<_>>(), TOLERANCE)).filter(|s| s.len() > 1).collect();
    let mut o = String::new();
    o += &format!("; {}\n; Harbour Graph: {} strokes, sheet {:.0} x {:.0} mm\n", doc.title.replace('\n', " "), todo.len(), SHEET_MM * w / w.max(h), SHEET_MM * h / w.max(h));
    o += "G21 ; millimetres\nG90 ; absolute\n";
    o += &format!("G0 Z{Z_UP} F{TRAVEL}\n");
    let mut at = (0.0, 0.0);
    while !todo.is_empty() {
        // The nearest end of any stroke (a stroke may be drawn backwards).
        let (mut best, mut rev, mut d) = (0, false, f64::MAX);
        for (i, s) in todo.iter().enumerate() {
            for (r, p) in [(false, s[0]), (true, s[s.len() - 1])] {
                let dd = (p.0 - at.0).hypot(p.1 - at.1);
                if dd < d {
                    (best, rev, d) = (i, r, dd);
                }
            }
        }
        let mut s = todo.swap_remove(best);
        if rev {
            s.reverse();
        }
        o += &format!("G0 X{:.3} Y{:.3} F{TRAVEL}\nG1 Z{Z_DOWN} F{FEED}\n", s[0].0, s[0].1);
        for p in &s[1..] {
            o += &format!("G1 X{:.3} Y{:.3} F{FEED}\n", p.0, p.1);
        }
        o += &format!("G0 Z{Z_UP} F{TRAVEL}\n");
        at = s[s.len() - 1];
    }
    o += "G0 X0 Y0 ; home\nM2 ; end\n";
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Doc {
        Doc::from_text(text).unwrap().0
    }

    #[test]
    fn a_line_is_one_stroke_clipped_to_the_view() {
        let d = doc("harbour-graph 1\nmode: function\ny = x\nview: 0 0 4\n");
        let s = strokes(&d, 0.0, 200, 100).unwrap().unwrap();
        assert_eq!(s.len(), 1);
        // The view is 8 wide and 4 tall (the shorter side is 4): y = x stays between -2 and 2.
        for p in &s[0] {
            assert!(p.0.abs() <= 2.0 + 1e-9 && p.1.abs() <= 2.0 + 1e-9, "{p:?}");
        }
        assert!((s[0][0].0 + 2.0).abs() < 1e-9 && (s[0][s[0].len() - 1].0 - 2.0).abs() < 1e-9);
    }

    #[test]
    fn hidden_formulas_make_no_strokes_and_other_modes_make_none() {
        let d = doc("harbour-graph 1\nmode: function\ny = x\ny = -x\noff: 0\nview: 0 0 4\n");
        assert_eq!(strokes(&d, 0.0, 100, 100).unwrap().unwrap().len(), 1);
        let t = doc("harbour-graph 1\nmode: terrain\nh = x\n");
        assert!(strokes(&t, 0.0, 100, 100).is_none());
    }

    #[test]
    fn a_curve_that_leaves_the_view_breaks_into_strokes() {
        let d = doc("harbour-graph 1\nmode: function\ny = tan(x)\nview: 0 0 4\n");
        let s = strokes(&d, 0.0, 200, 200).unwrap().unwrap();
        assert!(s.len() >= 2, "{} strokes", s.len());
    }

    #[test]
    fn the_gcode_lifts_the_pen_between_strokes_and_stays_on_the_sheet() {
        let d = doc("harbour-graph 1\ntitle: Test\nmode: function\ny = x\ny = -x\nview: 0 0 4\n");
        let st = strokes(&d, 0.0, 100, 100).unwrap().unwrap();
        let g = to_gcode(&d, &st, 100, 100);
        assert!(g.starts_with("; Test\n"), "{g}");
        assert_eq!(g.matches("G1 Z0").count(), 2, "the pen goes down once per stroke");
        assert!(g.contains("G21") && g.contains("M2"));
        for l in g.lines().filter(|l| l.starts_with("G1 X") || l.starts_with("G0 X")) {
            let v: Vec<f64> = l.split_whitespace().filter_map(|t| t.get(1..).and_then(|n| n.parse().ok())).take(2).collect();
            assert!(v.len() == 2 && v.iter().all(|c| (-0.001..=100.001).contains(c)), "{l}");
        }
    }

    #[test]
    fn simplify_drops_points_on_a_straight_line() {
        let line: Vec<_> = (0..50).map(|i| (i as f64, 2.0 * i as f64)).collect();
        assert_eq!(simplify(&line, 0.01).len(), 2);
        let bent = [(0.0, 0.0), (5.0, 0.0), (5.0, 5.0)];
        assert_eq!(simplify(&bent, 0.01).len(), 3);
    }
}
