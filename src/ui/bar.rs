//! A barra: apps à esquerda, instrumentos à direita. O meio é do mostrador (`dial.rs`).

use super::*;
use crate::tf;

/// Plaqueta pendurada na borda: reta em cima (o clique pega até o pixel 0), curva embaixo.
pub fn plate(ui: &Ui, x: f32, w: f32) {
    ui.surface(r(x, -20.0, w, PLATE_H + 20.0), 10.0);
}

pub fn draw(ui: &mut Ui, m: &Model, w: f32) {
    let free = side(w);
    left(ui, m, free);
    super::player::draw(ui, m, w);
    right(ui, m, w, w - free);
}

/// Largura de cada lado do mostrador.
pub fn side(w: f32) -> f32 {
    (w - DIAL_W) / 2.0 - 10.0
}

/// Quantos apps cabem até `end` e a largura da plaqueta deles.
pub fn apps(m: &Model, end: f32) -> (usize, f32) {
    let fit = (((end - 8.0 - 46.0) / 38.0) as usize).min(m.apps.len());
    (fit, 46.0 + fit as f32 * 38.0 + if fit > 0 { 6.0 } else { 0.0 })
}

fn left(ui: &mut Ui, m: &Model, end: f32) {
    let (fit, w) = apps(m, end);
    plate(ui, 8.0, ui.glide(id("apps"), w));
    let b = r(8.0, 0.0, 44.0, PLATE_H);
    let hot = ui.hit(b, Act::Launcher, tr("Buscar e abrir"));
    // a marca é o Rovy: olha para o mouse e amassa quando clicado
    let heat = ui.heat(b, hot);
    let soft =
        ui.bounce(id("marca"), 0.0) / 9.0 + 0.35 * ui.bounce(id("marca-perto"), f32::from(u8::from(hot)) * 6.0) / 6.0;
    let look = ui.mouse.filter(|_| hot).map_or(0.0, |m| (m.0 - b.x - 22.0) / 22.0);
    let look = ui.ease(id("marca-olho"), 0.0, look, 14.0);
    let c = ui.p.accent.mix(ui.p.text, heat * 0.5);
    super::mascote::rovy(ui.g, b.x + 22.0, 18.5, 23.0, c, ui.p.on_accent, soft, look);

    for (i, a) in m.apps.iter().take(fit).enumerate() {
        let b = r(54.0 + i as f32 * 38.0, 0.0, 38.0, PLATE_H);
        let hot = ui.hit(b, Act::App(i), a.name.clone());
        let on = ui.ease(id((4, &a.key)), 0.0, f32::from(u8::from(a.active)), 16.0);
        let c = Col { a: ui.p.up.a * on, ..ui.p.up }.mix(ui.p.line, ui.heat(b, hot));
        if c.a > 0.0 {
            ui.g.rect(r(b.x + 2.0, 3.0, 34.0, 27.0), 6.0, c);
        }
        // app novo desce para o lugar; quando um fecha, os vizinhos deslizam
        let (new, b) = (ui.ease(id((5, &a.key)), 0.0, 1.0, 12.0), R { x: ui.glide(id((6, &a.key)), b.x), ..b });
        let dy = ui.bounce(id((10, &a.key)), 0.0) - 12.0 * (1.0 - new);
        ui.g.fade(new, || ui.app_icon(m, &a.key, &a.name, r(b.x + 9.0, 5.0 + dy, 20.0, 20.0)));
        // Um tracinho por janela aberta.
        let n = a.wins.len().min(5);
        for k in 0..n {
            let x = b.x + 19.0 + (k as f32 - (n - 1) as f32 / 2.0) * 4.0 - 0.75;
            ui.g.rect(r(x, 27.0, 1.5, 4.0), 0.0, if a.active { ui.p.accent } else { ui.p.muted });
        }
    }
}

#[derive(Clone)]
pub struct Gauge {
    pub icon: Option<char>,
    pub text: String,
    /// O maior texto que este medidor costuma mostrar: o lugar dele já nasce desse tamanho.
    slot: String,
    ruler: Option<f32>,
    name: String,
    pub panel: Panel,
    pub alert: bool,
}

pub fn widget_name(id: &str) -> String {
    if let Some(c) = id.strip_prefix("custom:") {
        return c.into();
    }
    WIDGETS.iter().find(|w| w.0 == id).map(|w| tr(w.1).to_string()).unwrap_or_else(|| id.into())
}

pub fn gauge(m: &Model, id: &str) -> Option<Gauge> {
    let mut g = Gauge {
        icon: None,
        text: String::new(),
        slot: String::new(),
        ruler: None,
        name: widget_name(id),
        panel: Panel::Sistema(Parte::Tudo),
        alert: false,
    };
    let s = &m.sys;
    let ratio = |a: u64, b: u64| if b > 0 { a as f32 / b as f32 } else { 0.0 };
    match id {
        "papeis" => (g.icon, g.panel) = (Some('\u{EB9F}'), Panel::Papeis),
        "cpu" => {
            g.panel = Panel::Sistema(Parte::Cpu);
            (g.text, g.ruler) = (format!("CPU {}", pct(s.cpu)), Some(s.cpu));
            (g.icon, g.slot) = (Some(CHIP), "CPU 100%".into());
            g.alert = s.cpu > 0.9;
        }
        "memoria" => {
            g.panel = Panel::Sistema(Parte::Mem);
            let f = ratio(s.mem_used, s.mem_total);
            (g.text, g.ruler) = (format!("RAM {}", pct(f)), Some(f));
            (g.icon, g.slot) = (Some(CARD), "RAM 100%".into());
            g.alert = f > 0.9;
        }
        "rede" => {
            g.panel = Panel::Sistema(Parte::Rede);
            (g.icon, g.text) = (Some('\u{E896}'), format!("{}/s", bytes(s.down)));
            g.slot = "88,8\u{A0}MB/s".into();
        }
        "disco" => {
            g.panel = Panel::Sistema(Parte::Disco);
            (g.icon, g.text) = (Some('\u{EDA2}'), tf!("{} livres", bytes(s.disk_free)));
            g.alert = s.disk_total > 0 && ratio(s.disk_free, s.disk_total) < 0.05;
        }
        "clima" => {
            g.panel = Panel::Clima;
            g.text = m.weather.as_ref().map(|w| format!("{:.0}°", w.temp)).unwrap_or(tr("Clima").into());
            if let Some(w) = &m.weather {
                g.name = tf!("{}, {:.0}° em {}", weather_text(w.code), w.temp, w.city);
            }
        }
        "agenda" => {
            g.panel = Panel::Agenda;
            g.icon = Some('\u{E787}');
            g.text = match m.next_event(chrono::Duration::hours(24)) {
                Some(e) => format!("{} {}", e.start.format("%H:%M"), first(&e.title, 14)),
                None => tr("Livre").into(),
            };
        }
        "tarefas" => {
            g.panel = Panel::Tarefas;
            let n = m.st.todos.iter().filter(|t| !t.done).count();
            (g.icon, g.text) = (Some('\u{E73A}'), n.to_string());
            g.name = tf!("Tarefas: {} em aberto", n);
            let now = m.now.naive_local();
            g.alert = m.st.todos.iter().any(|t| t.late(now));
            let next = m.st.todos.iter().filter(|t| !t.done).filter_map(|t| Some((t.at?, &t.text))).min();
            if let Some((at, what)) = next {
                g.text = format!("{n} · {}", when(at, now));
                g.name = format!("{what}, {}", when(at, now));
            }
        }
        "foco" => {
            g.panel = Panel::Foco;
            g.icon = Some('\u{E916}');
            g.text = m.timer.as_ref().map(|t| count(t.left().as_secs())).unwrap_or(tr("Timer").into());
        }
        "tela" => {
            g.panel = Panel::Tela;
            let t: u32 = m.screen_today().iter().map(|a| a.1).sum();
            (g.icon, g.text) = (Some('\u{E7F4}'), span(t as u64 / 60 * 60));
        }
        "relogios" => {
            g.panel = Panel::Relogios;
            g.icon = Some('\u{E774}');
            let z = m.cfg.relogios.first()?;
            let tz: chrono_tz::Tz = z.parse().ok()?;
            g.text = format!("{} {}", city(z), m.now.with_timezone(&tz).format("%H:%M"));
        }
        "moedas" => {
            g.panel = Panel::Moedas;
            let c = m.coins.first();
            g.text = c.map(|c| money(c.1)).unwrap_or(tr("Moedas").into());
            g.icon = Some(match c {
                Some(c) if c.2 >= 0.0 => '\u{E74A}',
                Some(_) => '\u{E74B}',
                None => '\u{E8EF}',
            });
        }
        "github" => {
            g.panel = Panel::Github;
            g.icon = Some('\u{E943}');
            let n = m.github.as_ref().and_then(|v| v.last());
            g.text = n.map(|n| tf!("{} hoje", n)).unwrap_or("GitHub".into());
        }
        _ => {
            let n = id.strip_prefix("custom:")?;
            let i = m.cfg.personalizados.iter().position(|c| c.nome == n)?;
            g.panel = Panel::Custom(i);
            g.text = if m.permitted(&m.cfg.personalizados[i]) {
                m.custom.get(&i).cloned().unwrap_or("…".into())
            } else {
                "permitir?".into()
            };
        }
    }
    Some(g)
}

const CHIP: char = '\u{E950}';
const CARD: char = '\u{E964}';

/// Quais instrumentos não cabem na barra desta tela.
fn split(ui: &Ui, m: &Model, room: f32) -> (Vec<(String, Gauge, f32)>, usize, bool) {
    let all: Vec<(String, Gauge, f32)> = m
        .cfg
        .widgets
        .iter()
        .filter_map(|w| gauge(m, w).map(|g| (w.clone(), g)))
        .map(|(w, g)| {
            // de 9% para 10% nada anda: todo algarismo ocupa o lugar do mais largo
            let wide = |t: &str| ui.g.width(&t.replace(|c: char| c.is_ascii_digit(), "8"), NUM);
            let tw = if g.text.is_empty() { 0.0 } else { wide(&g.text).max(wide(&g.slot)) };
            (w, g, tw)
        })
        .collect();
    let total = |rulers: bool| all.iter().map(|g| 6.0 + size(m, g, rulers)).sum::<f32>();
    // Apertou? Primeiro saem as réguas dos medidores; se ainda faltar lugar, o resto vai para "+N".
    let rulers = total(true) <= room;
    let mut fit = all.len();
    if total(rulers) > room {
        let mut room = room - 46.0;
        fit = all
            .iter()
            .take_while(|g| {
                room -= 6.0 + size(m, g, rulers);
                room >= 0.0
            })
            .count();
    }
    (all, fit, rulers)
}

/// Só o texto já diz "CPU": na barra o desenho seria repetição.
fn drawn(m: &Model, wid: &str, g: &Gauge) -> bool {
    !matches!(wid, "cpu" | "memoria") && g.icon.is_some() || (wid == "clima" && m.weather.is_some())
}

fn size(m: &Model, x: &(String, Gauge, f32), rulers: bool) -> f32 {
    let iw = if drawn(m, &x.0, &x.1) { 22.0 } else { 0.0 };
    24.0 + iw - if x.2 == 0.0 { 6.0 } else { 0.0 } + x.2 + if rulers && x.1.ruler.is_some() { 40.0 } else { 0.0 }
}

pub fn city(tz: &str) -> String {
    tz.rsplit('/').next().unwrap_or(tz).replace('_', " ")
}

const NUM: Sty = dial(13.0);
/// O botão de minimizar tudo.
const CORNER: f32 = 32.0;

/// Largura do canto: rede, volume, bateria e o botão de minimizar.
fn corner(ui: &Ui, m: &Model) -> f32 {
    74.0 + m.sys.battery.map_or(0.0, |_| ui.g.width("100%", NUM) + 26.0) + CORNER
}

/// Os que estão em "+N" nesta tela.
pub fn hidden(ui: &Ui, m: &Model, w: f32) -> Vec<(String, Gauge)> {
    let start = w - side(w);
    let x = w - 8.0 - corner(ui, m);
    let x = x - tray_w(m, x, start).map_or(0.0, |t| t + 6.0);
    let (all, fit, _) = split(ui, m, x - start);
    all.into_iter().skip(fit).map(|g| (g.0, g.1)).collect()
}

fn right(ui: &mut Ui, m: &Model, w: f32, start: f32) {
    // Status, sempre no canto.
    let bat = m.sys.battery.map(|b| format!("{}%", b.0));
    let sw = corner(ui, m);
    let bw = sw - 74.0 - CORNER;
    let mut x = w - 8.0 - sw;
    plate(ui, x, sw);
    let rc = r(x, 0.0, sw - CORNER, PLATE_H);
    let hot = ui.hit(rc, Act::Panel(Panel::Rapido), tr("Controles rápidos"));
    let c = ui.p.muted.mix(ui.p.text, ui.heat(rc, hot));
    let net = match (&m.links.net, m.links.wifi) {
        (None, _) => '\u{F384}',
        (Some(_), Some(true)) => '\u{E701}',
        _ => '\u{E839}',
    };
    ui.g.icon(net, r(x + 10.0, 0.0, 22.0, PLATE_H), 15.0, c);
    ui.g.icon(volume_icon(m), r(x + 40.0, 0.0, 22.0, PLATE_H), 15.0, c);
    if let Some(t) = &bat {
        let charging = m.sys.battery.is_some_and(|b| b.1);
        ui.g.icon(if charging { '\u{E83E}' } else { '\u{E83F}' }, r(x + 68.0, 0.0, 20.0, PLATE_H), 15.0, c);
        ui.g.text(t, r(x + 90.0, 0.0, bw, PLATE_H), NUM, ui.p.text, Al::L);
    }

    // Vai até a quina: basta jogar o mouse no canto da tela.
    let rc = r(w - 8.0 - CORNER, 0.0, CORNER + 8.0, PLATE_H);
    let hot = ui.hit(rc, Act::Desktop, tr("Minimizar este monitor. Botão direito: todos"));
    let h = ui.heat(rc, hot);
    ui.g.rect(r(rc.x, 9.0, 1.0, PLATE_H - 18.0), 0.0, ui.p.line);
    let c = ui.p.muted.mix(ui.p.accent, h);
    let sq = r(rc.x + 9.0, 10.5, 16.0, 12.0);
    ui.g.stroke(sq, 2.5, c, 1.3);
    ui.g.rect(r(sq.x + 3.0, sq.bottom() - 4.5, sq.w - 6.0, 1.5), 0.5, c);

    x = tray(ui, m, x, start);
    let (all, fit, rulers) = split(ui, m, x - start);
    if fit < all.len() {
        x -= 6.0 + 40.0;
        plate(ui, x, 40.0);
        let rc = r(x, 0.0, 40.0, PLATE_H);
        let hot = ui.hit(rc, Act::Panel(Panel::Mais), tr("Mais instrumentos"));
        let c = ui.p.muted.mix(ui.p.text, ui.heat(rc, hot));
        ui.g.text(&format!("+{}", all.len() - fit), rc, NUM, c, Al::C);
    }
    for (wid, g, tw) in all.iter().take(fit).rev() {
        let gw = size(m, &(wid.clone(), g.clone(), *tw), rulers);
        let iw = if drawn(m, wid, g) { 22.0 } else { 0.0 };
        x -= 6.0 + gw;
        let hot = ui.hit(r(x, 0.0, gw, PLATE_H), Act::Panel(g.panel.clone()), g.name.clone());
        let x = ui.glide(id((7, wid)), x);
        plate(ui, x, gw);
        let h = ui.ease(id((8, wid)), 0.0, f32::from(u8::from(hot)), 18.0);
        if h > 0.0 {
            ui.g.fade(h, || ui.g.rect(r(x + 3.0, 3.0, gw - 6.0, 28.0), 7.0, ui.p.up));
        }
        let mark = if g.alert { ui.p.alert } else { ui.p.accent };
        if let Some(i) = g.icon.filter(|_| iw > 0.0 && wid != "clima") {
            ui.g.icon(i, r(x + 10.0, 0.0, 20.0, PLATE_H), 14.0, if g.alert { ui.p.alert } else { ui.p.muted });
        } else if let (true, Some(we)) = (iw > 0.0, &m.weather) {
            ui.weather_icon(we.code, r(x + 9.0, 8.0, 18.0, 18.0));
        }
        let rc = r(x + 12.0 + iw, 0.0, *tw, PLATE_H);
        match g.text.split_once(' ').filter(|_| g.ruler.is_some()) {
            // o nome preso à esquerda e o número à direita: só os algarismos mudam
            Some((a, b)) => {
                ui.g.text(a, R { w: tw + 4.0, ..rc }, NUM, ui.p.text, Al::L);
                ui.g.text(b, rc, NUM, ui.p.text, Al::R);
            }
            None if g.slot.is_empty() => ui.g.text(&g.text, R { w: tw + 4.0, ..rc }, NUM, ui.p.text, Al::L),
            None => ui.g.text(&g.text, rc, NUM, ui.p.text, Al::R),
        }
        if let Some(f) = g.ruler.filter(|_| rulers) {
            let f = ui.ease(id((9, wid)), 0.0, f.clamp(0.0, 1.0), 7.0);
            ui.marks(r(x + 12.0 + iw + tw + 8.0, 12.0, 32.0, 10.0), f, 9, mark);
        }
    }
}

/// Largura da bandeja, se há algo nela e ela cabe.
fn tray_w(m: &Model, x: f32, start: f32) -> Option<f32> {
    let w = 30.0 + m.tray.len().min(4) as f32 * 26.0 + 4.0;
    (!m.tray.is_empty() && x - 6.0 - w >= start).then_some(w)
}

/// Ícones de outros programas: alguns à mostra e a seta para os demais.
fn tray(ui: &mut Ui, m: &Model, x: f32, start: f32) -> f32 {
    let Some(w) = tray_w(m, x, start) else { return x };
    let n = m.tray.len().min(4);
    let x = x - 6.0 - w;
    plate(ui, x, w);
    let b = r(x, 0.0, 30.0, PLATE_H);
    let hot = ui.hit(b, Act::Panel(Panel::Bandeja), tr("Bandeja"));
    ui.g.icon('\u{E70D}', b, 11.0, ui.p.muted.mix(ui.p.text, ui.heat(b, hot)));
    for (i, t) in m.tray.iter().take(n).enumerate() {
        let b = r(x + 30.0 + i as f32 * 26.0, 0.0, 26.0, PLATE_H);
        let hot = ui.hit(b, Act::Icon(t.hwnd, t.id), t.full());
        let h = ui.heat(b, hot);
        if h > 0.0 {
            ui.g.fade(h, || ui.g.rect(r(b.x, 4.0, 26.0, 26.0), 6.0, ui.p.up));
        }
        ui.tray_icon(t, r(b.x + 5.0, 9.0, 16.0, 16.0));
    }
    x
}

pub fn volume_icon(m: &Model) -> char {
    match m.vol {
        _ if m.mute || m.vol == 0.0 => '\u{E74F}',
        v if v < 0.34 => '\u{E993}',
        v if v < 0.67 => '\u{E994}',
        _ => '\u{E995}',
    }
}
