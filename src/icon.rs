//! The app icon, drawn in code (no image files or decoders needed), in the Windows 11
//! "Fluent" style: a soft-shaded envelope with a letter coming out of it, lit from the top,
//! with a faint shadow under it.

fn seg_dist(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt()
}

/// Signed distance to a rounded rectangle (negative inside).
fn rrect(x: f32, y: f32, l: f32, t: f32, r: f32, b: f32, rad: f32) -> f32 {
    let (cx, cy) = ((l + r) / 2.0, (t + b) / 2.0);
    let (hx, hy) = ((r - l) / 2.0 - rad, (b - t) / 2.0 - rad);
    let (qx, qy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - rad
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn rgb(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32, ((c >> 8) & 255) as f32, (c & 255) as f32]
}

/// Paints `c` at opacity `a` over the pixel.
fn over(px: &mut [f32; 4], c: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    let out_a = a + px[3] * (1.0 - a);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        px[i] = (c[i] * a + px[i] * px[3] * (1.0 - a)) / out_a;
    }
    px[3] = out_a;
}

/// RGBA pixels of a `size`×`size` icon (hard edges: [`smooth`] supersamples it).
pub fn rgba(size: usize) -> (Vec<u8>, u32, u32) {
    let k = 64.0 / size as f32; // work in 64-unit design coordinates
    let mut out = vec![0u8; size * size * 4];
    // the envelope's box and the point where its front flaps meet
    let (el, et, er, eb, erad) = (5.0, 25.0, 59.0, 57.0, 6.0);
    let (vx, vy) = (32.0, 45.0);
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = ((x as f32 + 0.5) * k, (y as f32 + 0.5) * k);
            let mut p = [0.0f32; 4];
            // soft shadow under the envelope
            let sd = rrect(fx, fy, el + 1.0, et + 4.0, er - 1.0, eb + 3.0, erad + 2.0);
            if sd < 3.0 {
                over(&mut p, [0.0; 3], 0.22 * (1.0 - (sd + 1.0) / 4.0).clamp(0.0, 1.0));
            }
            let in_env = rrect(fx, fy, el, et, er, eb, erad) <= 0.0;
            // back of the envelope (seen inside, behind the letter): deep red
            if in_env {
                over(&mut p, lerp(rgb(0xa5_1d_17), rgb(0xc5_22_1f), (fy - et) / (eb - et)), 1.0);
            }
            // the letter: white paper, slightly cooler at the bottom, with three text lines
            if rrect(fx, fy, 13.0, 7.0, 51.0, 50.0, 3.5) <= 0.0 {
                let mut c = lerp(rgb(0xff_ff_ff), rgb(0xe6_ea_f0), (fy - 7.0) / 43.0);
                let line = |y0: f32, x1: f32| (fy - y0).abs() <= 1.4 && fx >= 19.0 && fx <= x1;
                if line(15.0, 45.0) || line(21.0, 45.0) || line(27.0, 37.0) {
                    c = rgb(0xb8_c0_cc);
                }
                over(&mut p, c, 1.0);
            }
            if in_env {
                // the front: two side flaps and a bottom flap meeting at (vx, vy), each shaded a
                // little differently so the envelope reads as folded paper
                let below_left = (fy - et) * (vx - el) >= (fx - el) * (vy - et);
                let below_right = (fy - et) * (er - vx) >= (er - fx) * (vy - et);
                if below_left && below_right {
                    // bottom flap: brightest, lit from the top
                    over(&mut p, lerp(rgb(0xff_6b_5b), rgb(0xe0_33_28), (fy - vy + 8.0) / (eb - vy + 8.0)), 1.0);
                } else if below_left || below_right {
                    let side = if fx < vx { lerp(rgb(0xf2_4b_3e), rgb(0xd2_2a_22), (fy - et) / (eb - et)) } else { lerp(rgb(0xe8_41_36), rgb(0xc4_25_1e), (fy - et) / (eb - et)) };
                    over(&mut p, side, 1.0);
                }
                // a fine light seam where the flaps meet
                let seam = seg_dist(fx, fy, el + 1.0, et + 1.0, vx, vy).min(seg_dist(fx, fy, er - 1.0, et + 1.0, vx, vy));
                if seam < 0.9 && fy > et + 2.0 {
                    over(&mut p, rgb(0xff_b4_a8), 0.55 * (1.0 - seam / 0.9));
                }
                // top highlight along the envelope's upper edge
                if fy < et + 1.6 {
                    over(&mut p, rgb(0xff_ff_ff), 0.18);
                }
            }
            let o = (y * size + x) * 4;
            for i in 0..3 {
                out[o + i] = p[i].round().clamp(0.0, 255.0) as u8;
            }
            out[o + 3] = (p[3] * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    (out, size as u32, size as u32)
}

/// The icon drawn 4× larger and averaged down, for smooth edges.
pub fn smooth(size: usize) -> Vec<u8> {
    let k = 4;
    let (big, _, _) = rgba(size * k);
    let mut out = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let mut acc = [0u32; 4];
            for dy in 0..k {
                for dx in 0..k {
                    let i = ((y * k + dy) * size * k + x * k + dx) * 4;
                    let a = big[i + 3] as u32;
                    for c in 0..3 {
                        acc[c] += big[i + c] as u32 * a;
                    }
                    acc[3] += a;
                }
            }
            let o = (y * size + x) * 4;
            if acc[3] > 0 {
                for c in 0..3 {
                    out[o + c] = (acc[c] / acc[3]) as u8;
                }
                out[o + 3] = (acc[3] / (k * k) as u32) as u8;
            }
        }
    }
    out
}
// ------------------------------------------------------------------ tiny PNG encoder

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uncompressed ("stored" deflate) RGBA PNG.
pub fn png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w * 4 + 1) as usize * h as usize);
    for row in rgba.chunks_exact(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, c) in chunks.iter().enumerate() {
        z.push((i + 1 == chunks.len()) as u8);
        let n = c.len() as u16;
        z.extend_from_slice(&n.to_le_bytes());
        z.extend_from_slice(&(!n).to_le_bytes());
        z.extend_from_slice(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"IEND"), 0xae42_6082);
    }

    /// `ICON_PREVIEW=dir` writes the icon at a few sizes, to look at.
    #[test]
    fn preview() {
        let Ok(dir) = std::env::var("ICON_PREVIEW") else { return };
        for n in [16, 24, 32, 48, 256] {
            std::fs::write(format!("{dir}/icon{n}.png"), super::png(&super::smooth(n), n as u32, n as u32)).unwrap();
        }
    }
}
