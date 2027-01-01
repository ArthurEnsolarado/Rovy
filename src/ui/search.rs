//! A busca que abre com a tecla Win.

use super::*;
use crate::acha::So;
use crate::tf;

pub const SEARCH_W: f32 = 640.0;
const X: f32 = 14.0;
/// Colunas da grade de apps (sem nada digitado).
pub const COLS: usize = 6;

pub fn draw(ui: &mut Ui, m: &Model, h: f32) -> f32 {
    let (g, p, s) = (ui.g, ui.p, &m.search);
    let all = r(0.0, 0.0, SEARCH_W, h);
    ui.card(all, 14.0);
    g.icon('\u{E721}', r(X + 8.0, 0.0, 30.0, 60.0), 19.0, p.accent);
    let q = r(X + 50.0, 0.0, SEARCH_W - 90.0, 60.0);
    let st = txt(20.0);
    if s.q.is_empty() {
        let hint = if s.deaf { tr("Clique aqui para digitar") } else { tr("Apps, projetos, pastas, arquivos, contas") };
        g.text(hint, r(q.x + 6.0, 0.0, q.w, 60.0), st, p.muted, Al::L);
    }
    if s.deaf {
        g.text(&s.q, q, st, p.text, Al::L);
    } else {
        ui.editing(&s.q, &m.edit, q, st);
    }
    g.rect(r(1.0, 60.0, SEARCH_W - 2.0, 1.0), 0.0, p.line);
    let mut x = X;
    for so in So::ALL {
        let w = g.width(so.name(), txt(13.0)) + 22.0;
        let rc = r(x, 68.0, w, 28.0);
        let (on, hot) = (so == s.only, ui.hit(rc, Act::Only(so), so.name()));
        let h = ui.heat(rc, hot && !on);
        if on {
            g.rect(ui.glide_rect(id("filtro"), rc), 14.0, p.accent);
        } else if h > 0.0 {
            g.fade(h, || g.rect(rc, 14.0, p.up));
        }
        g.text(so.name(), rc, txt(13.0), if on { p.on_accent } else { p.muted.mix(p.text, h) }, Al::C);
        x += w + 4.0;
    }
    g.text(tr("Tab troca"), r(x, 68.0, SEARCH_W - X - 8.0 - x, 28.0), txt(12.0), p.muted, Al::R);
    let mut y = 104.0;

    if s.grid() {
        let cw = (SEARCH_W - 2.0 * X) / COLS as f32;
        let cell = |i: usize| r(X + (i % COLS) as f32 * cw, y + (i / COLS) as f32 * 92.0, cw, 88.0);
        if s.sel < s.found.len() {
            let c = ui.glide_rect(id("grade"), cell(s.sel)).inset(2.0);
            g.rect(c, 8.0, p.up);
            g.stroke(c, 8.0, p.accent, 1.5);
        }
        for (i, f) in s.found.iter().enumerate() {
            let c = cell(i);
            let hot = ui.hit(c, Act::Found(i), f.title.clone());
            let h = ui.heat(c, hot && i != s.sel);
            if h > 0.0 {
                g.fade(h, || g.rect(c.inset(2.0), 8.0, p.up));
            }
            if let Ico::App(k) = &f.icon {
                ui.app_icon(m, k, &f.title, r(c.x + (cw - 36.0) / 2.0, c.y + 13.0, 36.0, 36.0));
            }
            if i == s.sel {
                pin(ui, m, f, i, r(c.right() - 32.0, c.y + 4.0, 28.0, 28.0));
            }
            g.text(&f.title, r(c.x + 8.0, c.y + 56.0, cw - 16.0, 20.0), txt(12.0), p.text, Al::C);
        }
        y += s.found.len().div_ceil(COLS) as f32 * 92.0 + 6.0;
        g.rect(r(X + 8.0, y, SEARCH_W - 2.0 * X - 16.0, 1.0), 0.0, p.line);
        g.text(
            tr("Digite, por exemplo:   “18% de 240”   “timer 10 min”   “projetos”      Botão direito num app: fixar"),
            r(X + 8.0, y + 1.0, SEARCH_W - 2.0 * X - 16.0, 38.0),
            txt(13.0),
            p.muted,
            Al::L,
        );
        return y + 42.0;
    }

    let line = |y: f32| r(X - 4.0, y, SEARCH_W - 2.0 * X + 8.0, 46.0);
    if s.sel < s.found.len() {
        g.rect(ui.glide_rect(id("lista"), line(y + s.sel as f32 * 48.0)), 8.0, p.up);
    }
    for (i, f) in s.found.iter().enumerate() {
        let rc = line(y);
        let hot = ui.hit(rc, Act::Found(i), f.title.clone());
        let on = i == s.sel;
        let h = ui.heat(rc, hot && !on);
        if h > 0.0 {
            g.fade(h, || g.rect(rc, 8.0, p.up));
        }
        let ic = r(X + 8.0, y + 9.0, 28.0, 28.0);
        match &f.icon {
            Ico::App(k) => ui.app_icon(m, k, &f.title, ic),
            Ico::Glyph(c) => g.icon(*c, ic, 18.0, if on { p.accent } else { p.muted }),
        }
        let confirm = on && s.confirm;
        // O resultado de uma conta merece corpo de instrumento.
        let big = matches!(f.act, Do::Copy(_));
        let label = if confirm { tf!("{}? Enter de novo confirma", f.title) } else { f.title.clone() };
        let sty = if big { dial(24.0) } else { txt(15.0) };
        let app = on && matches!(f.act, Do::Launch(_));
        let end = SEARCH_W - X - if app { 126.0 } else { 90.0 };
        let tw = g.width(&label, sty).min(end - (X + 50.0));
        g.text(&label, r(X + 50.0, y, tw + 2.0, 46.0), sty, if confirm { p.alert } else { p.text }, Al::L);
        g.text(&f.sub, r(X + 50.0 + tw + 12.0, y + 1.0, end - (X + 62.0 + tw), 46.0), txt(13.0), p.muted, Al::L);
        if app {
            pin(ui, m, f, i, r(end + 4.0, y + 8.0, 30.0, 30.0));
        }
        if on {
            let t = match f.act {
                Do::Copy(_) => tr("Copiar"),
                Do::Focus(_) => tr("Ir"),
                Do::Run(_) if confirm => tr("Confirmar"),
                Do::Run(_) => tr("Fazer"),
                Do::Theme(_) => tr("Usar"),
                Do::Walls(_) => tr("Ver"),
                Do::Vivo(None) => tr("Desligar"),
                Do::Vivo(_) => tr("Usar"),
                _ => tr("Abrir"),
            };
            g.text(t, r(SEARCH_W - X - 86.0, y, 58.0, 46.0), txt(13.0), p.muted, Al::R);
            g.icon('\u{E751}', r(SEARCH_W - X - 26.0, y, 22.0, 46.0), 13.0, p.muted);
        }
        y += 48.0;
    }
    if s.found.is_empty() {
        let t = match (s.q.trim(), s.only) {
            ("", So::Projetos) => tr("Procurando seus projetos nos discos…").into(),
            ("", _) => tr("Digite o nome, ou parte dele").into(),
            (q, _) => tf!("Nada com “{}” em {}", q, s.only.name()),
        };
        g.text(&t, r(X + 8.0, y, SEARCH_W - 2.0 * X - 16.0, 46.0), txt(14.0), p.muted, Al::L);
        y += 48.0;
    } else if s.found.get(s.sel).is_some_and(|f| crate::search::place(&f.act).is_some()) {
        let rc = r(X + 8.0, y, SEARCH_W - 2.0 * X - 16.0, 30.0);
        g.text(tr("Ctrl+Enter ou botão direito: mostrar na pasta"), rc, txt(12.0), p.muted, Al::L);
        y += 26.0;
    }
    y + 8.0
}

fn pin(ui: &mut Ui, m: &Model, f: &Found, i: usize, rc: R) {
    let Do::Launch(p) = &f.act else { return };
    let (gl, name) = match m.cfg.pinned(p) {
        Some(_) => ('\u{E77A}', tr("Desafixar da barra")),
        None => ('\u{E718}', tr("Fixar na barra")),
    };
    ui.ibtn(rc, gl, 13.0, Act::PinFound(i), name);
}
