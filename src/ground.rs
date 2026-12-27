//! What's behind everything in the window: one color, or colors that go into each other (the
//! gradient themes). Those are worked out anew for every frame instead of being kept as a picture,
//! which would take 14 MB for a big window.

use egui::epaint::{Mesh, RectShape, RoundedRect, Vertex, tessellator};
use egui::{Color32, Context, CornerRadius, Id, Pos2, Rect, Shape, TextureId, emath::GuiRounding, pos2, vec2};

/// The "texture" of a hole: what's behind everything shows where a shape is filled with it,
/// whatever has been painted there before.
pub const HOLE: TextureId = TextureId::User(u64::MAX);

/// What the gradient has to say of itself: a grid of this many squares each way. In between the
/// colors go straight from one to the next.
const GRID: usize = 32;

/// So many points below the title bar nothing of its color is left (that one is Windows', and has
/// only one).
const MELT: f32 = 84.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ground {
    Flat(Color32),
    /// The colors in the corners (top left, top right, bottom left, bottom right), and the title
    /// bar's, which they come out of.
    Sweep { corners: [Color32; 4], top: Color32 },
}

impl Default for Ground {
    fn default() -> Self {
        Ground::Flat(Color32::BLACK)
    }
}

fn key() -> Id {
    Id::unique("ground")
}

impl Ground {
    /// From now on this is behind what's in the window.
    pub fn lay(self, ctx: &Context) {
        ctx.data_mut(|d| d.insert_temp(key(), self));
    }

    pub fn of(ctx: &Context) -> Ground {
        ctx.data(|d| d.get_temp(key())).unwrap_or_default()
    }

    /// The color at a place, from 0 to 1 across and down (without the title bar's in it).
    pub fn at(&self, u: f32, v: f32) -> Color32 {
        self.colors()(u, v)
    }

    /// The same for many places.
    pub fn colors(&self) -> impl Fn(f32, f32) -> Color32 + use<> {
        let corners = match *self {
            Ground::Flat(c) => [c; 4],
            Ground::Sweep { corners, .. } => corners,
        }
        .map(lab);
        move |u, v| {
            let [r, g, b] = between(&corners, u, v).map(|x| (x * 255.0).round() as u8);
            Color32::from_rgb(r, g, b)
        }
    }
}

fn lab(c: Color32) -> [f32; 3] {
    crate::icon::lab((c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32)
}

/// Red, green and blue (0 to 1) between the corners, mixed the way the eye does it: in plain RGB
/// it's gray halfway from one color to another.
fn between(c: &[[f32; 3]; 4], u: f32, v: f32) -> [f32; 3] {
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| std::array::from_fn::<f32, 3, _>(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0));
    crate::icon::unlab(mix(mix(c[0], c[1], u), mix(c[2], c[3], u), v)).map(|x| x.clamp(0.0, 1.0))
}

/// The colors on the way from one to another (0 to 1).
pub fn way(a: Color32, b: Color32) -> impl Fn(f32) -> Color32 {
    let at = Ground::Sweep { corners: [a, b, a, b], top: a }.colors();
    move |t| at(t, 0.0)
}

/// The hole of [`HOLE`].
pub fn hole(r: Rect, round: impl Into<CornerRadius>) -> Shape {
    RectShape::filled(r, round, Color32::WHITE).with_texture(HOLE, Rect::from_min_max(Pos2::ZERO, Pos2::ZERO)).into()
}

/// Makes the corners of a box round after it has been filled with things that don't know of them (as
/// a browser does it): what's behind everything shows there again.
pub fn corners(r: Rect, round: f32, ppp: f32) -> Shape {
    const PARTS: u32 = 16;
    let soft = 0.5 / ppp;
    // (as egui's own boxes have it, see `painted`)
    let (r, round) = (r.round_to_pixels(ppp), round + 0.4);
    let mut mesh = Mesh::with_texture(HOLE);
    let mut put = |pos: Pos2, there: u8| {
        mesh.vertices.push(Vertex { pos, uv: Pos2::ZERO, color: Color32::from_white_alpha(there) });
        mesh.vertices.len() as u32 - 1
    };
    let mut triangles = vec![];
    for (corner, side) in [(r.left_top(), vec2(1.0, 1.0)), (r.right_top(), vec2(-1.0, 1.0)), (r.left_bottom(), vec2(1.0, -1.0)), (r.right_bottom(), vec2(-1.0, -1.0))] {
        let middle = corner + side * round;
        let tip = put(corner, 255);
        let mut last = None;
        for i in 0..=PARTS {
            let (up, across) = (i as f32 / PARTS as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
            let out = vec2(-side.x * across, -side.y * up);
            let now = (put(middle + out * (round + soft), 255), put(middle + out * (round - soft), 0));
            if let Some((a, b)) = last.replace(now) {
                triangles.extend([tip, a, now.0, a, b, now.0, b, now.0, now.1]);
            }
        }
    }
    mesh.indices = triangles;
    Shape::mesh(mesh)
}

/// A box that goes from one color to another, from left to right (one color: a plain box).
pub fn bar(p: &egui::Painter, r: Rect, round: impl Into<CornerRadius>, colors: [Color32; 2]) {
    let round = round.into();
    if colors[0] == colors[1] {
        p.rect_filled(r, round, colors[0]);
    } else {
        let way = way(colors[0], colors[1]);
        p.add(painted(r, round, p.pixels_per_point(), |q| way((q.x - r.left()) / r.width())));
    }
}

/// A box whose color depends on the place.
pub fn painted(r: Rect, round: impl Into<CornerRadius>, ppp: f32, color: impl Fn(Pos2) -> Color32) -> Shape {
    /// The longest side of a triangle: along it the color goes straight from one to the other.
    const LONGEST: f32 = 14.0;
    // (the soft edge and the little more for the corners are what egui's own boxes have)
    let more = |c: u8| if c == 0 { 0.0 } else { c as f32 + 0.4 };
    let c: CornerRadius = round.into();
    let round = egui::epaint::CornerRadiusF32 { nw: more(c.nw), ne: more(c.ne), sw: more(c.sw), se: more(c.se) };
    let mut points = vec![];
    tessellator::path::rounded_rectangle(&mut points, RoundedRect::new(r.round_to_pixels(ppp), round));
    let mut path = tessellator::Path::default();
    path.add_line_loop(&points);
    let mut mesh = Mesh::default();
    path.fill(1.0 / ppp, Color32::WHITE, &mut mesh);
    let mut todo: Vec<[u32; 3]> = mesh.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
    mesh.indices.clear();
    while let Some(t) = todo.pop() {
        let long = |k: usize| (mesh.vertices[t[k] as usize].pos - mesh.vertices[t[(k + 1) % 3] as usize].pos).length_sq();
        let k = (0..3).max_by(|a, b| long(*a).total_cmp(&long(*b))).unwrap_or(0);
        if long(k) <= LONGEST * LONGEST {
            mesh.indices.extend(t);
            continue;
        }
        // cut in the middle of that side, and so is the triangle on its other side: nothing opens
        let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
        let (p, q) = (mesh.vertices[a as usize], mesh.vertices[b as usize]);
        let m = mesh.vertices.len() as u32;
        let there = ((p.color.a() as u16 + q.color.a() as u16) / 2) as u8;
        mesh.vertices.push(Vertex { pos: pos2((p.pos.x + q.pos.x) / 2.0, (p.pos.y + q.pos.y) / 2.0), uv: p.uv, color: Color32::from_white_alpha(there) });
        todo.extend([[a, m, c], [m, b, c]]);
    }
    for v in &mut mesh.vertices {
        v.color = color(v.pos).gamma_multiply_u8(v.color.a());
    }
    Shape::mesh(mesh)
}

/// The background in the size of a window.
pub struct Laid {
    flat: Option<u32>,
    size: [f32; 2],
    /// red, green and blue (0 to 255) at the corners of the grid's squares, line by line
    grid: Vec<[f32; 3]>,
    top: [f32; 3],
    melt: f32,
}

/// What's added before the rest of a color is cut off, by place: without it one could see where
/// the color goes on by one (dark ones do so only every 20 pixels or so).
const DITHER: [[i32; 8]; 8] = {
    let mut m = [[0; 8]; 8];
    let mut i = 0;
    while i < 64 {
        let (x, y) = (i % 8, i / 8);
        let (mut v, mut bit) = (0, 0);
        while bit < 3 {
            v = v << 2 | (((x ^ y) >> bit) & 1) << 1 | ((y >> bit) & 1);
            bit += 1;
        }
        m[y][x] = (v as i32 * 2 + 1) * 512;
        i += 1;
    }
    m
};

impl Laid {
    pub fn new(g: Ground, w: usize, h: usize, ppp: f32) -> Laid {
        let bytes = |c: Color32| [c.r() as f32, c.g() as f32, c.b() as f32];
        let mut l = Laid { flat: None, size: [w as f32, h as f32], grid: vec![], top: [0.0; 3], melt: MELT * ppp };
        match g {
            Ground::Flat(c) => l.flat = Some((c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32),
            Ground::Sweep { corners, top } => {
                let c = corners.map(lab);
                let n = GRID as f32;
                l.grid = (0..=GRID).flat_map(|y| (0..=GRID).map(move |x| between(&c, x as f32 / n, y as f32 / n).map(|v| v * 255.0))).collect();
                l.top = bytes(top);
            }
        }
        l
    }

    /// The pixels of line `y` from `x0` on.
    pub fn line(&self, y: usize, x0: usize, out: &mut [u32]) {
        if let Some(c) = self.flat {
            out.fill(c);
            return;
        }
        let middle = y as f32 + 0.5;
        let v = (middle / self.size[1]).clamp(0.0, 1.0) * GRID as f32;
        let row = (v as usize).min(GRID - 1);
        let gone = (middle / self.melt).min(1.0);
        let gone = gone * gone * (3.0 - 2.0 * gone);
        let at = |k: usize| -> [f32; 3] {
            let (a, b) = (&self.grid[row * (GRID + 1) + k], &self.grid[(row + 1) * (GRID + 1) + k]);
            std::array::from_fn(|c| {
                let here = a[c] + (b[c] - a[c]) * (v - row as f32);
                self.top[c] + (here - self.top[c]) * gone
            })
        };
        let wide = self.size[0] / GRID as f32;
        let end = x0 + out.len();
        let mut x = x0;
        while x < end {
            let k = (((x as f32 + 0.5) / wide) as usize).min(GRID - 1);
            let stop = if k == GRID - 1 { end } else { (((k + 1) as f32 * wide - 0.5).ceil() as usize).clamp(x + 1, end) };
            let (a, b) = (at(k), at(k + 1));
            let step: [f32; 3] = std::array::from_fn(|c| (b[c] - a[c]) / wide);
            let from = std::array::from_fn(|c| a[c] + step[c] * (x as f32 + 0.5 - k as f32 * wide));
            ramp(&mut out[x - x0..stop - x0], x, from, step, &DITHER[y % 8]);
            x = stop;
        }
    }
}

/// Pixels from `x` on: the first has the color `from`, each next one `step` more. (In whole numbers,
/// eight at a time: that takes hardly longer than filling them with one color.)
fn ramp(out: &mut [u32], x: usize, from: [f32; 3], step: [f32; 3], dither: &[i32; 8]) {
    let step = step.map(|s| (s * 65536.0) as i32);
    let mut now: [[i32; 8]; 3] = std::array::from_fn(|c| std::array::from_fn(|i| (from[c] * 65536.0) as i32 + step[c] * i as i32 + dither[(x + i) % 8]));
    let pixel = |now: &[[i32; 8]; 3], i: usize| (now[0][i] & 0xff0000 | now[1][i] >> 8 & 0xff00 | now[2][i] >> 16 & 0xff) as u32;
    let mut eights = out.chunks_exact_mut(8);
    for px in &mut eights {
        for i in 0..8 {
            px[i] = pixel(&now, i);
        }
        for c in 0..3 {
            for i in 0..8 {
                now[c][i] += step[c] * 8;
            }
        }
    }
    for (i, px) in eights.into_remainder().iter_mut().enumerate() {
        *px = pixel(&now, i);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SWEEP: Ground = Ground::Sweep { corners: [Color32::from_rgb(40, 20, 100), Color32::from_rgb(200, 60, 40), Color32::from_rgb(10, 90, 60), Color32::from_rgb(20, 40, 160)], top: Color32::from_rgb(90, 40, 80) };

    fn rgb(p: u32) -> [i32; 3] {
        [16, 8, 0].map(|s| (p >> s & 255) as i32)
    }

    #[test]
    fn every_pixel_has_its_color() {
        for (w, h) in [(1000, 700), (317, 211), (40, 900), (8, 8)] {
            let l = Laid::new(SWEEP, w, h, 1.0);
            for y in 0..h {
                let mut line = vec![0; w];
                l.line(y, 0, &mut line);
                // a part of the line is the same as in the whole one
                for (a, b) in [(3, w / 2), (w / 3, w)] {
                    let mut part = vec![0; b - a];
                    l.line(y, a, &mut part);
                    assert!(part.iter().zip(&line[a..b]).all(|(p, q)| rgb(*p).iter().zip(rgb(*q)).all(|(p, q)| (p - q).abs() <= 1)), "{w}x{h}, line {y} from {a}");
                }
                if y as f32 <= MELT {
                    continue;
                }
                for x in [0, w / 7, w / 2, w - 1] {
                    let want = SWEEP.at((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                    let got = rgb(line[x]);
                    // (between the grid's points a color that's nearly gone is a little off)
                    assert!([want.r(), want.g(), want.b()].iter().zip(got).all(|(a, b)| (*a as i32 - b).abs() <= if *a < 16 { 5 } else { 2 }), "{w}x{h}: {got:?} at {x},{y} instead of {want:?}");
                }
            }
            // the first line can't be told from the title bar
            let mut first = vec![0; w];
            l.line(0, 0, &mut first);
            assert!(first.iter().all(|p| rgb(*p).iter().zip([90, 40, 80]).all(|(a, b)| (a - b).abs() <= 1)), "{:?}", rgb(first[w - 1]));
        }
    }

    /// The colors go on by one here and there first, then everywhere: no stripes, and right on the whole.
    #[test]
    fn no_stripes() {
        let (w, h) = (2560, 400);
        let g = Ground::Sweep { corners: [Color32::from_rgb(20, 20, 40), Color32::from_rgb(30, 20, 44), Color32::from_rgb(20, 20, 40), Color32::from_rgb(30, 20, 44)], top: Color32::from_rgb(20, 20, 40) };
        let l = Laid::new(g, w, h, 1.0);
        let lines: Vec<Vec<u32>> = (200..208).map(|y| { let mut v = vec![0; w]; l.line(y, 0, &mut v); v }).collect();
        let red = |x: usize| lines.iter().flat_map(|l| &l[x..x + 8]).map(|p| rgb(*p)[0]).sum::<i32>() as f32 / 64.0;
        let all: Vec<f32> = (0..w / 8).map(|k| red(k * 8)).collect();
        assert!(all.windows(2).all(|p| p[1] - p[0] > -0.02 && p[1] - p[0] < 0.1), "{all:?}");
        assert!((all[0] - 20.0).abs() < 0.1 && (all[all.len() - 1] - 30.0).abs() < 0.1);
        // one color stays as it is
        let one = Color32::from_rgb(7, 130, 255);
        let l = Laid::new(Ground::Sweep { corners: [one; 4], top: one }, w, h, 1.0);
        let mut v = vec![0; w];
        l.line(300, 0, &mut v);
        assert!(v.iter().all(|p| rgb(*p).iter().zip([7, 130, 255]).all(|(a, b)| (a - b).abs() <= 1)));
    }

    #[test]
    fn a_painted_box_has_no_gaps() {
        use crate::raster::{Textures, paint_frame};
        use egui::epaint::{ClippedShape, ImageDelta, TessellationOptions, Tessellator};
        let mut tex = Textures::default();
        tex.set(TextureId::Managed(0), &ImageDelta::full(egui::ColorImage::new([1, 1], vec![Color32::WHITE]), Default::default()));
        for (k, ppp) in [(0, 1.0), (1, 1.25), (2, 1.5), (3, 2.0)] {
            let r = Rect::from_min_size(pos2(10.0 + k as f32 * 1.3, 12.0), egui::vec2(140.0, 56.0));
            let way = way(Color32::from_rgb(255, 120, 40), Color32::from_rgb(150, 40, 220));
            let shape = painted(r, 16, ppp, |p| way((p.x - r.left()) / r.width()));
            let mut t = Tessellator::new(ppp, TessellationOptions::default(), [1, 1], vec![]);
            let prims = t.tessellate_shapes(vec![ClippedShape { clip_rect: Rect::EVERYTHING, shape, transform_after_tessellation: Default::default() }]);
            let (w, h) = ((180.0 * ppp) as usize, (90.0 * ppp) as usize);
            let mut buf = vec![0; w * h];
            paint_frame(&mut buf, w, h, Ground::default(), &mut tex, &prims, ppp);
            for y in ((r.top() + 1.0) * ppp) as usize..((r.bottom() - 1.0) * ppp) as usize {
                let line: Vec<[i32; 3]> = (((r.left() + 6.0) * ppp) as usize..((r.right() - 6.0) * ppp) as usize).map(|x| rgb(buf[y * w + x])).collect();
                let from = if (r.top() + 6.0..r.bottom() - 6.0).contains(&(y as f32 / ppp)) { 0 } else { (12.0 * ppp) as usize };
                let line = &line[from..line.len() - from];
                assert!(line.windows(2).all(|p| p[0].iter().zip(p[1]).all(|(a, b)| (a - b).abs() <= 3)), "{ppp}, line {y}: {line:?}");
            }
        }
    }

    /// A box that gets its round corners afterwards looks like one that has had them from the start.
    #[test]
    fn round_corners_afterwards() {
        use crate::raster::{Textures, paint_frame};
        use egui::epaint::{ClippedShape, ImageDelta, TessellationOptions, Tessellator};
        let mut tex = Textures::default();
        tex.set(TextureId::Managed(0), &ImageDelta::full(egui::ColorImage::new([1, 1], vec![Color32::WHITE]), Default::default()));
        for (ground, ppp) in [(SWEEP, 1.0), (SWEEP, 1.5), (Ground::Flat(Color32::from_rgb(17, 17, 17)), 1.25)] {
            let r = Rect::from_min_size(pos2(24.0, 16.0), vec2(200.0, 120.0));
            let (w, h) = ((248.0 * ppp) as usize, (152.0 * ppp) as usize);
            let mut paint = |shapes: Vec<Shape>| {
                let mut t = Tessellator::new(ppp, TessellationOptions::default(), [1, 1], vec![]);
                let prims = t.tessellate_shapes(shapes.into_iter().map(|shape| ClippedShape { clip_rect: Rect::EVERYTHING, shape, transform_after_tessellation: Default::default() }).collect());
                let mut buf = vec![0; w * h];
                paint_frame(&mut buf, w, h, ground, &mut tex, &prims, ppp);
                buf
            };
            let first = paint(vec![Shape::rect_filled(r, 16.0, Color32::WHITE)]);
            let later = paint(vec![Shape::rect_filled(r, 0.0, Color32::WHITE), corners(r, 16.0, ppp)]);
            let far = first.iter().zip(&later).map(|(a, b)| rgb(*a).iter().zip(rgb(*b)).map(|(a, b)| (a - b).abs()).max().unwrap()).enumerate().max_by_key(|x| x.1).unwrap();
            assert!(far.1 <= 40, "{ppp}: {} off at {},{}", far.1, far.0 % w, far.0 / w);
            // (what's in the corner's tip is the background, to the last bit)
            let l = Laid::new(ground, w, h, ppp);
            let mut line = vec![0; w];
            let y = (17.0 * ppp) as usize;
            l.line(y, 0, &mut line);
            assert_eq!(later[y * w + (25.0 * ppp) as usize], line[(25.0 * ppp) as usize]);
        }
    }

    /// Where there's a hole one sees what's behind, not what was painted over it.
    #[test]
    fn holes() {
        use crate::raster::{Textures, paint_frame};
        use egui::epaint::{ClippedShape, ImageDelta, TessellationOptions, Tessellator};
        let mut tex = Textures::default();
        tex.set(TextureId::Managed(0), &ImageDelta::full(egui::ColorImage::new([1, 1], vec![Color32::WHITE]), Default::default()));
        let all = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 500.0));
        for ground in [SWEEP, Ground::Flat(Color32::from_rgb(1, 2, 3))] {
            let r = Rect::from_min_size(pos2(100.0, 120.0), egui::vec2(256.0, 300.0));
            let shapes = [Shape::rect_filled(all, 0.0, Color32::WHITE), hole(r, CornerRadius { nw: 0, sw: 0, ne: 16, se: 16 })];
            let mut t = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], vec![]);
            let prims = t.tessellate_shapes(shapes.map(|shape| ClippedShape { clip_rect: Rect::EVERYTHING, shape, transform_after_tessellation: Default::default() }).to_vec());
            let mut buf = vec![0; 900 * 500];
            paint_frame(&mut buf, 900, 500, ground, &mut tex, &prims, 1.0);
            let l = Laid::new(ground, 900, 500, 1.0);
            for y in [130, 250, 400] {
                let mut line = vec![0; 900];
                l.line(y, 0, &mut line);
                assert!((104..352).all(|x| buf[y * 900 + x] == line[x]), "line {y}");
                assert!(buf[y * 900 + 90] == 0xffffff && buf[y * 900 + 360] == 0xffffff);
            }
            // round corners at the right
            assert!(buf[121 * 900 + 354] == 0xffffff && buf[121 * 900 + 101] != 0xffffff);
        }
    }
}
