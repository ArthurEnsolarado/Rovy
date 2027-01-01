//! A janela de configurações: no meio da tela, com as seções de um lado e os ajustes agrupados
//! do outro, como no GNOME. O rodapé é do Rovy.

use super::gallery::tabs;
use super::panels::{chave, field_at, temas_em};
use super::*;

pub const WIDE: f32 = 880.0;
pub const TALL: f32 = 640.0;
/// A faixa do título e a do rodapé não rolam.
pub const TOP: f32 = 58.0;
pub const FOOT: f32 = 64.0;
const SIDE: f32 = 216.0;
const X: f32 = SIDE + 28.0;
const W: f32 = WIDE - X - 28.0;
const ROW: f32 = 54.0;

pub fn draw(ui: &mut Ui, m: &Model, h: f32, scroll: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    // a lateral, o título e o rodapé ficam parados; o conteúdo passa entre eles
    ui.scrolled(-scroll, |ui| side(ui, m));
    let mut end = 0.0;
    let see = std::mem::replace(&mut ui.see, (TOP, h - FOOT));
    g.clip(r(SIDE + 1.0, TOP + scroll, WIDE - SIDE, (h - FOOT - TOP).max(0.0)), || {
        end = match m.aba {
            Aba::Aparencia => aparencia(ui, m, h, scroll),
            Aba::Barra => barra(ui, m),
            Aba::Teclas => teclas(ui, m),
            Aba::Musica => musica(ui, m),
            Aba::Clima => clima(ui, m),
            Aba::Geral => geral(ui, m),
        };
    });
    ui.see = see;
    ui.scrolled(-scroll, |ui| {
        g.text(tr(m.aba.name()), r(X, 14.0, W - 50.0, 32.0), txt(20.0).bold(), p.text, Al::L);
        ui.ibtn(r(WIDE - 46.0, 14.0, 32.0, 32.0), '\u{E711}', 12.0, Act::Fechar, tr("Fechar"));
        let line = (scroll / 24.0).clamp(0.0, 1.0);
        if line > 0.0 {
            g.fade(line, || g.rect(r(X, TOP - 1.0, W, 1.0), 0.0, p.line));
        }
        foot(ui, h);
    });
    end + FOOT
}

fn side(ui: &mut Ui, m: &Model) {
    let (g, p) = (ui.g, ui.p);
    g.text(tr("Configurações"), r(24.0, 14.0, SIDE - 32.0, 32.0), txt(16.0).bold(), p.text, Al::L);
    let at = |i: usize| r(12.0, TOP + 2.0 + i as f32 * 44.0, SIDE - 24.0, 40.0);
    let now = Aba::ALL.iter().position(|a| *a == m.aba).unwrap_or(0);
    g.rect(ui.hop_rect(id("aba"), at(now)), 8.0, p.accent);
    for (i, a) in Aba::ALL.into_iter().enumerate() {
        let (rc, k) = (at(i), ui.ease(id(("aba", i)), 0.0, f32::from(u8::from(a == m.aba)), 18.0));
        let hot = ui.hit(rc, Act::Aba(a), tr(a.name()));
        let heat = ui.heat(rc, hot) * (1.0 - k);
        if heat > 0.0 {
            g.fade(heat, || g.rect(rc, 8.0, p.up));
        }
        let c = p.text.mix(p.on_accent, k);
        g.icon(a.icon(), r(rc.x + 12.0, rc.y, 20.0, rc.h), 16.0, c);
        g.text(tr(a.name()), r(rc.x + 44.0, rc.y, rc.w - 50.0, rc.h), txt(14.0), c, Al::L);
    }
}

/// O Rovy, olhando para o mouse, e o que se faz com o programa inteiro.
fn foot(ui: &mut Ui, h: f32) {
    let (g, p) = (ui.g, ui.p);
    let y = h - FOOT;
    g.rect(r(1.0, y, WIDE - 2.0, 1.0), 0.0, p.line);
    g.rect(r(SIDE, 1.0, 1.0, y - 1.0), 0.0, p.line);
    let (soft, look) = (ui.bounce(id("rovy"), 0.0), ui.mouse.map_or(0.0, |m| ((m.0 - 44.0) / 260.0).clamp(-1.0, 1.0)));
    let look = ui.ease(id("olhar"), 0.0, look, 10.0);
    super::mascote::rovy(g, 44.0, y + 34.0, 42.0, p.accent, p.on_accent, soft, look);
    g.text("Rovy", r(76.0, y + 11.0, 130.0, 24.0), txt(17.0).bold(), p.text, Al::L);
    g.text(concat!("v", env!("CARGO_PKG_VERSION")), r(76.0, y + 33.0, 130.0, 18.0), txt(12.0), p.muted, Al::L);
    let mut x = WIDE - 20.0;
    for (label, act) in [
        (tr("Fechar Rovy"), Act::Quit),
        (tr("Abrir config.toml"), Act::ConfigFile),
        (tr("Código no GitHub"), Act::Open(env!("CARGO_PKG_REPOSITORY"))),
    ] {
        let w = g.width(label, txt(13.0).bold()) + 28.0;
        x -= w;
        ui.button(r(x, y + 15.0, w, 34.0), label, act, false);
        x -= 8.0;
    }
}

// ---------------------------------------------------------------- peças

/// Título do grupo e a caixa dele. Devolve onde entra a primeira linha.
fn group(ui: &Ui, y: f32, name: &str, h: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = y;
    if !name.is_empty() {
        g.text(name, r(X, y, W, 24.0), txt(14.0).bold(), p.text, Al::L);
        y += 30.0;
    }
    g.rect(r(X, y, W, h), 8.0, Col { a: p.up.a * 0.7, ..p.up });
    y
}

/// O realce e o nome de uma linha. `right` é o lugar guardado para o que fica à direita.
fn line(ui: &mut Ui, y: f32, label: &str, sub: &str, right: f32, act: Option<(Act, String)>) {
    let (g, p) = (ui.g, ui.p);
    if let Some((act, say)) = act {
        let rc = r(X, y, W, ROW);
        let hot = ui.hit(rc, act, say);
        let heat = ui.heat(rc, hot);
        if heat > 0.0 {
            g.fade(heat, || g.rect(rc.inset(3.0), 6.0, p.up));
        }
    }
    let (x, w) = (X + 16.0, W - 32.0 - right);
    if sub.is_empty() {
        g.text(label, r(x, y, w, ROW), txt(14.0), p.text, Al::L);
    } else {
        g.text(label, r(x, y + 7.0, w, 21.0), txt(14.0), p.text, Al::L);
        g.text(sub, r(x, y + 28.0, w, 18.0), txt(12.0), p.muted, Al::L);
    }
}

/// Um grupo só de chaves: (ligada, o que troca, nome, explicação).
fn switches(ui: &mut Ui, y: f32, name: &str, rows: &[(bool, Set, &str, &str)]) -> f32 {
    let mut y = group(ui, y, name, rows.len() as f32 * ROW);
    for (i, (on, set, label, sub)) in rows.iter().enumerate() {
        cut(ui, y, i);
        let state = if *on { tr("ligado") } else { tr("desligado") };
        line(ui, y, label, sub, 52.0, Some((Act::Toggle(*set), format!("{label}: {state}"))));
        chave(ui, r(X + W - 56.0, y + ROW / 2.0 - 11.0, 40.0, 22.0), *on, label);
        y += ROW;
    }
    y + 24.0
}

/// O fio entre uma linha e a de cima.
fn cut(ui: &Ui, y: f32, i: usize) {
    if i > 0 {
        ui.g.rect(r(X + 16.0, y, W - 32.0, 1.0), 0.0, Col { a: ui.p.line.a * 0.6, ..ui.p.line });
    }
}

/// Linha com um botão à direita.
fn go(ui: &mut Ui, y: f32, label: &str, sub: &str, name: &str, act: Act, main: bool) {
    let w = ui.g.width(name, txt(13.0).bold()) + 28.0;
    line(ui, y, label, sub, w + 12.0, None);
    ui.button(r(X + W - w - 12.0, y + 11.0, w, 32.0), name, act, main);
}

fn say(ui: &Ui, y: f32, t: &str, c: Col) -> f32 {
    y + ui.g.para(t, X, y, W, txt(12.0), c)
}

// ---------------------------------------------------------------- seções

fn aparencia(ui: &mut Ui, m: &Model, h: f32, scroll: f32) -> f32 {
    let back = !m.cfg.papel_original.is_empty();
    let mut y = group(ui, TOP + 4.0, "", ROW * if back { 2.0 } else { 1.0 });
    go(
        ui,
        y,
        tr("Papéis de parede"),
        tr("Imagens, vídeos e os que já estão no PC"),
        tr("Escolher"),
        Act::Panel(Panel::Papeis),
        true,
    );
    y += ROW;
    if back {
        cut(ui, y, 1);
        go(ui, y, tr("Voltar ao meu papel de parede"), "", tr("Voltar"), Act::WallBack, false);
        y += ROW;
    }
    y += 24.0;
    let now = crate::tf!("Tema: {}", m.cfg.tema.name());
    ui.g.text(&now, r(X, y, W, 24.0), txt(14.0).bold(), ui.p.text, Al::L);
    temas_em(ui, m, (X, y + 30.0, W), 3, h, scroll)
}

fn barra(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p, c) = (ui.g, ui.p, &m.cfg);
    let rows = [
        (
            c.esconder_barra_do_windows,
            Set::HideTaskbar,
            tr("Esconder a barra do Windows"),
            tr("Ela volta quando o Rovy fecha"),
        ),
        (
            c.barra_em_todos_os_monitores,
            Set::AllMonitors,
            tr("Barra em todos os monitores"),
            tr("Desligado, fica só no principal"),
        ),
        (c.nomes_no_centro, Set::Names, tr("Nome no centro"), tr("Ao passar o mouse, em vez de embaixo do item")),
    ];
    let y = switches(ui, TOP + 4.0, tr("Comportamento"), &rows);
    let custom = c.personalizados.iter().map(|x| format!("custom:{}", x.nome));
    let ids: Vec<String> = WIDGETS.iter().map(|w| w.0.to_string()).chain(custom).collect();
    let (half, tall) = (W / 2.0, 42.0);
    let y = group(ui, y, tr("Instrumentos na barra"), ids.len().div_ceil(2) as f32 * tall + 12.0) + 6.0;
    let n = ids.len();
    for (i, wid) in ids.into_iter().enumerate() {
        let (on, name) = (c.widgets.contains(&wid), super::bar::widget_name(&wid));
        let rc = r(X + (i % 2) as f32 * half, y + (i / 2) as f32 * tall, half, tall);
        let state = if on { tr("na barra") } else { tr("fora da barra") };
        let hot = ui.hit(rc, Act::Widget(wid), format!("{name}: {state}"));
        let heat = ui.heat(rc, hot);
        if heat > 0.0 {
            g.fade(heat, || g.rect(rc.inset(3.0), 6.0, p.up));
        }
        let (glyph, ink) = if on { ('\u{E73A}', p.accent) } else { ('\u{E739}', p.muted) };
        g.icon(glyph, r(rc.x + 16.0, rc.y, 18.0, tall), 16.0, ink);
        g.text(&name, r(rc.x + 46.0, rc.y, half - 56.0, tall), txt(14.0), p.text, Al::L);
    }
    y + n.div_ceil(2) as f32 * tall + 6.0
}

fn teclas(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p, c) = (ui.g, ui.p, &m.cfg);
    let rows = [
        (c.tecla_win, Set::WinKey, tr("Tecla Win abre a busca"), tr("Win com outra tecla segue igual")),
        (c.alt_tab, Set::AltTab, tr("Alt+Tab com busca"), tr("Em tela cheia vale o do Windows")),
    ];
    let y = switches(ui, TOP + 4.0, "", &rows);
    let all = [
        ("Win", tr("busca tudo")),
        ("Alt+Tab", tr("troca, e digitar filtra")),
        (tr("Na barra"), tr("botão direito ajusta")),
    ];
    let mut y = group(ui, y, tr("Para lembrar"), all.len() as f32 * 42.0);
    for (i, (k, t)) in all.into_iter().enumerate() {
        cut(ui, y, i);
        g.text(k, r(X + 16.0, y, 150.0, 42.0), txt(14.0).bold(), p.text, Al::L);
        g.text(t, r(X + 170.0, y, W - 186.0, 42.0), txt(14.0), p.muted, Al::R);
        y += 42.0;
    }
    y
}

fn musica(ui: &mut Ui, m: &Model) -> f32 {
    let c = &m.cfg;
    let y = group(ui, TOP + 4.0, "", ROW);
    let on = m.spotify.fase == crate::spotify::Fase::Dentro;
    let (sub, name) = match on {
        true => (tr("Conta ligada"), tr("Abrir")),
        false => (tr("Ligue o Spotify: busca, listas e curtir daqui"), tr("Ligar")),
    };
    go(ui, y, "Spotify", sub, name, Act::Panel(Panel::Spotify), !on);
    let rows = [
        (c.musica_na_barra, Set::Music, tr("Player na barra"), tr("Quando há música")),
        (c.musica_no_centro, Set::Middle, tr("Player junto da hora"), tr("Desligado, fica ao lado dos apps")),
        (
            c.navegador_no_player,
            Set::Web,
            tr("Navegador no player"),
            tr("YouTube e outras abas, além dos apps de música"),
        ),
        (c.letras_de_musica, Set::Lyrics, tr("Letra da música"), tr("Envia título e artista ao LRCLIB")),
    ];
    switches(ui, y + ROW + 24.0, tr("Player"), &rows) - 24.0
}

fn clima(ui: &mut Ui, m: &Model) -> f32 {
    let (c, p) = (&m.cfg, ui.p);
    let mut y = group(ui, TOP + 4.0, tr("Cidade do clima"), ROW + 48.0);
    field_at(ui, m, r(X + 12.0, y + 12.0, W - 24.0, 36.0), Input::City, &c.cidade, tr("Sua cidade"));
    let label = if m.locating { tr("Procurando…") } else { tr("Usar a cidade mais próxima") };
    let w = ui.g.width(label, txt(13.0).bold()) + 28.0;
    ui.button(r(X + 12.0, y + 58.0, w, 32.0), label, Act::Locate, c.cidade.is_empty());
    y += ROW + 56.0;
    if let Some(e) = &m.place_error {
        y = say(ui, y, e, p.alert) + 8.0;
        let name = tr("Abrir a localização do Windows");
        let w = ui.g.width(name, txt(13.0).bold()) + 28.0;
        ui.button(r(X, y, w, 32.0), name, Act::Open("ms-settings:privacy-location"), false);
        y += 32.0;
    }
    y += 20.0;
    let n = c.calendarios.len();
    let have = match n {
        0 => String::new(),
        1 => tr("1 calendário ligado").into(),
        n => crate::tf!("{} calendários ligados", n),
    };
    y = group(ui, y, tr("Agenda"), if n > 0 { ROW + 48.0 } else { 60.0 });
    field_at(ui, m, r(X + 12.0, y + 12.0, W - 24.0, 36.0), Input::Ics, &have, tr("Endereço ICS da agenda"));
    y += 60.0;
    if n > 0 {
        let name = tr("Desligar calendários");
        let w = ui.g.width(name, txt(13.0).bold()) + 28.0;
        ui.button(r(X + 12.0, y - 2.0, w, 32.0), name, Act::IcsDel, false);
        y += 42.0;
    }
    let t = tr("Google Agenda e Outlook têm um endereço ICS secreto nas configurações do calendário.");
    say(ui, y + 8.0, t, p.muted)
}

fn geral(ui: &mut Ui, m: &Model) -> f32 {
    let c = &m.cfg;
    let y = group(ui, TOP + 4.0, tr("Idioma"), 58.0);
    // cada um com o nome na própria língua: quem caiu no idioma errado acha o seu
    let all = std::iter::once(("", tr("Automático"))).chain(crate::idioma::IDIOMAS.iter().map(|i| (i.0, i.1)));
    let all = all.map(|(code, n)| (n.to_string(), c.idioma == code, Act::Idioma(code), n.to_string())).collect();
    tabs(ui, X + 12.0, y + 12.0, "idioma", all);
    let rows = [
        (m.autostart, Set::Autostart, tr("Abrir junto com o Windows"), ""),
        (c.ler_notificacoes, Set::Notifs, tr("Mensagens e códigos"), tr("Lê notificações, nada sai do PC")),
    ];
    let y = switches(ui, y + 82.0, tr("Sistema"), &rows) - 16.0;
    m.notif_error.as_ref().map_or(y, |e| say(ui, y, e, ui.p.alert))
}
