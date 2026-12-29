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

pub fn run(a: &mut App) {
    let spin = |a: &mut App, t: u64| {
        let end = Instant::now() + Duration::from_millis(t);
        while Instant::now() < end {
            a.turn(Duration::from_millis(5));
        }
    };
    spin(a, 4000);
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
