//! Temas, e a paleta tirada do papel de parede. As cores são montadas em OKLCH para o
//! contraste não depender da foto.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Col {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Col {
    pub const CLEAR: Col = Col { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };
    pub fn mix(self, o: Col, t: f32) -> Col {
        let f = |a: f32, b: f32| a + (b - a) * t;
        Col { r: f(self.r, o.r), g: f(self.g, o.g), b: f(self.b, o.b), a: f(self.a, o.a) }
    }
    pub fn hex(s: &str) -> Option<Col> {
        let v =
            u32::from_str_radix(s.trim_start_matches('#'), 16).ok().filter(|_| s.trim_start_matches('#').len() == 6)?;
        let c = |sh: u32| (v >> sh & 255) as f32 / 255.0;
        Some(Col { r: c(16), g: c(8), b: c(0), a: 1.0 })
    }
}

fn to_lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

/// sRGB -> (L, C, H em radianos)
pub fn to_oklch(c: Col) -> (f32, f32, f32) {
    let (r, g, b) = (to_lin(c.r), to_lin(c.g), to_lin(c.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    let a = 1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s;
    let bb = 0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s;
    (0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s, a.hypot(bb), bb.atan2(a))
}

pub fn oklch(l: f32, c: f32, h: f32) -> Col {
    // tira croma até caber no sRGB
    let mut c = c;
    loop {
        let (a, b) = (c * h.cos(), c * h.sin());
        let l_ = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
        let m_ = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
        let s_ = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
        let rgb = [
            4.076_741_7 * l_ - 3.307_711_6 * m_ + 0.230_969_94 * s_,
            -1.268_438 * l_ + 2.609_757_4 * m_ - 0.341_319_4 * s_,
            -0.004_196_086 * l_ - 0.703_418_6 * m_ + 1.707_614_7 * s_,
        ];
        if c <= 0.0 || rgb.iter().all(|v| (-0.0005..=1.0005).contains(v)) {
            let f = |v: f32| to_srgb(v.clamp(0.0, 1.0));
            return Col { r: f(rgb[0]), g: f(rgb[1]), b: f(rgb[2]), a: 1.0 };
        }
        c -= 0.004;
    }
}

pub fn contrast(a: Col, b: Col) -> f32 {
    let l = |c: Col| 0.2126 * to_lin(c.r) + 0.7152 * to_lin(c.g) + 0.0722 * to_lin(c.b) + 0.05;
    let (x, y) = (l(a), l(b));
    x.max(y) / x.min(y)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    #[default]
    Aero,
    Frutiger,
    Escuro,
    Claro,
    Luna,
    Terminal,
    Instrumento,
}

impl Look {
    pub const ALL: [Look; 7] =
        [Look::Aero, Look::Frutiger, Look::Escuro, Look::Claro, Look::Luna, Look::Terminal, Look::Instrumento];

    pub fn name(self) -> &'static str {
        match self {
            Look::Aero => "Aero Glass",
            Look::Frutiger => "Frutiger Aero",
            Look::Escuro => "Moderno escuro",
            Look::Claro => "Moderno claro",
            Look::Luna => "Luna",
            Look::Terminal => "Terminal",
            Look::Instrumento => "Instrumento",
        }
    }

    /// (números, texto)
    pub fn fonts(self) -> (&'static str, &'static str) {
        match self {
            Look::Aero | Look::Frutiger => ("Segoe UI", "Segoe UI"),
            Look::Escuro | Look::Claro => ("Segoe UI Variable Display", "Segoe UI Variable Text"),
            Look::Luna => ("Tahoma", "Tahoma"),
            Look::Terminal => ("Cascadia Mono", "Cascadia Mono"),
            Look::Instrumento => ("Bahnschrift", "Segoe UI Variable Text"),
        }
    }

    /// Multiplica todos os cantos arredondados.
    pub fn round(self) -> f32 {
        match self {
            Look::Terminal => 0.0,
            Look::Luna => 0.6,
            Look::Escuro | Look::Claro => 1.15,
            _ => 1.0,
        }
    }

    pub fn glossy(self) -> bool {
        matches!(self, Look::Aero | Look::Frutiger | Look::Luna)
    }
}

/// Um tema pronto para desenhar: a barra e os painéis podem ter cores diferentes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    pub look: Look,
    pub bar: Palette,
    pub panel: Palette,
    /// Quanto a tinta cobre o vidro.
    pub glass: f32,
}

impl Skin {
    /// No meio do caminho entre duas paletas do mesmo tema.
    pub fn mix(self, o: Skin, t: f32) -> Skin {
        let glass = self.glass + (o.glass - self.glass) * t;
        Skin { look: o.look, bar: self.bar.mix(o.bar, t), panel: self.panel.mix(o.panel, t), glass }
    }

    /// `photo` é a paleta do papel de parede; `blur`, ele desfocado em BGRA.
    pub fn new(look: Look, photo: Palette, blur: &[u8]) -> Skin {
        let h = |s| Col::hex(s).unwrap_or(Col::CLEAR);
        let white = |a| Col { r: 1.0, g: 1.0, b: 1.0, a };
        let (_, bc, bh) = to_oklch(photo.bg);
        let (_, ac, ah) = to_oklch(photo.accent);
        let one = |p: Palette| Skin { look, bar: p, panel: p, glass: 1.0 };
        match look {
            Look::Instrumento => one(photo),
            Look::Aero => {
                let p = Palette {
                    bg: oklch(0.22, (bc * 1.6).min(0.06), bh),
                    up: white(0.13),
                    line: white(0.26),
                    text: oklch(0.99, 0.003, bh),
                    muted: oklch(0.90, 0.02, bh),
                    accent: oklch(0.88, ac.max(0.07), ah),
                    ..photo
                };
                Skin { glass: glass_tint(&p, blur), ..one(p) }
            }
            Look::Frutiger => one(Palette {
                bg: h("E4F6FD"),
                up: Col { a: 0.13, ..h("0A6FB0") },
                line: Col { a: 0.32, ..h("0A5F96") },
                text: h("062C45"),
                muted: h("234E66"),
                accent: h("07568C"),
                on_accent: h("FFFFFF"),
                alert: h("A3180F"),
            }),
            Look::Escuro => one(Palette {
                bg: oklch(0.205, 0.006, 4.7),
                up: oklch(0.285, 0.008, 4.7),
                line: oklch(0.36, 0.008, 4.7),
                text: oklch(0.965, 0.002, 4.7),
                muted: oklch(0.755, 0.008, 4.7),
                accent: oklch(0.80, ac.clamp(0.06, 0.13), ah),
                ..photo
            }),
            Look::Claro => one(Palette {
                bg: oklch(0.985, 0.003, 4.7),
                up: oklch(0.935, 0.006, 4.7),
                line: oklch(0.85, 0.008, 4.7),
                text: oklch(0.24, 0.012, 4.7),
                muted: oklch(0.46, 0.012, 4.7),
                accent: oklch(0.45, ac.clamp(0.08, 0.16), ah),
                on_accent: oklch(0.99, 0.0, 0.0),
                alert: oklch(0.48, 0.18, 0.5),
            }),
            Look::Luna => Skin {
                look,
                glass: 1.0,
                bar: Palette {
                    bg: h("2152BC"),
                    up: white(0.12),
                    line: white(0.34),
                    text: h("FFFFFF"),
                    muted: h("F0F5FF"),
                    accent: h("FFF0B8"),
                    on_accent: h("12213F"),
                    alert: h("FFE0D6"),
                },
                panel: Palette {
                    bg: h("F5F8FF"),
                    up: h("DEE9FC"),
                    line: h("A3BCEE"),
                    text: h("12213F"),
                    muted: h("40537A"),
                    accent: h("1D4FBE"),
                    on_accent: h("FFFFFF"),
                    alert: h("A3180F"),
                },
            },
            Look::Terminal => one(Palette {
                bg: h("050A06"),
                up: h("11251A"),
                line: h("23502F"),
                text: h("8CF7A6"),
                muted: h("5CC279"),
                accent: h("D2FFDC"),
                on_accent: h("041008"),
                alert: h("FFB454"),
            }),
        }
    }
}

/// A menor cobertura em que o texto de apoio ainda se lê sobre a parte mais clara do papel.
fn glass_tint(p: &Palette, blur: &[u8]) -> f32 {
    let lum = |c: &[u8]| c[0] as f32 * 0.11 + c[1] as f32 * 0.59 + c[2] as f32 * 0.3;
    let worst = blur.chunks_exact(4).max_by(|a, b| lum(a).total_cmp(&lum(b))).unwrap_or(&[128, 128, 128, 255]);
    let px = Col { r: worst[2] as f32 / 255.0, g: worst[1] as f32 / 255.0, b: worst[0] as f32 / 255.0, a: 1.0 };
    let mut t = 0.42;
    let dim = |bg| contrast(p.muted, bg).min(contrast(p.accent, bg));
    while t < 0.95 && dim(glass_worst(p, px, t)) < 4.6 {
        t += 0.02;
    }
    t
}

/// Vidro + tinta + brilho + realce de item: o fundo mais claro que um texto pode pegar.
fn glass_worst(p: &Palette, px: Col, t: f32) -> Col {
    let white = Col { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    px.mix(p.bg, t).mix(white, GLOSS).mix(white, p.up.a)
}
/// Opacidade média do brilho atrás do texto no tema de vidro.
pub const GLOSS: f32 = 0.10;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub bg: Col,
    /// Superfície um degrau acima (hover, campo, trilho).
    pub up: Col,
    pub line: Col,
    pub text: Col,
    pub muted: Col,
    pub accent: Col,
    pub on_accent: Col,
    pub alert: Col,
}

impl Palette {
    pub fn mix(self, o: Palette, t: f32) -> Palette {
        Palette {
            bg: self.bg.mix(o.bg, t),
            up: self.up.mix(o.up, t),
            line: self.line.mix(o.line, t),
            text: self.text.mix(o.text, t),
            muted: self.muted.mix(o.muted, t),
            accent: self.accent.mix(o.accent, t),
            on_accent: self.on_accent.mix(o.on_accent, t),
            alert: self.alert.mix(o.alert, t),
        }
    }

    /// `base` pinta as superfícies; `mark` pinta a régua e os destaques.
    pub fn new(base: (f32, f32), mark: (f32, f32)) -> Palette {
        let (bh, bc) = (base.1, (base.0 * 0.45).min(0.044));
        let (ah, ac) = (mark.1, (mark.0 * 1.5).clamp(0.02, 0.15));
        Palette {
            bg: oklch(0.2, bc, bh),
            up: oklch(0.275, bc * 1.3, bh),
            line: oklch(0.36, bc * 1.3, bh),
            text: oklch(0.955, bc * 0.4, bh),
            muted: oklch(0.745, bc * 0.9, bh),
            accent: oklch(0.82, ac, ah),
            on_accent: oklch(0.2, bc, ah),
            alert: oklch(0.76, 0.14, 0.52),
        }
    }

    /// Lê pixels BGRA. A cor mais presente vira superfície, a mais viva vira destaque.
    pub fn from_pixels(bgra: &[u8]) -> Palette {
        const N: usize = 24;
        let (mut area, mut vivid) = ([(0f32, 0f32); N], [(0f32, 0f32); N]);
        let tau = std::f32::consts::TAU;
        for p in bgra.chunks_exact(4) {
            let c = Col { r: p[2] as f32 / 255.0, g: p[1] as f32 / 255.0, b: p[0] as f32 / 255.0, a: 1.0 };
            let (l, ch, h) = to_oklch(c);
            if ch < 0.012 || l < 0.06 {
                continue;
            }
            let k = ((h.rem_euclid(tau) / tau * N as f32) as usize).min(N - 1);
            area[k].0 += 1.0;
            area[k].1 += ch;
            // luz média conta mais: preto e branco estourado não são "a cor" da foto
            let w = ch * ch * (1.0 - (l - 0.65).abs());
            vivid[k].0 += w;
            vivid[k].1 += w * ch;
        }
        let pick = |b: &[(f32, f32); N]| {
            let sm = |i: usize| b[i].0 + 0.5 * (b[(i + 1) % N].0 + b[(i + N - 1) % N].0);
            let k = (0..N).max_by(|a, c| sm(*a).total_cmp(&sm(*c))).unwrap_or(0);
            let c = if b[k].0 > 0.0 { b[k].1 / b[k].0 } else { 0.0 };
            (c, (k as f32 + 0.5) / N as f32 * tau)
        };
        let total = (bgra.len() / 4) as f32;
        if area.iter().map(|a| a.0).sum::<f32>() < total * 0.02 {
            return Palette::new((0.0, 1.2), (0.02, 1.2)); // foto em preto e branco
        }
        let base = pick(&area);
        // O destaque sai de outra matiz sempre que a foto tiver uma de verdade (3% ou mais).
        let far = |i: usize| {
            let d = ((i as f32 + 0.5) / N as f32 * tau - base.1).abs();
            d.min(tau - d) > 0.75
        };
        let other: [(f32, f32); N] = std::array::from_fn(|i| if far(i) { vivid[i] } else { (0.0, 0.0) });
        let share: f32 = (0..N).filter(|i| far(*i)).map(|i| area[i].0).sum::<f32>() / total;
        Palette::new(base, pick(if share >= 0.03 { &other } else { &vivid }))
    }
}

impl Default for Palette {
    fn default() -> Self {
        Palette::new((0.08, 4.2), (0.13, 1.3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contraste_em_qualquer_papel_de_parede() {
        for i in 0..36 {
            for j in 0..12 {
                for c in [0.0, 0.1, 0.3] {
                    let p = Palette::new((c, i as f32 * 0.1745), (c, j as f32 * 0.5236));
                    for (n, fg, bg) in [
                        ("texto", p.text, p.up),
                        ("apoio", p.muted, p.up),
                        ("destaque", p.accent, p.up),
                        ("alerta", p.alert, p.up),
                        ("botão", p.on_accent, p.accent),
                    ] {
                        assert!(contrast(fg, bg) >= 4.5, "{n} {i}/{j}/{c}: {}", contrast(fg, bg));
                    }
                }
            }
        }
    }

    #[test]
    fn todo_tema_se_le_em_qualquer_papel() {
        let over = |top: Col, under: Col| under.mix(Col { a: 1.0, ..top }, top.a);
        for look in Look::ALL {
            for (r, g, b) in
                [(255u8, 255, 255), (0, 0, 0), (250, 220, 40), (30, 90, 220), (200, 30, 40), (120, 125, 130)]
            {
                let px = [b, g, r, 255].repeat(64);
                let s = Skin::new(look, Palette::from_pixels(&px), &px);
                for (place, p) in [("barra", s.bar), ("painel", s.panel)] {
                    let bg = if look == Look::Aero {
                        let c = Col { r: r as f32 / 255.0, g: g as f32 / 255.0, b: b as f32 / 255.0, a: 1.0 };
                        glass_worst(&p, c, s.glass)
                    } else {
                        over(p.up, p.bg)
                    };
                    for (n, fg) in [("texto", p.text), ("apoio", p.muted), ("destaque", p.accent)] {
                        let c = contrast(fg, bg);
                        assert!(c >= 4.5, "{look:?} {place} {n} em {r},{g},{b}: {c:.2}");
                    }
                    let c = contrast(p.on_accent, p.accent);
                    assert!(c >= 4.5, "{look:?} {place} botão: {c:.2}");
                }
            }
        }
    }

    #[test]
    fn paleta_segue_a_foto() {
        // 90% azul escuro, 10% laranja vivo
        let mut px = Vec::new();
        for i in 0..1000 {
            px.extend(if i % 10 == 0 { [20u8, 140, 255, 255] } else { [120u8, 50, 20, 255] });
        }
        let p = Palette::from_pixels(&px);
        assert!(p.bg.b > p.bg.r, "fundo puxa para o azul");
        assert!(p.accent.r > p.accent.b, "destaque puxa para o laranja");
        Palette::from_pixels(&[]);
    }
}
