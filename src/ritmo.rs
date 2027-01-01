//! O ritmo das animações: um quadro por atualização do monitor, no Hz dele.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, RECT};
use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmFlush, DwmGetCompositionTimingInfo};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput};
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Performance::QueryPerformanceFrequency;
use windows::core::{PCWSTR, s, w};

struct Tela {
    rc: RECT,
    hz: u32,
    out: IDXGIOutput,
}

thread_local! {
    static TELAS: RefCell<Vec<Tela>> = const { RefCell::new(vec![]) };
    static PERIODO: Cell<f32> = const { Cell::new(0.0) };
}

/// Relê os monitores e a taxa de cada um. Chamado quando algo muda neles.
pub fn monitores() {
    let mut all = vec![];
    unsafe {
        let f: windows::core::Result<IDXGIFactory1> = CreateDXGIFactory1();
        for a in f.iter().flat_map(|f| (0..8).map_while(|i| f.EnumAdapters1(i).ok())) {
            for out in (0..16).map_while(|i| a.EnumOutputs(i).ok()) {
                let Ok(d) = out.GetDesc() else { continue };
                let mut m = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
                let _ = EnumDisplaySettingsW(PCWSTR(d.DeviceName.as_ptr()), ENUM_CURRENT_SETTINGS, &mut m);
                all.push(Tela { rc: d.DesktopCoordinates, hz: m.dmDisplayFrequency, out });
            }
        }
    }
    let hz = all.iter().map(|t| t.hz).max().unwrap_or(0);
    PERIODO.set(if hz > 1 { 1.0 / hz as f32 } else { compositor() });
    TELAS.set(all);
}

fn compositor() -> f32 {
    let mut i = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let mut f = 0;
    unsafe {
        let _ = DwmGetCompositionTimingInfo(Default::default(), &mut i);
        let _ = QueryPerformanceFrequency(&mut f);
    }
    let p = i.qpcRefreshPeriod as f32 / f.max(1) as f32;
    if (0.001..0.05).contains(&p) { p } else { 1.0 / 60.0 }
}

/// Segundos entre duas atualizações do monitor mais rápido.
pub fn periodo() -> f32 {
    if PERIODO.get() == 0.0 {
        monitores();
    }
    PERIODO.get()
}

type Relogio = unsafe extern "system" fn(u32, *const HANDLE, u32) -> u32;

/// O relógio do compositor, bem mais firme que o `DwmFlush`. Só existe do Windows 11 em diante.
fn relogio() -> Option<Relogio> {
    static R: OnceLock<Option<Relogio>> = OnceLock::new();
    *R.get_or_init(|| unsafe {
        let dll = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f = GetProcAddress(dll, s!("DCompositionWaitForCompositorClock"))?;
        // SAFETY: é a assinatura que o Windows documenta para esta função.
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Relogio>(f))
    })
}

/// Espera a próxima atualização. `telas` são os monitores onde algo se mexe: se todos forem mais
/// lentos que o mais rápido do PC, quem marca é o deles, para nenhum quadro cair fora de hora.
pub fn espera(telas: &[RECT]) {
    let began = Instant::now();
    let slow = TELAS.with_borrow(|all| {
        let top = all.iter().map(|t| t.hz).max()?;
        let mine: Vec<&Tela> = telas.iter().filter_map(|r| all.iter().find(|t| t.rc == *r)).collect();
        let t = mine.iter().max_by_key(|t| t.hz)?;
        (mine.len() == telas.len() && t.hz > 1 && t.hz + 1 < top).then(|| t.out.clone())
    });
    unsafe {
        if let Some(out) = slow {
            // monitor desligado devolve na hora: aí vale o compositor, senão o laço não pararia
            if out.WaitForVBlank().is_ok() && began.elapsed() > Duration::from_micros(300) {
                return;
            }
        } else if let Some(f) = relogio()
            && f(0, std::ptr::null(), 50) == 0
        {
            return;
        }
        let _ = DwmFlush();
    }
}

/// O passo da animação. O relógio do PC treme um pouco; as atualizações do monitor, não: perto
/// de um número inteiro delas, vale o número inteiro.
pub fn passo(dt: f32) -> f32 {
    redondo(dt, periodo())
}

fn redondo(dt: f32, p: f32) -> f32 {
    let n = (dt / p).round();
    if n >= 1.0 && (dt - n * p).abs() < p * 0.35 { n * p } else { dt }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tremor_do_relogio_nao_vira_tremor_na_tela() {
        for hz in [60.0, 100.0, 144.0, 240.0] {
            let p = 1.0 / hz;
            let a = redondo(p * 0.9, p);
            assert!((a - redondo(p * 1.2, p)).abs() < 1e-6, "{hz}");
            assert!(redondo(p * 2.1, p) > a * 1.9, "quadro perdido anda o dobro");
            assert!(redondo(p * 0.2, p) < a, "passo curto não é esticado");
        }
    }
}
