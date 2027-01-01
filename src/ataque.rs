//! Ataca a própria interface numa área de trabalho invisível: arquivos adulterados,
//! mensagens forjadas por "outro programa", dados hostis e um macaco no mouse e no teclado.
//! Fica dentro de `app` para alcançar as partes privadas dele.

use super::*;
use crate::guarda::hold;
use windows::Win32::System::Threading::{
    GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources, GetProcessHandleCount,
};

struct Rnd(u64);
impl Rnd {
    fn n(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n.max(1)
    }
    fn f(&mut self) -> f32 {
        [0.0, -1.0, 0.5, 1.0, 1e38, -1e38, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e-40][self.n(10)]
    }
    fn s(&mut self) -> String {
        const BITS: [&str; 14] = [
            "a",
            "é",
            " ",
            "\0",
            "\n",
            "\u{202E}",
            "\u{1F469}\u{200D}\u{1F680}",
            "%s%n",
            "..\\..\\",
            "\\\\mau\\x",
            "<b>",
            "código 123456",
            "\u{0301}\u{0301}\u{0301}\u{0301}",
            "﷽",
        ];
        let len = [0, 1, 5, 40, 3000][self.n(5)];
        (0..len).map(|_| BITS[self.n(BITS.len())]).collect()
    }
}

/// Configuração e estado adulterados, gravados antes de o app abrir.
pub fn plant(dir: &std::path::Path) {
    let _ = std::fs::create_dir_all(dir);
    let cfg = r#"
tema = "aero"
busca_na_web = "C:\\Windows\\System32\\calc.exe "
github = "../../../etc"
cidade = "\u202E\u0000abc"
relogios = ["Marte/Olympus", "", "America/Sao_Paulo"]
widgets = ["cpu", "naoexiste", "custom:sumiu", "custom:mau", "", "memoria"]
moedas = ["&ids=x", "bitcoin"]
calendarios = ["file:///C:/Windows/win.ini", "http://127.0.0.1/x"]
destaque = "\#zzzzzz"
[[fixados]]
name = "rede"
id = "\\\\127.0.0.1\\nada\\x.exe"
exe = "\\\\127.0.0.1\\nada\\x.exe"
[[personalizados]]
nome = "mau"
comando = "echo invadido> %ROVY_HOME%\\invadido.txt"
segundos = 9223372036854775807
"#
    .replace("\\#", "#");
    let _ = std::fs::write(dir.join("config.toml"), cfg);
    let st = r#"{"todos":[{"text":"\u202e\u0000x","done":false}],
"events":[{"title":"fim","start":"+262142-12-31T23:59:59","end":"+262142-12-31T23:59:59"},
{"title":"inicio","start":"-262143-01-01T00:00:00","end":"2027-01-01T00:00:00"}],
"stash":["\\\\127.0.0.1\\nada\\a.txt","","C:\\"],"launches":{"x":4294967295}}"#;
    let _ = std::fs::write(dir.join("estado.json"), st);
}

fn usage() -> (u32, u32, u64) {
    unsafe {
        let me = GetCurrentProcess();
        let mut n = 0;
        let _ = GetProcessHandleCount(me, &mut n);
        let gui = GetGuiResources(me, GR_GDIOBJECTS) + GetGuiResources(me, GR_USEROBJECTS);
        let mut mem = windows::Win32::System::ProcessStatus::PROCESS_MEMORY_COUNTERS::default();
        let _ = windows::Win32::System::ProcessStatus::GetProcessMemoryInfo(me, &mut mem, size_of_val(&mem) as u32);
        (n, gui, mem.PagefileUsage as u64 >> 20)
    }
}

fn hostile(z: &mut Rnd) -> Msg {
    let day = [chrono::NaiveDate::MIN, chrono::NaiveDate::MAX, Local::now().date_naive()][z.n(3)];
    match z.n(19) {
        18 => {
            let v = |z: &mut Rnd| crate::vivo::Salvo { fonte: z.s(), nome: z.s() };
            Msg::Canal(z.n(3) as u64, crate::vivo::Canal { id: z.s(), nome: z.s(), videos: vec![v(z), v(z)] })
        }
        17 => Msg::Vivo(match z.n(4) {
            0 => crate::vivo::Conta::Pronto(z.s()),
            1 => crate::vivo::Conta::Erro(z.s(), z.s()),
            2 => crate::vivo::Conta::Nome(z.s(), z.s()),
            _ => crate::vivo::Conta::Retrato(z.s()),
        }),
        0 => Msg::Sys(Sys {
            cpu: z.f(),
            cpu_hist: (0..z.n(80)).map(|_| z.f()).collect(),
            mem_hist: (0..z.n(80)).map(|_| z.f()).collect(),
            net_hist: (0..z.n(80)).map(|_| z.f()).collect(),
            mem_used: u64::MAX,
            mem_total: [0, 1, u64::MAX][z.n(3)],
            disk_free: u64::MAX,
            disk_total: z.n(2) as u64,
            down: u64::MAX,
            up: 0,
            battery: Some((255, true)),
            commit: (u64::MAX, z.n(2) as u64),
            count: u32::MAX,
            hard: std::sync::Arc::new(Hard { cpu: z.s(), ram: z.s(), gpu: z.s(), disk: z.s(), ..Default::default() }),
            live: (z.n(3) > 0).then(|| Live {
                ghz: z.f(),
                read: u64::MAX,
                write: 0,
                busy: Some(z.f()),
                video: Some(Video { load: z.f(), used: u64::MAX, temp: Some(z.f()) }),
            }),
            procs: (0..z.n(9))
                .map(|_| Proc { name: z.s(), key: z.s(), exe: z.s(), cpu: z.f(), mem: u64::MAX, gpu: z.f() })
                .collect(),
        }),
        1 if z.n(2) == 0 => Msg::MusicVol((z.n(4) > 0).then(|| (z.f(), z.n(2) == 0))),
        1 => Msg::Volume(z.f(), z.n(2) == 0),
        2 => Msg::Media(Some(Media {
            web: z.n(2) == 0,
            title: z.s(),
            artist: z.s(),
            playing: z.n(2) == 0,
            pos: z.f(),
            dur: z.f(),
            at: Instant::now(),
            cover: Some(Img::new(9, 9, vec![255; z.n(400)])),
        })),
        3 => {
            let id = if z.n(2) == 0 { z.s() } else { "\n".into() };
            Msg::Lyrics(id, (0..z.n(50)).map(|_| (z.f(), z.s())).collect())
        }
        4 => Msg::Links(Links {
            net: Some(z.s()),
            wifi: Some(true),
            bt: Some(true),
            devices: vec![(z.s(), Some(255)); z.n(60)],
        }),
        5 => Msg::Weather(Some(Weather {
            city: z.s(),
            temp: z.f(),
            feels: z.f(),
            humidity: z.f(),
            wind: z.f(),
            code: i32::MIN,
            hours: (0..z.n(200)).map(|_| (day.and_time(Default::default()), z.f(), z.f())).collect(),
            days: (0..z.n(200)).map(|_| (day, i32::MAX, z.f(), z.f())).collect(),
        })),
        6 => Msg::Coins((0..z.n(40)).map(|_| (z.s(), z.f() as f64 * 1e200, z.f() as f64)).collect()),
        7 => Msg::Github(Some(vec![u32::MAX; z.n(40)])),
        8 => {
            let t = day.and_time(Default::default());
            Msg::Ics(
                vec![crate::parse::Event { title: z.s(), start: t, end: t, all_day: z.n(2) == 0 }; z.n(30)],
                Some(z.s()),
            )
        }
        9 => Msg::Notifs(Ok((0..z.n(150))
            .map(|i| Notif { id: i as u32, app: z.s(), title: z.s(), body: z.s() })
            .collect())),
        10 => Msg::Custom(z.n(9000), z.s()),
        11 => Msg::Bright(z.f()),
        12 => Msg::Info(z.s()),
        15 => Msg::Tray(
            (0..z.n(300))
                .map(|i| Tray {
                    hwnd: i as isize,
                    id: 1,
                    tip: z.s(),
                    img: Some(Img::new(9, 9, vec![255; z.n(400)])),
                    ..Default::default()
                })
                .collect(),
        ),
        13 => Msg::WallBusy(z.s(), z.f()),
        14 => Msg::Photo(
            Palette::from_pixels(&vec![z.n(256) as u8; z.n(64)]),
            [None, Some(Img::new(1, 1, vec![255; 4]))][z.n(2)].clone(),
        ),
        _ => {
            let v = (0..z.n(90)).map(|_| papel::Wall { id: z.s(), about: z.s(), ..Default::default() });
            Msg::Walls(u64::MAX, Ok((v.collect(), true)))
        }
    }
}

pub fn run(a: &mut App) -> Vec<String> {
    let mut bad = Vec::new();
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "ok    " } else { "FALHOU" });
        if !ok {
            bad.push(what.to_string());
        }
    };
    let spin = |a: &mut App, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            a.turn(Duration::from_millis(10));
        }
    };

    // ---- arquivos adulterados
    let c = &a.m.cfg;
    check(
        c.busca_na_web.starts_with("https://") && c.calendarios.is_empty() && c.github == "etc",
        "config hostil saneada",
    );
    check(a.m.st.events.is_empty(), "eventos com data impossível descartados");
    // aqui os serviços recebem a configuração, como na vida real, mas sem nada que use a rede
    a.m.cfg.moedas.clear();
    a.m.cfg.github.clear();
    a.m.cfg.cidade.clear();
    a.svc.config(&a.m);
    spin(a, 1500);
    let mark = home().join("invadido.txt");
    check(!mark.exists(), "comando não permitido não roda");
    a.act(K::Panel, Act::Allow(0));
    a.svc.config(&a.m);
    spin(a, 1500);
    check(mark.exists(), "depois de permitido, roda");

    // ---- mensagens forjadas, pela fila do Windows, de outra thread
    let targets: Vec<isize> = a.s.iter().map(|s| s.hwnd.0 as isize).collect();
    let me = unsafe { GetCurrentThreadId() };
    let evil = std::thread::spawn(move || unsafe {
        let mut z = Rnd(0xBAD_5EED);
        let odd = [
            WM_DROPFILES,
            WM_TIMER,
            WM_CLOSE,
            WM_DESTROY,
            WM_QUIT,
            WM_SYSCOMMAND,
            WM_COMMAND,
            WM_NCDESTROY,
            WM_CAPTURECHANGED,
            WM_CANCELMODE,
            WM_ENABLE,
            WM_ACTIVATE,
            WM_INPUTLANGCHANGE,
            WM_HOTKEY,
            WM_SETTINGCHANGE,
            WM_DISPLAYCHANGE,
            WM_PAINT,
            WM_ENDSESSION,
            WM_QUERYENDSESSION,
            WM_DEVICECHANGE,
            WM_POWERBROADCAST,
        ];
        for i in 0..60_000usize {
            let h = Some(wins::hwnd(targets[z.n(targets.len())]));
            let msg = match z.n(4) {
                0 => odd[z.n(odd.len())],
                1 => WM_APP + z.n(100) as u32,
                2 => z.n(0x400) as u32,
                _ => 0xC000 + z.n(0x3FFF) as u32,
            };
            // SC_* que abrem um laço próprio do Windows (mover, menu) não são defeito nosso
            if matches!(msg, WM_SYSCOMMAND | WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_CONTEXTMENU | WM_ENTERMENULOOP)
                || (0x1E0..0x1F0).contains(&msg)
            {
                continue;
            }
            let w = [0, 1, z.n(usize::MAX), 0xFFFF_FFFF, 0x4141_4141_4140][z.n(5)];
            let l = [0, 1, z.n(usize::MAX) as isize, -1, 0x4141_4141_4140][z.n(5)];
            let _ = PostMessageW(h, msg, WPARAM(w), LPARAM(l));
            if i % 500 == 0 {
                let _ = PostThreadMessageW(me, WM_QUIT, WPARAM(0), LPARAM(0));
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    });
    let mut worst = Duration::ZERO;
    let mut falls = 0;
    while !evil.is_finished() {
        let t = Instant::now();
        falls += usize::from(!hold(|| a.turn(Duration::from_millis(10))));
        worst = worst.max(t.elapsed());
    }
    falls += usize::from(!hold(|| spin(a, 300)));
    let alive = a.s.iter().all(|s| unsafe { IsWindow(Some(s.hwnd)) }.as_bool());
    check(falls == 0 && !a.quit && alive, "60 mil mensagens forjadas: nenhuma derruba nem fecha");
    println!("       pior volta do laço: {} ms", worst.as_millis());
    check(worst < Duration::from_secs(3), "a enxurrada não trava a interface");
    for s in &a.s[..1] {
        unsafe {
            let _ = ShowWindow(s.hwnd, SW_HIDE);
            let _ = SetWindowPos(s.hwnd, None, -5000, -5000, 1, 1, SWP_NOACTIVATE);
        }
    }
    a.hold_place();
    check(unsafe { IsWindowVisible(a.s[0].hwnd) }.as_bool(), "barra escondida por outro programa volta");

    // ---- Enter preso confirmaria "Desligar" sozinho
    a.dismiss();
    a.toggle_search();
    let h = a.s[K::Search.i()].hwnd.0 as isize;
    for c in "desligar".encode_utf16() {
        a.on(h, WM_CHAR, c as usize, 0);
    }
    a.on(h, WM_KEYDOWN, VK_RETURN.0 as usize, 0);
    for _ in 0..20 {
        a.on(h, WM_KEYDOWN, VK_RETURN.0 as usize, 1 << 30);
    }
    check(a.shown(K::Search) && a.m.search.confirm, "Enter preso não desliga o PC");
    a.dismiss();

    // ---- imagens estragadas
    let mut z = Rnd(0xC0FFEE);
    let png = {
        let p = home().join("x.png").to_string_lossy().into_owned();
        let _ = save_png(&p, 64, 36, &[90; 64 * 36 * 4]);
        std::fs::read(&p).unwrap_or_default()
    };
    let ok = hold(|| {
        for _ in 0..1500 {
            let mut b = png.clone();
            for _ in 0..1 + z.n(12) {
                let i = z.n(b.len());
                b[i] = z.n(256) as u8;
            }
            b.truncate(b.len() - z.n(3) * z.n(b.len() / 2));
            let _ = decode(Src::Bytes(&b), 320);
            let _ = decode_cover(Src::Bytes(&b), 1920, 1080);
        }
    });
    check(!png.is_empty() && ok, "1500 imagens corrompidas");
    // PNG de 57 bytes que diz ter 60000 x 60000
    let mut bomb = png.clone();
    bomb[16..24].copy_from_slice(&[0, 0, 0xEA, 0x60, 0, 0, 0xEA, 0x60]);
    let crc = !bomb[12..29].iter().fold(!0u32, |c, b| {
        (0..8).fold(c ^ *b as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 })
    });
    bomb[29..33].copy_from_slice(&crc.to_be_bytes());
    check(decode(Src::Bytes(&bomb), 320).is_err(), "imagem bomba recusada");

    // ---- macaco: mouse, teclado e dados hostis, tudo misturado
    let _ = hold(|| spin(a, 200));
    let mut cost = [(0u32, 0u128, 0u128); 16];
    let mut monkey = |a: &mut App, z: &mut Rnd, secs: u64, falls: &mut usize| -> usize {
        let end = Instant::now() + Duration::from_secs(secs);
        let mut n = 0;
        while Instant::now() < end {
            n += 1;
            let (t0, mut op) = (Instant::now(), 0);
            let ok = hold(|| {
                let all = a.all();
                let k = all[z.n(all.len())];
                let h = a.s[k.i()].hwnd.0 as isize;
                let at = match a.s[k.i()].hits.get(z.n(60)) {
                    Some(t) => (t.r.x + t.r.w * 0.5, t.r.y + t.r.h * 0.5),
                    None => (z.n(2000) as f32 - 50.0, z.n(1200) as f32 - 50.0),
                };
                let l = a.lp(k, at.0, at.1);
                op = z.n(14);
                match op {
                    0..=4 => {
                        for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_LBUTTONUP] {
                            a.on(h, m, 0, l);
                        }
                    }
                    5 => a.on(h, [WM_RBUTTONUP, WM_MBUTTONUP, WM_MOUSELEAVE, WM_LBUTTONDOWN][z.n(4)], 0, l),
                    6 => a.on(h, WM_MOUSEWHEEL, z.n(65536) << 16, l),
                    7 => {
                        for c in z.s().encode_utf16().take(200) {
                            a.on(h, WM_CHAR, c as usize, 0);
                        }
                    }
                    8 => a.on(h, WM_CHAR, [8, 127, 0xD800, 0xDC00, 0xFFFF, 0x10FFFF][z.n(6)], 0),
                    9 => {
                        let ks = [VK_TAB, VK_RETURN, VK_ESCAPE, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_SPACE];
                        a.on(h, WM_KEYDOWN, ks[z.n(8)].0 as usize, 0);
                    }
                    10 if z.n(4) == 0 => {
                        // monitores entrando, saindo e mudando de escala no meio de tudo
                        let one = |i: usize, z: &mut Rnd| {
                            let (x, w, h) = (i as i32 * 1920 - 1920, 800 + z.n(3000) as i32, 600 + z.n(2000) as i32);
                            (RECT { left: x, top: -300, right: x + w, bottom: h - 300 }, [1.0, 1.25, 1.5, 3.0][z.n(4)])
                        };
                        a.fake = Some((0..1 + z.n(4)).map(|i| one(i, z)).collect());
                        a.on(a.s[0].hwnd.0 as isize, WM_DISPLAYCHANGE, 0, 0);
                    }
                    10 => a.on(0, [WM_SWITCH, WM_SWITCH_KEY, WM_LAUNCHER][z.n(3)], z.n(100), 0),
                    11 => {
                        let ps = [
                            Panel::Papeis,
                            Panel::Temas,
                            Panel::Config,
                            Panel::Agenda,
                            Panel::Custom(z.n(3)),
                            Panel::Clima,
                            Panel::Sistema(
                                [Parte::Tudo, Parte::Cpu, Parte::Mem, Parte::Gpu, Parte::Disco, Parte::Rede][z.n(6)],
                            ),
                        ];
                        a.m.aba = Aba::ALL[z.n(6)];
                        a.open_panel(ps[z.n(7)].clone(), z.f());
                    }
                    12 => {
                        let mut m = hostile(z);
                        if let Msg::Walls(g, _) = &mut m {
                            *g = a.m.walls.gen_;
                        }
                        a.news(m);
                    }
                    _ => {
                        a.m.switch = Switch {
                            q: String::new(),
                            sel: 0,
                            wins: (0..z.n(120))
                                .map(|i| Win { hwnd: i as isize, title: z.s(), ..Default::default() })
                                .collect(),
                        };
                        a.show(K::Switch);
                    }
                }
                let d = t0.elapsed().as_millis();
                cost[op] = (cost[op].0 + 1, cost[op].1 + d, cost[op].2.max(d));
                let t1 = Instant::now();
                a.quit = false; // “Fechar Rovy” é um botão como outro qualquer
                if n % 3 == 0 {
                    a.turn(Duration::ZERO);
                    let d = t1.elapsed().as_millis();
                    cost[14] = (cost[14].0 + 1, cost[14].1 + d, cost[14].2.max(d));
                }
            });
            if !ok {
                *falls += 1;
                a.recover();
            }
        }
        n
    };
    let (mut falls, mut z) = (0, Rnd(0x0C7A_5E11));
    let warm = monkey(a, &mut z, 8, &mut falls);
    let first = usage();
    let n = warm + monkey(a, &mut z, 18, &mut falls);
    let last = usage();
    a.fake = None;
    a.place();
    println!("       custo por golpe (vezes, total ms, pior ms): {cost:?}");
    println!("       {n} golpes; recursos (identificadores, GDI+USER, MB): {first:?} -> {last:?}");
    check(falls == 0, &format!("macaco solto na interface ({falls} pânicos)"));
    check(n > 1000, "ritmo do macaco");
    check(last.0 < first.0 + 150 && last.1 < first.1 + 60, "sem vazar identificadores");
    check(last.2 < first.2 + 150, "sem vazar memória");
    a.dismiss();
    a.theme(Default::default());
    a.open_panel(Panel::Config, 500.0);
    let ok = hold(|| spin(a, 200));
    check(ok && a.shown(K::Panel) && !a.s[2].hits.is_empty() && !a.quit, "continua usável depois de tudo");
    bad
}
