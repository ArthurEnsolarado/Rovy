//! Desenha as telas em PNG com dados de exemplo, sem abrir janela nenhuma.

use crate::acha::{Files, So, Tipo};
use crate::gfx::*;
use crate::model::*;
use crate::parse::Event;
use crate::search::{self, Index};
use crate::theme::{Look, Palette, oklch};
use crate::ui::{self, BAR_H, DIAL_W, Ui};
use chrono::{Duration as Days, Local, NaiveDate, TimeZone};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::Result;

const W: f32 = 1600.0;
const H: f32 = 900.0;

/// Conteúdo de exemplo: em inglês nas imagens em inglês, em português no resto.
fn ex(pt: &'static str, en: &'static str) -> &'static str {
    if crate::idioma::ingles() { en } else { pt }
}

/// Papel de exemplo: as imagens de `ROVY_FUNDOS`, em ordem, ou um degradê liso.
fn fundo(i: usize, w: u32, h: u32) -> Arc<Img> {
    static JA: Mutex<BTreeMap<(usize, u32, u32), Arc<Img>>> = Mutex::new(BTreeMap::new());
    let mut all = JA.lock().unwrap_or_else(|e| e.into_inner());
    all.entry((i, w, h)).or_insert_with(|| pinta(i, w, h)).clone()
}

fn pinta(i: usize, w: u32, h: u32) -> Arc<Img> {
    let dir = std::env::var("ROVY_FUNDOS").ok().and_then(|d| std::fs::read_dir(d).ok());
    let mut all: Vec<_> = dir.into_iter().flatten().flatten().map(|f| f.path()).collect();
    all.sort();
    if let Some(p) = all.get(i % all.len().max(1))
        && let Ok(img) = crate::gfx::decode_cover(crate::gfx::Src::Path(&p.to_string_lossy()), w, h)
    {
        return img;
    }
    let (a, b) = (oklch(0.35, 0.06, i as f32 * 0.9), oklch(0.62, 0.08, i as f32 * 0.9 + 0.8));
    let px = (0..w * h).flat_map(|n| {
        let c = a.mix(b, (n / w) as f32 / h as f32);
        [c.b, c.g, c.r, 1.0].map(|v| (v * 255.0) as u8)
    });
    Img::new(w, h, px.collect())
}

fn scene(look: Look) -> Arc<Img> {
    fundo(Look::ALL.iter().position(|l| *l == look).unwrap_or(0), 1600, 900)
}

fn model(look: Look, bg: &Img) -> Model {
    let d = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap_or_default();
    let at = |h: u32, m: u32| d.and_hms_opt(h, m, 0).unwrap_or_default();
    let ev = |t: &str, h: u32, m: u32, len: i64| Event {
        title: t.into(),
        start: at(h, m),
        end: at(h, m) + Days::minutes(len),
        all_day: false,
    };
    let mut m = Model::new(Config::default(), State::default());
    m.now = Local.from_local_datetime(&at(14, 32)).single().unwrap_or_else(Local::now);
    (m.day, m.month) = (d, d);
    m.cfg.tema = look;
    m.photo = Palette::from_pixels(&bg.px);
    // o desfoque trabalha numa versão pequena, como no app
    let small: Vec<u8> = (0..90 * 160)
        .flat_map(|i| {
            let o = ((i / 160) * 10 * 1600 + (i % 160) * 10) * 4;
            bg.px[o..o + 4].to_vec()
        })
        .collect();
    m.blur = Some(blur(&Img::new(160, 90, small), 5));
    m.skin = m.skin_for(look);
    m.cfg.cidade = "Recife".into();
    m.cfg.widgets = ["cpu", "memoria", "clima", "tarefas", "moedas"].map(String::from).to_vec();
    m.st.events = vec![
        ev(ex("Revisar o corte do vídeo", "Review the video cut"), 9, 30, 90),
        ev(ex("Ligação com a Júlia", "Call with Julia"), 16, 0, 45),
        ev(ex("Ceia na casa da vó", "Dinner at grandma's"), 20, 0, 180),
        Event {
            start: at(10, 0) + Days::days(4),
            end: at(11, 0) + Days::days(4),
            ..ev(ex("Dentista", "Dentist"), 0, 0, 0)
        },
    ];
    let todo = |t: &str, done| Todo { text: t.into(), done, ..Default::default() };
    m.st.todos = vec![
        todo(ex("Comprar gelo", "Buy ice"), false),
        todo(ex("Embrulhar presentes", "Wrap the presents"), false),
        todo(ex("Mandar o orçamento", "Send the quote"), true),
    ];
    m.st.todos[0].at = Some(at(14, 20));
    m.st.todos[1].at = Some(at(18, 0));
    m.st.stash = vec!["C:\\Users\\voce\\Downloads\\orçamento.pdf".into()];
    m.st.screen.insert(
        d,
        [("Code", 9400), ("Chrome", 6100), ("Spotify", 1500), ("Discord", 900)].map(|x| (x.0.into(), x.1)).into(),
    );
    for i in 1..7 {
        m.st.screen.insert(d - Days::days(i), [("Code".into(), 9000 + (i as u32 * 7919) % 14000)].into());
    }
    m.sys = Sys {
        cpu: 0.27,
        cpu_hist: (0..60).map(|i| 0.22 + 0.16 * (i as f32 * 0.35).sin() + 0.1 * (i as f32 * 1.3).cos()).collect(),
        mem_hist: (0..60).map(|i| 0.52 + 0.05 * (i as f32 / 60.0) + 0.01 * (i as f32 * 0.9).sin()).collect(),
        net_hist: (0..60).map(|i| 3e6 * (0.5 + 0.5 * (i as f32 * 0.21).sin()).powi(3)).collect(),
        mem_used: 9_800_000_000,
        mem_total: 17_100_000_000,
        disk_free: 212_000_000_000,
        disk_total: 511_000_000_000,
        down: 3_400_000,
        up: 210_000,
        battery: None,
        commit: (21_800_000_000, 29_800_000_000),
        count: 231,
        hard: Arc::new(Hard {
            cpu: "AMD Ryzen 5 5500".into(),
            cores: 6,
            threads: 12,
            mhz: 3600,
            ram: ex("DDR4 3200, 2 pentes", "DDR4 3200, 2 sticks").into(),
            gpu: "NVIDIA GeForce RTX 3060".into(),
            vram: 12_700_000_000,
            disk: ex("SSD de exemplo 480 GB", "Example SSD 480 GB").into(),
        }),
        live: Some(Live {
            ghz: 4.2,
            read: 12_400_000,
            write: 1_300_000,
            busy: Some(0.08),
            video: Some(Video { load: 0.62, used: 5_300_000_000, temp: Some(61.0) }),
        }),
        procs: vec![
            Proc {
                name: ex("Explorador", "Explorer").into(),
                key: "|c:\\windows\\explorer.exe".into(),
                exe: "C:\\Programas\\explorador.exe".into(),
                cpu: 0.09,
                mem: 2_900_000_000,
                gpu: 0.03,
            },
            Proc {
                name: ex("Bloco de Notas", "Notepad").into(),
                key: "|c:\\windows\\system32\\notepad.exe".into(),
                exe: String::new(),
                cpu: 0.06,
                mem: 1_400_000_000,
                gpu: 0.03,
            },
            Proc {
                name: ex("Sem ícone", "No icon").into(),
                key: String::new(),
                exe: String::new(),
                cpu: 0.02,
                mem: 410_000_000,
                gpu: 0.0,
            },
        ],
    };
    m.proc_open = Some((ex("Explorador", "Explorer").into(), false));
    (m.vol, m.bright) = (0.62, Some(0.8));
    m.links = Links {
        net: Some(ex("Casa 5G", "Home 5G").into()),
        wifi: Some(true),
        bt: Some(true),
        devices: vec![(ex("Fone sem fio", "Wireless headphones").into(), Some(76))],
    };
    m.music_vol = Some((0.6, false));
    m.media = Some(Media {
        web: false,
        title: ex("Exemplo de música", "Example song").into(),
        artist: ex("Nome do artista", "Artist name").into(),
        playing: true,
        pos: 96.0,
        dur: 224.0,
        at: Instant::now(),
        cover: Some(fundo(1, 256, 256)),
    });
    m.beat = [0.8, 0.55, 0.3];
    m.lyrics = [
        (80.0, ex("O primeiro verso já passou", "The first line is already gone")),
        (88.0, ex("E este também ficou para trás", "And this one is behind us too")),
        (
            95.0,
            ex(
                "Este é o verso que está sendo cantado agora, comprido o bastante para quebrar",
                "This is the line being sung right now, long enough to wrap around",
            ),
        ),
        (101.0, ex("O próximo vem logo em seguida", "The next one comes right after")),
        (108.0, ""),
        (115.0, ex("Depois da pausa a voz volta", "After the break the voice returns")),
        (122.0, "E a letra continua subindo"),
    ]
    .map(|(t, s)| (t, s.into()))
    .into();
    m.weather = Some(Weather {
        city: "Recife".into(),
        temp: 29.0,
        feels: 32.0,
        humidity: 71.0,
        wind: 14.0,
        code: 2,
        hours: (0..24)
            .map(|i| {
                let f = i as f32;
                (
                    at(14, 0) + Days::hours(i),
                    26.5 + 3.5 * (f / 24.0 * 6.28 + 1.2).sin(),
                    (60.0 * (f * 0.4).sin()).max(0.0),
                )
            })
            .collect(),
        days: (0..7)
            .map(|i| {
                (d + Days::days(i), [2, 80, 61, 3, 0, 95, 1][i as usize], 23.0 + (i % 3) as f32, 29.0 + (i % 2) as f32)
            })
            .collect(),
    });
    m.coins = vec![("bitcoin".into(), 512_340.0, 2.4), ("ethereum".into(), 18_920.0, -1.1)];
    let exe = |n: &str, f: &str| (n.to_string(), format!("|c:\\windows\\{f}"));
    let apps = [
        exe(ex("Explorador", "Explorer"), "explorer.exe"),
        exe(ex("Bloco de Notas", "Notepad"), "system32\\notepad.exe"),
        exe(ex("Gerenciador", "Manager"), "system32\\taskmgr.exe"),
        exe("Terminal", "system32\\cmd.exe"),
        exe(ex("Registro", "Registry"), "regedit.exe"),
    ];
    for (i, (n, k)) in apps.iter().enumerate() {
        if let Some(img) = search::icon(k) {
            m.icons.insert(k.clone(), img);
        }
        let wins: Vec<isize> = (0..[2, 1, 1, 3, 0][i]).map(|j| (i * 10 + j + 1) as isize).collect();
        for h in &wins {
            let title = format!("{n}, {}", h % 10);
            m.wins.push(Win { hwnd: *h, title, app: n.clone(), key: k.clone(), min: *h == 21, ..Default::default() });
        }
        m.apps.push(BarApp { key: k.clone(), name: n.clone(), pin: Some(i), wins, active: i == 1 });
        m.cfg.fixados.push(Pin { name: n.clone(), id: String::new(), exe: k[1..].into() });
    }
    m.tray = apps
        .iter()
        .chain(&apps)
        .enumerate()
        .map(|(i, (n, k))| Tray {
            hwnd: 1,
            id: i as u32,
            app: n.clone(),
            tip: n.clone(),
            img: m.icons.get(k).cloned(),
            ..Default::default()
        })
        .collect();
    // proporções variadas, para ver as sobras em volta das miniaturas
    for (i, w) in m.wins.iter().enumerate() {
        m.sizes.insert(w.hwnd, [(1920.0, 1040.0), (600.0, 900.0), (1400.0, 300.0), (180.0, 80.0)][i % 4]);
    }
    m
}

type Draw<'a> = Box<dyn Fn(&mut Ui) + 'a>;

/// Um quadro: papel de parede, barra, mostrador e o que mais `extra` pedir.
fn shot(g: &Gfx, m: &Model, bg: &Img, open: f32, extra: Vec<(f32, f32, Draw)>, path: &str) -> Result<()> {
    let scale = 1.25;
    let (w, h) = ((W * scale) as u32, (H * scale) as u32);
    let mut size = ui::dial::Size { closed_w: 200.0, open_h: 400.0 };
    for (e, last) in [(0.0, false), (1.0, false), (open, true)] {
        let mut ui = Ui::new(g, m, true);
        ui.screen = (W, H);
        let f = |ui: &mut Ui, size: &mut ui::dial::Size| {
            let s = ui::dial::draw(ui, m, None, e, size.closed_w, size.open_h);
            if e < 0.5 {
                size.closed_w = s.closed_w;
            } else {
                size.open_h = s.open_h;
            }
        };
        if !last {
            g.offscreen(8, 8, 1.0, || f(&mut ui, &mut size))?;
            continue;
        }
        let px = g.offscreen(w, h, scale, || {
            g.image(bg, r(0.0, 0.0, W, H), 0.0);
            ui::bar::draw(&mut ui, m, W);
            ui.at = ((W - DIAL_W) / 2.0, 0.0);
            g.shift((W - DIAL_W) / 2.0, 0.0, || f(&mut ui, &mut size));
            for (x, y, d) in &extra {
                let mut ui = Ui::new(g, m, false);
                (ui.at, ui.screen) = ((*x, *y), (W, H));
                g.shift(*x, *y, || d(&mut ui));
            }
        })?;
        save_png(path, w, h, &px)?;
    }
    Ok(())
}

pub fn render(dir: &str) -> Result<()> {
    let _ = std::fs::create_dir_all(dir);
    let g = Gfx::new()?;
    // `ROVY_TEMAS=escuro,papel` desenha só estes; `1/3`, a primeira de três partes de tudo
    let some = std::env::var("ROVY_TEMAS").unwrap_or_default();
    let part = some.split_once('/').and_then(|(a, b)| Some((a.parse::<usize>().ok()?, b.parse::<usize>().ok()?)));
    let want = |(i, l): &(usize, Look)| match part {
        Some((a, n)) => i % n.max(1) + 1 == a,
        None => some.is_empty() || some.split(',').any(|s| s == format!("{l:?}").to_lowercase()),
    };
    for (_, look) in Look::ALL.into_iter().enumerate().filter(want) {
        let bg = scene(look);
        let mut m = model(look, &bg);
        let name = |n: &str| format!("{dir}\\{look:?}-{n}.png").to_lowercase();
        shot(&g, &m, &bg, 0.0, vec![], &name("1-barra"))?;
        shot(&g, &m, &bg, 1.0, vec![], &name("2-mostrador"))?;
        // sem letra, com o nome da música; e com o player ao lado dos apps
        let words = std::mem::take(&mut m.lyrics);
        shot(&g, &m, &bg, 0.0, vec![], &name("2-mostrador-musica"))?;
        m.lyrics = words;
        m.cfg.musica_no_centro = false;
        shot(&g, &m, &bg, 0.0, vec![], &name("2-player-na-barra"))?;
        m.cfg.musica_no_centro = true;

        let height = |m: &Model| {
            let mut h = 0.0;
            let mut ui = Ui::new(&g, m, false);
            let _ = g.offscreen(8, 8, 1.0, || h = ui::panels::draw(&mut ui, m, 5000.0, 0.0));
            h
        };
        for (file, set) in [
            ("3-paineis", [Panel::Agenda, Panel::Clima, Panel::Foco, Panel::Rapido]),
            ("4-paineis", [Panel::Temas, Panel::Tela, Panel::Relogios, Panel::Tarefas]),
        ] {
            let ms: Vec<Model> = set
                .into_iter()
                .map(|p| {
                    let mut x = model(look, &bg);
                    x.panel = p;
                    x
                })
                .collect();
            let extra = ms
                .iter()
                .enumerate()
                .map(|(i, x)| {
                    let h = height(x).min(H - BAR_H - 16.0);
                    let d: Draw = Box::new(move |ui: &mut Ui| {
                        ui::panels::draw(ui, x, h, 0.0);
                    });
                    (40.0 + i as f32 * 388.0, BAR_H + 4.0, d)
                })
                .collect();
            shot(&g, &m, &bg, 0.0, extra, &name(file))?;
        }

        // as configurações, seção por seção, e as páginas do sistema
        for (i, aba) in Aba::ALL.into_iter().enumerate() {
            let mut x = model(look, &bg);
            (x.panel, x.aba) = (Panel::Config, aba);
            let (w, h) = (ui::ajustes::WIDE, ui::ajustes::TALL);
            let d: Draw = Box::new(|ui| {
                ui::panels::draw(ui, &x, h, 0.0);
            });
            let at = ((W - w) / 2.0, BAR_H + (H - BAR_H - h) / 2.0, d);
            shot(&g, &m, &bg, 0.0, vec![at], &name(&format!("d-ajustes-{i}")))?;
        }
        for (n, set) in
            [[Parte::Cpu, Parte::Mem, Parte::Rede], [Parte::Gpu, Parte::Disco, Parte::Tudo]].into_iter().enumerate()
        {
            let ms = set.map(|q| {
                let mut x = model(look, &bg);
                x.panel = Panel::Sistema(q);
                x
            });
            let extra = ms.iter().enumerate().map(|(i, x)| {
                let h = height(x).min(H - BAR_H - 16.0);
                let d: Draw = Box::new(move |ui: &mut Ui| {
                    ui::panels::draw(ui, x, h, 0.0);
                });
                (40.0 + i as f32 * 480.0, BAR_H + 4.0, d)
            });
            shot(&g, &m, &bg, 0.0, extra.collect(), &name(&format!("e-sistema-{n}")))?;
        }

        // bandeja aberta e, à esquerda, o que aparece ao parar o mouse num app
        let mut x = model(look, &bg);
        x.panel = Panel::Bandeja;
        x.peek =
            Peek { music: false, name: x.wins[3].app.clone(), key: x.wins[3].key.clone(), wins: x.wins[..4].to_vec() };
        let mut y = model(look, &bg);
        y.peek.name = crate::idioma::tr("Buscar e abrir").into();
        let mut tools = model(look, &bg);
        tools.panel = Panel::Atalhos;
        for (t, tip) in
            x.tray.iter_mut().zip([ex("Spotify: tocando", "Spotify: playing"), ex("Sem novidades", "Nothing new"), ""])
        {
            t.tip = tip.into();
        }
        let (h, tools_h) = (height(&x), height(&tools));
        // o player aberto: com letra, procurando, e com a letra desligada
        let mut com = model(look, &bg);
        com.cfg.musica_no_centro = false;
        com.peek.music = true;
        let com = &com;
        let mut sem = model(look, &bg);
        (sem.peek.music, sem.lyrics_busy) = (true, true);
        sem.lyrics.clear();
        sem.cfg.letras_de_musica = true;
        let mut off = model(look, &bg);
        off.peek.music = true;
        off.lyrics.clear();
        off.cfg.letras_de_musica = false;
        let player: Vec<(f32, f32, Draw)> = [com, &sem, &off]
            .into_iter()
            .enumerate()
            .map(|(i, x)| {
                let d: Draw = Box::new(move |ui| _ = ui::peek::draw(ui, x, ui::player::WIDE));
                (60.0 + i as f32 * 500.0, BAR_H + 4.0, d)
            })
            .collect();
        // e a plaqueta em barras mais estreitas, como num monitor menor
        let bars = [1590.0, 1540.0, 1470.0, 1390.0].into_iter().enumerate().map(|(i, w)| {
            let d: Draw = Box::new(move |ui: &mut Ui| {
                ui.screen.0 = w;
                ui::player::draw(ui, com, w);
            });
            (0.0, 640.0 + i as f32 * 50.0, d)
        });
        let player = player.into_iter().chain(bars).collect();
        shot(&g, &m, &bg, 0.0, player, &name("11-player"))?;
        let extra: Vec<(f32, f32, Draw)> = vec![
            (W - 372.0, BAR_H + 4.0, Box::new(|ui| _ = ui::panels::draw(ui, &x, h, 0.0))),
            (60.0, BAR_H + 4.0, Box::new(|ui| _ = ui::peek::draw(ui, &x, ui::peek::width(ui.g, &x, W)))),
            (520.0, BAR_H + 4.0, Box::new(|ui| _ = ui::panels::draw(ui, &tools, tools_h, 0.0))),
            (60.0, 300.0, Box::new(|ui| _ = ui::peek::draw(ui, &y, ui::peek::width(ui.g, &y, W)))),
        ];
        shot(&g, &m, &bg, 0.0, extra, &name("10-bandeja"))?;

        // Spotify: o passo a passo e a conta ligada
        let mut fora = model(look, &bg);
        fora.panel = Panel::Spotify;
        fora.cfg.spotify = "0123456789abcdef0123456789abcdef".into();
        let mut dentro = model(look, &bg);
        dentro.panel = Panel::Spotify;
        let it = |nome: &str, sub: &str, lista| {
            let uri = format!("spotify:track:{}", nome.len());
            crate::spotify::Item { uri, nome: nome.into(), sub: sub.into(), lista }
        };
        let song = it(ex("Exemplo de música", "Example song"), ex("Nome do artista", "Artist name"), false);
        dentro.spotify = crate::spotify::Tela {
            fase: crate::spotify::Fase::Dentro,
            itens: vec![
                song.clone(),
                it(ex("Outra faixa", "Another track"), ex("Nome do artista", "Artist name"), false),
                it(ex("Estudo e foco", "Study and focus"), ex("você", "you"), true),
                it(ex("Viagem", "Road trip"), ex("você", "you"), true),
            ],
            faixa: Some(song),
            tocando: true,
            curtida: true,
            aparelho: ex("Celular", "Phone").into(),
            ..Default::default()
        };
        dentro.peek.music = true;
        let (hf, hd) = (height(&fora), height(&dentro));
        let all: Vec<(f32, f32, Draw)> = vec![
            (60.0, BAR_H + 4.0, Box::new(|ui| _ = ui::panels::draw(ui, &fora, hf, 0.0))),
            (480.0, BAR_H + 4.0, Box::new(|ui| _ = ui::panels::draw(ui, &dentro, hd, 0.0))),
            (900.0, BAR_H + 4.0, Box::new(|ui| _ = ui::peek::draw(ui, &dentro, ui::player::WIDE))),
        ];
        shot(&g, &m, &bg, 0.0, all, &name("12-spotify"))?;

        let ix = Index {
            pinned: vec![],
            apps: m.cfg.fixados.iter().map(|p| (crate::parse::fold(&p.name), p.clone())).collect(),
            near: Files::sample(&[
                ("C:\\Users\\voce\\Documents\\registro de gastos.xlsx", Tipo::Documento),
                ("C:\\Users\\voce\\Desktop\\receitas-bot", Tipo::Projeto),
            ]),
            far: Files::sample(&[
                ("D:\\Projetos\\relogio-solar", Tipo::Projeto),
                ("D:\\Fotos\\Recife", Tipo::Pasta),
                ("D:\\Fotos\\Recife\\rede na praia.jpg", Tipo::Imagem),
            ]),
        };
        for (file, q, only) in [
            ("5-busca", "", So::Tudo),
            ("6-busca-conta", "18% de 240", So::Tudo),
            ("7-busca-texto", "re", So::Tudo),
            ("7-busca-projetos", "", So::Projetos),
            ("7-busca-vazia", "xadrez", So::Midia),
        ] {
            (m.search.q, m.search.only) = (q.into(), only);
            m.search.found = search::find(&m, &ix);
            let mut h = 0.0;
            let mut u = Ui::new(&g, &m, false);
            g.offscreen(8, 8, 1.0, || h = ui::search::draw(&mut u, &m, 2000.0))?;
            let x = (W - ui::search::SEARCH_W) / 2.0;
            let d: Draw = Box::new(|ui| {
                ui::search::draw(ui, &m, h);
            });
            shot(&g, &m, &bg, 0.0, vec![(x, H * 0.14, d)], &name(file))?;
        }

        let mut x = model(look, &bg);
        x.panel = Panel::Papeis;
        x.walls.items = (0..18)
            .map(|i| crate::papel::Wall {
                id: format!("i{i}"),
                size: (3840, 2160),
                about: String::new(),
                ..Default::default()
            })
            .collect();
        for i in 0..17 {
            x.walls.thumbs.insert(format!("i{i}"), fundo(i, 256, 144));
        }
        x.walls.screens = vec![[0, 0, 1920, 1080], [-1920, 0, 0, 1080]];
        (x.walls.current, x.walls.busy) = (vec!["i0".into()], Some(("i5".into(), 0.43)));
        x.walls.more = true;
        x.walls.mine = ["i0", "i3", "i6"].map(String::from).into();
        for (i, q) in x.walls.screens.clone().into_iter().enumerate() {
            x.walls.faces.insert(q, fundo(i * 5, 320, 180));
        }
        let d: Draw = Box::new(|ui| {
            ui::panels::draw(ui, &x, H - BAR_H - 16.0, 0.0);
        });
        shot(&g, &m, &bg, 0.0, vec![((W - ui::gallery::GALLERY_W) / 2.0, BAR_H + 4.0, d)], &name("9-papeis"))?;
        x.walls.busy = None;
        x.walls.cat = crate::papel::Cat::Baixados;
        x.walls.at = crate::papel::Onde::Um([-1920, 0, 0, 1080]);
        (x.walls.items, x.walls.more, x.walls.bytes) = (x.walls.items[..7].to_vec(), false, 61 << 20);
        x.walls.items.iter_mut().for_each(|i| i.about = "8,7 MB".into());
        x.walls.mine = x.walls.items.iter().map(|i| i.id.clone()).collect();
        for (i, c) in [crate::papel::Cat::Anime, crate::papel::Cat::Espaco].into_iter().cycle().enumerate().take(5) {
            x.st.papeis.insert(
                format!("i{i}"),
                (c.name().into(), ex("Nebulosa do Caranguejo, NASA", "Crab Nebula, NASA").into()),
            );
        }
        let d: Draw = Box::new(|ui| {
            ui::panels::draw(ui, &x, 620.0, 0.0);
        });
        let at = ((W - ui::gallery::GALLERY_W) / 2.0, BAR_H + 4.0, d);
        shot(&g, &m, &bg, 0.0, vec![at], &name("9-papeis-baixados"))?;
        use crate::vivo::{Salvo, Vivo};
        let names = [
            ("C:\\v\\lagoa.mp4", ex("Lagoa à noite", "Lagoon at night")),
            ("https://youtu.be/dQw4w9WgXcQ", ex("Chuva na janela, 10 horas", "Rain on the window, 10 hours")),
            ("C:\\v\\gato.gif", "gato.gif"),
        ];
        for (n, on) in [("a-animados", true), ("b-animados-vazio", false), ("c-animados-escondidos", true)] {
            let mut x = model(look, &bg);
            x.panel = Panel::Papeis;
            x.walls.cat = crate::papel::Cat::Vivos;
            x.walls.screens = vec![[0, 0, 1920, 1080], [-1920, 0, 0, 1080]];
            x.cfg.esconder_miniaturas = n.starts_with('c');
            if on {
                x.st.vivos = names.iter().map(|(f, n)| Salvo { fonte: (*f).into(), nome: (*n).into() }).collect();
                x.walls.items = x.st.vivos.iter().map(crate::papel::vivo).collect();
                x.cfg.vivos = vec![Vivo { fonte: names[0].0.into(), volume: 35, ..Default::default() }];
                let c = |n: &str| crate::vivo::Canal { nome: n.into(), ..Default::default() };
                x.st.canais = vec![c(ex("Paisagens 4K", "4K landscapes")), c(ex("Chuva & Lo-fi", "Rain & Lo-fi"))];
                for (i, (f, _)) in names.into_iter().enumerate().take(2) {
                    x.walls.thumbs.insert(f.into(), fundo(i + 2, 256, 144));
                }
            }
            let h = {
                let mut h = 0.0;
                let mut ui = Ui::new(&g, &x, false);
                let _ = g.offscreen(8, 8, 1.0, || h = ui::panels::draw(&mut ui, &x, 5000.0, 0.0));
                h
            };
            let d: Draw = Box::new(|ui| {
                ui::panels::draw(ui, &x, h.min(H - BAR_H - 20.0), 0.0);
            });
            shot(&g, &m, &bg, 0.0, vec![((W - ui::gallery::GALLERY_W) / 2.0, BAR_H + 4.0, d)], &name(n))?;
        }

        m.switch = Switch { q: String::new(), sel: 1, wins: m.wins.clone() };
        let (w, h) = ui::switch::size(m.switch.wins.len(), W * 0.92, H * 0.86);
        let d: Draw = Box::new(|ui| ui::switch::draw(ui, &m, w, h, W * 0.92));
        shot(&g, &m, &bg, 0.0, vec![((W - w) / 2.0, (H - h) / 2.0, d)], &name("8-alt-tab"))?;
    }

    if part.is_some_and(|p| p.0 != 1) {
        return Ok(()); // o resto não depende do tema: fica com a primeira parte
    }

    // Estados do mostrador fechado, um embaixo do outro.
    let states: Vec<(&str, Box<dyn Fn(&mut Model)>)> = vec![
        ("repouso", Box::new(|m| m.media = None)),
        ("música", Box::new(|_| {})),
        ("volume", Box::new(|m| m.flash = Some((Flash::Volume, Instant::now())))),
        ("código", Box::new(|m| m.flash = Some((Flash::Code("482913".into()), Instant::now())))),
        (
            "fone",
            Box::new(|m| {
                m.flash =
                    Some((Flash::Device(ex("Fone sem fio", "Wireless headphones").into(), Some(76)), Instant::now()))
            }),
        ),
        (
            "mensagem",
            Box::new(|m| {
                let n = Notif {
                    id: 1,
                    app: "Chat".into(),
                    title: ex("Júlia", "Julia").into(),
                    body: ex(
                        "Chego em dez minutos, pode ir abrindo o portão da garagem",
                        "There in ten minutes, you can open the garage door",
                    )
                    .into(),
                };
                m.flash = Some((Flash::Message(n), Instant::now()));
            }),
        ),
        (
            "timer",
            Box::new(|m| {
                let (total, left) = (Duration::from_secs(1500), Duration::from_secs(932));
                m.timer = Some(Timer { total, left, since: None, focus: true, what: String::new() });
            }),
        ),
        ("evento", Box::new(|m| m.now += Days::minutes(70))),
    ];
    let (a, b, all) = (scene(Look::Instrumento), scene(Look::Frutiger), r(0.0, 0.0, W, H));
    for (i, t) in [0.0, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
        let px = g.offscreen(1600, 900, 1.0, || crate::papel::wave_frame(&g, &[(all, &a, &b)], t))?;
        save_png(&format!("{dir}\\onda-{i}.png"), 1600, 900, &px)?;
    }

    let bg = scene(Look::Aero);
    let px = g.offscreen(1200, 1000, 2.0, || {
        g.image(&bg, r(0.0, 0.0, 600.0, 500.0), 0.0);
        for (i, (_, set)) in states.iter().enumerate() {
            let mut m = model(Look::Aero, &bg);
            set(&mut m);
            let mut ui = Ui::new(&g, &m, true);
            (ui.at, ui.screen) = ((70.0, i as f32 * 60.0 + 16.0), (600.0, 500.0));
            g.shift(70.0, i as f32 * 60.0 + 16.0, || {
                g.clip(r(0.0, 0.0, DIAL_W, BAR_H), || {
                    let w = g.width("", dial(10.0)) + 0.01;
                    // primeira passada só mede; a segunda desenha na largura certa
                    let mut s = ui::dial::Size { closed_w: w, open_h: 0.0 };
                    g.fade(0.0, || s = ui::dial::draw(&mut ui, &m, None, 0.0, 200.0, 0.0));
                    ui::dial::draw(&mut ui, &m, None, 0.0, s.closed_w, 0.0);
                });
            });
        }
    })?;
    save_png(&format!("{dir}\\9-estados.png"), 1200, 1000, &px)
}
