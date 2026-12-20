//! A tiny CPU rasterizer for egui meshes.
//!
//! egui already anti-aliases by "feathering" (thin translucent triangles along edges), so a
//! plain point-sampled triangle filler with premultiplied-alpha blending gives the same result
//! as the GPU renderer. Rendering on the CPU means no OpenGL/DirectX driver is ever loaded,
//! which is where most of the memory of a typical GPU-backed UI goes.

use egui::epaint::{ClippedPrimitive, ImageDelta, Mesh, Primitive, Vertex};
use egui::{ImageData, TextureId};
use std::collections::HashMap;

pub struct Texture {
    w: usize,
    h: usize,
    /// premultiplied sRGBA
    px: Vec<[u8; 4]>,
}

#[derive(Default)]
pub struct Textures {
    map: HashMap<TextureId, Texture>,
}

impl Textures {
    pub fn set(&mut self, id: TextureId, delta: &ImageDelta) {
        let ImageData::Color(img) = &delta.image;
        let [w, h] = img.resolution();
        let src = img.pixels().iter().map(|c| c.to_array());
        match delta.pos {
            None => {
                self.map.insert(id, Texture { w, h, px: src.collect() });
            }
            Some([x0, y0]) => {
                let Some(t) = self.map.get_mut(&id) else { return };
                let src: Vec<[u8; 4]> = src.collect();
                for y in 0..h {
                    let dy = y0 + y;
                    if dy >= t.h {
                        break;
                    }
                    let n = w.min(t.w.saturating_sub(x0));
                    let d = dy * t.w + x0;
                    t.px[d..d + n].copy_from_slice(&src[y * w..y * w + n]);
                }
            }
        }
    }

    pub fn free(&mut self, id: TextureId) {
        self.map.remove(&id);
    }
}

/// Where to draw: `buf` holds rows `y0 .. y0 + h` of a `w`-pixel-wide frame, so a frame can
/// be split into horizontal strips that are drawn on several threads at once.
pub struct Target<'a> {
    pub buf: &'a mut [u32],
    pub w: usize,
    pub h: usize,
    pub y0: usize,
}

#[inline(always)]
fn mul(a: u8, b: u8) -> u8 {
    ((a as u32 * b as u32 + 127) / 255) as u8
}

#[inline(always)]
fn blend(dst: u32, s: [u8; 4]) -> u32 {
    let a = s[3] as u32;
    if a == 255 {
        return (s[0] as u32) << 16 | (s[1] as u32) << 8 | s[2] as u32;
    }
    if a == 0 && s[0] == 0 && s[1] == 0 && s[2] == 0 {
        return dst;
    }
    let inv = 255 - a;
    let dr = (dst >> 16) & 0xff;
    let dg = (dst >> 8) & 0xff;
    let db = dst & 0xff;
    let r = (s[0] as u32 + (dr * inv + 127) / 255).min(255);
    let g = (s[1] as u32 + (dg * inv + 127) / 255).min(255);
    let b = (s[2] as u32 + (db * inv + 127) / 255).min(255);
    r << 16 | g << 8 | b
}

impl Texture {
    #[inline(always)]
    fn sample(&self, u: f32, v: f32) -> [u8; 4] {
        let x = ((u * self.w as f32) as isize).clamp(0, self.w as isize - 1) as usize;
        let y = ((v * self.h as f32) as isize).clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }
}

#[inline(always)]
fn modulate(t: [u8; 4], c: [u8; 4]) -> [u8; 4] {
    [mul(t[0], c[0]), mul(t[1], c[1]), mul(t[2], c[2]), mul(t[3], c[3])]
}

/// Clears and draws a whole frame, split into strips drawn on all CPU cores at once (each
/// strip gets every primitive in order, clipped to its rows, so the result is the same as
/// drawing it on one thread, just several times faster on big or high-DPI windows).
pub fn paint_frame(buf: &mut [u32], w: usize, h: usize, clear_rgb: u32, textures: &Textures, prims: &[ClippedPrimitive], ppp: f32) {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let n = *THREADS.get_or_init(|| std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 12));
    // small frames aren't worth the threads
    let n = if w * h < 200_000 { 1 } else { n };
    let band = h.div_ceil(n).max(1);
    if n == 1 {
        let mut t = Target { buf, w, h, y0: 0 };
        clear(&mut t, clear_rgb);
        paint(&mut t, textures, prims, ppp);
        return;
    }
    std::thread::scope(|s| {
        for (i, chunk) in buf[..w * h].chunks_mut(band * w).enumerate() {
            s.spawn(move || {
                let rows = chunk.len() / w;
                let mut t = Target { buf: chunk, w, h: rows, y0: i * band };
                clear(&mut t, clear_rgb);
                paint(&mut t, textures, prims, ppp);
            });
        }
    });
}

pub fn clear(target: &mut Target, rgb: u32) {
    target.buf.fill(rgb);
}

pub fn paint(target: &mut Target, textures: &Textures, prims: &[ClippedPrimitive], ppp: f32) {
    for p in prims {
        let Primitive::Mesh(mesh) = &p.primitive else { continue };
        let Some(tex) = textures.map.get(&mesh.texture_id) else { continue };
        let clip = [
            ((p.clip_rect.min.x * ppp).round().max(0.0) as usize).min(target.w),
            ((p.clip_rect.min.y * ppp).round().max(0.0) as usize).clamp(target.y0, target.y0 + target.h),
            ((p.clip_rect.max.x * ppp).round().max(0.0) as usize).min(target.w),
            ((p.clip_rect.max.y * ppp).round().max(0.0) as usize).clamp(target.y0, target.y0 + target.h),
        ];
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            continue;
        }
        draw_mesh(target, tex, mesh, ppp, clip);
    }
}

#[derive(Clone, Copy)]
struct V {
    x: f32,
    y: f32,
    u: f32,
    v: f32,
    c: [f32; 4],
}

fn conv(v: &Vertex, ppp: f32) -> V {
    let c = v.color.to_array();
    V {
        x: v.pos.x * ppp,
        y: v.pos.y * ppp,
        u: v.uv.x,
        v: v.uv.y,
        c: [c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32],
    }
}

/// Tie-breaking rule for pixels exactly on an edge: anti-symmetric, so a pixel on the edge
/// shared by two triangles is drawn by exactly one of them (no double-blended seams).
#[inline(always)]
fn owns_edge(a: &V, b: &V) -> bool {
    a.y > b.y || (a.y == b.y && a.x < b.x)
}

/// Text: an upright rectangle showing its part of the texture at exactly one texel per pixel.
/// Copied straight across, texel by texel. Filling it as two triangles instead could pick the
/// texel next door where a letter lands between two pixels, which lost or doubled thin strokes
/// ("Fami y"). Returns false if `q` is something else.
fn draw_glyph(t: &mut Target, tex: &Texture, mesh: &Mesh, q: &[u32], ppp: f32, clip: [usize; 4]) -> bool {
    let i = q[0];
    if q != [i, i + 1, i + 2, i + 2, i + 1, i + 3] {
        return false;
    }
    let Some([a, b, c, d]) = mesh.vertices.get(i as usize..i as usize + 4) else { return false };
    if a.color != b.color || a.color != c.color || a.color != d.color {
        return false;
    }
    if a.pos.y != b.pos.y || c.pos.y != d.pos.y || a.pos.x != c.pos.x || b.pos.x != d.pos.x || a.uv.y != b.uv.y || c.uv.y != d.uv.y || a.uv.x != c.uv.x || b.uv.x != d.uv.x {
        return false;
    }
    let (w, h) = ((d.pos.x - a.pos.x) * ppp, (d.pos.y - a.pos.y) * ppp);
    let (tw, th) = ((d.uv.x - a.uv.x) * tex.w as f32, (d.uv.y - a.uv.y) * tex.h as f32);
    if tw < 0.5 || th < 0.5 || (w - tw).abs() > 0.05 || (h - th).abs() > 0.05 {
        return false;
    }
    // halves always go the same way, whatever the rounding error
    let snap = |v: f32| (v + 0.502).floor() as i64;
    let (x0, y0) = (snap(a.pos.x * ppp), snap(a.pos.y * ppp));
    let (u0, v0) = (snap(a.uv.x * tex.w as f32), snap(a.uv.y * tex.h as f32));
    let (w, h) = (tw.round() as i64, th.round() as i64);
    let color = a.color.to_array();
    let (cx0, cx1) = (x0.max(clip[0] as i64), (x0 + w).min(clip[2] as i64));
    for y in y0.max(clip[1] as i64)..(y0 + h).min(clip[3] as i64) {
        let v = v0 + y - y0;
        if v < 0 || v >= tex.h as i64 {
            continue;
        }
        let row = (y as usize - t.y0) * t.w;
        for x in cx0..cx1 {
            let u = u0 + x - x0;
            if u < 0 || u >= tex.w as i64 {
                continue;
            }
            let s = tex.px[v as usize * tex.w + u as usize];
            if s != [0; 4] {
                let p = &mut t.buf[row + x as usize];
                *p = blend(*p, modulate(s, color));
            }
        }
    }
    true
}

fn draw_mesh(t: &mut Target, tex: &Texture, mesh: &Mesh, ppp: f32, clip: [usize; 4]) {
    let mut skip = 0;
    for (k, tri) in mesh.indices.chunks_exact(3).enumerate() {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        if let Some(q) = mesh.indices.get(k * 3..k * 3 + 6) {
            if draw_glyph(t, tex, mesh, q, ppp, clip) {
                skip = 1;
                continue;
            }
        }
        let (Some(a), Some(b), Some(c)) = (
            mesh.vertices.get(tri[0] as usize),
            mesh.vertices.get(tri[1] as usize),
            mesh.vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let solid = a.color == b.color && b.color == c.color && a.uv == b.uv && b.uv == c.uv;
        let (a, mut b, mut c) = (conv(a, ppp), conv(b, ppp), conv(c, ppp));
        let mut area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        if area.abs() < 1e-8 {
            continue;
        }
        if area < 0.0 {
            std::mem::swap(&mut b, &mut c);
            area = -area;
        }
        let minx = a.x.min(b.x).min(c.x).floor().max(clip[0] as f32) as usize;
        let maxx = (a.x.max(b.x).max(c.x).ceil() as usize).min(clip[2]);
        let miny = a.y.min(b.y).min(c.y).floor().max(clip[1] as f32) as usize;
        let maxy = (a.y.max(b.y).max(c.y).ceil() as usize).min(clip[3]);
        if minx >= maxx || miny >= maxy {
            continue;
        }

        // Edge functions e(p) = A*x + B*y + C, positive inside.
        // e0 is opposite a (edge b->c), e1 opposite b (c->a), e2 opposite c (a->b).
        let edge = |p: &V, q: &V| {
            let ea = p.y - q.y;
            let eb = q.x - p.x;
            let ec = p.x * q.y - p.y * q.x;
            (ea, eb, ec)
        };
        let e = [edge(&b, &c), edge(&c, &a), edge(&a, &b)];
        let own = [owns_edge(&b, &c), owns_edge(&c, &a), owns_edge(&a, &b)];
        let inv_area = 1.0 / area;

        let solid_px = if solid {
            let s = tex.sample(a.u, a.v);
            let col = [a.c[0] as u8, a.c[1] as u8, a.c[2] as u8, a.c[3] as u8];
            Some(modulate(s, col))
        } else {
            None
        };
        if let Some(px) = solid_px {
            if px[3] == 0 && px[0] == 0 && px[1] == 0 && px[2] == 0 {
                continue;
            }
        }

        for y in miny..maxy {
            let py = y as f32 + 0.5;
            // Find the span [lo, hi) of x where all edge functions are >= 0.
            let mut lo = minx as f32;
            let mut hi = maxx as f32;
            let mut empty = false;
            for (ea, eb, ec) in e {
                let k = eb * py + ec; // e = ea*x + k
                if ea > 0.0 {
                    lo = lo.max(-k / ea - 0.5 - 1.0);
                } else if ea < 0.0 {
                    hi = hi.min(-k / ea - 0.5 + 2.0);
                } else if k < 0.0 {
                    empty = true;
                }
            }
            if empty || lo >= hi {
                continue;
            }
            let x0 = (lo.floor().max(minx as f32)) as usize;
            let x1 = (hi.ceil() as usize).min(maxx);
            let row = (y - t.y0) * t.w;
            let weights = |x: usize| {
                let px = x as f32 + 0.5;
                (
                    e[0].0 * px + e[0].1 * py + e[0].2,
                    e[1].0 * px + e[1].1 * py + e[1].2,
                    e[2].0 * px + e[2].1 * py + e[2].2,
                )
            };
            let inside = |x: usize| {
                let (w0, w1, w2) = weights(x);
                !(w0 < 0.0 || w1 < 0.0 || w2 < 0.0)
                    && !((w0 == 0.0 && !own[0]) || (w1 == 0.0 && !own[1]) || (w2 == 0.0 && !own[2]))
            };
            // Triangles are convex: find the exact span ends, then fill without per-pixel tests.
            let Some(first) = (x0..x1).find(|&x| inside(x)) else { continue };
            let last = (first..x1).rev().find(|&x| inside(x)).unwrap_or(first);
            if let Some(s) = solid_px {
                let span = &mut t.buf[row + first..=row + last];
                if s[3] == 255 {
                    span.fill((s[0] as u32) << 16 | (s[1] as u32) << 8 | s[2] as u32);
                } else {
                    for d in span {
                        *d = blend(*d, s);
                    }
                }
                continue;
            }
            for x in first..=last {
                let (w0, w1, w2) = weights(x);
                let src = match solid_px {
                    Some(s) => s,
                    None => {
                        let (l0, l1, l2) = (w0 * inv_area, w1 * inv_area, w2 * inv_area);
                        let u = a.u * l0 + b.u * l1 + c.u * l2;
                        let v = a.v * l0 + b.v * l1 + c.v * l2;
                        let col = [
                            (a.c[0] * l0 + b.c[0] * l1 + c.c[0] * l2 + 0.5) as u8,
                            (a.c[1] * l0 + b.c[1] * l1 + c.c[1] * l2 + 0.5) as u8,
                            (a.c[2] * l0 + b.c[2] * l1 + c.c[2] * l2 + 0.5) as u8,
                            (a.c[3] * l0 + b.c[3] * l1 + c.c[3] * l2 + 0.5) as u8,
                        ];
                        modulate(tex.sample(u, v), col)
                    }
                };
                let d = &mut t.buf[row + x];
                *d = blend(*d, src);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{ClippedShape, Shape, TessellationOptions, Tessellator};
    use egui::{Color32, Pos2, Rect, pos2};

    fn render(center: Pos2) -> Vec<u32> {
        let mut tex = Textures::default();
        // 1x1 white texture standing in for the font atlas
        let img = egui::ColorImage::new([1, 1], vec![Color32::WHITE]);
        tex.set(TextureId::Managed(0), &ImageDelta::full(img, Default::default()));
        let shape = Shape::circle_filled(center, 4.0, Color32::from_rgb(0, 150, 230));
        let clip = Rect::from_min_size(Pos2::ZERO, egui::vec2(20.0, 20.0));
        let mut t = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], vec![]);
        let prims = t.tessellate_shapes(vec![ClippedShape { clip_rect: clip, shape, transform_after_tessellation: Default::default() }]);
        let mut buf = vec![0u32; 400];
        let mut target = Target { buf: &mut buf, w: 20, h: 20, y0: 0 };
        paint(&mut target, &tex, &prims, 1.0);
        buf
    }

    #[test]
    fn small_circles_are_round() {
        for k in 0..10 {
            let c = pos2(10.0 + k as f32 * 0.1, 10.0 + k as f32 * 0.13);
            let buf = render(c);
            let corner = buf[(c.y as usize - 4) * 20 + (c.x as usize - 4)];
            let s: String = (0..20).map(|y| (0..20).map(|x| if buf[y*20+x] & 0xff > 200 { '#' } else if buf[y*20+x] != 0 { '+' } else { '.' }).collect::<String>() + "\n").collect();
            assert!(corner & 0xff < 120, "corner filled at {c:?}\n{s}");
        }
    }
}
