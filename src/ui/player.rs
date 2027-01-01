//! O player: a plaqueta no vão entre os apps e o mostrador, e o que desce dela com a letra.

use super::*;
use crate::tf;

pub const WIDE: f32 = 468.0;
const PAD: f32 = 22.0;
const ART: f32 = 124.0;
const HEAD: f32 = 208.0;
/// Altura da janela por onde a letra passa.
const VIEW: f32 = 290.0;
const LINE: Sty = Sty { f: Fam::Text, s: 21.0, w: 600 };
const GAP: f32 = 18.0;
/// Abaixo disto somem as barrinhas; depois, o artista e os botões de pular.
const FULL: f32 = 258.0;
const SOME: f32 = 200.0;
const LEAST: f32 = 140.0;

/// Espaço livre para o player numa barra desta largura, ou nada se ele não couber.
pub fn room(m: &Model, screen: f32) -> Option<R> {
    let end = bar::side(screen);
    let x = 8.0 + bar::apps(m, end).1 + 8.0;
    (m.cfg.musica_na_barra && !m.cfg.musica_no_centro && m.media.is_some() && end - x >= LEAST)
        .then(|| r(x, 0.0, end - x, PLATE_H))
}

/// A pílula da hora é quem mostra a música nesta tela?
pub fn center(m: &Model, screen: f32) -> bool {
    let busy = m.timer.is_some() || m.next_event(chrono::Duration::minutes(30)).is_some();
    !busy && m.media.as_ref().is_some_and(|x| x.playing || m.cfg.musica_na_barra) && room(m, screen).is_none()
}

pub const PX_W: f32 = 20.0;

/// O som em pixels: 7 colunas de 5 quadradinhos. Cada um acende aos poucos conforme o som passa
/// por ele, então a grade é dura e o movimento é liso.
pub fn pixels(ui: &Ui, m: &Model, x: f32, cy: f32) {
    let (g, p) = (ui.g, ui.p);
    let (x, top) = (x.round(), (cy - 7.0).round());
    for i in 0..7usize {
        let far = i.abs_diff(3);
        let v = m.beat[far.min(2)] * [0.62, 0.86, 0.74, 1.0, 0.80, 0.92, 0.56][i] * 5.0;
        for j in 0..5usize {
            let lit = (v - j as f32 + if j == 0 { 0.5 } else { 0.0 }).clamp(0.0, 1.0);
            let c = Col { a: p.accent.a * (0.14 + 0.86 * lit), ..p.accent };
            g.rect(r(x + i as f32 * 3.0, top + (4 - j) as f32 * 3.0, 2.0, 2.0), 0.0, c);
        }
    }
}

pub fn draw(ui: &mut Ui, m: &Model, screen: f32) {
    let (Some(space), Some(md)) = (room(m, screen), &m.media) else { return };
    let (g, p) = (ui.g, ui.p);
    let (ts, by) = (txt(14.0).bold(), txt(13.0));
    // capa, barras e botões; o que sobra é do título e do artista
    let (bars, skip) = (space.w >= FULL, space.w >= SOME);
    let btns = if skip { 108.0 } else { 42.0 };
    let fixed = 46.0 + if bars { 46.0 } else { 8.0 } + btns;
    let left = (space.w - fixed).min(330.0);
    let tw = g.width(&md.title, ts).min(left);
    let aw = (g.width(&md.artist, by) + 12.0).min(left - tw);
    let aw = if aw < 48.0 { 0.0 } else { aw };
    let w = ui.glide(id("player-l"), fixed + tw + aw);
    let b = R { x: ui.glide(id("player-x"), space.x), w, ..space };
    let on = ui.ease(id("player"), 0.0, 1.0, 9.0);
    g.fade(on, || {
        g.shift(0.0, (on - 1.0) * PLATE_H, || {
            bar::plate(ui, b.x, b.w);
            let hot = ui.hit(b, Act::Music, tr("Música"));
            let heat = ui.heat(r(-7.0, 0.0, 1.0, 1.0), hot);
            if heat > 0.0 {
                g.fade(heat, || g.rect(r(b.x + 3.0, 3.0, b.w - 6.0, 28.0), 7.0, p.up));
            }
            cover(ui, md, r(b.x + 10.0, 4.0, 26.0, 26.0), 6.0);
            // música nova: o nome sobe para o lugar
            let new = ui.ease(id((&md.title, &md.artist)), 0.0, 1.0, 11.0);
            g.clip(b, || {
                g.fade(new, || {
                    g.shift(0.0, (1.0 - new) * 9.0, || {
                        g.text(&md.title, r(b.x + 46.0, 0.0, tw + 1.0, PLATE_H), ts, p.text, Al::L);
                        g.text(&md.artist, r(b.x + 46.0 + tw + 12.0, 0.0, aw - 12.0, PLATE_H), by, p.muted, Al::L);
                    })
                })
            });
            let x = b.right() - btns - 50.0;
            if bars {
                pixels(ui, m, x + 14.0, PLATE_H / 2.0);
            }
            let (gl, name) = play_glyph(md);
            let all = [
                ('\u{E892}', MediaCmd::Prev, tr("Anterior")),
                (gl, MediaCmd::Toggle, name),
                ('\u{E893}', MediaCmd::Next, tr("Próxima")),
            ];
            for (i, (gl, cmd, name)) in all.into_iter().enumerate().filter(|(i, _)| skip || *i == 1) {
                let x = if skip { i as f32 * 33.0 - 106.0 } else { -40.0 };
                let rc = r(b.right() + x, 2.0, 32.0, 30.0);
                ui.ibtn(rc, gl, if i == 1 { 14.0 } else { 12.5 }, Act::Media(cmd), name);
            }
        })
    });
}

pub fn play_glyph(md: &Media) -> (char, &'static str) {
    if md.playing { ('\u{E769}', tr("Pausar")) } else { ('\u{E768}', tr("Tocar")) }
}

fn cover(ui: &Ui, md: &Media, c: R, rad: f32) {
    match &md.cover {
        Some(i) => ui.g.image(i, c, rad),
        None => {
            ui.g.rect(c, rad, ui.p.up);
            ui.g.icon('\u{E8D6}', c, c.w * 0.5, ui.p.muted);
        }
    }
}

/// O que desce da plaqueta. Devolve a altura.
pub fn drop(ui: &mut Ui, m: &Model, w: f32) -> f32 {
    let Some(md) = &m.media else { return HEAD };
    let (g, p) = (ui.g, ui.p);
    let quiet = m.spotify.aqui && !md.web;
    let foot = match (&m.lyrics[..], m.cfg.letras_de_musica) {
        _ if quiet => 46.0,
        ([], true) => 46.0,
        ([], false) => 104.0,
        _ => VIEW + 20.0,
    };
    let base = HEAD + foot;
    let more = if md.web { 0.0 } else { super::spotify::altura(m) };
    let h = base + more;
    ui.card(r(0.0, 0.0, w, h), 14.0);
    cover(ui, md, r(PAD, PAD, ART, ART), 12.0);
    let x = PAD + ART + 20.0;
    let tw = w - PAD - x;
    g.text(&md.title, r(x, PAD + 2.0, tw, 28.0), txt(20.0).bold(), p.text, Al::L);
    g.text(&md.artist, r(x, PAD + 32.0, tw, 22.0), txt(15.0), p.muted, Al::L);
    let y = PAD + 74.0;
    ui.ibtn(r(x - 10.0, y + 3.0, 44.0, 44.0), '\u{E892}', 18.0, Act::Media(MediaCmd::Prev), tr("Anterior"));
    let play = r(x + 46.0, y, 50.0, 50.0);
    let (gl, name) = play_glyph(md);
    let hot = ui.hit(play, Act::Media(MediaCmd::Toggle), name);
    let c = p.accent.mix(p.text, 0.35 * ui.heat(play, hot));
    let face = ui.squash(play, hot);
    ui.knob(face, face.w / 2.0 / ui.skin.look.round().max(0.1), c);
    g.icon(gl, face, 19.0, p.on_accent);
    ui.ibtn(r(x + 108.0, y + 3.0, 44.0, 44.0), '\u{E893}', 18.0, Act::Media(MediaCmd::Next), tr("Próxima"));
    // o volume só da música, no resto da linha dos botões
    let (icon, bar) = (r(x + 156.0, y + 9.0, 32.0, 32.0), x + 198.0);
    if let Some((v, mute)) = m.music_vol.filter(|_| w - PAD - bar >= 50.0) {
        let v = if mute { 0.0 } else { v };
        let (gl, name) = match v {
            v if v <= 0.0 => ('\u{E74F}', if mute { tr("Voltar o som da música") } else { tr("Música sem som") }),
            v if v < 0.34 => ('\u{E993}', tr("Silenciar só a música")),
            v if v < 0.67 => ('\u{E994}', tr("Silenciar só a música")),
            _ => ('\u{E995}', tr("Silenciar só a música")),
        };
        ui.ibtn(icon, gl, 16.0, Act::MusicMute, name);
        ui.slider(r(bar, y + 20.0, w - PAD - bar, 10.0), v, 21, Act::MusicVol, tr("Volume da música"));
    }
    if md.dur > 0.0 {
        // o tempo fica embaixo, e a régua usa a largura toda
        let (now, y) = (md.now(), PAD + ART + 18.0);
        ui.slider(r(PAD, y, w - PAD * 2.0, 10.0), now / md.dur, 61, Act::Seek, tr("Posição da música"));
        g.text(&count(now as u64), r(PAD, y + 16.0, 60.0, 18.0), dial(13.0), p.muted, Al::L);
        g.text(&count(md.dur as u64), r(w - PAD - 60.0, y + 16.0, 60.0, 18.0), dial(13.0), p.muted, Al::R);
    }
    let y = HEAD;
    if quiet {
        let t = tr("Tocando pelo Rovy, a letra fica de fora: regra do Spotify.");
        g.text(t, r(PAD, y + 4.0, w - PAD * 2.0, 24.0), txt(13.0), p.muted, Al::L);
    } else if !m.lyrics.is_empty() {
        lyrics(ui, m, r(PAD, y + 6.0, w - PAD * 2.0, VIEW));
    } else if !m.cfg.letras_de_musica {
        ui.button(r(PAD, y + 4.0, w - PAD * 2.0, 40.0), tr("Mostrar a letra"), Act::Toggle(Set::Lyrics), false);
        g.para(tr("Envia título e artista ao LRCLIB."), PAD, y + 56.0, w - PAD * 2.0, txt(13.0), p.muted);
    } else {
        let t =
            if m.lyrics_busy { tr("Procurando a letra…") } else { tr("Sem letra sincronizada para esta música.") };
        g.text(t, r(PAD, y + 4.0, w - PAD * 2.0, 24.0), txt(14.0), p.muted, Al::L);
    }
    if more > 0.0 {
        super::spotify::rodape(ui, m, PAD, base, w - PAD * 2.0);
    }
    h
}

/// A linha cantada fica no meio e as outras passam por ela.
fn lyrics(ui: &mut Ui, m: &Model, v: R) {
    let (g, p) = (ui.g, ui.p);
    let now = m.lyric_at();
    // onde a leitura está, em linhas: anda de uma para a outra sem salto
    let at = ui.ease(id("letra"), now.unwrap_or(0) as f32, now.unwrap_or(0) as f32, 8.5);
    let at = at.clamp(0.0, (m.lyrics.len() - 1) as f32);
    let show = |i: usize| m.lyrics.get(i).map(|l| if l.1.is_empty() { "♪" } else { l.1.as_str() });
    let tall = |i: usize| show(i).map_or(0.0, |t| g.tall(t, v.w, LINE) + GAP);
    let base = at.floor() as usize;
    let step = (tall(base) + tall(base + 1)) / 2.0;
    let mid = v.y + v.h * 0.40 - at.fract() * step;
    // no começo da música a letra já nasce no alto, sem um vão vazio em cima
    let mut above = tall(base) / 2.0;
    for i in (0..base).rev() {
        if above > v.h {
            break;
        }
        above += tall(i);
    }
    let mid = mid.min(v.y + above);
    g.clip(v, || {
        let mut line = |i: usize, y: f32, h: f32| {
            let Some(t) = show(i) else { return };
            let c = y + h / 2.0;
            // some aos poucos nas beiradas
            let up = if i == 0 { 1.0 } else { (c - v.y) / 46.0 };
            let edge = up.min((v.bottom() - c) / 46.0).clamp(0.0, 1.0);
            if edge <= 0.0 {
                return;
            }
            let near = if now.is_some() { (1.0 - (i as f32 - at).abs()).clamp(0.0, 1.0) } else { 0.0 };
            let rc = r(v.x - 8.0, y, v.w + 16.0, h);
            let hot = ui.hit(rc, Act::SeekTo((m.lyrics[i].0.max(0.0) * 1000.0) as u32, i), tf!("Ir para: {}", t));
            let lit = ui.ease(id(("verso", i)), 0.0, f32::from(u8::from(hot)), 16.0);
            let c = p.muted.mix(p.text, near.max(lit * 0.7));
            g.fade(edge * (0.55 + 0.45 * near.max(lit)), || _ = g.para(t, v.x, y + GAP / 2.0, v.w, LINE, c));
        };
        let (mut i, h) = (base, tall(base));
        let mut y = mid - h / 2.0;
        let top = y;
        while y < v.bottom() && i < m.lyrics.len() {
            let h = tall(i);
            line(i, y, h);
            (y, i) = (y + h, i + 1);
        }
        let (mut y, mut i) = (top, base);
        while y > v.y && i > 0 {
            i -= 1;
            let h = tall(i);
            y -= h;
            line(i, y, h);
        }
    });
}
