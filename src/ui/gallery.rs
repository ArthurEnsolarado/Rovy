//! Galeria de papéis de parede.

use super::panels::field_at;
use super::*;
use crate::papel::{Cat, Onde};
use crate::tf;
use crate::vivo::{self, Encaixe, Pausa, QUADROS, QUALIDADES, VELOCIDADES};

pub const GALLERY_W: f32 = 960.0;
const X: f32 = 24.0;
const W: f32 = GALLERY_W - 2.0 * X;
const COLS: usize = 4;
const GAP: f32 = 12.0;

pub fn draw(ui: &mut Ui, m: &Model, h: f32, scroll: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    // título, busca e categorias ficam parados; só as fotos passam, e nunca por cima deles
    let (mut top, mut end) = (0.0, 0.0);
    ui.scrolled(-scroll, |ui| top = head(ui, m));
    let see = std::mem::replace(&mut ui.see, (top, f32::INFINITY));
    g.clip(r(0.0, top + scroll, GALLERY_W, 1e6), || end = photos(ui, m, h, scroll, top));
    ui.see = see;
    let line = (scroll / 24.0).clamp(0.0, 1.0);
    if line > 0.0 {
        g.fade(line, || g.rect(r(X, top + scroll - 1.0, W, 1.0), 0.0, p.line));
    }
    end
}

/// Uma fileira de escolhas coladas, com o destaque que desliza. Devolve a largura.
pub fn tabs(ui: &mut Ui, x: f32, y: f32, key: &str, all: Vec<(String, bool, Act, String)>) -> f32 {
    let (g, p, sty) = (ui.g, ui.p, txt(13.0).bold());
    let size = |t: &str| (g.width(t, sty) + 26.0).max(40.0);
    let w = all.iter().map(|a| size(&a.0)).sum::<f32>() + 6.0;
    g.rect(r(x, y, w, 34.0), 9.0, p.up);
    let at = |i: usize| r(x + 3.0 + all[..i].iter().map(|a| size(&a.0)).sum::<f32>(), y + 3.0, size(&all[i].0), 28.0);
    if let Some(i) = all.iter().position(|a| a.1) {
        let b = R { w: ui.glide(id((key, "w")), at(i).w), ..ui.hop_rect(id(key), at(i)) };
        g.rect(b, 7.0, p.accent);
    }
    for (i, (label, on, act, say)) in all.iter().enumerate() {
        let k = ui.ease(id((key, i)), 0.0, f32::from(u8::from(*on)), 18.0);
        let hot = ui.hit(at(i), act.clone(), say.clone());
        g.text(label, at(i), sty, p.muted.mix(p.text, ui.heat(at(i), hot)).mix(p.on_accent, k), Al::C);
    }
    w
}

/// As telas em miniatura, com o que está em cada uma: clicar escolhe onde o próximo papel entra.
fn screens(ui: &mut Ui, m: &Model, y: f32) {
    let (g, p, w) = (ui.g, ui.p, &m.walls);
    let many = w.screens.len() > 1;
    // da esquerda para a direita, como estão na mesa; o número é o mesmo de sempre
    let mut row: Vec<(usize, [i32; 4])> = w.screens.iter().copied().enumerate().take(6).collect();
    row.sort_by_key(|(_, q)| (q[0], q[1]));
    let (mut x, h) = (X, 62.0);
    for (i, q) in row {
        let (sw, sh) = ((q[2] - q[0]).max(1) as f32, (q[3] - q[1]).max(1) as f32);
        let rc = r(x, y, (h * sw / sh).clamp(36.0, 150.0), h);
        let own = m.cfg.vivos.iter().find(|v| v.monitor == q).or(m.cfg.vivos.iter().find(|v| v.monitor.is_empty()));
        match w.faces.get(&q).filter(|_| own.is_none() || !m.cfg.esconder_miniaturas) {
            Some(t) => g.image(t, rc, 6.0),
            None => {
                g.rect(rc, 6.0, p.up);
                g.icon(
                    if own.is_some() && m.cfg.esconder_miniaturas { '\u{ED1A}' } else { '\u{E7F4}' },
                    rc,
                    18.0,
                    p.muted,
                );
            }
        }
        g.stroke(rc, 6.0, p.line, 1.0);
        let on = w.at == Onde::Um(q) || w.at != Onde::Um(q) && !matches!(w.at, Onde::Um(_));
        let heat = if many {
            let what = if own.is_some() { tr("um animado") } else { tr("um papel parado") };
            let hot = ui.hit(rc, Act::WallAt(Onde::Um(q)), tf!("Trocar só na tela {}, que está com {}", i + 1, what));
            ui.heat(rc, hot)
        } else {
            0.0
        };
        let k = ui.ease(id(("mesa", i)), 0.0, f32::from(u8::from(on && many)), 16.0).max(heat * 0.5);
        if many {
            // as que não vão receber o papel recuam
            g.rect(rc, 6.0, Col { a: 0.5 * (1.0 - k), ..p.bg });
        }
        if k > 0.0 {
            // solto da imagem: colado nela, um anel escuro some num papel escuro
            g.fade(k, || g.stroke(rc.inset(-6.0), 10.0, p.accent, 3.0));
        }
        if many || own.is_some() {
            let tag = r(rc.x + 5.0, rc.bottom() - 23.0, if own.is_some() && many { 34.0 } else { 18.0 }, 18.0);
            let sure = if on && many { 1.0 } else { 0.0 };
            g.rect(tag, 5.0, Col { a: 0.88, ..p.bg }.mix(p.accent, sure));
            let ink = p.text.mix(p.on_accent, sure);
            if many {
                g.text(&format!("{}", i + 1), R { w: 18.0, ..tag }, txt(12.0).bold(), ink, Al::C);
            }
            if own.is_some() {
                g.icon('\u{E768}', r(tag.right() - 18.0, tag.y, 18.0, 18.0), 9.0, ink);
            }
        }
        x += rc.w + 18.0;
    }

    if many {
        let say = match w.at {
            Onde::Todos => tr("O próximo papel entra em todas as telas").into(),
            Onde::Estender => tr("Uma imagem só, atravessando as telas").into(),
            Onde::Um(q) => {
                let n = w.screens.iter().position(|s| *s == q).map_or(1, |i| i + 1);
                tf!("O próximo papel entra só na tela {}", n)
            }
        };
        g.text(&say, r(x, y, 340.0, 22.0), txt(13.0), p.muted, Al::L);
        let all = vec![
            (
                tr("Todas as telas").into(),
                w.at == Onde::Todos,
                Act::WallAt(Onde::Todos),
                tr("O papel inteiro em cada tela").into(),
            ),
            (
                tr("Estender").into(),
                w.at == Onde::Estender,
                Act::WallAt(Onde::Estender),
                tr("Uma imagem só atravessando todas").into(),
            ),
        ];
        tabs(ui, x, y + 28.0, "onde", all);
    } else {
        g.text(tr("Na sua tela agora"), r(x, y + 20.0, 300.0, 22.0), txt(13.0), p.muted, Al::L);
    }
}

/// Devolve onde as fotos começam.
fn head(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p, w) = (ui.g, ui.p, &m.walls);
    g.text(tr("Papéis de parede"), r(X, 15.0, 190.0, 34.0), txt(20.0).bold(), p.text, Al::L);
    let tab = if w.q.is_empty() { w.cat } else { w.last };
    let have = if w.mine.is_empty() { tr("Baixados").to_string() } else { tf!("Baixados  {}", w.mine.len()) };
    let find = !matches!(tab, Cat::Vivos | Cat::Baixados);
    let all = vec![
        (tr("Descobrir").into(), find, Act::Cat(w.last), tr("Papéis novos, da internet").into()),
        (have, tab == Cat::Baixados, Act::Cat(Cat::Baixados), tr("Os que já estão no PC").into()),
        (tr("Animados").into(), tab == Cat::Vivos, Act::Cat(Cat::Vivos), tr("Vídeo, GIF, YouTube e X").into()),
    ];
    let tw = tabs(ui, X + 196.0, 15.0, "abas", all);
    let fx = X + 196.0 + tw + 14.0;
    field_at(ui, m, r(fx, 14.0, X + W - fx, 36.0), Input::Wall, &w.q, tr("Procurar na internet: totoro, lago…"));
    let mut y = 64.0;
    screens(ui, m, y);

    let act = |ui: &mut Ui, x: &mut f32, label: &str, a: Act| {
        let bw = ui.g.width(label, txt(13.0).bold()) + 26.0;
        *x -= bw;
        ui.button(r(*x, y + 28.0, bw, 34.0), label, a, false);
        *x -= 8.0;
    };
    let mut rx = X + W;
    if tab != Cat::Vivos {
        if !w.items.is_empty() {
            act(ui, &mut rx, tr("Sortear um"), Act::WallRandom);
        }
        if tab == Cat::Baixados {
            act(ui, &mut rx, tr("Abrir pasta"), Act::WallFolder);
        }
    }
    if !m.cfg.papel_original.is_empty() {
        act(ui, &mut rx, tr("Voltar ao meu"), Act::WallBack);
    }
    y += 76.0;

    if find {
        // de que tipo: uma linha só
        let mut x = X;
        for c in Cat::ALL.into_iter().filter(|c| !matches!(c, Cat::Vivos | Cat::Baixados)) {
            let on = w.q.is_empty() && w.cat == c;
            let sty = txt(13.0).bold();
            let cw = g.width(tr(c.name()), sty) + 24.0;
            let rc = r(x, y, cw, 32.0);
            let hot = ui.hit(rc, Act::Cat(c), tr(c.name()));
            let k = ui.ease(id(("cat", c.name())), 0.0, f32::from(u8::from(on)), 16.0);
            let heat = ui.heat(rc, hot);
            if k.max(heat) > 0.0 {
                g.fade(k.max(heat), || g.rect(rc, 7.0, p.up));
            }
            g.text(tr(c.name()), rc, sty, p.muted.mix(p.text, k.max(heat)), Al::C);
            if k > 0.0 {
                let line = r(rc.x + 12.0, rc.bottom() - 4.0, rc.w - 24.0, 2.0);
                g.fade(k, || g.rect(line, 1.0, p.accent));
            }
            x += cw + 2.0;
        }
        return y + 42.0;
    }

    if w.cat == Cat::Vivos && w.q.is_empty() {
        let on = m.vivo().is_some();
        let bw = if on { 262.0 } else { 160.0 };
        let ask = tr("Cole um link: vídeo ou canal do YouTube, X, um site…");
        field_at(ui, m, r(X, y, W - bw - 10.0, 36.0), Input::Vivo, "", ask);
        ui.button(r(X + W - bw, y, 160.0, 36.0), tr("Escolher arquivo…"), Act::VivoFile, !on);
        if on {
            ui.button(r(X + W - 94.0, y, 94.0, 36.0), tr("Desligar"), Act::VivoStop, false);
        }
        y += 46.0;
        // de onde vêm os quadros abaixo: os guardados ou um canal
        let hide = if m.cfg.esconder_miniaturas { tr("Mostrar miniaturas") } else { tr("Esconder miniaturas") };
        let sty = txt(13.0).bold();
        let hw = g.width(hide, sty) + 26.0;
        ui.button(r(X + W - hw, y, hw, 32.0), hide, Act::VivoHide, false);
        let mut right = X + W - hw - 8.0;
        if w.canal.as_ref().is_some_and(|c| m.st.canais.iter().any(|k| k.id == *c)) {
            ui.button(r(right - 100.0, y, 100.0, 32.0), tr("Tirar canal"), Act::CanalDel, false);
            right -= 108.0;
        }
        let mut x = X;
        let tabs = m.st.canais.iter().map(|c| (Some(c.id.clone()), c.nome.as_str()));
        for (i, (id_, name)) in std::iter::once((None, tr("Guardados"))).chain(tabs).enumerate() {
            let cw = (g.width(name, sty) + 26.0).min(180.0);
            if x + cw > right {
                (x, y, right) = (X, y + 38.0, X + W);
            }
            let (rc, on) = (r(x, y, cw, 32.0), w.canal == id_);
            let hot = ui.hit(rc, Act::Canal(id_), name);
            let k = ui.ease(id(("canal", i)), 0.0, f32::from(u8::from(on)), 16.0);
            ui.knob(rc, 7.0, p.up.mix(p.line, ui.heat(rc, hot)).mix(p.accent, k));
            g.text(name, r(x + 10.0, y, cw - 20.0, 32.0), sty, p.text.mix(p.on_accent, k), Al::C);
            x += cw + 7.0;
        }
        return y + 42.0;
    }

    let n = w.mine.len();
    let what = match n {
        0 => String::new(),
        1 => tf!("1 papel, {}", crate::papel::megas(w.bytes)),
        _ => tf!("{} papéis, {} no total. Os mais novos primeiro", n, crate::papel::megas(w.bytes)),
    };
    g.text(&what, r(X, y, W, 22.0), txt(13.0), p.muted, Al::L);
    // por assunto, do que tem mais ao que tem menos
    let mut by: std::collections::BTreeMap<&str, usize> = Default::default();
    w.mine.iter().for_each(|k| *by.entry(crate::papel::assunto(&m.st.papeis, k)).or_default() += 1);
    if by.len() < 2 {
        return y + 28.0;
    }
    let mut by: Vec<_> = by.into_iter().collect();
    by.sort_by_key(|b| (std::cmp::Reverse(b.1), b.0));
    let (mut x, sty) = (X, txt(13.0).bold());
    let all = std::iter::once((None, n)).chain(by.into_iter().map(|b| (Some(b.0.to_string()), b.1)));
    y += 28.0;
    for (pick, many) in all {
        let label = format!("{}  {many}", pick.as_deref().map_or(tr("Todos"), crate::papel::rotulo));
        let cw = g.width(&label, sty) + 24.0;
        if x + cw > X + W {
            break;
        }
        let (rc, on) = (r(x, y, cw, 30.0), w.pasta == pick);
        let hot = ui.hit(rc, Act::Pasta(pick), label.clone());
        let k = ui.ease(id(("pasta", x as i32)), 0.0, f32::from(u8::from(on)), 16.0);
        ui.knob(rc, 7.0, p.up.mix(p.line, ui.heat(rc, hot)).mix(p.accent, k));
        g.text(&label, rc, sty, p.text.mix(p.on_accent, k), Al::C);
        x += cw + 7.0;
    }
    y + 40.0
}

/// O que vem escrito antes das fotos em "Descobrir". Devolve onde terminam.
fn note(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let (g, p, w) = (ui.g, ui.p, &m.walls);
    if w.q.is_empty() && w.cat.tints() {
        let on = m.cfg.papel_nas_cores_do_tema;
        let label = tf!("Só nas cores do tema {}", m.cfg.tema.name());
        let lw = g.width(&label, txt(13.0));
        ui.row(r(X - 6.0, y, lw + 40.0, 28.0), Act::WallTint, &label);
        let (glyph, c) = if on { ('\u{E73A}', p.accent) } else { ('\u{E739}', p.muted) };
        g.icon(glyph, r(X, y, 18.0, 28.0), 15.0, c);
        g.text(&label, r(X + 26.0, y, lw + 4.0, 28.0), txt(13.0), p.text, Al::L);
    } else {
        let what = match w.cat {
            _ if !w.q.is_empty() => match &w.corrigido {
                Some(c) => tf!("Quase nada com “{}”. Mostrando “{}”", w.q, c),
                None => tf!("Resultados de “{}”", w.q),
            },
            Cat::Tema => tf!("Escolhidos para combinar com o {}", m.cfg.tema.name()),
            _ => tr("As fotos mais recentes do Bing, em 4K").into(),
        };
        g.text(&what, r(X, y, W, 28.0), txt(13.0), p.muted, Al::L);
    }
    y + 34.0
}

fn photos(ui: &mut Ui, m: &Model, h: f32, scroll: f32, top: f32) -> f32 {
    let (g, p, w) = (ui.g, ui.p, &m.walls);
    let mut y = top + 4.0;
    let vivos = w.cat == Cat::Vivos && w.q.is_empty();
    let saved = w.cat == Cat::Baixados && w.q.is_empty();
    if vivos {
        y = controls(ui, m, y);
    } else if !saved {
        y = note(ui, m, y);
    }
    if let Some(e) = &w.error {
        g.text(e, r(X, y, W, 26.0), txt(14.0), p.alert, Al::L);
        y += 34.0;
    }
    if w.items.is_empty() && !w.loading && w.error.is_none() {
        let t = match w.cat {
            _ if w.canal.is_some() => tr("Esse canal não tem vídeo recente"),
            _ if vivos => tr("Escolha um vídeo ou GIF do PC, ou cole um link. O que você usar fica guardado aqui."),
            Cat::Baixados if saved => tr("Nada baixado ainda. O que você escolher em Descobrir fica guardado aqui."),
            _ => tr("Nada encontrado. Tente outra palavra."),
        };
        g.text(t, r(X, y, W, 26.0), txt(14.0), p.muted, Al::L);
        y += 34.0;
    }

    let tw = (W - GAP * (COLS - 1) as f32) / COLS as f32;
    let th = tw * 9.0 / 16.0;
    // enquanto carrega, uma fileira vazia segura o lugar
    let ghosts = if w.loading { COLS * if w.items.is_empty() { 4 } else { 1 } } else { 0 };
    for i in 0..w.items.len() + ghosts {
        let rc = r(X + (i % COLS) as f32 * (tw + GAP), y + (i / COLS) as f32 * (th + GAP), tw, th);
        let seen = rc.bottom() > scroll + top && rc.y < scroll + h;
        let Some(it) = w.items.get(i) else {
            if seen {
                g.rect(rc, 7.0, p.up);
            }
            continue;
        };
        let size = if it.size.0 > 0 { format!("{} × {}", it.size.0, it.size.1) } else { String::new() };
        let title = m.st.papeis.get(crate::papel::chave(&it.id)).map(|t| &t.1).filter(|t| saved && !t.is_empty());
        let name = if let Some(t) = title {
            format!("{t}  {}", it.about)
        } else if it.about.is_empty() {
            size.clone()
        } else {
            it.about.clone()
        };
        // a parte escondida atrás do cabeçalho não recebe clique
        let cut = (scroll + top - rc.y).clamp(0.0, rc.h);
        let area = if cut < rc.h { R { y: rc.y + cut, h: rc.h - cut, ..rc } } else { R { h: 0.0, ..rc } };
        let hot = ui.hit(
            area,
            Act::WallUse(i),
            tf!(
                "Usar este papel. {}{}",
                name,
                if !saved && w.mine.contains(crate::papel::chave(&it.id)) { tr(". Já está no PC") } else { "" }
            ),
        );
        let del = r(rc.x + 6.0, rc.y + 6.0, 24.0, 24.0);
        let key = crate::papel::chave(&it.id);
        let using = |c: &String| !c.is_empty() && crate::papel::chave(c) == key;
        // o que está em uso não tem como apagar
        let bin = saved && !w.current.iter().any(using);
        let (drop, say) = match saved {
            true => (Act::WallDel(i), tr("Apagar do PC (vai para a Lixeira)")),
            false => (Act::VivoDel(i), tr("Tirar da lista (o arquivo continua no PC)")),
        };
        let can = bin || vivos && w.canal.is_none();
        let over = can && area.h == rc.h && ui.hit(del, drop, say);
        if !seen {
            continue;
        }
        let veil = vivos && m.cfg.esconder_miniaturas;
        match w.thumbs.get(&it.id) {
            Some(_) | None if veil => {
                g.rect(rc, 7.0, p.up);
                g.icon('\u{ED1A}', rc, 24.0, p.muted);
            }
            Some(t) => {
                // a miniatura que acabou de chegar aparece aos poucos
                let new = ui.ease(id(("foto", &it.id)), 0.0, 1.0, 9.0);
                if new < 1.0 {
                    g.rect(rc, 7.0, p.up);
                }
                g.fade(new, || g.image(t, rc, 7.0));
                g.stroke(rc, 7.0, p.line, 1.0); // papel branco em painel branco ainda tem borda
            }
            None => g.rect(rc, 7.0, p.up),
        }
        let h = ui.heat(rc, hot);
        let busy = w.busy.as_ref().filter(|b| b.0 == it.id).map(|b| b.1);
        let foot = r(rc.x, rc.bottom() - 28.0, rc.w, 28.0);
        if let Some(f) = busy {
            g.rect(rc, 7.0, Col { a: 0.80, ..p.bg });
            let label = if f >= 1.0 || f < 0.0 { tr("Aplicando…").into() } else { tf!("Baixando {:.0}%", f * 100.0) };
            let y = rc.y + th / 2.0 - if f < 0.0 { 12.0 } else { 24.0 };
            g.text(&label, r(rc.x, y, rc.w, 24.0), txt(13.0).bold(), p.text, Al::C);
            if f >= 0.0 {
                ui.ruler(r(rc.x + 30.0, rc.y + th / 2.0 + 6.0, rc.w - 60.0, 9.0), f, 21, p.accent);
            }
        } else if vivos {
            // sem miniatura ainda, o nome é tudo o que há: fica à vista, a não ser que peçam segredo
            g.fade(if veil { h } else { 1.0 }, || {
                g.clip(foot, || g.rect(rc, 7.0, Col { a: 0.86, ..p.bg }));
                g.text(&name, r(foot.x + 8.0, foot.y, foot.w - 16.0, foot.h), txt(12.0), p.text, Al::L);
            });
        } else if h > 0.0 && !name.is_empty() {
            // o rodapé sobe de dentro da foto
            let dy = foot.h * (1.0 - h);
            g.clip(foot, || {
                g.clip(R { y: foot.y + dy, ..foot }, || g.rect(rc, 7.0, Col { a: 0.90, ..p.bg }));
                g.text(&name, r(foot.x + 8.0, foot.y + dy, foot.w - 16.0, foot.h), txt(12.0), p.text, Al::L);
            });
        }
        let on = match w.at {
            _ if vivos && matches!(w.at, Onde::Um(_)) => m.vivo().is_some_and(|v| v.fonte == it.id),
            _ if vivos => m.cfg.vivos.iter().any(|v| v.fonte == it.id),
            Onde::Um(q) => w.screens.iter().position(|s| *s == q).and_then(|i| w.current.get(i)).is_some_and(using),
            _ => w.current.iter().any(using),
        };
        if on || h > 0.0 {
            g.fade(if on { 1.0 } else { h }, || g.stroke(rc.inset(-2.0), 9.0, p.accent, if on { 3.0 } else { 2.0 }));
        }
        if !vivos && !saved && w.mine.contains(key) && busy.is_none() {
            let b = r(rc.x + 6.0, rc.y + 6.0, 46.0, 22.0);
            g.rect(b, 6.0, Col { a: 0.88, ..p.bg });
            g.text(tr("No PC"), b, txt(12.0).bold(), p.text, Al::C);
        }
        if can && (h > 0.0 || over) {
            let k = h.max(f32::from(u8::from(over)));
            g.fade(k, || {
                g.rect(del, 6.0, if over { p.alert } else { Col { a: 0.90, ..p.bg } });
                g.icon('\u{E711}', del, 10.0, if over { p.bg } else { p.text });
            });
        }
        if on {
            let b = r(rc.right() - 30.0, rc.y + 6.0, 24.0, 24.0);
            g.rect(b, 6.0, p.accent);
            g.icon('\u{E73E}', b, 13.0, p.on_accent);
        }
    }
    y += (w.items.len() + ghosts).div_ceil(COLS) as f32 * (th + GAP) + 4.0;
    let from = match w.cat {
        _ if !w.q.is_empty() => tr("Do Wallhaven, do Danbooru e do Wikimedia Commons, só conteúdo livre."),
        Cat::Anime => tr("Do Wallhaven e do Danbooru, só conteúdo livre."),
        Cat::Natureza | Cat::Cidade => tr("Do Wallhaven e do Wikimedia Commons."),
        Cat::Espaco => tr("Do Wallhaven e da NASA."),
        Cat::Pinturas => tr("Do Wallhaven e do Museu de Arte de Cleveland, em domínio público."),
        Cat::Dia => tr("Fotos do Bing, para uso como papel de parede."),
        Cat::Baixados => "",
        Cat::Vivos => {
            tr("Links tocam pela internet: o site sabe que você abriu. Os do X passam pelo vxtwitter e ficam no PC.")
        }
        _ => tr("Imagens do wallhaven.cc, só conteúdo livre."),
    };
    if !w.loading {
        g.text(from, r(X, y, W, 22.0), txt(12.0), p.muted, Al::L);
    }
    (y + 26.0).max(560.0)
}

/// Uma escolha entre poucas, com o rótulo em cima.
fn choice(ui: &mut Ui, at: (f32, f32), title: &str, all: &[(String, bool, Ajuste)], able: bool) {
    let (g, p, sty) = (ui.g, ui.p, txt(13.0).bold());
    let (x, y) = at;
    g.text(title, r(x, y, 440.0, 20.0), txt(12.0), p.muted, Al::L);
    let size = |t: &str| (g.width(t, sty) + 22.0).max(40.0);
    let y = y + 22.0;
    g.rect(r(x, y, all.iter().map(|a| size(&a.0)).sum::<f32>() + 6.0, 32.0), 8.0, p.up);
    let place =
        |i: usize| r(x + 3.0 + all[..i].iter().map(|a| size(&a.0)).sum::<f32>(), y + 3.0, size(&all[i].0), 26.0);
    if let Some(i) = all.iter().position(|a| a.1).filter(|_| able) {
        let rc = place(i);
        let b = R { w: ui.glide(id((title, "w")), rc.w), ..ui.hop_rect(id(title), rc) };
        g.rect(b, 6.0, p.accent);
    }
    for (i, (label, on, a)) in all.iter().enumerate() {
        let rc = place(i);
        let k = ui.ease(id((title, label)), 0.0, f32::from(u8::from(*on && able)), 18.0);
        let heat = if able {
            let hot = ui.hit(rc, Act::VivoSet(*a), format!("{title}: {label}"));
            ui.heat(rc, hot)
        } else {
            0.0
        };
        let c = p.muted.mix(p.text, heat).mix(p.on_accent, k);
        g.text(label, rc, sty, if able { c } else { Col { a: 0.45, ..p.muted } }, Al::C);
    }
}

/// Os ajustes do papel animado que está tocando. Devolve onde terminam.
fn controls(ui: &mut Ui, m: &Model, mut y: f32) -> f32 {
    let Some(v) = m.vivo() else { return y };
    let (g, p) = (ui.g, ui.p);
    let all = m.st.canais.iter().flat_map(|c| &c.videos).chain(&m.st.vivos);
    let name = all.into_iter().find(|s| s.fonte == v.fonte).map(|s| s.nome.clone()).unwrap_or_default();
    let name = if name.is_empty() { vivo::nome(&v.fonte) } else { name };
    let opening = m.walls.opening.as_ref() == Some(&v.fonte);
    let half = W / 2.0;
    let now = match m.walls.baixando {
        n @ 1..100 if opening => tf!("Baixando… {}%", n),
        _ if opening => tr("Abrindo…").into(),
        _ => tr("Ligado agora").into(),
    };
    g.text(&now, r(X, y, 300.0, 18.0), txt(12.0), p.muted, Al::L);
    g.text(&name, r(X, y + 18.0, half - 20.0, 24.0), txt(15.0).bold(), p.text, Al::L);
    let (caps, vel) = vivo::ler(&v.fonte).map(|f| f.aceita()).map_or((false, false), |a| (a.0, a.1));
    if vel {
        let (glyph, say) = if v.volume == 0 {
            ('\u{E74F}', tr("Ligar o som do papel"))
        } else {
            ('\u{E995}', tr("Tirar o som do papel"))
        };
        ui.ibtn(r(X + half, y + 8.0, 32.0, 32.0), glyph, 16.0, Act::VivoMute, say);
        let bar = r(X + half + 44.0, y + 19.0, half - 110.0, 10.0);
        ui.slider(bar, v.volume as f32 / 100.0, 41, Act::VivoVol, tr("Volume do papel"));
        let n = if v.volume == 0 { tr("Mudo").into() } else { format!("{}%", v.volume) };
        g.text(&n, r(X + W - 56.0, y + 12.0, 56.0, 24.0), dial(14.0), p.text, Al::R);
    } else {
        g.text(tr("GIF não tem som"), r(X + half, y + 12.0, half, 24.0), txt(13.0), p.muted, Al::L);
    }
    y += 54.0;
    let l = |s: &str| s.to_string();
    let speed = |n: u32| format!("{}×", f64::from(n) / 100.0).replace('.', crate::idioma::ponto());
    let set: Vec<_> = VELOCIDADES.iter().map(|n| (speed(*n), v.velocidade == *n, Ajuste::Velocidade(*n))).collect();
    choice(ui, (X, y), tr("Velocidade"), &set, true);
    let rate = |n: u32| if n == 0 { l(tr("Original")) } else { n.to_string() };
    let set: Vec<_> = QUADROS.iter().map(|n| (rate(*n), v.quadros == *n, Ajuste::Quadros(*n))).collect();
    let t = if caps { tr("Máximo de quadros por segundo") } else { tr("Quadros por segundo: quem decide é o site") };
    choice(ui, (X + half, y), t, &set, caps);
    y += 64.0;
    let set: Vec<_> = QUALIDADES
        .iter()
        .zip([tr("Total"), tr("Alta"), tr("Média"), tr("Leve")])
        .map(|(n, s)| (l(s), v.qualidade == *n, Ajuste::Qualidade(*n)))
        .collect();
    choice(ui, (X, y), tr("Qualidade"), &set, true);
    let set = [(Encaixe::Encher, tr("Encher")), (Encaixe::Inteiro, tr("Inteiro")), (Encaixe::Esticar, tr("Esticar"))]
        .map(|(e, s)| (l(s), v.encaixe == e, Ajuste::Encaixe(e)));
    choice(ui, (X + half, y), tr("Na tela"), &set, true);
    y += 64.0;
    let set = [
        (Pausa::Coberto, tr("Coberto ou em jogo")),
        (Pausa::Janela, tr("Com janela aberta")),
        (Pausa::Nunca, tr("Nunca")),
    ]
    .map(|(e, s)| (l(s), v.pausa == e, Ajuste::Pausa(e)));
    choice(ui, (X, y), tr("Pausar"), &set, true);
    let hint = match v.pausa {
        Pausa::Coberto => tr("Parado, ele não gasta vídeo nem processador."),
        Pausa::Janela => tr("Só anda com a área de trabalho livre."),
        Pausa::Nunca => tr("Anda até com um jogo aberto. Gasta mais."),
    };
    g.text(hint, r(X, y + 56.0, half, 20.0), txt(12.0), p.muted, Al::L);
    let set = [(0, tr("Nunca")), (15, "15 min"), (30, "30 min"), (60, tr("1 hora")), (1440, tr("1 dia"))]
        .map(|(n, s)| (l(s), m.cfg.trocar_animado == n, Ajuste::Troca(n)));
    choice(ui, (X + half, y), tr("Trocar sozinho"), &set, true);
    y += 88.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y + 14.0
}
