//! O que aparece embaixo da barra quando o mouse para num item: o nome ou, num app aberto,
//! as janelas dele ao vivo.

use super::*;

const CW: f32 = 212.0;
const CH: f32 = 162.0;
const PAD: f32 = 8.0;
const S: Sty = txt(13.0);

/// Quantas janelas cabem lado a lado.
pub fn fit(n: usize, screen: f32) -> usize {
    n.min((((screen - 16.0 - 2.0 * PAD) / CW) as usize).clamp(1, 6))
}

pub fn width(g: &Gfx, m: &Model, screen: f32) -> f32 {
    if m.peek.music {
        return player::WIDE.min(screen - 16.0);
    }
    match m.peek.wins.len() {
        0 => (g.width(&m.peek.name, S) + 28.0).min(420.0),
        n => fit(n, screen) as f32 * CW + 2.0 * PAD,
    }
}

pub fn draw(ui: &mut Ui, m: &Model, w: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let k = &m.peek;
    if k.music {
        return player::drop(ui, m, w);
    }
    if k.wins.is_empty() {
        ui.card(r(0.0, 0.0, w, 32.0), 9.0);
        g.text(&k.name, r(14.0, 0.0, w - 26.0, 32.0), S, p.text, Al::L);
        return 32.0;
    }
    let h = CH + 2.0 * PAD;
    ui.card(r(0.0, 0.0, w, h), 12.0);
    let n = fit(k.wins.len(), ui.screen.0);
    for (i, win) in k.wins.iter().take(n).enumerate() {
        let b = r(PAD + i as f32 * CW, PAD, CW, CH);
        ui.row(b.inset(2.0), Act::Focus(win.hwnd), win.title.clone());
        ui.app_icon(m, &win.key, &win.app, r(b.x + 10.0, b.y + 10.0, 16.0, 16.0));
        // com mais janelas do que cabem, a última diz quantas faltam
        let more = k.wins.len() - n;
        let extra = if more > 0 && i + 1 == n { format!(" (+{more})") } else { String::new() };
        g.text(&format!("{}{extra}", win.title), r(b.x + 32.0, b.y + 6.0, CW - 68.0, 24.0), S, p.text, Al::L);
        ui.ibtn(
            r(b.right() - 34.0, b.y + 5.0, 26.0, 26.0),
            '\u{E711}',
            11.0,
            Act::Close(win.hwnd),
            tr("Fechar esta janela"),
        );
        ui.thumb(m, win, r(b.x + 10.0, b.y + 36.0, CW - 20.0, CH - 46.0));
    }
    h
}
