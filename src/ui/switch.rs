//! Alt+Tab: cada janela com miniatura ao vivo e nome; digitar filtra.

use super::*;

const CW: f32 = 244.0;
const CH: f32 = 184.0;
const PAD: f32 = 14.0;
const TOP: f32 = 44.0;

pub fn cols(n: usize, max_w: f32) -> usize {
    n.clamp(1, (((max_w - 2.0 * PAD) / CW) as usize).clamp(1, 6))
}

pub fn size(n: usize, max_w: f32, max_h: f32) -> (f32, f32) {
    let c = cols(n, max_w);
    let rows = n.div_ceil(c).max(1);
    // largura mínima para o filtro caber mesmo com uma janela só
    let w = (c as f32 * CW + 2.0 * PAD).max(420.0);
    (w, (TOP + rows as f32 * CH + PAD).min(max_h))
}

pub fn draw(ui: &mut Ui, m: &Model, w: f32, h: f32, max_w: f32) {
    let (g, p) = (ui.g, ui.p);
    let all = r(0.0, 0.0, w, h);
    ui.card(all, 14.0);
    let wins = m.switch.shown();
    let head = r(PAD + 8.0, 4.0, w - 2.0 * PAD - 16.0, 38.0);
    if m.switch.q.is_empty() {
        g.text(tr("Digite parte do nome para filtrar"), head, txt(13.0), p.muted, Al::L);
    } else {
        g.text(&m.switch.q, head, txt(16.0).bold(), p.accent, Al::L);
    }
    g.text(&format!("{}/{}", (m.switch.sel + 1).min(wins.len()), wins.len()), head, dial(14.0), p.muted, Al::R);
    if wins.is_empty() {
        super::mascote::rovy(g, w / 2.0, h / 2.0, 54.0, p.accent, p.on_accent, 0.2, 0.0);
        g.text(tr("Nenhuma janela com esse nome"), r(0.0, h / 2.0 + 26.0, w, 24.0), txt(15.0), p.text, Al::C);
        return;
    }
    let c = cols(wins.len(), max_w);
    // com linhas demais para a tela, acompanha a selecionada
    let seen = (((h - TOP - PAD) / CH) as usize).max(1);
    let skip = (m.switch.sel / c).saturating_sub(seen - 1);
    let cell = |i: usize| r(PAD + (i % c) as f32 * CW, TOP + (i / c).saturating_sub(skip) as f32 * CH, CW, CH);
    if m.switch.sel < wins.len() {
        let b = ui.glide_rect(id("troca"), cell(m.switch.sel)).inset(3.0);
        g.rect(b, 9.0, p.line);
        g.stroke(b, 9.0, p.accent, 2.0);
    }
    for (i, win) in wins.iter().enumerate().skip(skip * c).take(seen * c) {
        let b = cell(i);
        let on = i == m.switch.sel;
        let hot = ui.hit(b, Act::Switch(i), win.title.clone());
        let h = ui.heat(b, hot && !on);
        if h > 0.0 {
            g.fade(h, || g.rect(b.inset(3.0), 9.0, p.up));
        }
        ui.app_icon(m, &win.key, &win.app, r(b.x + 13.0, b.y + 12.0, 18.0, 18.0));
        let tag = if win.min { 48.0 } else { 26.0 };
        if win.min {
            g.icon('\u{E921}', r(b.right() - 60.0, b.y + 9.0, 20.0, 24.0), 11.0, p.muted);
        }
        g.text(&win.title, r(b.x + 38.0, b.y + 9.0, CW - 50.0 - tag, 24.0), txt(13.0), p.text, Al::L);
        let x = r(b.right() - 38.0, b.y + 8.0, 26.0, 26.0);
        ui.ibtn(x, '\u{E711}', 11.0, Act::Close(win.hwnd), tr("Fechar esta janela"));
        let t = r(b.x + 12.0, b.y + 38.0, CW - 24.0, CH - 50.0);
        ui.thumb(m, win, t);
    }
}
