//! The app icon, drawn in code (no image files or decoders needed): a white envelope on a
//! rounded tile that goes from orange through red and pink to purple.

/// Signed distance to a rounded rectangle (negative inside) that's centered on 32×32, given by
/// its left and top edge.
fn rrect(x: f32, y: f32, left: f32, top: f32, rad: f32) -> f32 {
    let (qx, qy) = ((x - 32.0).abs() - (32.0 - left - rad), (y - 32.0).abs() - (32.0 - top - rad));
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - rad
}

/// 1 inside a shape, fading to 0 over `blur` around its edge.
fn soft(d: f32, blur: f32) -> f32 {
    let t = (0.5 - d / blur).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rgb(c: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((c >> s) & 255) as f32 / 255.0)
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0))
}

/// A color in OKLab. Colors are mixed there because they stay bright on the way from one to the
/// other; in RGB they turn grayish.
pub(crate) fn lab(c: u32) -> [f32; 3] {
    let [r, g, b] = rgb(c).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s, 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s]
}

/// The RGB of a color in OKLab.
pub(crate) fn unlab([k, u, v]: [f32; 3]) -> [f32; 3] {
    let l = (k + 0.396_337_78 * u + 0.215_803_76 * v).powi(3);
    let m = (k - 0.105_561_346 * u - 0.063_854_17 * v).powi(3);
    let s = (k - 0.089_484_18 * u - 1.291_485_5 * v).powi(3);
    let linear = [4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s, -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s, -0.004_196_086_3 * l - 0.703_418_6 * m + 1.707_614_7 * s];
    linear.map(|v| if v <= 0.003_130_8 { v.max(0.0) * 12.92 } else { 1.055 * v.min(1.0).powf(1.0 / 2.4) - 0.055 })
}

/// Paints `c` at opacity `a` over the pixel.
fn over(px: &mut [f32; 4], c: [f32; 3], a: f32) {
    let out_a = a + px[3] * (1.0 - a);
    if a <= 0.0 || out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        px[i] = (c[i] * a + px[i] * px[3] * (1.0 - a)) / out_a;
    }
    px[3] = out_a;
}

/// RGBA pixels of a `size`×`size` icon with smooth edges.
pub fn smooth(size: usize) -> Vec<u8> {
    let px = 64.0 / size as f32; // it's designed on 64×64: a pixel is this big there
    // straight edges of small icons go between two pixels, or they'd be blurry
    let small = size <= 48;
    let snap = |v: f32| if small { (v / px - 0.01).round() * px } else { v };
    let edge = if small { (2.0 / px).floor() * px } else { 2.0 };
    let (left, top) = (snap(11.0), snap(17.0));
    let line = (1.75f32).max(0.62 * px); // half as wide as the line of the flap

    // the colors in the tile's corners, and a warm light at the top left
    let corners = [0xff_8a_1f, 0xff_3f_3a, 0xff_24_70, 0xb8_12_b0].map(lab);
    let (light, white, blush) = (rgb(0xff_d2_3a), rgb(0xff_ff_ff), rgb(0xff_e9_f0));
    let parts = if small { 4 } else { 2 }; // (each pixel is this many samples wide and high)
    let step = px / parts as f32;
    let cover = |d: f32| (0.5 - d / step).clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(size * size * 4);
    for i in 0..size * size {
        let (x, y) = ((i % size) as f32 * px, (i / size) as f32 * px);
        let (cx, cy) = (x + px / 2.0, y + px / 2.0);
        let (u, v) = ((cx - 2.0) / 60.0, (cy - 2.0) / 60.0);
        let glow = (1.0 - ((cx - 13.5).powi(2) + (cy - 5.0).powi(2)).sqrt() / 41.5).max(0.0);
        let tile = mix(unlab(mix(mix(corners[0], corners[1], u), mix(corners[2], corners[3], u), v)), light, 0.55 * glow * glow);
        let paper = mix(white, blush, (cy - top) / 30.0);
        let mut sum = [0.0f32; 4];
        for n in 0..parts * parts {
            let (x, y) = (x + ((n % parts) as f32 + 0.5) * step, y + ((n / parts) as f32 + 0.5) * step);
            let mut p = [0.0f32; 4];
            let on = cover(rrect(x, y, edge, edge, 15.5));
            over(&mut p, tile, on);
            // the envelope and the shadow around it; the line of the flap is a gap in it
            let envelope = cover(rrect(x, y, left, top, 6.2));
            over(&mut p, rgb(0x5c_00_48), 0.35 * soft(rrect(x, y - 3.5, left + 1.0, top + 0.5, 6.2), 7.0) * on * (1.0 - envelope));
            let flap = (y - 36.0 + 0.86 * (((x - 32.0).powi(2) + 13.0).sqrt() - 3.6)) / 1.32;
            over(&mut p, paper, envelope * (1.0 - cover(flap.abs() - line)));
            for c in 0..3 {
                sum[c] += p[c] * p[3];
            }
            sum[3] += p[3];
        }
        let byte = |v: f32| (v * 255.0).round() as u8;
        let a = sum[3].max(f32::MIN_POSITIVE);
        out.extend([byte(sum[0] / a), byte(sum[1] / a), byte(sum[2] / a), byte(sum[3] / (parts * parts) as f32)]);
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
