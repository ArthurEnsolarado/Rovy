//! `rovy --medir`: cronometra o Alt+Tab com as janelas e miniaturas de verdade, num monitor
//! inventado longe da tela. Não toca no foco, na bandeja nem na configuração.

use super::*;
use std::sync::atomic::AtomicBool;

/// Ligado, tudo nasce fora da tela.
pub static AWAY: AtomicBool = AtomicBool::new(false);
pub const FAR: RECT = RECT { left: 0, top: 9000, right: 1920, bottom: 10080 };

fn ms(d: Duration) -> f32 {
    d.as_secs_f32() * 1000.0
}

fn line(name: &str, v: &mut [f32]) {
    v.sort_by(f32::total_cmp);
    let at = |f: f32| v[((v.len() - 1) as f32 * f) as usize];
    println!("{name:34} n={:4}  mediana {:6.2}  p95 {:6.2}  pior {:6.2} ms", v.len(), at(0.5), at(0.95), at(1.0));
}

thread_local! {
    /// Cada quadro animado: o intervalo desde o anterior e o tempo de desenho, em ms.
    pub static QUADROS: std::cell::RefCell<Vec<(f32, f32)>> = const { std::cell::RefCell::new(vec![]) };
}

/// Aberturas e rolagem quadro a quadro. `ROVY_TEMAS` escolhe o tema.
fn fluidez(a: &mut App) {
    let hz = ritmo::periodo() * 1000.0;
    println!("\nquadro do monitor: {hz:.2} ms");
    println!(
        "{:30} {:>7} {:>8} {:>8} {:>8} {:>9} {:>9}",
        "", "quadros", "perdidos", "p95", "pior", "desenho", "pior des."
    );
    let say = |name: &str| {
        let mut v = QUADROS.take();
        if v.len() < 4 {
            return println!("{name:30} sem quadros");
        }
        let n = v.len();
        let lost = v.iter().filter(|q| q.0 > hz * 1.5).count();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (p95, top) = (v[(n - 1) * 95 / 100].0, v[n - 1].0);
        v.sort_by(|a, b| a.1.total_cmp(&b.1));
        println!("{name:30} {n:7} {lost:8} {p95:8.1} {top:8.1} {:9.1} {:9.1}", v[n / 2].1, v[n - 1].1);
    };
    let spin = |a: &mut App, t: u64| {
        let end = Instant::now() + Duration::from_millis(t);
        while Instant::now() < end {
            a.turn(Duration::from_millis(5));
        }
    };
    let close = |a: &mut App| {
        a.dismiss();
        spin(a, 450);
        QUADROS.take();
    };
    close(a);
    // uma galeria inventada, sem rede e sem abrir imagem de ninguém
    let w = &mut a.m.walls;
    w.items = (0..60)
        .map(|i| papel::Wall {
            id: format!("i{i}"),
            size: (3840, 2160),
            about: "Paisagem de exemplo".into(),
            ..Default::default()
        })
        .collect();
    for i in 0..60u32 {
        let px = (0..384 * 216u32).flat_map(|k| [(k * (i + 3)) as u8, (k / 384) as u8, (k % 384) as u8, 255]);
        w.thumbs.insert(format!("i{i}"), Img::new(384, 216, px.collect()));
    }
    (w.more, w.loading) = (false, false);
    for (name, p) in [
        ("papéis", Panel::Papeis),
        ("configurações", Panel::Config),
        ("temas", Panel::Temas),
        ("sistema", Panel::Sistema(Parte::Cpu)),
    ] {
        for time in ["1ª vez", "de novo"] {
            a.open_panel(p.clone(), 900.0);
            spin(a, 600);
            say(&format!("abrir {name}, {time}"));
            if time == "1ª vez" {
                close(a);
            }
        }
        for i in 0..24 {
            let d: i16 = if i < 12 { -120 } else { 120 };
            a.on(a.s[K::Panel.i()].hwnd.0 as isize, WM_MOUSEWHEEL, (d as u16 as usize) << 16, 0);
            spin(a, 50);
        }
        spin(a, 400);
        say(&format!("rolar {name}"));
        a.dismiss();
        spin(a, 450);
        say(&format!("fechar {name}"));
    }
    a.toggle_search();
    spin(a, 600);
    say("abrir a busca, 1ª vez");
    close(a);
    a.toggle_search();
    spin(a, 600);
    say("abrir a busca, de novo");
    close(a);
    a.set_dial(0, true);
    spin(a, 700);
    say("abrir o mostrador");
    a.set_dial(0, false);
    spin(a, 500);
    say("fechar o mostrador");
}

pub fn run(a: &mut App) {
    if let Ok(t) = std::env::var("ROVY_TEMAS")
        && let Some(l) = crate::theme::Look::ALL.into_iter().find(|l| format!("{l:?}").to_lowercase() == t)
    {
        a.theme(l);
    }
    let spin = |a: &mut App, t: u64| {
        let end = Instant::now() + Duration::from_millis(t);
        while Instant::now() < end {
            a.turn(Duration::from_millis(5));
        }
    };
    spin(a, 3000);
    fluidez(a);
    println!("{} janelas", a.m.wins.len());
    let mut v: Vec<f32> = (0..200)
        .map(|_| {
            let t = Instant::now();
            unsafe { drop(DwmFlush()) };
            ms(t.elapsed())
        })
        .collect();
    line("DwmFlush sozinho", &mut v);
    let mut v: Vec<f32> = (0..30)
        .map(|_| {
            let t = Instant::now();
            drop(wins::list());
            ms(t.elapsed())
        })
        .collect();
    line("listar janelas", &mut v);
    let mut v: Vec<f32> = (0..30)
        .map(|_| {
            let t = Instant::now();
            a.refresh_windows();
            ms(t.elapsed())
        })
        .collect();
    line("atualizar a lista toda", &mut v);
    let (mut open, mut gap, mut step, mut turn, mut close) = (vec![], vec![], vec![], vec![], vec![]);
    for _ in 0..12 {
        let t = Instant::now();
        a.switching(0);
        open.push(ms(t.elapsed()));
        for k in 0..6 {
            let end = Instant::now() + Duration::from_millis(110);
            while Instant::now() < end {
                let t = Instant::now();
                a.turn(Duration::from_millis(1));
                (if k == 0 { &mut gap } else { &mut turn }).push(ms(t.elapsed()));
            }
            let t = Instant::now();
            a.switching(0);
            a.turn(Duration::from_millis(1));
            step.push(ms(t.elapsed()));
        }
        a.switching(2);
        let t = Instant::now();
        while a.s[K::Switch.i()].leaving {
            a.turn(Duration::from_millis(1));
        }
        close.push(ms(t.elapsed()));
        spin(a, 120);
    }
    line("abrir: até o primeiro quadro", &mut open);
    line("quadros enquanto entra", &mut gap);
    line("Tab: até o quadro seguinte", &mut step);
    line("quadros enquanto anda", &mut turn);
    line("fechar: animação inteira", &mut close);
}
