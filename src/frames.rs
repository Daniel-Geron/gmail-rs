//! The frames of boxes in mails, drawn as a browser does: solid, dashed, dotted, double and the
//! four that look carved, each side with its own width and color, also around round corners.

use crate::render::{Dash, Edge, Radii};
use egui::emath::GuiRounding;
use egui::epaint::{Mesh, RectShape, Vertex, WHITE_UV};
use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, TextureId, Vec2, pos2, vec2};
use std::f32::consts::FRAC_PI_2;

/// How round the corners of a box are, across and down: top left, top right, bottom right, bottom
/// left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Round(pub [Vec2; 4]);

impl Round {
    pub const NONE: Round = Round([Vec2::ZERO; 4]);

    /// `r`: the whole box, which percentages are of. If two corners are too much for the side
    /// between them, all are less.
    pub fn of(radius: &Radii, r: Rect) -> Round {
        let size = r.size().max(Vec2::ZERO);
        let v = radius.map(|[x, y]| vec2(x.of(size.x), y.of(size.y)));
        let v = v.map(|v| if v.min_elem() > 0.0 { v } else { Vec2::ZERO });
        let k = [(size.x, v[0].x + v[1].x), (size.y, v[1].y + v[2].y), (size.x, v[2].x + v[3].x), (size.y, v[3].y + v[0].y)];
        let k = k.iter().map(|(long, sum)| long / sum.max(0.01)).fold(1.0, f32::min);
        Round(v.map(|v| v * k))
    }

    /// The same for what's inside a frame whose sides are so wide.
    pub fn inside(self, [t, r, b, l]: [f32; 4]) -> Round {
        let less = [vec2(l, t), vec2(r, t), vec2(r, b), vec2(l, b)];
        Round([0, 1, 2, 3].map(|i| {
            let v = self.0[i] - less[i];
            if v.min_elem() > 0.0 { v } else { Vec2::ZERO }
        }))
    }

    /// As egui knows them, which are parts of circles and at most half as big as the box.
    fn plain(&self, r: Rect) -> Option<CornerRadius> {
        let most = r.size().min_elem() / 2.0;
        let [nw, ne, se, sw] = self.0;
        self.0.iter().all(|v| (v.x - v.y).abs() < 0.5 && v.x <= most + 0.5).then(|| {
            let [nw, ne, se, sw] = [nw, ne, se, sw].map(|v| v.x.round() as u8);
            CornerRadius { nw, ne, sw, se }
        })
    }
}

/// A box in one color without round corners, in whole pixels but never less than one. (egui makes
/// lines of thin ones, whose ends fade: of a dot there's nothing left.)
pub(crate) fn sharp(p: &Painter, r: Rect, color: Color32) {
    let ppp = p.pixels_per_point();
    let one = |a: f32, b: f32| {
        let from = a.round_to_pixels(ppp);
        (from, if b - a < 3.0 { from + ((b - a) * ppp).round().max(1.0) / ppp } else { b.round_to_pixels(ppp) })
    };
    let ((x0, x1), (y0, y1)) = (one(r.left(), r.right()), one(r.top(), r.bottom()));
    let to = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    if r.is_positive() && color != Color32::TRANSPARENT && to.intersects(p.clip_rect()) {
        let mut m = Mesh::default();
        m.add_colored_rect(to, color);
        p.add(Shape::mesh(m));
    }
}

/// A box in one color, or a part of a picture in it.
pub(crate) fn filled(p: &Painter, r: Rect, round: Round, color: Color32, picture: Option<(TextureId, Rect)>) {
    if !r.is_positive() {
        return;
    }
    if round == Round::NONE && picture.is_none() {
        return sharp(p, r, color);
    }
    if let Some(c) = round.plain(r) {
        let s = RectShape::filled(r, c, color);
        p.add(if let Some((id, uv)) = picture { s.with_texture(id, uv) } else { s });
        return;
    }
    let c = Corners::new(r, &[Edge::default(); 4], round);
    let half = 0.5 / p.pixels_per_point();
    let mut mesh = picture.map_or_else(Mesh::default, |(id, _)| Mesh::with_texture(id));
    let mut put = |pos: Pos2, color: Color32| {
        let uv = picture.map_or(WHITE_UV, |(_, uv)| uv.min + (pos - r.min) / r.size() * uv.size());
        mesh.vertices.push(Vertex { pos, uv, color });
    };
    put(r.center(), color);
    // the outline, from the top left around with the clock: once just inside, once just outside
    for k in 0..4 {
        let (a, b) = if k % 2 == 0 { (0.0, FRAC_PI_2) } else { (FRAC_PI_2, 0.0) };
        let n = c.steps(k);
        for j in 0..=n {
            let (at, out) = c.point(k, 0.0, a + (b - a) * j as f32 / n as f32);
            let out = if c.radius[k] == Vec2::ZERO { -c.at[k].1 } else { out };
            put(at - out * half, color);
            put(at + out * half, Color32::TRANSPARENT);
        }
    }
    let n = (mesh.vertices.len() as u32 - 1) / 2;
    for i in 0..n {
        let (a, b) = (1 + 2 * i, 1 + 2 * ((i + 1) % n));
        mesh.indices.extend([0, a, b, a, a + 1, b, b, a + 1, b + 1]);
    }
    p.add(Shape::mesh(mesh));
}

/// The color of the sides in the shade and of those in the light (`inset` and its like).
pub(crate) fn shades(c: Color32) -> (Color32, Color32) {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let of = |k: f32| Color32::from_rgba_unmultiplied((r as f32 * k).round() as u8, (g as f32 * k).round() as u8, (b as f32 * k).round() as u8, a);
    let most = r.max(g).max(b) as f32 / 255.0;
    let dark = match [r, g, b] {
        [255, 255, 255] => Color32::from_rgba_unmultiplied(0xab, 0xab, 0xab, a),
        _ => of(if most > 0.33 { (most - 0.33) / most } else { 0.0 }),
    };
    // (too dark for a shade: the other sides get lighter instead)
    let light = match contrast(c, dark) {
        x if x >= 1.75 => c,
        _ if most == 0.0 => Color32::from_rgba_unmultiplied(0x54, 0x54, 0x54, a),
        _ => of((most + 0.33).min(1.0) / most),
    };
    (dark, light)
}

/// How well one color can be told from the other: from 1 to 21, text needs 4.5.
pub(crate) fn contrast(a: Color32, b: Color32) -> f32 {
    let light = |c: Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied().map(|v| v as f32 / 255.0).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// What side `i` (top, right, bottom, left) is made of, from the outside to the inside: where each
/// stripe begins and ends, and its color.
fn stripes(e: &Edge, i: usize) -> Vec<(f32, f32, Color32)> {
    // (the light comes from the upper left)
    let near = i == 0 || i == 3;
    let (dark, light) = shades(e.color);
    match e.dash {
        Dash::Double if e.w >= 3.0 => {
            let one = (e.w / 3.0).round();
            vec![(0.0, one, e.color), (e.w - one, e.w, e.color)]
        }
        Dash::Groove | Dash::Ridge if e.w >= 2.0 => {
            let half = if near { (e.w / 2.0).ceil() } else { (e.w / 2.0).floor() };
            let (a, b) = if near == (e.dash == Dash::Groove) { (dark, light) } else { (light, dark) };
            vec![(0.0, half, a), (half, e.w, b)]
        }
        Dash::Inset => vec![(0.0, e.w, if near { dark } else { light })],
        Dash::Outset => vec![(0.0, e.w, if near { light } else { dark })],
        _ => vec![(0.0, e.w, e.color)],
    }
}

/// A box's frame, inside `r`.
pub(crate) fn borders(p: &Painter, r: Rect, s: &[Edge; 4], round: Round) {
    let there = |e: &Edge| e.w > 0.0 && e.color.a() > 0;
    if !s.iter().any(there) {
        return;
    }
    let broken = |e: &Edge| matches!(e.dash, Dash::Dashed | Dash::Dotted);
    if s.iter().all(|x| *x == s[0]) {
        match (s[0].dash, round.plain(r)) {
            (Dash::Solid | Dash::Double, Some(_)) => {
                // (a frame in a frame, if it's double)
                for (a, b, c) in stripes(&s[0], 0) {
                    let (r, round) = (r.shrink(a), round.inside([a; 4]));
                    p.rect_stroke(r, round.plain(r).unwrap_or_default(), Stroke::new(b - a, c), StrokeKind::Inside);
                }
                return;
            }
            (Dash::Dashed | Dash::Dotted, _) if round != Round::NONE => return round_dashes(p, r, &s[0], round),
            _ => {}
        }
    }
    if round != Round::NONE && !s.iter().any(broken) {
        for (i, e) in s.iter().enumerate().filter(|(_, e)| there(e)) {
            for (a, b, c) in stripes(e, i) {
                bend(p, r, s, round, i, (a / e.w, b / e.w), c);
            }
        }
        return;
    }
    // the four sides, with their corners cut where two of different colors meet
    let [t, rt, bt, l] = s.map(|e| e.w);
    let outer = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom()];
    let inner = [outer[0] + vec2(l, t), outer[1] + vec2(-rt, t), outer[2] + vec2(-rt, -bt), outer[3] + vec2(l, -bt)];
    for (i, e) in s.iter().enumerate().filter(|(_, e)| there(e)) {
        let k = (i + 1) % 4;
        if broken(e) {
            dashes(p, Rect::from_points(&[outer[i], outer[k], inner[i], inner[k]]), i % 2 == 0, e);
            continue;
        }
        // (one line through a table, say, has no corners)
        let slants = [s[(i + 3) % 4], s[k]].iter().any(|n| n.w > 0.0 && (n.color != e.color || n.dash != e.dash || !matches!(e.dash, Dash::Solid)) && n.w.max(e.w) > 1.0);
        for (a, b, c) in stripes(e, i) {
            let at = |k: usize, w: f32| outer[k] + (inner[k] - outer[k]) * (w / e.w);
            let q = [at(i, a), at(k, a), at(k, b), at(i, b)];
            if slants {
                p.add(Shape::convex_polygon(q.to_vec(), c, Stroke::NONE));
            } else {
                sharp(p, Rect::from_points(&q), c);
            }
        }
    }
}

/// The places where the outline of a frame bends. Sides and corners go around with the clock,
/// corner `k` is where side `k` begins.
struct Corners {
    /// the corner itself, and which way the box is from there
    at: [(Pos2, Vec2); 4],
    /// how wide the frame is there: across, down
    w: [Vec2; 4],
    radius: [Vec2; 4],
}

impl Corners {
    fn new(r: Rect, s: &[Edge; 4], round: Round) -> Corners {
        let [t, rt, b, l] = s.map(|e| e.w);
        Corners {
            at: [(r.left_top(), vec2(1.0, 1.0)), (r.right_top(), vec2(-1.0, 1.0)), (r.right_bottom(), vec2(-1.0, -1.0)), (r.left_bottom(), vec2(1.0, -1.0))],
            w: [vec2(l, t), vec2(rt, t), vec2(rt, b), vec2(l, b)],
            radius: round.0,
        }
    }

    /// How many straight pieces a corner is drawn with.
    fn steps(&self, k: usize) -> usize {
        ((self.radius[k].max_elem() / 1.5).ceil() as usize).clamp(1, 48)
    }

    /// A point of the line that's `f` of the way from the outside of the frame to its inside, and
    /// which way is out there. `t`: 0 at the upright side, a quarter turn at the flat one.
    fn point(&self, k: usize, f: f32, t: f32) -> (Pos2, Vec2) {
        let ((at, to), w) = (self.at[k], self.w[k]);
        let round = self.radius[k] - w * f;
        let round = if round.min_elem() > 0.0 { round } else { Vec2::ZERO };
        let (sin, cos) = t.sin_cos();
        let n = if round == Vec2::ZERO { vec2(cos, sin) } else { vec2(cos * round.y, sin * round.x).normalized() };
        (at + to * (w * f + round * vec2(1.0 - cos, 1.0 - sin)), -to * n)
    }

    /// Where one side ends and the next begins: on the line from the outer corner to the inner one.
    fn split(&self, k: usize) -> f32 {
        let w = self.w[k];
        let (mut a, mut b) = (0.0, FRAC_PI_2);
        for _ in 0..16 {
            let t: f32 = (a + b) / 2.0;
            if (1.0 - t.cos()) * w.y < (1.0 - t.sin()) * w.x { a = t } else { b = t }
        }
        (a + b) / 2.0
    }
}

/// A part of side `i`, around the round corners at its ends.
fn bend(p: &Painter, r: Rect, s: &[Edge; 4], round: Round, i: usize, (from, to): (f32, f32), color: Color32) {
    let c = Corners::new(r, s, round);
    // which angles of the corner where it begins, and of the one where it ends
    let side = if i % 2 == 0 { FRAC_PI_2 } else { 0.0 };
    let next = (i + 1) % 4;
    let (n, m) = (c.steps(i), c.steps(next));
    let (a, b) = (c.split(i), c.split(next));
    let first = (0..=n).map(|j| (i, a + (side - a) * j as f32 / n as f32));
    let last = (0..=m).map(|j| (next, side + (b - side) * j as f32 / m as f32));
    let half = 0.5 / p.pixels_per_point();
    let mut mesh = Mesh::default();
    for (k, t) in first.chain(last) {
        let ((o, no), (q, nq)) = (c.point(k, from, t), c.point(k, to, t));
        // (where it gets thinner than a pixel it fades)
        let wide = (q - o).length();
        let row = if wide >= 2.0 * half {
            [(o + no * half, Color32::TRANSPARENT), (o - no * half, color), (q + nq * half, color), (q - nq * half, Color32::TRANSPARENT)]
        } else {
            let (mid, col) = (o + (q - o) / 2.0, color.gamma_multiply(wide / (2.0 * half)));
            [(mid + no * 2.0 * half, Color32::TRANSPARENT), (mid, col), (mid, col), (mid - no * 2.0 * half, Color32::TRANSPARENT)]
        };
        let v = mesh.vertices.len() as u32;
        mesh.vertices.extend(row.map(|(pos, color)| Vertex { pos, uv: WHITE_UV, color }));
        if v > 0 {
            for x in 0..3 {
                mesh.indices.extend([v - 4 + x, v - 3 + x, v + x, v + x, v - 3 + x, v + 1 + x]);
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

/// How long dashes are and how far apart, to go evenly into a line this long. `round`: it ends
/// where it began.
pub(crate) fn rhythm(e: &Edge, long: f32, round: bool) -> (f32, f32, usize) {
    let (on, off) = match e.dash {
        Dash::Dotted => (e.w, e.w),
        _ if e.w >= 3.0 => (e.w * 2.0, e.w),
        _ => (e.w * 3.0, e.w * 2.0),
    };
    let n = (if round { long } else { long + off } / (on + off)).floor().max(1.0);
    let gap = |n: f32| if round { (long - n * on) / n } else if n > 1.0 { (long - n * on) / (n - 1.0) } else { f32::MAX };
    let n = if gap(n + 1.0) > 0.0 && (gap(n + 1.0) - off).abs() < (gap(n) - off).abs() { n + 1.0 } else { n };
    (on, if n > 1.0 || round { gap(n) } else { 0.0 }, (n as usize).min(4000))
}

/// A side that isn't one line. The gaps are such that it begins and ends with a dash.
fn dashes(p: &Painter, r: Rect, across: bool, e: &Edge) {
    let (on, off, n) = rhythm(e, if across { r.width() } else { r.height() }, false);
    let clip = p.clip_rect();
    for i in 0..n {
        let at = i as f32 * (on + off);
        let d = if across { Rect::from_min_size(pos2(r.left() + at, r.top()), vec2(on, e.w)) } else { Rect::from_min_size(pos2(r.left(), r.top() + at), vec2(e.w, on)) };
        if !d.intersects(clip) {
            continue;
        }
        if e.dash == Dash::Dotted && e.w >= 3.0 {
            p.circle_filled(d.center(), e.w / 2.0, e.color);
        } else {
            sharp(p, d, e.color);
        }
    }
}

/// The same all around a box with round corners.
fn round_dashes(p: &Painter, r: Rect, e: &Edge, round: Round) {
    let c = Corners::new(r, &[*e; 4], round);
    // the middle of the line, from the top left around with the clock
    let mut path = vec![];
    for k in 0..4 {
        let (a, b) = if k % 2 == 0 { (0.0, FRAC_PI_2) } else { (FRAC_PI_2, 0.0) };
        let n = c.steps(k);
        path.extend((0..=n).map(|j| c.point(k, 0.5, a + (b - a) * j as f32 / n as f32).0));
    }
    path.dedup_by(|a, b| a.distance(*b) < 0.01);
    path.push(path[0]);
    let mut far = vec![0.0];
    for w in path.windows(2) {
        far.push(far[far.len() - 1] + w[0].distance(w[1]));
    }
    let long = far[far.len() - 1];
    if long <= 0.0 {
        return;
    }
    let at = |d: f32| {
        let i = far.partition_point(|f| *f <= d).clamp(1, path.len() - 1);
        path[i - 1] + (path[i] - path[i - 1]) * ((d - far[i - 1]) / (far[i] - far[i - 1]).max(0.001)).clamp(0.0, 1.0)
    };
    let (on, off, n) = rhythm(e, long, true);
    let clip = p.clip_rect().expand(e.w);
    for i in 0..n {
        let (a, b) = (i as f32 * (on + off), i as f32 * (on + off) + on);
        if !clip.contains(at(a)) && !clip.contains(at(b)) {
            continue;
        }
        if e.dash == Dash::Dotted && e.w >= 3.0 {
            p.circle_filled(at((a + b) / 2.0), e.w / 2.0, e.color);
            continue;
        }
        let mut line = vec![at(a)];
        line.extend(far.iter().zip(&path).filter(|(f, _)| **f > a + 0.01 && **f < b - 0.01).map(|(_, p)| *p));
        line.push(at(b));
        p.line(line, Stroke::new(e.w, e.color));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The colors Chromium gives them.
    #[test]
    fn carved() {
        let hex = |c: u32| Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8);
        for (c, dark, light) in [(0x999999, 0x454545, 0x999999), (0, 0, 0x545454), (0xffffff, 0xababab, 0xffffff), (0xcc0000, 0x780000, 0xcc0000), (0x336699, 0x172e45, 0x336699), (0xdddddd, 0x898989, 0xdddddd), (0x222222, 0, 0x767676), (0x808080, 0x2c2c2c, 0x808080), (0xeeeeee, 0x9a9a9a, 0xeeeeee)] {
            assert_eq!(shades(hex(c)), (hex(dark), hex(light)), "{c:06x}");
        }
        let e = |dash, w| Edge { w, color: hex(0x999999), dash };
        let widths = |d, w, i| stripes(&e(d, w), i).iter().map(|s| (s.0, s.1, s.2 == hex(0x454545))).collect::<Vec<_>>();
        assert_eq!(widths(Dash::Double, 2.0, 0), [(0.0, 2.0, false)]);
        assert_eq!(widths(Dash::Double, 4.0, 0), [(0.0, 1.0, false), (3.0, 4.0, false)]);
        assert_eq!(widths(Dash::Double, 8.0, 1), [(0.0, 3.0, false), (5.0, 8.0, false)]);
        assert_eq!((widths(Dash::Groove, 3.0, 3), widths(Dash::Groove, 3.0, 1)), (vec![(0.0, 2.0, true), (2.0, 3.0, false)], vec![(0.0, 1.0, false), (1.0, 3.0, true)]));
        assert_eq!((widths(Dash::Ridge, 1.0, 0), widths(Dash::Inset, 1.0, 0), widths(Dash::Outset, 1.0, 0)), (vec![(0.0, 1.0, false)], vec![(0.0, 1.0, true)], vec![(0.0, 1.0, false)]));
    }

    /// Where two sides of a round corner meet: in the middle if they're as wide, and a side without
    /// a neighbor has all of it.
    #[test]
    fn around_corners() {
        let e = |w| Edge { w, color: Color32::RED, dash: Dash::Solid };
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 50.0));
        let eight = Round([vec2(8.0, 8.0); 4]);
        let c = Corners::new(r, &[e(4.0), e(0.0), e(2.0), e(4.0)], eight);
        assert!((c.split(0) - FRAC_PI_2 / 2.0).abs() < 0.01 && c.split(1) < 0.01 && c.split(2) < 0.01 && c.split(3) > 0.9, "{:?}", [0, 1, 2, 3].map(|k| c.split(k)));
        let near = |a: Pos2, x: f32, y: f32| (a - pos2(x, y)).length() < 0.02;
        // outside, and inside
        assert!(near(c.point(0, 0.0, 0.0).0, 10.0, 28.0) && near(c.point(0, 0.0, FRAC_PI_2).0, 18.0, 20.0));
        assert!(near(c.point(0, 1.0, 0.0).0, 14.0, 28.0) && near(c.point(1, 1.0, FRAC_PI_2).0, 102.0, 24.0) && near(c.point(1, 1.0, 0.0).0, 110.0, 28.0));
        // (wider than the corner is round: it's square inside)
        let c = Corners::new(r, &[e(1.0), e(1.0), e(1.0), e(9.0)], eight);
        assert!(near(c.point(0, 1.0, 0.0).0, 19.0, 21.0) && near(c.point(0, 1.0, 1.0).0, 19.0, 21.0));
        assert_eq!(rhythm(&Edge { w: 2.0, dash: Dash::Dashed, ..e(2.0) }, 100.0, true).2, 10);
    }

    /// Percentages are of the box, corners that are too big get smaller together, and inside of a
    /// frame they're less round.
    #[test]
    fn how_round() {
        use crate::css::Len::{Pct, Px};
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(100.0, 40.0));
        let same = |x, y| Round([vec2(x, y); 4]);
        assert_eq!(Round::of(&[[Pct(50.0); 2]; 4], r), same(50.0, 20.0));
        assert_eq!(Round::of(&[[Px(999.0); 2]; 4], r), same(20.0, 20.0));
        assert_eq!(Round::of(&[[Px(8.0), Px(4.0)]; 4], r), same(8.0, 4.0));
        let top = Round::of(&[[Px(30.0); 2], [Px(30.0); 2], [Px(0.0); 2], [Px(0.0); 2]], r);
        assert_eq!(top.0, [vec2(30.0, 30.0), vec2(30.0, 30.0), Vec2::ZERO, Vec2::ZERO]);
        // (egui wouldn't draw those as round as that)
        assert_eq!((top.plain(r), same(20.0, 20.0).plain(r), same(20.0, 10.0).plain(r)), (None, Some(CornerRadius::same(20)), None));
        assert_eq!(same(8.0, 8.0).inside([2.0, 3.0, 8.0, 1.0]).0, [vec2(7.0, 6.0), vec2(5.0, 6.0), Vec2::ZERO, Vec2::ZERO]);
    }
}
