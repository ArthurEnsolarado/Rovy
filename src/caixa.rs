//! Caixa-preta: percebe quando a tela congela e diz se foi o PC inteiro ou só o Rovy.
//!
//! Uma thread que não faz mais nada dorme um pouco e confere o relógio. Se ela mesma acorda muito
//! atrasada, faltou máquina para todos. Se só a interface parou, o problema é nosso, e fica
//! anotado em que passo. Tudo só neste PC, em `travadas.txt`.

use crate::model::{Hitch, home};
use crate::services::{Msg, Out};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;
use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

pub const PARADO: usize = 0;
pub const AVISOS: usize = 1;
pub const DESENHO: usize = 2;
pub const TELA: usize = 3;
const NAMES: [&str; 4] = ["", "respondendo a um clique ou aviso", "desenhando", "esperando a placa de vídeo"];

/// A partir daqui dá para sentir.
const LONG: u64 = 700;
static STEP: AtomicUsize = AtomicUsize::new(PARADO);
static SINCE: AtomicU64 = AtomicU64::new(0);
static HEARD: AtomicU32 = AtomicU32::new(0);
static DOING: Mutex<String> = Mutex::new(String::new());

/// Milissegundos de PC acordado: suspender não conta como travada.
fn now() -> u64 {
    let mut t = 0;
    unsafe {
        let _ = QueryUnbiasedInterruptTime(&mut t);
    }
    t / 10_000
}

/// A interface diz o que vai fazer.
pub fn step(s: usize) {
    SINCE.store(now(), Relaxed);
    STEP.store(s, Relaxed);
}

/// Que aviso do Windows está sendo tratado.
pub fn heard(msg: u32) {
    HEARD.store(msg, Relaxed);
    if let Ok(mut d) = DOING.lock() {
        d.clear();
    }
}

/// Que clique. Só o tipo dele: nomes de janelas e de arquivos não vão para o registro.
pub fn doing(a: &impl std::fmt::Debug) {
    if let Ok(mut d) = DOING.lock() {
        d.clear();
        d.extend(format!("{a:?}").chars().take_while(|c| c.is_alphanumeric()).take(24));
    }
}

fn what() -> String {
    let d = DOING.lock().map(|d| d.clone()).unwrap_or_default();
    format!("aviso {:#x} {d}", HEARD.load(Relaxed)).trim_end().to_string()
}

/// A interface está presa no meio de algo? Quem captura teclas usa isto para não engolir um Alt+Tab
/// que ninguém vai atender. Engasgo curto não conta: a tecla fica na fila, e o Rovy atende em seguida.
pub fn stuck() -> bool {
    let (s, t) = (STEP.load(Relaxed), SINCE.load(Relaxed));
    s != PARADO && now().saturating_sub(t) > 1500
}

/// Junta as medidas de uma travada até ela passar.
#[derive(Default)]
struct Box_ {
    late: u64,
    ui: u64,
    step: usize,
}

impl Box_ {
    /// `late`: quanto esta thread acordou atrasada; `ui`: há quanto tempo a interface não anda.
    fn look(&mut self, late: u64, ui: u64, step: usize) -> Option<(f32, bool, &'static str)> {
        if late >= LONG {
            self.late += late;
        }
        if step != PARADO && ui >= LONG {
            (self.ui, self.step) = (self.ui.max(ui), step);
            return None; // ainda travada: espera para saber quanto durou
        }
        let b = std::mem::take(self);
        let whole = b.late > 0 && b.late * 2 >= b.ui;
        let ms = b.ui.max(b.late);
        (ms > 0).then(|| (ms as f32 / 1000.0, whole, if whole { "" } else { crate::idioma::tr(NAMES[b.step.min(3)]) }))
    }
}

pub fn watch(out: Out) {
    const NAP: u64 = 200;
    let mut b = Box_::default();
    let mut seen = String::new();
    loop {
        let t = now();
        std::thread::sleep(Duration::from_millis(NAP));
        let n = now();
        let slow = now().saturating_sub(SINCE.load(Relaxed)) > LONG && STEP.load(Relaxed) != PARADO;
        if slow {
            seen = what(); // agora, enquanto dura: depois já será outro
        }
        let (step, since) = (STEP.load(Relaxed), SINCE.load(Relaxed));
        if let Some((secs, whole, step)) = b.look((n - t).saturating_sub(NAP), n.saturating_sub(since), step) {
            out.send(Msg::Hitch(Hitch {
                at: chrono::Local::now(),
                secs,
                whole,
                step,
                what: std::mem::take(&mut seen),
                top: String::new(),
            }));
        }
    }
}

/// Guarda no arquivo, que nunca passa das últimas 200.
pub fn keep(line: &str) {
    let f = home().join("travadas.txt");
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    let mut v: Vec<&str> = old.lines().collect();
    v.push(line);
    let v = &v[v.len().saturating_sub(200)..];
    let _ = std::fs::write(f, v.join("\r\n") + "\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diz_quem_travou() {
        let mut b = Box_::default();
        assert_eq!(b.look(5, 60_000, PARADO), None, "sem nada a fazer não é travada");
        assert_eq!(b.look(5, 100, DESENHO), None);
        // só a interface parou, e o aviso sai quando ela volta
        assert_eq!(b.look(5, 900, AVISOS), None);
        assert_eq!(b.look(5, 1500, AVISOS), None);
        assert_eq!(b.look(5, 10, PARADO), Some((1.5, false, NAMES[AVISOS])));
        assert_eq!(b.look(5, 10, PARADO), None, "conta uma vez só");
        // até a caixa-preta acordou atrasada: foi o PC
        assert_eq!(b.look(3000, 3100, TELA), None);
        assert!(b.look(5, 10, PARADO).is_some_and(|x| x.1 && x.0 > 3.0));
        assert!(b.look(2000, 10, PARADO).is_some_and(|x| x.1));
    }
}
