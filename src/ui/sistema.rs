//! O painel Sistema: cada peça com o nome, quanto está em uso e o que esse número quer dizer.

use super::*;
use crate::tf;

pub const WIDE: f32 = 456.0;
const X: f32 = 20.0;
const W: f32 = WIDE - 2.0 * X;
/// As três colunas de números da lista, da direita para a esquerda.
const COL: f32 = 68.0;

/// Uma peça do PC.
struct Part<'a> {
    what: &'a str,
    model: &'a str,
    value: String,
    /// O que o número grande mede.
    means: &'a str,
    alert: bool,
}

/// O nome da peça à esquerda e o número à direita. Devolve onde o medidor começa.
fn head(ui: &Ui, y: f32, k: Part) -> f32 {
    let (g, p) = (ui.g, ui.p);
    g.text(k.what, r(X, y, W * 0.6, 18.0), txt(13.0), p.muted, Al::L);
    let name = if k.model.is_empty() { k.what } else { k.model };
    g.text(name, r(X, y + 17.0, W - 120.0, 26.0), txt(18.0).bold(), p.text, Al::L);
    let mw = g.width(k.means, txt(13.0));
    g.text(k.means, r(X, y + 19.0, W, 22.0), txt(13.0), p.muted, Al::R);
    let c = if k.alert { p.alert } else { p.text };
    g.text(&k.value, r(X, y + 8.0, W - mw - 7.0, 36.0), dial(28.0), c, Al::R);
    y + 50.0
}

/// A linha miúda embaixo do medidor.
fn foot(ui: &Ui, y: f32, a: &str, b: &str) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let bw = g.width(b, txt(13.0));
    g.text(a, r(X, y, W - bw - 12.0, 20.0), txt(13.0), p.muted, Al::L);
    g.text(b, r(X, y, W, 20.0), txt(13.0), p.muted, Al::R);
    y + 34.0
}

fn ratio(a: u64, b: u64) -> f32 {
    if b > 0 { (a as f64 / b as f64) as f32 } else { 0.0 }
}

/// Uma frase com o que merece atenção agora.
fn verdict(m: &Model) -> (String, bool) {
    let s = &m.sys;
    let recent = |h: &&Hitch| (m.now - h.at).num_minutes().abs() < 60;
    if let Some(h) = m.hitch.as_ref().filter(recent) {
        return (tf!("Às {}, {}.", h.at.format("%H:%M"), h.text()), true);
    }
    let heavy = |by: Sort| s.procs.iter().min_by(|a, b| by.cmp(a, b)).map(|p| p.name.as_str()).unwrap_or("nenhum");
    if s.mem_total > 0 && ratio(s.mem_used, s.mem_total) > 0.9 {
        return (tf!("Memória quase cheia. Quem mais usa: {}.", heavy(Sort::Mem)), true);
    }
    if s.cpu > 0.9 {
        return (tf!("Processador no limite. Quem mais usa: {}.", heavy(Sort::Cpu)), true);
    }
    if s.disk_total > 0 && ratio(s.disk_free, s.disk_total) < 0.05 {
        return (tr("Disco quase cheio.").into(), true);
    }
    (tr("Nada no limite agora.").into(), false)
}

/// Barrinhas dos últimos 2 minutos, da mais velha para a de agora. Cada valor vai de 0 a 1.
fn graph(ui: &Ui, y: f32, h: f32, hist: impl ExactSizeIterator<Item = f32>) -> f32 {
    let (g, p) = (ui.g, ui.p);
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    let (n, step) = (hist.len(), W / 60.0);
    let bar = |i: usize, t: f32, c: Col| g.rect(r(X + i as f32 * step, y + h + 1.0 - t, step - 2.5, t), 0.0, c);
    (0..60usize.saturating_sub(n)).for_each(|i| bar(i, 2.0, p.line));
    for (i, v) in hist.skip(n.saturating_sub(60)).enumerate() {
        bar(i + 60usize.saturating_sub(n), 2.0 + v.clamp(0.0, 1.0) * (h - 2.0), p.accent);
    }
    y + h + 7.0
}

/// Números lado a lado, cada um com o que é embaixo.
fn facts(ui: &Ui, y: f32, all: &[(String, &str)]) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let w = W / all.len().max(1) as f32;
    for (i, (v, name)) in all.iter().enumerate() {
        let x = X + i as f32 * w;
        g.text(v, r(x, y, w - 8.0, 28.0), dial(19.0), p.text, Al::L);
        g.text(name, r(x, y + 27.0, w - 8.0, 20.0), txt(13.0), p.muted, Al::L);
    }
    y + 62.0
}

fn ghz(v: f32) -> String {
    format!("{v:.1} GHz").replace('.', crate::idioma::ponto())
}

pub fn draw(ui: &mut Ui, m: &Model, part: Parte) -> f32 {
    let (g, p, s) = (ui.g, ui.p, &m.sys);
    g.text(tr("Sistema"), r(X, 16.0, W - 170.0, 26.0), txt(18.0).bold(), p.text, Al::L);
    let bw = g.width(tr("Abrir Gerenciador"), txt(13.0).bold()) + 22.0;
    ui.button(r(X + W - bw, 14.0, bw, 30.0), tr("Abrir Gerenciador"), Act::Manager, false);
    let all = [
        (Parte::Tudo, tr("Tudo")),
        (Parte::Cpu, "CPU"),
        (Parte::Mem, "RAM"),
        (Parte::Gpu, tr("Vídeo")),
        (Parte::Disco, tr("Disco")),
        (Parte::Rede, tr("Rede")),
    ];
    let all = all.map(|(k, t)| (t.to_string(), k == part, Act::Panel(Panel::Sistema(k)), t.to_string()));
    super::gallery::tabs(ui, X, 54.0, "partes", all.into());
    let y = 102.0;
    match part {
        Parte::Tudo => tudo(ui, m, y),
        Parte::Cpu => cpu(ui, m, y),
        Parte::Mem => mem(ui, m, y),
        Parte::Gpu => gpu(ui, m, y),
        Parte::Disco => {
            let y = disco(ui, m, y);
            let busy = s.live.as_ref().and_then(|l| l.busy).map_or("…".into(), pct);
            let rate = |f: fn(&Live) -> u64| s.live.as_ref().map_or("…".into(), |l| format!("{}/s", bytes(f(l))));
            let all = [(rate(|l| l.read), tr("lendo")), (rate(|l| l.write), tr("gravando")), (busy, tr("ocupado"))];
            let y = facts(ui, y, &all);
            ui.button(r(X, y, W, 34.0), tr("O que ocupa espaço"), Act::Open("ms-settings:storagesense"), false);
            y + 34.0
        }
        Parte::Rede => rede(ui, m, y),
    }
}

fn cpu(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let s = &m.sys;
    let k = Part {
        what: tr("Processador"),
        model: &s.hard.cpu,
        value: pct(s.cpu),
        means: tr("em uso"),
        alert: s.cpu > 0.9,
    };
    let y = head(ui, y, k);
    let y = graph(ui, y, 96.0, s.cpu_hist.iter().copied());
    let y = foot(ui, y, "", tr("últimos 2 minutos"));
    let speed = s.live.as_ref().filter(|l| l.ghz > 0.0).map_or("…".into(), |l| ghz(l.ghz));
    let all = [
        (speed, tr("velocidade")),
        (s.hard.cores.to_string(), tr("núcleos")),
        (s.hard.threads.to_string(), "threads"),
        (s.count.to_string(), tr("processos")),
    ];
    let y = facts(ui, y, &all);
    programs(ui, m, y)
}

fn mem(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let s = &m.sys;
    let f = ratio(s.mem_used, s.mem_total);
    let model = format!("{} {}", bytes(s.mem_total), s.hard.ram);
    let k = Part { what: tr("Memória RAM"), model: model.trim(), value: pct(f), means: tr("em uso"), alert: f > 0.9 };
    let y = head(ui, y, k);
    let y = graph(ui, y, 96.0, s.mem_hist.iter().copied());
    let y = foot(ui, y, "", tr("últimos 2 minutos"));
    let free = s.mem_total.saturating_sub(s.mem_used);
    let y = facts(
        ui,
        y,
        &[(bytes(s.mem_used), tr("em uso")), (bytes(free), tr("livres")), (bytes(s.commit.0), tr("confirmada"))],
    );
    programs(ui, m, y)
}

fn gpu(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let (s, p) = (&m.sys, ui.p);
    let v = s.live.as_ref().and_then(|l| l.video.as_ref());
    let value = v.map_or("…".into(), |v| pct(v.load));
    let k = Part { what: tr("Placa de vídeo"), model: &s.hard.gpu, value, means: tr("em uso"), alert: false };
    let y = head(ui, y, k);
    ui.ruler(r(X, y, W, 10.0), v.map_or(0.0, |v| v.load), 61, p.accent);
    let mut all =
        vec![(v.map_or("…".into(), |v| bytes(v.used)), tr("memória usada")), (bytes(s.hard.vram), tr("memória total"))];
    all.extend(v.and_then(|v| v.temp).map(|t| (format!("{t:.0} °C"), tr("temperatura"))));
    let y = facts(ui, y + 24.0, &all);
    programs(ui, m, y)
}

fn rede(ui: &mut Ui, m: &Model, y: f32) -> f32 {
    let s = &m.sys;
    let model = m.links.net.as_deref().unwrap_or(tr("Sem conexão"));
    let k =
        Part { what: tr("Rede"), model, value: format!("{}/s", bytes(s.down)), means: tr("baixando"), alert: false };
    let y = head(ui, y, k);
    // a altura toda é o pico; parada, a rede não vira um gráfico cheio de ruído
    let peak = s.net_hist.iter().copied().fold(0.0, f32::max);
    let y = graph(ui, y, 96.0, s.net_hist.iter().map(|v| v / peak.max(100_000.0)));
    let y = foot(ui, y, &tf!("Pico de {}/s", bytes(peak as u64)), tr("últimos 2 minutos"));
    let y = facts(
        ui,
        y,
        &[(format!("{}/s", bytes(s.down)), tr("baixando")), (format!("{}/s", bytes(s.up)), tr("enviando"))],
    );
    ui.button(r(X, y, W, 34.0), tr("Configurações de rede"), Act::Open("ms-settings:network"), false);
    y + 34.0
}

fn disco(ui: &Ui, m: &Model, y: f32) -> f32 {
    let (s, p) = (&m.sys, ui.p);
    let f = ratio(s.disk_total.saturating_sub(s.disk_free), s.disk_total);
    let k = Part { what: tr("Disco C:"), model: &s.hard.disk, value: pct(f), means: tr("cheio"), alert: f > 0.95 };
    let y = head(ui, y, k);
    ui.ruler(r(X, y, W, 10.0), f, 61, if f > 0.95 { p.alert } else { p.accent });
    let b = s.live.as_ref().map(|l| tf!("Lendo {}/s, gravando {}/s", bytes(l.read), bytes(l.write)));
    let a = tf!("{} livres de {}", bytes(s.disk_free), bytes(s.disk_total));
    let b = b.filter(|_| m.panel == Panel::Sistema(Parte::Tudo)); // na página do disco ele tem lugar próprio
    foot(ui, y + 15.0, &a, &b.unwrap_or_default())
}

fn tudo(ui: &mut Ui, m: &Model, mut y: f32) -> f32 {
    let (g, p, s) = (ui.g, ui.p, &m.sys);
    let (h, live) = (&s.hard, s.live.as_ref());
    let (say, bad) = verdict(m);
    y += g.para(&say, X, y, W, txt(13.0), if bad { p.alert } else { p.muted }) + 14.0;

    let k = Part { what: tr("Processador"), model: &h.cpu, value: pct(s.cpu), means: tr("em uso"), alert: s.cpu > 0.9 };
    y = head(ui, y, k);
    // a altura toda é 100%: dá para ler o gráfico sem adivinhar a escala
    y = graph(ui, y, 42.0, s.cpu_hist.iter().copied());
    let mut a = vec![];
    if let Some(l) = live.filter(|l| l.ghz > 0.0) {
        a.push(ghz(l.ghz));
    }
    if h.cores > 0 {
        a.push(tf!("{} núcleos, {} threads", h.cores, h.threads));
    }
    a.push(tf!("{} processos", s.count));
    y = foot(ui, y, &a.join(" · "), tr("últimos 2 minutos"));

    let f = ratio(s.mem_used, s.mem_total);
    let model = format!("{} {}", bytes(s.mem_total), h.ram);
    let k = Part { what: tr("Memória RAM"), model: model.trim(), value: pct(f), means: tr("em uso"), alert: f > 0.9 };
    y = head(ui, y, k);
    ui.ruler(r(X, y, W, 10.0), f, 61, if f > 0.9 { p.alert } else { p.accent });
    let free = s.mem_total.saturating_sub(s.mem_used);
    let commit = tf!("Confirmada {} de {}", bytes(s.commit.0), bytes(s.commit.1));
    y = foot(ui, y + 15.0, &tf!("{} em uso, {} livres", bytes(s.mem_used), bytes(free)), &commit);

    if !h.gpu.is_empty() {
        let v = live.and_then(|l| l.video.as_ref());
        let load = v.map_or(0.0, |v| v.load);
        let value = v.map_or("…".into(), |v| pct(v.load));
        y = head(ui, y, Part { what: tr("Placa de vídeo"), model: &h.gpu, value, means: tr("em uso"), alert: false });
        ui.ruler(r(X, y, W, 10.0), load, 61, p.accent);
        let a = v.map(|v| tf!("{} de {} de memória de vídeo", bytes(v.used), bytes(h.vram)));
        let b = v.and_then(|v| v.temp).map(|t| format!("{t:.0} °C"));
        y = foot(ui, y + 15.0, &a.unwrap_or_default(), &b.unwrap_or_default());
    }

    y = disco(ui, m, y);

    g.text(tr("Rede"), r(X, y, 80.0, 22.0), txt(13.0), p.muted, Al::L);
    let net = tf!("Baixando {}/s, enviando {}/s", bytes(s.down), bytes(s.up));
    g.text(&net, r(X, y, W, 22.0), dial(14.0), p.text, Al::R);
    y += 34.0;
    g.rect(r(X, y, W, 1.0), 0.0, p.line);
    programs(ui, m, y + 8.0)
}

fn programs(ui: &mut Ui, m: &Model, mut y: f32) -> f32 {
    let (g, p) = (ui.g, ui.p);
    let col = |i: usize, y: f32, h: f32| r(X + W - (3 - i) as f32 * COL, y, COL, h);
    g.text(tr("Programas mais pesados"), r(X, y, W - 3.0 * COL, 26.0), txt(13.0), p.muted, Al::L);
    let all = [
        (Sort::Cpu, "CPU", tr("Ordenar por processador")),
        (Sort::Mem, "RAM", tr("Ordenar por memória")),
        (Sort::Gpu, tr("Vídeo"), tr("Ordenar por placa de vídeo")),
    ];
    for (i, (by, t, name)) in all.into_iter().enumerate() {
        let on = m.proc_sort == by;
        let hot = ui.hit(col(i, y, 26.0), Act::ProcSort(by), name);
        let c = if on || hot { p.text } else { p.muted };
        let t = if on { format!("↓ {t}") } else { t.to_string() };
        g.text(&t, col(i, y, 26.0), if on { txt(13.0).bold() } else { txt(13.0) }, c, Al::R);
    }
    y += 30.0;
    for q in &m.sys.procs {
        let row = r(X - 8.0, y - 2.0, W + 16.0, 30.0);
        ui.row(row, Act::Proc(q.name.clone()), tf!("Opções de {}", q.name));
        ui.app_icon(m, &q.key, &q.name, r(X, y + 2.0, 22.0, 22.0));
        g.text(&q.name, r(X + 32.0, y, W - 3.0 * COL - 36.0, 26.0), txt(14.0), p.text, Al::L);
        let gpu = if m.sys.live.is_some() { pct(q.gpu) } else { "…".into() };
        for (i, (by, t)) in [(Sort::Cpu, pct(q.cpu)), (Sort::Mem, bytes(q.mem)), (Sort::Gpu, gpu)].iter().enumerate() {
            let c = if m.proc_sort == *by { p.text } else { p.muted };
            g.text(t, col(i, y, 26.0), dial(14.0), c, Al::R);
        }
        y += 31.0;
        let chosen = m.proc_open.as_ref().filter(|o| o.0 == q.name);
        let open = ui.ease(id(("processo", &q.name)), 0.0, f32::from(u8::from(chosen.is_some())), 14.0);
        if open > 0.0 {
            let sure = chosen.is_some_and(|o| o.1);
            let mut chips = vec![];
            if m.window_of(q).is_some() {
                chips.push((tr("Mostrar"), Act::ProcShow(q.name.clone())));
            }
            if !q.exe.is_empty() {
                chips.push((tr("Abrir pasta"), Act::ProcFolder(q.name.clone())));
            }
            if crate::wins::killable(&q.exe) {
                let t = if sure { tr("Encerrar mesmo?") } else { tr("Encerrar") };
                chips.push((t, Act::ProcKill(q.name.clone())));
            } else {
                chips.push((tr("Ver no Gerenciador"), Act::Manager));
            }
            let n = chips.len() as f32;
            let part = (W - 6.0 * (n - 1.0)) / n;
            let from = ui.hits.len();
            g.fade(open, || {
                for (i, (label, act)) in chips.into_iter().enumerate() {
                    let main = sure && matches!(act, Act::ProcKill(_));
                    ui.button(r(X + i as f32 * (part + 6.0), y - 8.0 * (1.0 - open), part, 28.0), label, act, main);
                }
            });
            if chosen.is_none() {
                ui.hits.truncate(from); // fechando: não vale clique
            }
            y += 38.0 * open;
        }
    }
    y
}
