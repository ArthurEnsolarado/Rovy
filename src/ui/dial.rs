//! O mostrador central. Fechado, mostra a hora ou o que estiver acontecendo.
//! Aberto, mostra o dia inteiro e o calendário.

use super::*;
use crate::gfx::Img;
use crate::tf;
use chrono::{Duration as Days, Timelike};
use std::sync::Arc;

#[derive(Default)]
struct Face {
    icon: Option<char>,
    cover: Option<Arc<Img>>,
    a: String,
    b: String,
    num: String,
    /// (fração, traços)
    ruler: Option<(f32, usize)>,
    act: Option<Act>,
    alert: bool,
    /// Um relógio de ponteiros no lugar do ícone.
    clock: bool,
    /// A música mora aqui: capa, nome ou verso, o som em pixels e a hora.
    song: bool,
    /// Verso de música: a pílula acompanha o tamanho dele sem quicar e nada pula.
    verse: bool,
}

/// Um relógio de ponteiros. Pequeno, só os ponteiros; grande, com marcas, segundos e os
/// compromissos das próximas 12 horas na beirada.
fn clock(ui: &Ui, m: &Model, cx: f32, cy: f32, rad: f32) {
    let (g, p) = (ui.g, ui.p);
    let big = rad > 20.0;
    let secs = m.now.num_seconds_from_midnight();
    let at = |turn: f32, k: f32| {
        let (s, c) = (turn * std::f32::consts::TAU).sin_cos();
        (cx + s * rad * k, cy - c * rad * k)
    };
    g.dot(cx, cy, rad, p.line);
    g.dot(cx, cy, rad - if big { 1.5 } else { 1.2 }, p.up);
    if big {
        for i in 0..12 {
            let t = i as f32 / 12.0;
            let main = i % 3 == 0;
            g.line(
                at(t, if main { 0.76 } else { 0.83 }),
                at(t, 0.9),
                if main { p.text } else { p.muted },
                if main { 2.2 } else { 1.2 },
            );
        }
        let now = m.now.naive_local();
        for (e, _) in m.events_on(now.date()).iter().filter(|e| !e.0.all_day && e.0.start >= now) {
            let ahead = (e.start - now).num_minutes();
            if ahead < 12 * 60 {
                let (x, y) = at((e.start.num_seconds_from_midnight() % 43_200) as f32 / 43_200.0, 0.64);
                g.dot(x, y, 2.6, p.accent);
            }
        }
    }
    let (hour, min) = ((secs % 43_200) as f32 / 43_200.0, (secs % 3600) as f32 / 3600.0);
    let k = if big { 1.0 } else { 0.55 };
    g.line(at(hour, -0.08), at(hour, 0.48), p.text, 3.6 * k);
    g.line(at(min, -0.08), at(min, 0.72), p.text, 2.6 * k);
    if big {
        // o segundo salta e assenta, como num relógio de quartzo
        let s = ui.bounce(id(("segundo", m.now.date_naive())), secs as f32) / 60.0;
        g.line(at(s, -0.16), at(s, 0.8), p.accent, 1.3);
        g.dot(cx, cy, 3.4, p.accent);
    }
}

/// O que mostrar fechado, do mais urgente para o menos.
fn face(m: &Model, hint: Option<&str>, player: bool) -> Face {
    let time = m.now.format("%H:%M").to_string();
    if let Some((f, _)) = &m.flash {
        return match f.clone() {
            Flash::Volume => Face {
                icon: Some(super::bar::volume_icon(m)),
                num: if m.mute { "mudo".into() } else { format!("{:.0}", m.vol * 100.0) },
                ruler: Some((if m.mute { 0.0 } else { m.vol }, 33)),
                ..Default::default()
            },
            Flash::Code(c) => Face {
                icon: Some('\u{E72E}'),
                b: tr("Clique para copiar").into(),
                num: c.clone(),
                act: Some(Act::Code(c)),
                ..Default::default()
            },
            Flash::Copied => Face { icon: Some('\u{E73E}'), a: tr("Copiado").into(), ..Default::default() },
            Flash::Message(n) => Face {
                icon: Some('\u{E8BD}'),
                a: if n.title.is_empty() { n.app } else { n.title },
                b: n.body,
                ..Default::default()
            },
            Flash::Due(t) => Face {
                icon: Some('\u{EA8F}'),
                a: t,
                num: time,
                act: Some(Act::Panel(Panel::Tarefas)),
                alert: true,
                ..Default::default()
            },
            Flash::TimerDone { focus, what } => Face {
                icon: Some('\u{E916}'),
                a: if !what.is_empty() {
                    tf!("Fim do foco: {}", what)
                } else if focus {
                    tr("Foco concluído, hora da pausa").into()
                } else {
                    tr("O tempo acabou").into()
                },
                num: time,
                act: Some(Act::TimerStop),
                alert: true,
                ..Default::default()
            },
            Flash::Device(n, b) => Face {
                icon: Some('\u{E7F6}'),
                a: n,
                b: if b.is_none() { tr("Conectado").into() } else { String::new() },
                num: b.map(|b| format!("{b}%")).unwrap_or_default(),
                ruler: b.map(|b| (b as f32 / 100.0, 13)),
                ..Default::default()
            },
            Flash::Stashed(n) => Face {
                icon: Some('\u{E7B8}'),
                a: if n == 1 { tr("Arquivo guardado aqui").into() } else { tf!("{} arquivos guardados aqui", n) },
                ..Default::default()
            },
            Flash::Info(s) => Face { a: s, ..Default::default() },
        };
    }
    if let Some(h) = hint {
        return Face { a: h.into(), num: time, ..Default::default() };
    }
    if let Some(e) = m.next_event(Days::minutes(30)) {
        let min = (e.start - m.now.naive_local()).num_seconds().div_euclid(60)
            + i64::from((e.start - m.now.naive_local()).num_seconds() % 60 > 0);
        return Face {
            icon: Some('\u{E787}'),
            a: e.title.clone(),
            b: tf!("em {}\u{A0}min", min),
            num: time,
            ..Default::default()
        };
    }
    if let Some(t) = &m.timer {
        let left = t.left();
        return Face {
            icon: Some(if t.since.is_some() { '\u{E916}' } else { '\u{E769}' }),
            b: if !t.what.is_empty() {
                t.what.clone()
            } else if t.focus {
                tr("Foco").into()
            } else {
                String::new()
            },
            num: count(left.as_secs()),
            ruler: Some((1.0 - left.as_secs_f32() / t.total.as_secs_f32().max(1.0), 25)),
            ..Default::default()
        };
    }
    // pausada, continua à mão
    if let Some(md) = m.media.as_ref().filter(|x| x.playing || m.cfg.musica_na_barra && !player) {
        let verse = m.lyric_at().is_some() && md.playing;
        let lyric = m.lyric().filter(|_| md.playing);
        if player {
            // a música já está na barra: aqui, só o verso ou a hora
            return match m.lyric_at() {
                Some(_) => Face { a: lyric.unwrap_or("♪").into(), num: time, verse: true, ..Default::default() },
                None => idle(m, time),
            };
        }
        return Face {
            icon: md.cover.is_none().then_some('\u{E8D6}'),
            cover: md.cover.clone(),
            a: if verse { lyric.unwrap_or("♪") } else { &md.title }.into(),
            b: if verse { String::new() } else { md.artist.clone() },
            num: time,
            song: true,
            verse,
            ..Default::default()
        };
    }
    idle(m, time)
}

fn idle(m: &Model, time: String) -> Face {
    let d = m.now.date_naive();
    Face {
        b: format!("{} {} {}", first(weekday(d), 3), d.day(), first(month(d), 3)),
        num: time,
        clock: true,
        ..Default::default()
    }
}

const NUM: Sty = Sty { f: Fam::Dial, s: 17.0, w: 600 };
const A: Sty = Sty { f: Fam::Text, s: 13.0, w: 600 };
const B: Sty = txt(13.0);

pub struct Size {
    /// Largura que o mostrador fechado quer ter.
    pub closed_w: f32,
    /// Altura do mostrador aberto.
    pub open_h: f32,
}

/// `open` vai de 0 a 1; `w` é a largura atual (animada) do mostrador fechado.
pub fn draw(ui: &mut Ui, m: &Model, hint: Option<&str>, open: f32, w: f32, open_h: f32) -> Size {
    let f = face(m, hint, super::player::room(m, ui.screen.0).is_some());
    let lead = if f.icon.is_some() || f.cover.is_some() || f.clock { 28.0 } else { 0.0 };
    let gap = |w: f32| if w > 0.0 { w + 10.0 } else { 0.0 };
    let rw = f.ruler.map(|x| x.1 as f32 * 4.0).unwrap_or(0.0);
    let nw = ui.g.width(&f.num, NUM);
    // anterior, tocar e próxima; com letra, o verso fica com o lugar e eles só vêm com o mouse
    let kw = if f.song && !f.verse { KEYS } else { 0.0 };
    let ew = if f.song { super::player::PX_W } else { 0.0 };
    let room = DIAL_W - 20.0 - 32.0 - lead - gap(rw) - gap(nw) - gap(kw) - gap(ew);
    let aw = ui.g.width(&f.a, A).min(if f.b.is_empty() { room } else { room * 0.62 });
    // o verso curto guarda o lugar dos botões, que aparecem com o mouse
    let aw = if f.song && f.verse { aw.max(KEYS) } else { aw };
    let bw = ui.g.width(&f.b, B).min((room - gap(aw)).max(0.0));
    let want = (32.0 + lead + gap(aw) + gap(bw) + gap(kw) + gap(ew) + gap(rw) + gap(nw) - 10.0).max(120.0);

    let e = open;
    let lerp = |a: f32, b: f32| a + (b - a) * e;
    let (sw, sh) = (lerp(w, DIAL_W), lerp(PLATE_H, open_h));
    let x = (DIAL_W - sw) / 2.0;
    ui.surface(r(x, -30.0, sw, sh + 30.0), lerp(10.0, 18.0));

    if e < 0.5 {
        let g = ui.g;
        let act = f.act.clone().unwrap_or(Act::Panel(Panel::Agenda));
        ui.hit(r(x, 0.0, sw, PLATE_H), act, tr("Mostrador"));
        let p = ui.p;
        // cada assunto novo (música, aviso, dica) sobe para o lugar
        let new = ui.ease(id((&f.a, &f.b, f.icon)), 0.0, 1.0, if f.verse { 18.0 } else { 13.0 });
        if let Some(md) = m.media.as_ref().filter(|_| f.song) {
            song(ui, m, md, &f, (x, sw, nw, aw, bw), new, 1.0 - e * 2.0);
        } else if f.verse {
            // preso às bordas da pílula: a hora desliza com ela, e o verso é revelado
            let end = x + sw - 16.0 - nw;
            g.fade(1.0 - e * 2.0, || {
                g.clip(r(x + 14.0, 0.0, (end - x - 22.0).max(0.0), PLATE_H), || {
                    g.fade(new, || g.text(&f.a, r(x + 16.0, 0.0, aw + 1.0, PLATE_H), A, p.text, Al::L));
                });
                g.text(&f.num, r(end, 0.0, nw + 2.0, PLATE_H), NUM, p.text, Al::L);
            });
        }
        g.clip(r(x, 0.0, sw, PLATE_H), || {
            if f.verse || f.song {
                return;
            }
            g.fade((1.0 - e * 2.0) * new, || {
                g.shift(0.0, (1.0 - new) * 11.0, || {
                    let mut cx = (DIAL_W - want) / 2.0 + 16.0;
                    let row = |x: f32, w: f32| r(x, 0.0, w, PLATE_H);
                    if f.clock {
                        clock(ui, m, cx + 7.0, PLATE_H / 2.0, 10.0);
                    } else if let Some(c) = &f.cover {
                        g.image(c, r(cx - 4.0, 5.0, 24.0, 24.0), 5.0);
                    } else if let Some(i) = f.icon {
                        g.icon(i, row(cx - 3.0, 22.0), 16.0, if f.alert { p.alert } else { p.accent });
                    }
                    cx += lead;
                    g.text(&f.a, row(cx, aw + 1.0), A, p.text, Al::L);
                    cx += gap(aw);
                    g.text(&f.b, row(cx, bw + 1.0), B, p.muted, Al::L);
                    cx += gap(bw);
                    if let Some((v, n)) = f.ruler {
                        ui.ruler(r(cx, 11.0, rw - 4.0, 12.0), v, n, p.accent);
                        cx += gap(rw);
                    }
                    g.text(&f.num, row(cx, nw + 2.0), NUM, p.text, Al::L);
                })
            });
        });
    }
    let mut h = open_h;
    if e > 0.0 {
        let g = ui.g;
        g.clip(r(x, 0.0, sw, sh), || {
            g.fade(((e - 0.4) / 0.6).clamp(0.0, 1.0), || h = opened(ui, m));
        });
        if e < 0.9 {
            ui.hits.retain(|h| matches!(h.act, Act::Code(_)));
        }
    }
    Size { closed_w: want, open_h: h }
}

const KEYS: f32 = 84.0;

/// A pílula com música. Tudo preso às bordas dela: a largura muda e nada pula.
fn song(
    ui: &mut Ui,
    m: &Model,
    md: &Media,
    f: &Face,
    (x, sw, nw, aw, bw): (f32, f32, f32, f32, f32),
    new: f32,
    seen: f32,
) {
    let (g, p) = (ui.g, ui.p);
    let end = x + sw - 16.0 - nw;
    let px = end - 12.0 - super::player::PX_W;
    // da capa aos pixels é a música; o resto é a hora
    let mine = r(x, 0.0, (end - 6.0 - x).max(0.0), PLATE_H);
    let hot = ui.hit(mine, Act::Music, tr("Música"));
    let heat = ui.heat(r(-9.0, 0.0, 1.0, 1.0), hot);
    let keys = if f.verse { heat } else { 1.0 };
    let (tx, stop) = (x + 44.0, px - 10.0 - (KEYS + 6.0) * keys);
    g.fade(seen, || {
        match &f.cover {
            Some(c) => g.image(c, r(x + 12.0, 5.0, 24.0, 24.0), 5.0),
            None => _ = g.icon('\u{E8D6}', r(x + 13.0, 0.0, 22.0, PLATE_H), 16.0, p.accent),
        }
        g.clip(r(tx, 0.0, (stop - tx).max(0.0), PLATE_H), || {
            g.fade(new, || {
                g.shift(0.0, if f.verse { 0.0 } else { (1.0 - new) * 9.0 }, || {
                    g.text(&f.a, r(tx, 0.0, aw + 1.0, PLATE_H), A, p.text, Al::L);
                    g.text(&f.b, r(tx + aw + 10.0, 0.0, bw + 1.0, PLATE_H), B, p.muted, Al::L);
                })
            })
        });
        super::player::pixels(ui, m, px, PLATE_H / 2.0);
        g.text(&f.num, r(end, 0.0, nw + 2.0, PLATE_H), NUM, p.text, Al::L);
    });
    if keys > 0.02 {
        let (gl, name) = super::player::play_glyph(md);
        let all = [
            ('\u{E892}', MediaCmd::Prev, tr("Anterior")),
            (gl, MediaCmd::Toggle, name),
            ('\u{E893}', MediaCmd::Next, tr("Próxima")),
        ];
        g.fade(seen * keys, || {
            for (i, (gl, cmd, name)) in all.into_iter().enumerate() {
                ui.ibtn(r(stop + 6.0 + i as f32 * 28.0, 3.0, 28.0, 28.0), gl, 12.5, Act::Media(cmd), name);
            }
        });
    }
}

const PAD: f32 = 22.0;
const W: f32 = DIAL_W - 2.0 * PAD;

fn opened(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let d = m.now.date_naive();
    clock(ui, m, PAD + 46.0, 62.0, 46.0);
    let (x, w) = (PAD + 112.0, W - 112.0);
    g.text(&m.now.format("%H:%M").to_string(), r(x, 12.0, 160.0, 56.0), dial(48.0), p.text, Al::L);
    ui.row(r(x - 8.0, 70.0, w + 16.0, 28.0), Act::Panel(Panel::Agenda), tr("Abrir a agenda"));
    g.text(&day_name(d), r(x, 73.0, w, 22.0), txt(15.0).bold(), p.text, Al::L);
    let sub = r(x + 130.0, 32.0, w - 130.0, 22.0);
    match &m.weather {
        Some(we) => {
            let t = format!("{:.0}°", we.temp);
            let tw = g.width(&t, dial(18.0));
            let area = r(sub.right() - tw - 34.0, 28.0, tw + 42.0, 30.0);
            ui.row(area, Act::Panel(Panel::Clima), tf!("Ver o clima: {}", weather_text(we.code)));
            ui.weather_icon(we.code, r(sub.right() - tw - 28.0, 33.0, 20.0, 20.0));
            g.text(&t, sub, dial(18.0), p.text, Al::R);
        }
        None => {
            ui.row(r(sub.right() - 122.0, 28.0, 130.0, 30.0), Act::Panel(Panel::Clima), tr("Escolher a cidade"));
            g.text(tr("Escolher cidade…"), sub, B, p.muted, Al::R);
        }
    }
    let mut y = 124.0;
    let rule = |y: &mut f32| {
        g.rect(r(PAD, *y, W, 1.0), 0.0, p.line);
        *y += 13.0;
    };

    rule(&mut y);
    g.text(&tf!("{} de {}", month(m.month), m.month.year()), r(PAD, y, W, 24.0), txt(15.0).bold(), p.text, Al::L);
    ui.ibtn(r(PAD + W - 60.0, y - 3.0, 30.0, 30.0), '\u{E76B}', 12.0, Act::Month(-1), tr("Mês anterior"));
    ui.ibtn(r(PAD + W - 28.0, y - 3.0, 30.0, 30.0), '\u{E76C}', 12.0, Act::Month(1), tr("Próximo mês"));
    y = super::panels::grid(ui, m, PAD, y + 32.0, W, 30.0) + 10.0;

    // com o player na barra ou na própria pílula, repeti-lo aqui só ocupava o lugar do calendário
    let away = super::player::room(m, ui.screen.0).is_none()
        && !(m.cfg.musica_no_centro && super::player::center(m, ui.screen.0));
    if let Some(md) = m.media.as_ref().filter(|_| away) {
        rule(&mut y);
        let c = r(PAD, y, 64.0, 64.0);
        match &md.cover {
            Some(i) => g.image(i, c, 8.0),
            None => {
                g.rect(c, 8.0, p.up);
                g.icon('\u{E8D6}', c, 24.0, p.muted);
            }
        }
        let (x, w) = (PAD + 78.0, W - 78.0);
        g.text(&md.title, r(x, y, w - 116.0, 20.0), txt(15.0).bold(), p.text, Al::L);
        g.text(&md.artist, r(x, y + 20.0, w - 116.0, 18.0), B, p.muted, Al::L);
        let bx = PAD + W - 108.0;
        ui.ibtn(r(bx, y, 34.0, 34.0), '\u{E892}', 14.0, Act::Media(MediaCmd::Prev), tr("Anterior"));
        let play = r(bx + 37.0, y, 34.0, 34.0);
        let (gl, name) = if md.playing { ('\u{E769}', tr("Pausar")) } else { ('\u{E768}', tr("Tocar")) };
        let hot = ui.hit(play, Act::Media(MediaCmd::Toggle), name);
        ui.knob(play, 17.0 / ui.skin.look.round().max(0.1), p.accent.mix(p.text, 0.35 * ui.heat(play, hot)));
        g.icon(gl, play, 14.0, p.on_accent);
        ui.ibtn(r(bx + 74.0, y, 34.0, 34.0), '\u{E893}', 14.0, Act::Media(MediaCmd::Next), tr("Próxima"));
        if md.dur > 0.0 {
            let now = md.now();
            g.text(&count(now as u64), r(x, y + 46.0, 40.0, 18.0), dial(12.0), p.muted, Al::L);
            g.text(&count(md.dur as u64), r(PAD + W - 44.0, y + 46.0, 44.0, 18.0), dial(12.0), p.muted, Al::R);
            ui.slider(r(x + 44.0, y + 50.0, w - 92.0, 10.0), now / md.dur, 49, Act::Seek, tr("Posição da música"));
        }
        y += 76.0;
        if !m.lyrics.is_empty() {
            // lugar fixo: verso curto, longo ou pausa não mexem na altura
            let l = m.lyric().unwrap_or("♪");
            let new = ui.ease(id(("verso", m.lyric_at())), 0.0, 1.0, 12.0);
            g.fade(new, || g.text(l, r(PAD, y - 3.0 + 6.0 * (1.0 - new), W, 22.0), txt(15.0), p.accent, Al::L));
            y += 28.0;
        }
    }

    rule(&mut y);
    y = timer(ui, m, PAD, y, W) + 14.0;

    let now = m.now.naive_local();
    let other = m.day != d;
    let list = m.events_on(m.day);
    let next: Vec<_> = list.iter().filter(|e| other || e.0.end > now || e.0.all_day).take(3).collect();
    let mut todos: Vec<_> = m.st.todos.iter().enumerate().filter(|t| !t.1.done).collect();
    // as que têm hora vêm antes, da mais próxima para a mais distante
    todos.sort_by_key(|t| t.1.at.unwrap_or(chrono::NaiveDateTime::MAX));
    todos.truncate(3);
    // numa tela baixa entra o que couber: o que passasse do fim não teria como ser visto
    let (floor, row) = (ui.screen.1 - 24.0, 28.0);
    let mut left = ((floor - y - 21.0 - if other { row } else { 0.0 }) / row).max(0.0) as usize;
    let next: Vec<_> = next.into_iter().take(left).collect();
    left -= next.len();
    todos.truncate(left);
    if other || !next.is_empty() || !todos.is_empty() {
        rule(&mut y);
        if other {
            let t = if next.is_empty() { tr("nada marcado") } else { "" };
            g.text(&day_name(m.day), r(PAD, y, W, 20.0), txt(14.0).bold(), p.text, Al::L);
            g.text(t, r(PAD, y, W, 20.0), B, p.muted, Al::R);
            y += 28.0;
        }
        for (e, _) in next {
            let t = if e.all_day { tr("dia todo").into() } else { e.start.format("%H:%M").to_string() };
            ui.row(r(PAD - 8.0, y - 3.0, W + 16.0, 26.0), Act::Panel(Panel::Agenda), tr("Abrir a agenda"));
            g.text(&t, r(PAD, y, 58.0, 20.0), dial(14.0), p.accent, Al::L);
            g.text(&e.title, r(PAD + 64.0, y, W - 64.0, 20.0), txt(14.0), p.text, Al::L);
            y += 28.0;
        }
        for (i, t) in todos {
            ui.row(r(PAD - 8.0, y - 3.0, W + 16.0, 26.0), Act::Todo(i), tf!("Concluir: {}", t.text));
            g.icon('\u{E739}', r(PAD, y, 20.0, 20.0), 15.0, p.muted);
            let when = t.at.map(|a| when(a, m.now.naive_local())).unwrap_or_default();
            let c = if t.late(m.now.naive_local()) { p.alert } else { p.muted };
            g.text(&t.text, r(PAD + 64.0, y, W - 170.0, 20.0), txt(14.0), p.text, Al::L);
            g.text(&when, r(PAD + W - 100.0, y, 100.0, 20.0), dial(13.0), c, Al::R);
            y += 28.0;
        }
        y += 8.0;
    }

    let left = ((floor - y - 21.0) / row).max(0.0) as usize;
    if !m.st.stash.is_empty() && left > 0 {
        rule(&mut y);
        for (i, s) in m.st.stash.iter().enumerate().rev().take(left.min(4)) {
            let name = s.rsplit('\\').next().unwrap_or(s);
            ui.row(r(PAD - 8.0, y - 3.0, W - 18.0, 26.0), Act::Stash(i), tf!("Abrir ou arrastar {}", name));
            g.icon('\u{E8A5}', r(PAD, y, 20.0, 20.0), 15.0, p.muted);
            g.text(name, r(PAD + 28.0, y, W - 60.0, 20.0), txt(14.0), p.text, Al::L);
            ui.ibtn(r(PAD + W - 20.0, y - 3.0, 26.0, 26.0), '\u{E711}', 11.0, Act::StashDel(i), tr("Tirar daqui"));
            y += 28.0;
        }
        y += 8.0;
    }

    let left = ((floor - y - 13.0) / 44.0).max(0.0) as usize;
    if !m.notifs.is_empty() && left > 0 {
        rule(&mut y);
        for n in m.notifs.iter().take(left.min(3)) {
            let head =
                if n.title.is_empty() || n.title == n.app { n.app.clone() } else { format!("{}: {}", n.app, n.title) };
            g.text(&head, r(PAD, y, W, 18.0), txt(13.0).bold(), p.text, Al::L);
            g.text(&n.body.replace('\n', " "), r(PAD, y + 18.0, W, 18.0), B, p.muted, Al::L);
            y += 44.0;
        }
    }
    y + 2.0
}

/// Timer rodando, ou os botões para começar um.
pub fn timer(ui: &mut Ui, m: &Model, x: f32, y: f32, w: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    // um dá lugar ao outro: os botões descem e somem, a contagem chega de cima (e vice-versa)
    let to = f32::from(u8::from(m.timer.is_some()));
    let on = ui.ease(id(("timer", x as i32)), to, to, 9.0);
    if on < 1.0 {
        let n = ui.hits.len();
        let bw = (w - 24.0) / 4.0;
        for (i, (l, s, f)) in
            [("5 min", 300, false), ("10 min", 600, false), ("30 min", 1800, false), (tr("Focar 25"), 1500, true)]
                .into_iter()
                .enumerate()
        {
            // cada botão um pouco depois do vizinho
            let k = ((1.0 - on) * 1.6 - i as f32 * 0.2).clamp(0.0, 1.0);
            g.fade(k, || {
                g.shift(0.0, (1.0 - k) * 14.0, || {
                    ui.button(r(x + i as f32 * (bw + 8.0), y, bw, 32.0), l, Act::Timer(s, f), false);
                })
            });
        }
        if m.timer.is_some() {
            ui.hits.truncate(n); // estão saindo
        }
    }
    if let Some(t) = &m.timer {
        g.fade(on, || {
            g.shift(0.0, (on - 1.0) * 14.0, || {
                let left = t.left();
                let s = count(left.as_secs());
                let sw = g.width(&s, dial(26.0));
                g.text(&s, r(x, y, sw + 4.0, 32.0), dial(26.0), p.text, Al::L);
                let rx = x + sw + 16.0;
                let f = 1.0 - left.as_secs_f32() / t.total.as_secs_f32().max(1.0);
                ui.ruler(r(rx, y + 10.0, w - sw - 16.0 - 80.0, 14.0), f, 33, p.accent);
                let (gl, n) = if t.since.is_some() {
                    ('\u{E769}', tr("Pausar o timer"))
                } else {
                    ('\u{E768}', tr("Continuar o timer"))
                };
                ui.ibtn(r(x + w - 68.0, y, 32.0, 32.0), gl, 14.0, Act::TimerPause, n);
                ui.ibtn(r(x + w - 34.0, y, 32.0, 32.0), '\u{E711}', 13.0, Act::TimerStop, tr("Encerrar o timer"));
            })
        });
    }
    y + 32.0
}
