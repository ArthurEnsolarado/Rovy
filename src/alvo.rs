//! De onde as janelas saem. Ao minimizar e restaurar, o Windows pergunta onde fica o botão da
//! janela, e quem responde é a barra dele, escondida lá embaixo. Aqui respondemos por cima: o
//! botão é o ícone na nossa barra. Numa thread própria, porque o Windows espera a resposta.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// Só quando a barra do Windows está escondida; à vista, a resposta certa é a dela.
pub static ON: AtomicBool = AtomicBool::new(false);
static ME: AtomicIsize = AtomicIsize::new(0);
/// Perguntas respondidas.
static DONE: AtomicU32 = AtomicU32::new(0);
static SPOTS: Mutex<Option<HashMap<isize, Vec<RECT>>>> = Mutex::new(None);
const AGAIN: u32 = WM_APP + 1;

/// Onde está o ícone de cada janela, um por barra.
pub fn spots(v: HashMap<isize, Vec<RECT>>) {
    if let Ok(mut s) = SPOTS.lock() {
        *s = Some(v);
    }
}

/// O Explorer recomeçou e se registrou depois de nós: a última resposta é a que vale.
pub fn again() {
    unsafe {
        let _ = PostMessageW(Some(HWND(ME.load(Relaxed) as *mut _)), AGAIN, WPARAM(0), LPARAM(0));
    }
}

/// O ícone da janela na barra do monitor dela; sem ícone, o canto de cima.
pub fn spot(own: &[RECT], mon: RECT) -> RECT {
    let inside = |r: &&RECT| r.left >= mon.left && r.right <= mon.right && r.top >= mon.top && r.top < mon.bottom;
    let corner = RECT { left: mon.left + 20, top: mon.top, right: mon.left + 60, bottom: mon.top + 30 };
    own.iter().find(inside).copied().unwrap_or(corner)
}

fn answer(h: HWND) -> Option<RECT> {
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() {
            return None;
        }
        let s = SPOTS.lock().ok()?;
        let own = s.as_ref().and_then(|m| m.get(&(h.0 as isize))).map_or(&[][..], |v| v);
        Some(spot(own, i.rcMonitor))
    }
}

/// O que vem no aviso. O retângulo é em inteiros curtos, e não como a documentação diz.
#[repr(C)]
struct Ask {
    hwnd: HWND,
    rc: [i16; 4],
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    thread_local!(static HOOK: u32 = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) });
    unsafe {
        if msg == AGAIN {
            let _ = DeregisterShellHookWindow(h);
            let _ = RegisterShellHookWindow(h);
            return LRESULT(0);
        }
        if msg == HOOK.with(|x| *x) {
            if w.0 == HSHELL_GETMINRECT as usize && ON.load(Relaxed) && readable(l.0) {
                let a = &mut *(l.0 as *mut Ask);
                if IsWindow(Some(a.hwnd)).as_bool()
                    && let Some(r) = answer(a.hwnd)
                {
                    a.rc = [r.left, r.top, r.right, r.bottom].map(|v| v.clamp(-32768, 32767) as i16);
                    DONE.fetch_add(1, Relaxed);
                    return LRESULT(1);
                }
            }
            return LRESULT(0);
        }
        DefWindowProcW(h, msg, w, l)
    }
}

/// O endereço é memória nossa em que dá para escrever? Um aviso forjado não pode derrubar o Rovy.
fn readable(at: isize) -> bool {
    use windows::Win32::System::Memory::*;
    if at <= 0 || at % align_of::<Ask>() as isize != 0 {
        return false;
    }
    let mut m = MEMORY_BASIC_INFORMATION::default();
    let got = unsafe { VirtualQuery(Some(at as *const _), &mut m, size_of_val(&m)) } != 0;
    got && m.State == MEM_COMMIT
        && m.Protect == PAGE_READWRITE
        && at as usize + size_of::<Ask>() <= m.BaseAddress as usize + m.RegionSize
}

pub fn start() {
    std::thread::spawn(|| unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("RovyAlvo"), ..Default::default() };
        RegisterClassW(&class);
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let made = CreateWindowExW(ex, w!("RovyAlvo"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None);
        let Ok(h) = made else { return };
        ME.store(h.0 as isize, Relaxed);
        let _ = RegisterShellHookWindow(h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimiza uma janela de verdade e vê se a pergunta do Windows chega e é respondida.
    #[test]
    #[ignore = "mostra uma janela por um instante"]
    fn o_windows_pergunta() {
        ON.store(true, Relaxed);
        start();
        std::thread::sleep(std::time::Duration::from_millis(400));
        unsafe {
            let st = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
            let h = CreateWindowExW(
                Default::default(),
                w!("Static"),
                w!("t"),
                st,
                200,
                200,
                300,
                200,
                None,
                None,
                None,
                None,
            );
            let h = h.unwrap();
            let before = DONE.load(Relaxed);
            let _ = ShowWindow(h, SW_MINIMIZE);
            std::thread::sleep(std::time::Duration::from_millis(400));
            let _ = DestroyWindow(h);
            assert!(DONE.load(Relaxed) > before);
        }
    }

    #[test]
    fn sai_do_icone_no_monitor_da_janela() {
        let rc = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let (one, two) = (rc(0, 0, 1920, 1080), rc(-1920, 0, -384, 864));
        let own = [rc(100, 0, 140, 30), rc(-1800, 0, -1760, 30)];
        assert_eq!(spot(&own, two), own[1]);
        assert_eq!(spot(&own, one), own[0]);
        let r = spot(&[], two);
        assert!(r.left >= two.left && r.top == two.top && r.bottom < two.bottom / 2, "sem ícone, ainda em cima");
        assert!(!readable(0) && !readable(8) && !readable(-8));
        let mut a = Ask { hwnd: HWND::default(), rc: [0; 4] };
        assert!(readable(&raw mut a as isize));
    }
}
