//! Papéis de parede dos temas, desenhados por conta. Nenhuma imagem de terceiros.

use crate::theme::Look;

type C = [f32; 3];

fn mix(a: C, b: C, t: f32) -> C {
    let t = t.clamp(0.0, 1.0);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn add(a: C, b: C, k: f32) -> C {
    std::array::from_fn(|i| a[i] + b[i] * k)
}
fn hex(v: u32) -> C {
    [(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0]
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn hash(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

fn noise(x: f32, y: f32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (u, v) = (smooth(0.0, 1.0, x - i), smooth(0.0, 1.0, y - j));
    let (i, j) = (i as i32, j as i32);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    l(l(hash(i, j), hash(i + 1, j), u), l(hash(i, j + 1), hash(i + 1, j + 1), u), v)
}

fn fbm(x: f32, y: f32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut k) = (0.0, 0.5, 1.0);
    for _ in 0..octaves {
        sum += amp * noise(x * k, y * k);
        (amp, k) = (amp * 0.5, k * 2.03);
    }
    sum
}

fn clouds(sky: C, x: f32, y: f32, amount: f32) -> C {
    let n = fbm(x * 2.6 + 4.0, y * 5.2, 6);
    let c = smooth(0.62 - amount, 0.86 - amount * 0.6, n);
    mix(sky, [1.0, 1.0, 1.0], c * 0.85)
}

/// Bolha de vidro: borda clara, miolo quase vazio, dois reflexos.
fn bubble(c: C, x: f32, y: f32, bx: f32, by: f32, rad: f32) -> C {
    let d = (x - bx).hypot(y - by) / rad;
    if d > 1.02 {
        return c;
    }
    let edge = 1.0 - smooth(0.985, 1.015, d);
    let rim = d.powi(5) * 0.55;
    let shine = (1.0 - ((x - bx + rad * 0.32).hypot((y - by + rad * 0.45) * 1.5) / (rad * 0.42))).max(0.0);
    let low = (1.0 - ((x - bx - rad * 0.3).hypot(y - by - rad * 0.5) / (rad * 0.4))).max(0.0);
    let tint = mix(hex(0xBFF3FF), hex(0xD8FFC0), (y - by) / rad * 0.5 + 0.5);
    let lit = mix(c, tint, 0.10 + rim);
    mix(c, add(lit, [1.0; 3], shine.powf(0.8) * 0.75 + low * 0.25), edge)
}

fn waves(x: f32, y: f32, top: C, low: C, light: C) -> C {
    let mut c = mix(top, low, y);
    for i in 0..6 {
        let l = i as f32;
        let ridge =
            0.18 + l * 0.15 + 0.10 * (x * (1.5 + l * 0.22) + l * 1.35).sin() + 0.035 * (x * 3.7 - l * 2.0).sin();
        let below = smooth(ridge - 0.0012, ridge + 0.0012, y);
        let depth = ((y - ridge) / 0.30).clamp(0.0, 1.0);
        // cada dobra nasce iluminada na crista e escurece descendo
        let fold = mix(mix(low, light, 0.55 - l * 0.05), mix(top, low, 0.5 + l * 0.08), depth.powf(0.45));
        c = mix(c, fold, below * 0.92);
    }
    c
}

/// Cor em (x, y), com x de 0 a 1,78 e y de 0 a 1.
fn pixel(look: Look, x: f32, y: f32) -> C {
    match look {
        Look::Aero => {
            let mut c = mix(hex(0x062A4E), hex(0x0E6F8E), smooth(0.0, 1.1, y * 0.7 + x * 0.25));
            let glow = (-((x - 0.55) / 0.75).powi(2) - ((y - 0.52) / 0.42).powi(2)).exp();
            c = add(c, hex(0x2CC2C9), glow * 0.55);
            for i in 0..7 {
                let l = i as f32;
                let mid =
                    0.50 + 0.17 * (x * 1.9 + l * 0.33).sin() + 0.06 * (x * 4.1 + l * 0.8).cos() + (l - 3.0) * 0.028;
                let w = 0.012 + 0.05 * (0.5 + 0.5 * (x * 2.3 + l * 1.7).sin());
                let d = (y - mid) / w;
                // fita: corte nítido em cima, véu macio embaixo
                let band = if d < 0.0 { (-(d * 3.2).powi(2)).exp() } else { (-(d * 0.75).powi(2)).exp() };
                let tint = mix(hex(0x66E3F2), hex(0xB6F09A), l / 6.0);
                c = add(c, tint, band * 0.17);
            }
            c
        }
        Look::Frutiger => {
            let sky = mix(hex(0x1583CF), hex(0xC4EEFB), smooth(0.0, 0.72, y));
            let mut c = clouds(sky, x, y, 0.10);
            let sun = (x - 1.38).hypot(y - 0.17);
            c = add(c, [1.0, 0.98, 0.86], (-(sun / 0.20).powi(2)).exp() * 0.6 + smooth(0.075, 0.06, sun) * 0.5);
            for (base, amp, k, ph, hi, lo) in
                [(0.70, 0.055, 2.4, 0.6, 0x9BDD5B, 0x3E9E3A), (0.80, 0.075, 1.9, 2.6, 0x7FD13B, 0x1F7F2E)]
            {
                let ridge = base + amp * (x * k + ph).sin() + amp * 0.3 * (x * k * 2.3).cos();
                let below = smooth(ridge - 0.0015, ridge + 0.0015, y);
                let depth = ((y - ridge) / 0.30).clamp(0.0, 1.0);
                let blades = noise(x * 260.0, y * 90.0) * 0.07 * depth;
                let mut g = mix(hex(hi), hex(lo), depth.powf(0.7));
                g = add(g, [1.0, 1.0, 0.7], (1.0 - depth * 5.0).max(0.0) * 0.22 + blades - 0.03);
                c = mix(c, g, below);
            }
            for (bx, by, rad) in [
                (0.20, 0.58, 0.085),
                (0.36, 0.33, 0.038),
                (0.10, 0.27, 0.026),
                (0.52, 0.66, 0.030),
                (0.74, 0.44, 0.018),
                (1.62, 0.55, 0.070),
                (1.50, 0.76, 0.032),
                (1.18, 0.60, 0.022),
                (0.30, 0.80, 0.024),
                (0.93, 0.27, 0.014),
            ] {
                c = bubble(c, x, y, bx, by, rad);
            }
            c
        }
        Look::Luna => {
            let c = clouds(mix(hex(0x2C6BD6), hex(0xBCD9F7), smooth(0.0, 0.75, y)), x * 0.8 + 3.0, y, 0.13);
            let ridge = 0.66 - 0.10 * smooth(0.2, 1.5, x) + 0.045 * (x * 2.6 + 0.4).sin();
            let below = smooth(ridge - 0.0015, ridge + 0.0015, y);
            let depth = ((y - ridge) / 0.42).clamp(0.0, 1.0);
            let shade = fbm(x * 1.8, y * 4.0, 4);
            let g = mix(hex(0x8CC63E), hex(0x3B8A22), depth * 0.6 + shade * 0.55);
            let g = add(g, [1.0; 3], (noise(x * 300.0, y * 120.0) - 0.5) * 0.06 * depth);
            mix(c, g, below)
        }
        Look::Escuro => waves(x, y, hex(0x0D0F14), hex(0x151924), hex(0x3C4B78)),
        Look::Claro => waves(x, y, hex(0xF6F7FA), hex(0xDDE4F0), hex(0xFFFFFF)),
        Look::Terminal => {
            // curvas de nível, como num mapa topográfico de fósforo verde
            let h = fbm(x * 2.1 + 7.0, y * 2.1, 4) * 16.0;
            let slope = ((fbm(x * 2.1 + 7.004, y * 2.1, 4) * 16.0 - h)
                .hypot(fbm(x * 2.1 + 7.0, y * 2.1 + 0.004, 4) * 16.0 - h))
            .max(0.004);
            let near = (h - h.round()).abs() / slope * 1.9;
            let major = (h.round() as i32) % 4 == 0;
            let line = (1.0 - near).clamp(0.0, 1.0) * if major { 0.42 } else { 0.17 };
            let vignette = 1.0 - 0.5 * ((x - 0.89).hypot(y - 0.5));
            mix(hex(0x040806), hex(0x43C46A), line * vignette)
        }
        Look::Instrumento => {
            let mut c = mix(hex(0x261C48), hex(0xEE8452), (y * 1.35).min(1.0).powf(1.4));
            let d = (x - 1.28).hypot(y - 0.56);
            c = mix(c, hex(0xFFD696), (1.0 - d * 1.9).max(0.0).powi(2) * 0.8);
            c = mix(c, hex(0xFFD696), smooth(0.0715, 0.0690, d));
            for layer in 0..3 {
                let l = layer as f32;
                let ridge = 0.62
                    + l * 0.12
                    + 0.05 * (x * 0.5625 * (5.0 + l * 3.0) + l * 2.1).sin()
                    + 0.022 * (x * 0.5625 * (17.0 + l * 6.0) + l).sin();
                let far = mix([0.0; 3], hex(0xEE8452), 0.62);
                c = mix(c, mix(far, hex(0x2C1A34), 0.45 + l * 0.27), smooth(ridge - 0.0013, ridge + 0.0013, y));
            }
            c
        }
    }
}

/// Imagem BGRA do tema.
pub fn paint(look: Look, w: usize, h: usize) -> Vec<u8> {
    let mut px = vec![255u8; w * h * 4];
    let threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1));
    let rows = h.div_ceil(threads);
    std::thread::scope(|s| {
        for (n, part) in px.chunks_mut(rows * w * 4).enumerate() {
            s.spawn(move || {
                for (i, p) in part.chunks_exact_mut(4).enumerate() {
                    let (x, y) = (i % w, n * rows + i / w);
                    let c = pixel(look, x as f32 / h as f32, y as f32 / h as f32);
                    // meio nível de ruído tira as faixas dos degradês escuros
                    let dither = hash(x as i32, y as i32) - 0.5;
                    for k in 0..3 {
                        p[2 - k] = (c[k] * 255.0 + 0.5 + dither).clamp(0.0, 255.0) as u8;
                    }
                }
            });
        }
    });
    px
}
