//! Os painéis que abrem embaixo de cada instrumento. Cada um devolve a altura que precisa.

use super::*;
use crate::tf;
use crate::theme::Look;
use chrono::{Duration as Days, Months, Timelike};

pub const PANEL_W: f32 = 356.0;
pub const X: f32 = 20.0;
pub const W: f32 = PANEL_W - 2.0 * X;

pub fn width(p: &Panel) -> f32 {
    match p {
        Panel::Papeis => super::gallery::GALLERY_W,
        Panel::Sistema => super::sistema::WIDE,
        _ => PANEL_W,
    }
}

pub fn draw(ui: &mut Ui, m: &Model, h: f32, scroll: f32) -> f32 {
    let g = ui.g;
    let all = r(0.0, 0.0, width(&m.panel), h);
    ui.card(all, 12.0);
    let mut end = 0.0;
    g.clip(all.inset(1.0), || {
        ui.scrolled(scroll, |ui| {
            end = match m.panel.clone() {
                Panel::Agenda => agenda(ui, m),
                Panel::Clima => clima(ui, m),
                Panel::Sistema => super::sistema::draw(ui, m),
                Panel::Tarefas => tarefas(ui, m),
                Panel::Foco => {
                    let y = title(ui, tr("Timer e foco"));
                    let y = super::dial::timer(ui, m, X, y, W) + 14.0;
                    note(ui, tr("Na busca, escreva “timer 1h30” ou “foco 50” para outro tempo."), y)
                }
                Panel::Tela => tela(ui, m),
                Panel::Relogios => relogios(ui, m),
                Panel::Moedas => moedas(ui, m),
                Panel::Github => github(ui, m),
                Panel::Rapido => rapido(ui, m),
                Panel::Config => config(ui, m),
                Panel::Temas => temas(ui, m, h, scroll),
                Panel::Papeis => super::gallery::draw(ui, m, h, scroll),
                Panel::Bandeja => bandeja(ui, m),
                Panel::Spotify => super::spotify::draw(ui, m),
                Panel::Mais => mais(ui, m),
                Panel::Atalhos => atalhos(ui),
                Panel::App(k) => app(ui, m, &k),
                Panel::Custom(i) => custom(ui, m, i),
            } + 18.0;
        });
    });
    end
}

pub fn title(ui: &Ui, t: &str) -> f32 {
    ui.g.text(t, r(X, 16.0, W - 60.0, 26.0), txt(18.0).bold(), ui.p.text, Al::L);
    52.0
}

pub fn note(ui: &Ui, t: &str, y: f32) -> f32 {
    y + ui.g.para(t, X, y, W, txt(13.0), ui.p.muted)
}

/// Linha "rótulo ........ valor"
fn pair(ui: &Ui, y: f32, a: &str, b: &str) -> f32 {
    ui.g.text(a, r(X, y, W * 0.6, 22.0), txt(14.0), ui.p.muted, Al::L);
    ui.g.text(b, r(X + W * 0.35, y, W * 0.65, 22.0), dial(14.0), ui.p.text, Al::R);
    y + 26.0
}

pub fn field(ui: &mut Ui, m: &Model, y: f32, kind: Input, value: &str, ask: &str) -> f32 {
    field_at(ui, m, r(X, y, W, 36.0), kind, value, ask);
    y + 36.0
}

pub fn field_at(ui: &mut Ui, m: &Model, rc: R, kind: Input, value: &str, ask: &str) {
    let y = rc.y;
    let on = m.input == Some(kind);
    let hot = ui.hit(rc, Act::Input(kind), ask);
    ui.g.rect(rc, 7.0, ui.p.up);
    let h = ui.heat(rc, on || hot);
    if h > 0.0 {
        ui.g.fade(h, || ui.g.stroke(rc, 7.0, if on { ui.p.accent } else { ui.p.line }, if on { 2.0 } else { 1.0 }));
    }
    let inner = r(rc.x + 12.0, y, rc.w - 24.0, 36.0);
    let s = txt(14.0);
    let shown = if on { &m.typed } else { value };
    if shown.is_empty() {
        ui.g.text(ask, inner, s, ui.p.muted, Al::L);
    }
    if on {
        ui.editing(shown, &m.edit, inner, s);
    } else {
        ui.g.text(shown, inner, s, ui.p.text, Al::L);
    }
}

/// Os dias de `m.month`, com hoje cheio e o escolhido contornado. Devolve onde termina.
pub fn grid(ui: &mut Ui, m: &Model, x: f32, mut y: f32, w: f32, row: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let cw = w / 7.0;
    for (i, d) in [tr("seg"), tr("ter"), tr("qua"), tr("qui"), tr("sex"), tr("sáb"), tr("dom")].iter().enumerate() {
        g.text(d, r(x + i as f32 * cw, y, cw, 18.0), txt(12.0), p.muted, Al::C);
    }
    y += 22.0;
    let one = m.month.with_day(1).unwrap_or(m.month);
    let lead = one.weekday().num_days_from_monday() as i64;
    let len = (one + Months::new(1) - one).num_days();
    let today = m.now.date_naive();
    for i in 0..((lead + len + 6) / 7 * 7) {
        let d = one + Days::days(i - lead);
        if d.month() != one.month() {
            continue;
        }
        let c = r(x + (i % 7) as f32 * cw, y + (i / 7) as f32 * row, cw, row);
        let hot = ui.hit(c, Act::Day(d), day_name(d));
        let side = row - 2.0;
        let box_ = r(c.x + (cw - side) / 2.0, c.y + 1.0, side, side);
        let h = ui.heat(c, hot);
        if d == today {
            g.rect(box_, 7.0, p.accent);
        } else if h > 0.0 {
            g.fade(h, || g.rect(box_, 7.0, p.up));
        }
        if d == m.day {
            g.stroke(ui.glide_rect(id("dia"), box_).inset(-1.0), 8.0, p.text, 1.5);
        }
        g.text(
            &d.day().to_string(),
            r(c.x, c.y, cw, row - 4.0),
            dial(14.0),
            if d == today { p.on_accent } else { p.text },
            Al::C,
        );
        let n = m.events_on(d).len().min(4);
        for k in 0..n {
            let x = c.x + cw / 2.0 + (k as f32 - (n - 1) as f32 / 2.0) * 4.0 - 0.75;
            g.rect(r(x, c.y + row - 9.0, 1.5, 4.0), 0.0, if d == today { p.on_accent } else { p.accent });
        }
    }
    y + ((lead + len + 6) / 7) as f32 * row
}

fn agenda(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, &tf!("{} de {}", month(m.month), m.month.year()));
    ui.ibtn(r(X + W - 60.0, 14.0, 30.0, 30.0), '\u{E76B}', 12.0, Act::Month(-1), tr("Mês anterior"));
    ui.ibtn(r(X + W - 28.0, 14.0, 30.0, 30.0), '\u{E76C}', 12.0, Act::Month(1), tr("Próximo mês"));
    y = grid(ui, m, X, y, W, 34.0) + 12.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y += 12.0;
    g.text(&day_name(m.day), r(X, y, W, 22.0), txt(14.0).bold(), p.text, Al::L);
    y += 28.0;
    let ev = m.events_on(m.day);
    if ev.is_empty() {
        g.text(tr("Nada marcado"), r(X, y, W, 22.0), txt(14.0), p.muted, Al::L);
        y += 30.0;
    }
    for (e, i) in ev {
        let t = if e.all_day { tr("dia todo").into() } else { e.start.format("%H:%M").to_string() };
        g.text(&t, r(X, y, 58.0, 22.0), dial(14.0), p.accent, Al::L);
        g.text(&e.title, r(X + 64.0, y, W - 92.0, 22.0), txt(14.0), p.text, Al::L);
        if let Some(i) = i {
            ui.ibtn(r(X + W - 24.0, y - 2.0, 26.0, 26.0), '\u{E711}', 11.0, Act::EventDel(i), tr("Apagar evento"));
        }
        y += 28.0;
    }
    y = field(ui, m, y + 4.0, Input::Event, "", tr("Marcar, como “dentista sex 14h30”"));
    if let Some(e) = &m.ics_error {
        y = note(ui, e, y + 10.0);
    }
    y
}

fn clima(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let Some(w) = &m.weather else {
        let y = title(ui, tr("Clima"));
        let y = field(ui, m, y, Input::City, &m.cfg.cidade, tr("Sua cidade"));
        let y = y + 8.0;
        let label = if m.locating { tr("Procurando…") } else { tr("Usar a cidade mais próxima") };
        ui.button(r(X, y, W, 34.0), label, Act::Locate, m.cfg.cidade.is_empty());
        let mut y = y + 34.0;
        if let Some(e) = &m.place_error {
            y = note(ui, e, y + 10.0) + 8.0;
            ui.button(
                r(X, y, W, 34.0),
                tr("Abrir a localização do Windows"),
                Act::Open("ms-settings:privacy-location"),
                false,
            );
            y += 34.0;
        }
        let t = if m.cfg.cidade.is_empty() {
            tr(
                "A posição é comparada com uma lista de cidades aqui no PC e esquecida. Só a cidade vai para o Open-Meteo, que faz a previsão.",
            )
        } else {
            tr("Sem previsão ainda. Confira o nome da cidade e a internet.")
        };
        return note(ui, t, y + 10.0);
    };
    let mut y = title(ui, &w.city);
    g.text(&format!("{:.0}°", w.temp), r(X, y, 150.0, 64.0), dial(60.0), p.text, Al::L);
    ui.weather_icon(w.code, r(X + W - 56.0, y + 4.0, 56.0, 56.0));
    y += 68.0;
    g.text(weather_text(w.code), r(X, y, W, 22.0), txt(15.0).bold(), p.text, Al::L);
    y += 22.0;
    let t = tf!("Sensação de {:.0}°, umidade {:.0}%, vento {:.0}\u{A0}km/h", w.feels, w.humidity, w.wind);
    y = note(ui, &t, y) + 16.0;

    // 24 horas: a altura do traço é a temperatura, a base clara é a chance de chuva.
    let (lo, hi) = w.hours.iter().fold((f32::MAX, f32::MIN), |a, h| (a.0.min(h.1), a.1.max(h.1)));
    let step = W / 24.0;
    for (i, (t, c, rain)) in w.hours.iter().enumerate() {
        let k = if hi > lo { (c - lo) / (hi - lo) } else { 0.5 };
        let (x, h) = (X + i as f32 * step, 14.0 + 40.0 * k);
        g.rect(r(x, y + 70.0 - h, step - 4.0, h), 2.0, p.line);
        g.rect(r(x, y + 70.0 - h * rain / 100.0, step - 4.0, h * rain / 100.0), 2.0, p.accent);
        if i % 6 == 0 {
            g.text(&format!("{c:.0}°"), r(x, y + 70.0 - h - 17.0, 40.0, 15.0), dial(12.0), p.text, Al::L);
            g.text(&format!("{}h", t.hour()), r(x, y + 74.0, 40.0, 15.0), dial(12.0), p.muted, Al::L);
        }
    }
    y = note(ui, tr("Parte colorida: chance de chuva"), y + 94.0) + 12.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y += 10.0;
    for (d, code, a, b) in &w.days {
        let n = if *d == m.now.date_naive() { tr("hoje") } else { weekday(*d) };
        g.text(n, r(X, y, 100.0, 26.0), txt(14.0), p.text, Al::L);
        ui.weather_icon(*code, r(X + 120.0, y + 3.0, 20.0, 20.0));
        g.text(&format!("{a:.0}°"), r(X + W - 100.0, y, 44.0, 26.0), dial(14.0), p.muted, Al::R);
        g.text(&format!("{b:.0}°"), r(X + W - 46.0, y, 46.0, 26.0), dial(14.0), p.text, Al::R);
        y += 28.0;
    }
    y
}

/// Botão no canto do título, do tamanho do texto dele em cada tema.
pub fn corner(ui: &mut Ui, label: &'static str, act: Act) {
    let w = ui.g.width(label, txt(13.0).bold()) + 22.0;
    ui.button(r(X + W - w, 14.0, w, 30.0), label, act, false);
}

fn tarefas(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Tarefas"));
    if m.st.todos.iter().any(|t| t.done) {
        corner(ui, tr("Limpar concluídas"), Act::TodoClear);
    }
    y = field(ui, m, y, Input::Todo, "", tr("Anotar uma tarefa")) + 12.0;
    if m.st.todos.is_empty() {
        return note(ui, tr("Escreva a hora junto que eu lembro: “remédio 22h”, “ligar em 20 min”."), y);
    }
    let now = m.now.naive_local();
    for (i, t) in m.st.todos.iter().enumerate() {
        let verb = if t.done { tr("Reabrir") } else { tr("Concluir") };
        let hot = ui.row(r(X - 8.0, y, W + 16.0, 32.0), Act::Todo(i), format!("{verb}: {}", t.text));
        g.icon(
            if t.done { '\u{E73A}' } else { '\u{E739}' },
            r(X, y, 20.0, 32.0),
            16.0,
            if t.done { p.accent } else { p.muted },
        );
        let late = t.late(now);
        let time = t.at.filter(|_| !t.done && !hot).map(|a| when(a, now)).unwrap_or_default();
        let tw = if hot { 64.0 } else { g.width(&time, dial(13.0)) + 8.0 };
        g.text(&t.text, r(X + 30.0, y, W - 34.0 - tw, 32.0), txt(14.0), if t.done { p.muted } else { p.text }, Al::L);
        g.text(&time, r(X, y, W, 32.0), dial(13.0), if late { p.alert } else { p.accent }, Al::R);
        if hot {
            if !t.done {
                ui.ibtn(
                    r(X + W - 56.0, y + 2.0, 28.0, 28.0),
                    '\u{E916}',
                    14.0,
                    Act::TodoMenu(i),
                    tr("Lembrar ou focar"),
                );
            }
            ui.ibtn(r(X + W - 26.0, y + 2.0, 28.0, 28.0), '\u{E74D}', 13.0, Act::TodoDel(i), tr("Apagar tarefa"));
        }
        y += 34.0;
        // atrasada já mostra o que dá para fazer com ela
        let open = ui.ease(
            id(("opções", &t.text)),
            0.0,
            f32::from(u8::from(!t.done && (m.todo_open == Some(i) || late))),
            14.0,
        );
        if open > 0.0 {
            let last =
                if t.at.is_some() { (tr("Sem hora"), Act::Remind(i, 0)) } else { (tr("Amanhã"), Act::Remind(i, -1)) };
            let chips = [
                ("15 min", Act::Remind(i, 900)),
                (tr("1 hora"), Act::Remind(i, 3600)),
                last,
                (tr("Focar"), Act::Work(i)),
            ];
            let part = (W - 18.0) / 4.0;
            g.fade(open, || {
                for (n, (label, act)) in chips.into_iter().enumerate() {
                    ui.button(r(X + n as f32 * (part + 6.0), y - 8.0 * (1.0 - open), part, 28.0), label, act, false);
                }
            });
            y += 38.0 * open;
        }
    }
    note(ui, tr("Escreva a hora junto que eu lembro: “remédio 22h”, “ligar em 20 min”."), y + 6.0)
}

fn tela(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Tempo de tela"));
    let v = m.screen_today();
    let total: u32 = v.iter().map(|a| a.1).sum();
    if total < 60 {
        return note(ui, tr("A contagem de hoje começou agora. Ela fica só neste PC."), y);
    }
    g.text(&span(total as u64 / 60 * 60), r(X, y, W, 44.0), dial(38.0), p.text, Al::L);
    y += 56.0;
    let max = v[0].1.max(1) as f32;
    for (n, s) in v.iter().take(7) {
        g.text(n, r(X, y, W - 100.0, 20.0), txt(14.0), p.text, Al::L);
        g.text(
            &if *s < 60 { "< 1 min".into() } else { span(*s as u64 / 60 * 60) },
            r(X + W - 100.0, y, 100.0, 20.0),
            dial(13.0),
            p.muted,
            Al::R,
        );
        ui.ruler(r(X, y + 22.0, W, 7.0), *s as f32 / max, 61, p.accent);
        y += 40.0;
    }
    let today = m.now.date_naive();
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y += 14.0;
    let days: Vec<u32> =
        (0..7).map(|i| m.st.screen.get(&(today - Days::days(6 - i))).map(|d| d.values().sum()).unwrap_or(0)).collect();
    let top = *days.iter().max().unwrap_or(&1) as f32;
    for (i, s) in days.iter().enumerate() {
        let (x, h) = (X + i as f32 * W / 7.0, 3.0 + 46.0 * *s as f32 / top.max(1.0));
        g.rect(r(x, y + 50.0 - h, W / 7.0 - 6.0, h), 3.0, if i == 6 { p.accent } else { p.line });
        let d = today - Days::days(6 - i as i64);
        g.text(&first(weekday(d), 3), r(x, y + 54.0, W / 7.0 - 6.0, 16.0), txt(12.0), p.muted, Al::C);
    }
    y + 72.0
}

fn relogios(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Relógios do mundo"));
    for z in &m.cfg.relogios {
        let Ok(tz) = z.parse::<chrono_tz::Tz>() else {
            y = note(ui, &tf!("Fuso desconhecido: {}", z), y) + 10.0;
            continue;
        };
        let t = m.now.with_timezone(&tz);
        g.text(&super::bar::city(z), r(X, y, W - 90.0, 24.0), txt(15.0), p.text, Al::L);
        let diff = (t.date_naive() - m.now.date_naive()).num_days();
        let day = [tr("ontem"), tr("hoje"), tr("amanhã")][(diff + 1).clamp(0, 2) as usize];
        g.text(day, r(X, y + 22.0, 90.0, 18.0), txt(12.0), p.muted, Al::L);
        g.text(&t.format("%H:%M").to_string(), r(X + W - 100.0, y, 100.0, 34.0), dial(26.0), p.text, Al::R);
        ui.ruler(r(X + 64.0, y + 26.0, 130.0, 9.0), t.num_seconds_from_midnight() as f32 / 86400.0, 25, p.accent);
        y += 54.0;
    }
    y
}

fn moedas(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Moedas"));
    if m.coins.is_empty() {
        return note(ui, tr("Sem cotação ainda. Os preços vêm do CoinGecko a cada 5 minutos."), y);
    }
    for (id, v, d) in &m.coins {
        let n = first(id, 1).to_uppercase() + &id.chars().skip(1).collect::<String>();
        g.text(&n, r(X, y, 120.0, 34.0), txt(15.0), p.text, Al::L);
        g.text(&money(*v), r(X + 90.0, y, W - 90.0, 22.0), dial(18.0), p.text, Al::R);
        let t = tf!(
            "{} {}% em 24\u{A0}h",
            if *d >= 0.0 { "▲" } else { "▼" },
            format!("{:.1}", d.abs()).replace('.', crate::idioma::ponto())
        );
        g.text(
            &t,
            r(X + 90.0, y + 22.0, W - 90.0, 18.0),
            dial(12.0),
            if *d >= 0.0 { p.accent } else { p.alert },
            Al::R,
        );
        y += 52.0;
    }
    y
}

fn github(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let y = title(ui, "GitHub");
    let mut y = field(ui, m, y, Input::Github, &m.cfg.github, tr("Seu usuário")) + 14.0;
    let Some(v) = &m.github else {
        let t = if m.cfg.github.is_empty() {
            tr("Mostra só atividade pública, sem senha nem token.")
        } else {
            tr("Sem resposta do GitHub ainda.")
        };
        return note(ui, t, y);
    };
    let top = *v.iter().max().unwrap_or(&1) as f32;
    let cw = W / v.len() as f32;
    for (i, n) in v.iter().enumerate() {
        let h = 4.0 + 56.0 * *n as f32 / top.max(1.0);
        g.rect(r(X + i as f32 * cw, y + 60.0 - h, cw - 4.0, h), 3.0, if *n > 0 { p.accent } else { p.line });
    }
    y += 72.0;
    y = pair(ui, y, tr("Hoje"), &v.last().unwrap_or(&0).to_string());
    pair(ui, y, tr("Últimos 14 dias"), &v.iter().sum::<u32>().to_string())
}

fn switch(ui: &mut Ui, y: f32, on: bool, act: Act, label: &str, sub: &str) -> f32 {
    let h = if sub.is_empty() { 36.0 } else { 50.0 };
    let state = if on { "ligado" } else { "desligado" };
    ui.row(r(X - 8.0, y, W + 16.0, h), act, format!("{label}: {state}"));
    let (g, p) = (ui.g, ui.p);
    if sub.is_empty() {
        g.text(label, r(X, y, W - 56.0, h), txt(14.0), p.text, Al::L);
    } else {
        g.text(label, r(X, y + 5.0, W - 56.0, 20.0), txt(14.0), p.text, Al::L);
        g.text(sub, r(X, y + 25.0, W - 56.0, 18.0), txt(12.0), p.muted, Al::L);
    }
    let t = r(X + W - 40.0, y + h / 2.0 - 11.0, 40.0, 22.0);
    let to = f32::from(u8::from(on));
    let at = ui.bounce(id(("chave", label)), to);
    let k = at.clamp(0.0, 1.0);
    g.fade(1.0 - k, || g.stroke(t, 11.0, p.muted, 1.5));
    g.fade(k, || g.rect(t, 11.0, p.accent));
    // no meio do caminho a bolinha estica e vira uma pílula
    let (rad, long) = (6.5 + k, 28.0 * k * (1.0 - k));
    let x = t.x + 11.0 + (t.w - 22.0) * at.clamp(-0.12, 1.12);
    let ball = r(x - rad - long / 2.0, t.y + 11.0 - rad, 2.0 * rad + long, 2.0 * rad);
    g.rect(ball, rad / ui.skin.look.round().max(0.1), p.muted.mix(p.on_accent, k));
    y + h
}

fn rapido(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Controles"));
    ui.ibtn(r(X + W - 30.0, 14.0, 32.0, 32.0), '\u{E713}', 16.0, Act::Panel(Panel::Config), tr("Configurar o Rovy"));
    let slide = |ui: &mut Ui, y: f32, glyph: char, v: f32, act: Act, name: &str| {
        ui.slider(r(X + 42.0, y + 10.0, W - 90.0, 14.0), v, 41, act, name);
        g.text(&format!("{:.0}", v * 100.0), r(X + W - 40.0, y, 40.0, 34.0), dial(16.0), p.text, Al::R);
        if name != tr("Volume") {
            g.icon(glyph, r(X - 6.0, y, 32.0, 34.0), 16.0, p.muted);
        }
        y + 44.0
    };
    let name = if m.mute { tr("Ligar o som") } else { tr("Silenciar") };
    ui.ibtn(r(X - 6.0, y + 1.0, 32.0, 32.0), super::bar::volume_icon(m), 16.0, Act::Mute, name);
    y = slide(ui, y, ' ', m.vol, Act::Volume, tr("Volume"));
    if let Some(b) = m.bright {
        y = slide(ui, y, '\u{E706}', b, Act::Bright, tr("Brilho"));
    }
    y += 4.0;
    if let Some(on) = m.links.wifi {
        let sub = if on { m.links.net.as_deref().unwrap_or(tr("Sem conexão")) } else { "" };
        y = switch(ui, y, on, Act::Link(LinkCmd::Wifi), "Wi-Fi", sub);
    } else {
        y = pair(ui, y + 4.0, tr("Rede"), m.links.net.as_deref().unwrap_or(tr("Sem conexão"))) + 4.0;
    }
    if let Some(on) = m.links.bt {
        y = switch(ui, y, on, Act::Link(LinkCmd::Bluetooth), "Bluetooth", "");
    }
    y = switch(ui, y, m.dark, Act::Dark, tr("Tema escuro do Windows"), "");
    for (n, b) in &m.links.devices {
        g.icon('\u{E7F6}', r(X, y, 20.0, 34.0), 15.0, p.muted);
        g.text(n, r(X + 28.0, y, W - 140.0, 34.0), txt(14.0), p.text, Al::L);
        match b {
            Some(b) => {
                ui.ruler(r(X + W - 96.0, y + 12.0, 50.0, 10.0), *b as f32 / 100.0, 13, p.accent);
                g.text(&format!("{b}%"), r(X + W - 42.0, y, 42.0, 34.0), dial(13.0), p.text, Al::R);
            }
            None => g.text("conectado", r(X + W - 100.0, y, 100.0, 34.0), txt(13.0), p.muted, Al::R),
        }
        y += 36.0;
    }
    y += 12.0;
    if m.cfg.vivos.is_empty() {
        ui.button(r(X, y, W, 36.0), tr("Papéis de parede"), Act::Panel(Panel::Papeis), true);
    } else {
        let half = (W - 8.0) / 2.0;
        ui.button(r(X, y, half, 36.0), tr("Papéis de parede"), Act::Panel(Panel::Papeis), true);
        ui.button(r(X + half + 8.0, y, half, 36.0), tr("Desligar animado"), Act::VivoOff, false);
    }
    y += 44.0;
    let part = (W - 16.0) / 3.0;
    for (i, (label, act)) in [
        (tr("Temas"), Act::Panel(Panel::Temas)),
        (tr("Bandeja"), Act::Panel(Panel::Bandeja)),
        ("Windows", Act::Open("ms-settings:")),
    ]
    .into_iter()
    .enumerate()
    {
        ui.button(r(X + i as f32 * (part + 8.0), y, part, 34.0), label, act, false);
    }
    y + 34.0
}

fn config(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p, c) = (ui.g, ui.p, &m.cfg);
    let mut y = title(ui, "Rovy");
    let soft = ui.bounce(id("rovy"), 0.0);
    super::mascote::rovy(g, X + g.width("Rovy", txt(18.0).bold()) + 26.0, 30.0, 30.0, p.accent, p.on_accent, soft, 0.0);
    ui.button(r(X, y, W, 36.0), &tf!("Tema: {}", c.tema.name()), Act::Panel(Panel::Temas), true);
    y += 44.0;
    ui.button(r(X, y, W, 36.0), tr("Papéis de parede"), Act::Panel(Panel::Papeis), false);
    y += 46.0;
    // cada um com o nome na própria língua: quem caiu no idioma errado acha o seu
    g.icon('\u{E774}', r(X, y, 20.0, 30.0), 15.0, p.muted);
    let mut x = X + 28.0;
    let all = std::iter::once(("", tr("Automático"))).chain(crate::idioma::IDIOMAS.iter().map(|i| (i.0, i.1)));
    for (code, name) in all {
        let w = g.width(name, txt(13.0).bold()) + 14.0;
        ui.button(r(x, y, w, 30.0), name, Act::Idioma(code), c.idioma == code);
        x += w + 3.0;
    }
    y += 42.0;
    y = switch(
        ui,
        y,
        c.tecla_win,
        Act::Toggle(Set::WinKey),
        tr("Tecla Win abre a busca"),
        tr("Win com outra tecla segue igual"),
    );
    y = switch(
        ui,
        y,
        c.alt_tab,
        Act::Toggle(Set::AltTab),
        tr("Alt+Tab com busca"),
        tr("Em tela cheia vale o do Windows"),
    );
    y = switch(
        ui,
        y,
        c.esconder_barra_do_windows,
        Act::Toggle(Set::HideTaskbar),
        tr("Esconder a barra do Windows"),
        tr("Ela volta quando o Rovy fecha"),
    );
    y = switch(
        ui,
        y,
        c.barra_em_todos_os_monitores,
        Act::Toggle(Set::AllMonitors),
        tr("Barra em todos os monitores"),
        tr("Desligado, fica só no principal"),
    );
    y = switch(
        ui,
        y,
        c.nomes_no_centro,
        Act::Toggle(Set::Names),
        tr("Nome no centro"),
        tr("Ao passar o mouse, em vez de embaixo do item"),
    );
    y = switch(
        ui,
        y,
        c.musica_na_barra,
        Act::Toggle(Set::Music),
        tr("Player na barra"),
        tr("Entre os apps e o centro, quando há música"),
    );
    y = switch(
        ui,
        y,
        c.navegador_no_player,
        Act::Toggle(Set::Web),
        tr("Navegador no player"),
        tr("YouTube e outras abas, além dos apps de música"),
    );
    y = switch(ui, y, m.autostart, Act::Toggle(Set::Autostart), tr("Abrir junto com o Windows"), "");
    y = switch(
        ui,
        y,
        c.letras_de_musica,
        Act::Toggle(Set::Lyrics),
        tr("Letra da música"),
        tr("Envia título e artista ao LRCLIB"),
    );
    let on = m.spotify.fase == crate::spotify::Fase::Dentro;
    let say = if on { tr("Spotify ligado") } else { tr("Ligar o Spotify") };
    ui.button(r(X, y + 4.0, W, 34.0), say, Act::Panel(Panel::Spotify), false);
    y += 46.0;
    y = switch(
        ui,
        y,
        c.ler_notificacoes,
        Act::Toggle(Set::Notifs),
        tr("Mensagens e códigos"),
        tr("Lê notificações, nada sai do PC"),
    );
    if let Some(e) = &m.notif_error {
        y = note(ui, e, y + 4.0) + 6.0;
    }
    y += 10.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y += 12.0;
    y = field(ui, m, y, Input::City, &c.cidade, tr("Cidade do clima")) + 8.0;
    let n = c.calendarios.len();
    let have = match n {
        0 => String::new(),
        1 => tr("1 calendário ligado").into(),
        n => tf!("{} calendários ligados", n),
    };
    y = field(ui, m, y, Input::Ics, &have, tr("Endereço ICS da agenda"));
    if n > 0 {
        ui.button(r(X, y + 8.0, W, 32.0), tr("Desligar calendários"), Act::IcsDel, false);
        y += 40.0;
    }
    y = note(ui, tr("Google Agenda e Outlook têm um endereço ICS secreto nas configurações do calendário."), y + 8.0)
        + 14.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    y += 12.0;
    g.text(tr("Instrumentos na barra"), r(X, y, W, 22.0), txt(14.0).bold(), p.text, Al::L);
    y += 28.0;
    let custom = c.personalizados.iter().map(|x| format!("custom:{}", x.nome));
    let ids = WIDGETS.iter().map(|w| w.0.to_string()).chain(custom);
    for (i, id) in ids.enumerate() {
        let on = c.widgets.contains(&id);
        let name = super::bar::widget_name(&id);
        let (cx, cy) = (X + (i % 2) as f32 * (W / 2.0), y + (i / 2) as f32 * 32.0);
        ui.row(
            r(cx - 6.0, cy, W / 2.0, 30.0),
            Act::Widget(id),
            format!("{name}: {}", if on { tr("na barra") } else { tr("fora da barra") }),
        );
        g.icon(
            if on { '\u{E73A}' } else { '\u{E739}' },
            r(cx, cy, 18.0, 30.0),
            15.0,
            if on { p.accent } else { p.muted },
        );
        g.text(&name, r(cx + 26.0, cy, W / 2.0 - 36.0, 30.0), txt(13.0), p.text, Al::L);
    }
    y += ((WIDGETS.len() + c.personalizados.len()).div_ceil(2)) as f32 * 32.0 + 12.0;
    let half = (W - 8.0) / 2.0;
    ui.button(r(X, y, half, 34.0), tr("Abrir config.toml"), Act::ConfigFile, false);
    ui.button(r(X + half + 8.0, y, half, 34.0), tr("Fechar Rovy"), Act::Quit, false);
    y + 34.0
}

/// Cartões com uma miniatura de verdade de cada tema: clicou, trocou.
/// As cores do vidro, em duas fileiras; a primeira opção segue o papel de parede.
fn vidro(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let now = m.cfg.cor_do_vidro.and_then(|i| crate::theme::VIDROS.get(i)).map(|v| tr(v.0));
    let say = now.map_or(tr("Cor do vidro: a do papel").into(), |n| tf!("Cor do vidro: {}", n));
    g.text(&say, r(X, y, W, 22.0), txt(13.0), p.muted, Al::L);
    let (n, gap) = (9, 6.0);
    let s = (W - gap * (n - 1) as f32) / n as f32;
    let all = std::iter::once((None, tr("a do papel de parede"), None))
        .chain(crate::theme::VIDROS.iter().enumerate().map(|(i, v)| (Some(i), tr(v.0), Col::hex(v.1))));
    for (k, (pick, name, c)) in all.enumerate() {
        let rc = r(X + (k % n) as f32 * (s + gap), y + 28.0 + (k / n) as f32 * (28.0 + gap), s, 28.0);
        let hot = ui.hit(rc, Act::Vidro(pick), tf!("Vidro na cor {}", name));
        let (on, heat) = (m.cfg.cor_do_vidro == pick, ui.heat(rc, hot));
        match c {
            Some(c) => g.rect(rc, 6.0, c),
            None => {
                g.rect(rc, 6.0, p.up);
                g.icon('\u{E91B}', rc, 14.0, p.text);
            }
        }
        g.stroke(rc, 6.0, p.line, 1.0);
        if on || heat > 0.0 {
            g.fade(if on { 1.0 } else { heat }, || g.stroke(rc.inset(-2.0), 8.0, p.accent, 2.0));
        }
    }
    y + 28.0 + 2.0 * (28.0 + gap) + 10.0
}

fn temas(ui: &mut Ui, m: &Model, h: f32, scroll: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Temas"));
    if m.cfg.tema.glass() {
        y = vidro(ui, m, y);
    }
    let (cw, ch) = ((W - 12.0) / 2.0, 92.0);
    for (i, look) in Look::ALL.into_iter().enumerate() {
        let (x, cy) = (X + (i % 2) as f32 * (cw + 12.0), y + (i / 2) as f32 * (ch + 32.0));
        let on = m.cfg.tema == look;
        let hot = ui.hit(r(x, cy, cw, ch + 24.0), Act::Theme(look), tf!("Usar o tema {}", look.name()));
        let card = r(x, cy, cw, ch);
        if card.bottom() + 32.0 < scroll || card.y > scroll + h {
            continue; // fora da vista
        }
        let skin = m.skin_for(look);
        g.clip(card, || {
            let mine = g.set_look(look);
            match &m.blur {
                Some(b) => g.image(b, card, 0.0),
                None => g.rect(card, 0.0, p.line),
            }
            // o cartão é uma tela em miniatura: barra em cima, painel embaixo
            g.shift(x, cy, || {
                let mut bar = Ui::themed(g, m, skin, true);
                bar.screen = (cw, ch);
                bar.surface(r(38.0, -20.0, cw - 76.0, 42.0), 8.0);
                g.text("14:32", r(44.0, 0.0, 44.0, 21.0), dial(11.0).bold(), bar.p.text, Al::L);
                bar.ruler(r(cw - 68.0, 7.0, 24.0, 8.0), 0.6, 6, bar.p.accent);
            });
            let (px, py) = (x + 12.0, cy + 32.0);
            g.shift(px, py, || {
                let mut pan = Ui::themed(g, m, skin, false);
                (pan.at, pan.screen) = ((12.0, 32.0), (cw, ch));
                pan.surface(r(0.0, 0.0, cw - 24.0, 80.0), 8.0);
                g.text("Aa", r(10.0, 6.0, 40.0, 24.0), txt(16.0).bold(), pan.p.text, Al::L);
                g.text(tr("texto"), r(40.0, 7.0, 40.0, 24.0), txt(11.0), pan.p.muted, Al::L);
                pan.knob(r(cw - 68.0, 9.0, 34.0, 18.0), 5.0, pan.p.accent);
                pan.ruler(r(10.0, 40.0, cw - 44.0, 9.0), 0.45, 25, pan.p.accent);
            });
            g.set_look(mine);
        });
        let k = ui.ease(id(("tema", i)), 0.0, f32::from(u8::from(on)), 14.0);
        g.stroke(card.inset(-1.0), 3.0, p.line.mix(p.accent, k.max(ui.heat(card, hot))), 1.0 + 1.5 * k);
        let name = r(x, cy + ch + 3.0, cw, 20.0);
        if on {
            g.icon('\u{E73E}', r(x, name.y, 16.0, 20.0), 13.0, p.accent);
        }
        let dx = if on { 20.0 } else { 0.0 };
        g.text(
            look.name(),
            R { x: x + dx, w: cw - dx, ..name },
            if on { txt(13.0).bold() } else { txt(13.0) },
            p.text,
            Al::L,
        );
    }
    y += Look::ALL.len().div_ceil(2) as f32 * (ch + 32.0) + 4.0;
    ui.button(r(X, y, W, 36.0), tr("Escolher papel de parede"), Act::Panel(Panel::Papeis), true);
    y += 44.0;
    if !m.cfg.papel_original.is_empty() {
        ui.button(r(X, y, W, 34.0), tr("Voltar ao meu papel de parede"), Act::WallBack, false);
        y += 42.0;
    }
    y += 4.0;
    for (k, t) in [
        ("Win", tr("busca tudo")),
        ("Alt+Tab", tr("troca, e digitar filtra")),
        (tr("Na barra"), tr("botão direito ajusta")),
    ] {
        g.text(k, r(X, y, 92.0, 22.0), txt(13.0).bold(), p.text, Al::L);
        g.text(t, r(X + 94.0, y, W - 94.0, 22.0), txt(13.0), p.muted, Al::L);
        y += 23.0;
    }
    y
}

fn app(ui: &mut Ui, m: &Model, key: &str) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let Some(a) = m.apps.iter().find(|a| a.key == key) else {
        let y = title(ui, tr("App fechado"));
        return note(ui, tr("As janelas dele já foram fechadas."), y);
    };
    let mut y = title(ui, &a.name);
    for h in &a.wins {
        let Some(w) = m.wins.iter().find(|w| w.hwnd == *h) else { continue };
        ui.row(r(X - 8.0, y, W - 20.0, 32.0), Act::Focus(*h), tf!("Ir para {}", w.title));
        g.text(&w.title, r(X, y, W - 40.0, 32.0), txt(14.0), p.text, Al::L);
        ui.ibtn(r(X + W - 26.0, y + 1.0, 30.0, 30.0), '\u{E711}', 12.0, Act::Close(*h), tr("Fechar esta janela"));
        y += 34.0;
    }
    y += 8.0;
    let half = (W - 8.0) / 2.0;
    ui.button(r(X, y, half, 34.0), tr("Nova janela"), Act::NewWindow(key.into()), false);
    let pin = if a.pin.is_some() { tr("Desafixar") } else { tr("Fixar na barra") };
    ui.button(r(X + half + 8.0, y, half, 34.0), pin, Act::Pin(key.into()), false);
    y + 34.0
}

fn bandeja(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Bandeja"));
    if m.tray.is_empty() {
        return note(ui, tr("Nenhum programa deixou um ícone aqui."), y);
    }
    // cada programa com o nome e, embaixo, o que ele está dizendo agora
    for t in &m.tray {
        let says = t.says();
        let says = match says.as_str() {
            "" if t.call == 0 => tr("Aberto antes do Rovy").into(),
            "" => tr("Aberto em segundo plano").into(),
            _ => says,
        };
        let name = if t.app.is_empty() { t.name() } else { &t.app };
        ui.row(r(X - 8.0, y, W + 16.0, 50.0), Act::Icon(t.hwnd, t.id), t.full());
        ui.tray_icon(t, r(X, y + 13.0, 24.0, 24.0));
        g.text(name, r(X + 38.0, y + 5.0, W - 78.0, 20.0), txt(14.0).bold(), p.text, Al::L);
        g.text(&says, r(X + 38.0, y + 25.0, W - 78.0, 18.0), txt(12.5), p.muted, Al::L);
        ui.ibtn(
            r(X + W - 30.0, y + 9.0, 32.0, 32.0),
            '\u{E712}',
            14.0,
            Act::IconMenu(t.hwnd, t.id),
            tr("Menu do programa"),
        );
        y += 52.0;
    }
    note(ui, tr("Clique abre o programa. Os três pontos, ou o botão direito, abrem o menu dele."), y + 8.0)
}

/// O que o botão direito no Rovy mostra, como no Iniciar do Windows.
fn atalhos(ui: &mut Ui) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Atalhos"));
    let mut line = |ui: &mut Ui, glyph: char, name: &str, act: Act| {
        ui.row(r(X - 8.0, y, W + 16.0, 34.0), act, name);
        g.icon(glyph, r(X, y, 20.0, 34.0), 15.0, p.accent);
        g.text(name, r(X + 32.0, y, W - 32.0, 34.0), txt(14.0), p.text, Al::L);
        y += 35.0;
    };
    let tool = |ui: &mut Ui, line: &mut dyn FnMut(&mut Ui, char, &str, Act), i: usize| {
        let t = crate::search::TOOLS[i];
        line(ui, t.3, tr(t.0), Act::Tool(i));
    };
    tool(ui, &mut line, 0);
    line(ui, '\u{E8B7}', tr("Explorador de Arquivos"), Act::Folder);
    line(ui, '\u{E713}', tr("Configurações do Windows"), Act::Open("ms-settings:"));
    line(ui, '\u{E71D}', tr("Aplicativos instalados"), Act::Open("ms-settings:appsfeatures"));
    for i in [5, 2, 3, 1] {
        tool(ui, &mut line, i);
    }
    line(ui, '\u{E790}', tr("Configurar o Rovy"), Act::Panel(Panel::Config));
    y
}

fn mais(ui: &mut Ui, m: &Model) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let mut y = title(ui, tr("Instrumentos"));
    // só os que não couberam: os outros já estão na barra
    let all = super::bar::hidden(ui, m, ui.screen.0);
    for (wid, q) in &all {
        let name = super::bar::widget_name(wid);
        ui.row(r(X - 8.0, y, W + 16.0, 34.0), Act::Panel(q.panel.clone()), name.clone());
        match (q.icon, &m.weather) {
            (_, Some(w)) if wid == "clima" => ui.weather_icon(w.code, r(X + 1.0, y + 8.0, 18.0, 18.0)),
            (i, _) => {
                g.icon(i.unwrap_or('\u{E943}'), r(X, y, 20.0, 34.0), 15.0, if q.alert { p.alert } else { p.muted })
            }
        }
        g.text(&name, r(X + 30.0, y, W * 0.6 - 30.0, 34.0), txt(14.0), p.text, Al::L);
        g.text(&q.text, r(X + W * 0.5, y, W * 0.5, 34.0), dial(14.0), p.text, Al::R);
        y += 36.0;
    }
    if all.is_empty() {
        return note(ui, tr("Todos os instrumentos cabem na barra."), y);
    }
    note(ui, tr("A ordem em Configurar define quem fica na barra."), y + 6.0)
}

fn custom(ui: &mut Ui, m: &Model, i: usize) -> f32 {
    let Some(c) = m.cfg.personalizados.get(i) else { return title(ui, tr("Widget removido")) };
    let y = title(ui, &c.nome);
    if !m.permitted(c) {
        let y =
            note(ui, tr("Este widget quer rodar o comando abaixo no seu PC. Só permita se souber o que ele faz."), y)
                + 10.0;
        let y = y + ui.g.para(&crate::parse::clean(&c.comando, 600), X, y, W, txt(13.0).bold(), ui.p.text) + 14.0;
        ui.button(r(X, y, W, 34.0), tr("Permitir este comando"), Act::Allow(i), true);
        return y + 34.0;
    }
    let v = m.custom.get(&i).map(String::as_str).unwrap_or("…");
    ui.g.text(v, r(X, y, W, 40.0), dial(28.0), ui.p.text, Al::L);
    note(ui, &tf!("Resultado de “{}”, a cada {}.", c.comando, span(c.segundos)), y + 48.0)
}
