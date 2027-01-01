//! O painel do Spotify: o passo a passo para ligar a conta e, depois, busca, listas e controles.

use super::panels::{W, X, corner, field, note, title};
use super::*;
use crate::spotify::{Cmd, Fase, VOLTA};
use crate::tf;

pub fn draw(ui: &mut Ui, m: &Model) -> f32 {
    if m.spotify.fase == Fase::Dentro { dentro(ui, m) } else { fora(ui, m) }
}

fn passo(ui: &Ui, n: &str, t: &str, y: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    g.rect(r(X, y, 24.0, 24.0), 12.0, p.accent);
    g.text(n, r(X, y, 24.0, 24.0), txt(13.0).bold(), p.on_accent, Al::C);
    y + g.para(t, X + 34.0, y + 2.0, W - 34.0, txt(14.0), p.text).max(22.0) + 10.0
}

fn erro(ui: &Ui, m: &Model, y: f32) -> f32 {
    let Some(e) = &m.spotify.erro else { return y };
    y + ui.g.para(e, X, y, W, txt(13.0), ui.p.alert) + 10.0
}

fn fora(ui: &mut Ui, m: &Model) -> f32 {
    let p = ui.p;
    let mut y = title(ui, tr("Ligar o Spotify"));
    y += ui.g.para(
        tr("Busque, toque suas listas e curta músicas daqui, sem abrir o Spotify. Leva uns 2 minutos, uma vez só."),
        X,
        y,
        W,
        txt(14.0),
        p.muted,
    ) + 16.0;
    let (bx, bw) = (X + 34.0, W - 34.0);
    y = passo(ui, "1", tr("Entre no site de desenvolvedor do Spotify e clique em Create app."), y);
    ui.button(r(bx, y, bw, 34.0), tr("Abrir o site"), Act::Open(crate::spotify::PAINEL), false);
    y += 50.0;
    y = passo(ui, "2", tr("Dê o nome que quiser. Em Redirect URIs, cole este endereço e salve:"), y);
    ui.button(r(bx, y, bw, 34.0), VOLTA, Act::Code(VOLTA.into()), false);
    y += 50.0;
    y = passo(ui, "3", tr("Copie o Client ID que aparece no app criado e cole aqui:"), y);
    super::panels::field_at(ui, m, r(bx, y, bw, 36.0), Input::SpotifyId, &m.cfg.spotify, "Client ID");
    y += 52.0;
    let wait = m.spotify.fase == Fase::Entrando;
    let able = !m.cfg.spotify.is_empty();
    y = erro(ui, m, y);
    if wait {
        y = note(ui, tr("Esperando você entrar, no navegador…"), y) + 10.0;
        ui.button(r(X, y, W, 36.0), tr("Cancelar"), Act::Spotify(Cmd::Sair), false);
        y += 50.0;
    } else if able {
        ui.button(r(X, y, W, 36.0), tr("Entrar com o Spotify"), Act::Spotify(Cmd::Ligar), true);
        y += 50.0;
    }
    note(
        ui,
        tr(
            "Precisa do Spotify Premium: é regra deles. A senha é só no site do Spotify, o Rovy nunca a vê. O acesso fica cifrado neste PC e dura 6 meses.",
        ),
        y,
    )
}

fn dentro(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p, s) = (ui.g, ui.p, &m.spotify);
    let mut y = title(ui, "Spotify");
    corner(ui, tr("Sair"), Act::Spotify(Cmd::Sair));
    if let Some(f) = &s.faixa {
        g.text(&f.nome, r(X, y, W - 112.0, 22.0), txt(15.0).bold(), p.text, Al::L);
        let sub = if s.aparelho.is_empty() { f.sub.clone() } else { format!("{} · {}", f.sub, s.aparelho) };
        g.text(&sub, r(X, y + 22.0, W - 112.0, 18.0), txt(12.5), p.muted, Al::L);
        let all = [
            (
                if s.curtida { '\u{EB52}' } else { '\u{EB51}' },
                Cmd::Curtir,
                if s.curtida { tr("Tirar das curtidas") } else { tr("Curtir") },
                s.curtida,
            ),
            ('\u{E8B1}', Cmd::Misturar, tr("Ordem aleatória"), s.misturar),
            ('\u{E8EE}', Cmd::Repetir, tr("Repetir"), s.repetir),
        ];
        for (i, (gl, c, name, on)) in all.into_iter().enumerate() {
            let rc = r(X + W - 104.0 + i as f32 * 36.0, y + 3.0, 34.0, 34.0);
            if on {
                g.rect(rc, 8.0, p.up);
            }
            ui.ibtn(rc, gl, 15.0, Act::Spotify(c), name);
            if on {
                // ligado se vê também sem a cor
                g.rect(r(rc.x + 11.0, rc.bottom() - 4.0, 12.0, 2.0), 1.0, p.accent);
            }
        }
        y += 50.0;
        if !s.aqui {
            ui.button(r(X, y, W, 34.0), tr("Tocar pelo Rovy"), Act::Spotify(Cmd::Aqui), false);
            y += 44.0;
        }
    }
    y = field(ui, m, y, Input::SpotifyBusca, &s.busca, tr("Buscar música, artista ou lista")) + 10.0;
    y = erro(ui, m, y);
    if s.ocupado {
        return note(ui, tr("Um instante…"), y);
    }
    if !s.busca.is_empty() {
        ui.button(r(X, y, W, 30.0), tr("Voltar para as suas listas"), Act::Spotify(Cmd::Listas), false);
        y += 40.0;
    }
    if s.itens.is_empty() && s.erro.is_none() {
        let t = if s.busca.is_empty() {
            tr("Suas listas aparecem aqui.")
        } else {
            tr("Nada encontrado. Tente outra palavra.")
        };
        y = note(ui, t, y) + 8.0;
    }
    for (i, it) in s.itens.iter().enumerate() {
        let hot = ui.row(r(X - 8.0, y, W + 16.0, 42.0), Act::Spotify(Cmd::Item(i)), tf!("Tocar {}", it.nome));
        let now = s.faixa.as_ref().is_some_and(|f| f.uri == it.uri);
        let gl = if it.lista { '\u{E8FD}' } else { '\u{E8D6}' };
        g.icon(gl, r(X, y, 20.0, 42.0), 15.0, if now { p.accent } else { p.muted });
        let w = W - 32.0 - if hot { 64.0 } else { 0.0 };
        let sty = if now { txt(14.0).bold() } else { txt(14.0) };
        if it.sub.is_empty() {
            g.text(&it.nome, r(X + 30.0, y, w, 42.0), sty, p.text, Al::L);
        } else {
            g.text(&it.nome, r(X + 30.0, y + 3.0, w, 20.0), sty, p.text, Al::L);
            g.text(&it.sub, r(X + 30.0, y + 22.0, w, 17.0), txt(12.0), p.muted, Al::L);
        }
        if hot {
            if !it.lista {
                let b = r(X + W - 60.0, y + 6.0, 30.0, 30.0);
                ui.ibtn(b, '\u{E710}', 13.0, Act::Spotify(Cmd::Fila(i)), tr("Pôr na fila"));
            }
            let b = r(X + W - 28.0, y + 6.0, 30.0, 30.0);
            ui.ibtn(b, '\u{E8A7}', 13.0, Act::Spotify(Cmd::Abrir(i)), tr("Abrir no Spotify"));
        }
        y += 44.0;
    }
    note(ui, tr("Nomes e músicas vêm do Spotify."), y + 6.0)
}

/// Quanto o rodapé do player ocupa.
pub fn altura(m: &Model) -> f32 {
    match m.spotify.fase {
        Fase::Dentro => 54.0,
        _ if m.cfg.sem_convite_do_spotify => 0.0,
        _ => 74.0,
    }
}

/// O rodapé do player: o convite, ou o atalho de quem já ligou.
pub fn rodape(ui: &mut Ui, m: &Model, pad: f32, y: f32, w: f32) {
    let (g, p) = (ui.g, ui.p);
    if m.spotify.fase == Fase::Dentro {
        ui.button(r(pad, y, w, 36.0), tr("Buscar no Spotify"), Act::Panel(Panel::Spotify), false);
        return;
    }
    let b = r(pad, y, w, 56.0);
    let hot = ui.hit(b, Act::Panel(Panel::Spotify), tr("Quer usar o player inteiro?"));
    let heat = ui.heat(b, hot);
    g.rect(b, 10.0, p.accent.mix(p.text, 0.2 * heat));
    g.icon('\u{E8D6}', r(b.x + 12.0, b.y, 26.0, b.h), 18.0, p.on_accent);
    g.text(
        tr("Quer usar o player inteiro?"),
        r(b.x + 50.0, b.y + 8.0, w - 96.0, 21.0),
        txt(15.0).bold(),
        p.on_accent,
        Al::L,
    );
    g.text(
        tr("Ligue o Spotify: busca, listas e curtir daqui"),
        r(b.x + 50.0, b.y + 29.0, w - 96.0, 18.0),
        txt(12.5),
        p.on_accent,
        Al::L,
    );
    let x = r(b.right() - 40.0, b.y + 12.0, 32.0, 32.0);
    ui.hit(x, Act::SemConvite, tr("Não mostrar mais"));
    g.icon('\u{E711}', x, 11.0, p.on_accent);
}
