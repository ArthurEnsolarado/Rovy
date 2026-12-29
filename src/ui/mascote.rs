//! O Rovy: um slime meio oval, de curvinhas miúdas, dois olhos de ponto e orelhas de gato.

use super::*;

/// Desenha o Rovy com `size` de largura, o meio do corpo em (x, y). `soft` é o quanto ele está
/// espremido (positivo) ou esticado (negativo), e `look` para onde os olhos vão, de -1 a 1.
pub fn rovy(g: &Gfx, x: f32, y: f32, size: f32, skin: Col, eye: Col, soft: f32, look: f32) {
    let k = size / 2.0;
    let soft = soft.clamp(-1.0, 1.0);
    // o pé fica no lugar: ele amassa contra o chão
    let at = |px: f32, py: f32| (x + px * k * (1.0 + soft * 0.14), y + (0.66 - (0.66 - py) * (1.0 - soft * 0.20)) * k);
    let ear = |s: f32, tip: f32, inset: f32| -> Vec<(f32, f32)> {
        let (a, b, c) = ((0.84 - inset, -0.30), (0.64, tip), (0.30 + inset, -0.66));
        let on = |p: (f32, f32), q: (f32, f32), t: f32| (p.0 + (q.0 - p.0) * t, p.1 + (q.1 - p.1) * t);
        let (e, f) = (on(b, a, 0.42), on(b, c, 0.42));
        // a ponta é arredondada
        let mut v = vec![a, e];
        v.extend((1..8).map(|i| {
            let t = i as f32 / 8.0;
            on(on(e, b, t), on(b, f, t), t)
        }));
        v.extend([f, c]);
        v.into_iter().map(|p| at(p.0 * s, p.1)).collect()
    };
    for s in [-1.0, 1.0] {
        g.shape(&ear(s, -1.02, 0.0), skin);
    }
    let body: Vec<_> = (0..96)
        .map(|i| {
            let (s, c) = (i as f32 / 96.0 * std::f32::consts::TAU).sin_cos();
            let a = i as f32 / 96.0 * std::f32::consts::TAU;
            // curvinhas miúdas: quase nada em cima, gominhos no pé
            let wave = 1.0 + (0.004 + 0.018 * s.max(0.0)) * ((a - std::f32::consts::FRAC_PI_2) * 14.0).cos();
            // mais largo embaixo, como gelatina assentada
            at(c * (0.92 + 0.07 * s) * wave, if s > 0.0 { s.powf(0.80) * 0.62 } else { s * 0.80 } * wave)
        })
        .collect();
    g.shape(&body, skin);
    if size >= 40.0 {
        for s in [-1.0, 1.0] {
            let inner: Vec<_> = ear(s, -0.87, 0.12);
            g.shape(&inner, skin.mix(eye, 0.22));
        }
        let (hx, hy) = at(-0.46, -0.40);
        g.dot(hx, hy, 0.10 * k, a(WHITE, 0.45));
        let (hx, hy) = at(-0.65, -0.19);
        g.dot(hx, hy, 0.05 * k, a(WHITE, 0.35));
    }
    for s in [-1.0, 1.0] {
        let (ex, ey) = at(0.31 * s + look * 0.09, 0.04);
        g.dot(ex, ey, (0.12 * k).max(1.25), eye);
    }
}

/// O ícone do programa, em vários tamanhos.
pub fn icon(g: &Gfx) -> windows::core::Result<Vec<u8>> {
    let sizes = [16u32, 20, 24, 32, 48, 64, 128, 256];
    let (mut head, mut data) = (vec![0u8, 0, 1, 0, sizes.len() as u8, 0], vec![]);
    for n in sizes {
        let s = n as f32;
        let px =
            g.offscreen(n, n, 1.0, || rovy(g, s / 2.0, s * 0.62, s * 0.94, hex("B9A6F2"), hex("1B1530"), 0.0, 0.0))?;
        let at = 6 + 16 * sizes.len() + data.len();
        // DIB de 32 bits, de baixo para cima, sem alfa pré-multiplicado
        let mut b: Vec<u8> = vec![];
        for v in [40, n, n * 2, 1 | 32 << 16, 0, n * n * 4, 0, 0, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        for y in (0..n as usize).rev() {
            for p in px[y * n as usize * 4..][..n as usize * 4].chunks(4) {
                let al = p[3] as u32;
                b.extend([0, 1, 2].map(|i| (p[i] as u32 * 255).checked_div(al).unwrap_or(0).min(255) as u8));
                b.push(p[3]);
            }
        }
        b.resize(b.len() + (n.div_ceil(32) * 4 * n) as usize, 0);
        head.extend([n as u8, n as u8, 0, 0, 1, 0, 32, 0]);
        head.extend((b.len() as u32).to_le_bytes());
        head.extend((at as u32).to_le_bytes());
        data.extend(b);
    }
    head.extend(data);
    Ok(head)
}
