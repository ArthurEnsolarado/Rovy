//! Gancho de teclado: tecla Win e Alt+Tab. Roda numa thread só dele e decide em
//! microssegundos. Em tela cheia (jogos) a tecla Win abre a busca e o Alt+Tab é nosso,
//! menos quando o jogo tomou a placa de vídeo só para ele.

use crate::wins::{NOOP, OURS, hwnd, tap};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub static WIN_KEY: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static FULLSCREEN: AtomicBool = AtomicBool::new(false);
/// Tela cheia exclusiva: a lista de janelas não apareceria por cima do jogo.
pub static EXCLUSIVE: AtomicBool = AtomicBool::new(false);
/// O troca-janelas está aberto e o Alt continua apertado.
pub static SWITCHING: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static WIN_ALONE: AtomicBool = AtomicBool::new(false);

pub const WM_LAUNCHER: u32 = WM_APP + 1;
/// wParam: 0 próxima, 1 anterior, 2 confirmar, 3 cancelar, 4 linha abaixo, 5 linha acima, 6 fechar janela
pub const WM_SWITCH: u32 = WM_APP + 2;
/// wParam: tecla virtual digitada no filtro
pub const WM_SWITCH_KEY: u32 = WM_APP + 3;

const WM_TAP: u32 = WM_APP + 9;

fn post(msg: u32, w: usize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(TARGET.load(Relaxed))), msg, WPARAM(w), LPARAM(0));
    }
}

/// Injeta a tecla neutra (e solta `up`, se houver) logo depois que o gancho devolver a vez.
/// De dentro dele, a injeção espera todos os outros ganchos do PC, e o Windows ignora ou
/// desliga quem demora: era assim que o Alt+Tab original aparecia.
fn later(up: u16) {
    unsafe {
        let _ = PostThreadMessageW(GetCurrentThreadId(), WM_TAP, WPARAM(up as usize), LPARAM(0));
    }
}

fn down(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}

/// Devolve `true` para engolir a tecla.
fn key(k: &KBDLLHOOKSTRUCT, up: bool) -> bool {
    if k.dwExtraInfo == OURS {
        return false;
    }
    let vk = VIRTUAL_KEY(k.vkCode as u16);
    let alt = matches!(vk, VK_LMENU | VK_RMENU | VK_MENU);

    if SWITCHING.load(Relaxed) {
        if alt {
            if up {
                SWITCHING.store(false, Relaxed);
                post(WM_SWITCH, 2);
            }
            return false; // o Alt solto precisa chegar ao app que viu ele descer
        }
        if matches!(vk, VK_SHIFT | VK_LSHIFT | VK_RSHIFT | VK_CONTROL | VK_LCONTROL | VK_RCONTROL) {
            return false;
        }
        if !up {
            match vk {
                VK_TAB => post(WM_SWITCH, down(VK_SHIFT) as usize),
                VK_RIGHT => post(WM_SWITCH, 0),
                VK_LEFT => post(WM_SWITCH, 1),
                VK_DOWN => post(WM_SWITCH, 4),
                VK_UP => post(WM_SWITCH, 5),
                VK_DELETE => post(WM_SWITCH, 6),
                VK_RETURN | VK_ESCAPE => {
                    SWITCHING.store(false, Relaxed);
                    post(WM_SWITCH, if vk == VK_RETURN { 2 } else { 3 });
                }
                _ => post(WM_SWITCH_KEY, vk.0 as usize),
            }
        }
        return true;
    }
    // com a interface travada, quem atende é o Windows
    if crate::caixa::stuck() {
        WIN_ALONE.store(false, Relaxed);
        return false;
    }
    if matches!(vk, VK_LWIN | VK_RWIN) {
        if !WIN_KEY.load(Relaxed) {
            return false;
        }
        if !up {
            WIN_ALONE.store(true, Relaxed);
        } else if WIN_ALONE.swap(false, Relaxed) {
            // Win sozinha: uma tecla neutra no meio impede o Iniciar de abrir.
            later(vk.0);
            post(WM_LAUNCHER, 0);
            return true;
        }
        return false;
    }
    if !up {
        WIN_ALONE.store(false, Relaxed); // Win+E, Win+L etc. seguem normais
    }
    let alt_held = k.flags.contains(LLKHF_ALTDOWN);
    if vk == VK_TAB && alt_held && !up && ALT_TAB.load(Relaxed) && !EXCLUSIVE.load(Relaxed) && !down(VK_CONTROL) {
        SWITCHING.store(true, Relaxed);
        later(0); // o app de trás não abre o menu dele
        post(WM_SWITCH, down(VK_SHIFT) as usize);
        return true;
    }
    false
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if key(k, k.flags.contains(LLKHF_UP)) {
                return LRESULT(1);
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

pub fn start(target: HWND) {
    TARGET.store(target.0 as isize, Relaxed);
    std::thread::spawn(|| unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let Ok(mut h) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else { return };
        // o Windows desliga um gancho sem avisar; renovar sai de graça e garante que ele está de pé
        SetTimer(None, 0, 3000, None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                WM_TAP if m.wParam.0 == 0 => tap(&[(NOOP, false), (NOOP, true)]),
                WM_TAP => tap(&[(NOOP, false), (NOOP, true), (m.wParam.0 as u16, true)]),
                WM_TIMER if !SWITCHING.load(Relaxed) => {
                    if let Ok(new) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) {
                        let _ = UnhookWindowsHookEx(h);
                        h = new;
                    }
                }
                _ => {}
            }
        }
        let _ = UnhookWindowsHookEx(h);
    });
}

#[cfg(test)]
mod freeze_tests {
    use super::*;

    #[test]
    fn interface_travada_devolve_o_alt_tab_ao_windows() {
        ALT_TAB.store(true, Relaxed);
        let tab = KBDLLHOOKSTRUCT { vkCode: VK_TAB.0 as u32, flags: LLKHF_ALTDOWN, ..Default::default() };
        crate::caixa::step(crate::caixa::AVISOS);
        std::thread::sleep(std::time::Duration::from_millis(1700));
        let frozen = key(&tab, false);
        crate::caixa::step(crate::caixa::PARADO);
        SWITCHING.store(false, Relaxed);
        let fine = key(&tab, false);
        SWITCHING.store(false, Relaxed);
        EXCLUSIVE.store(true, Relaxed);
        let game = key(&tab, false);
        EXCLUSIVE.store(false, Relaxed);
        SWITCHING.store(false, Relaxed);
        ALT_TAB.store(false, Relaxed);
        assert!(!game, "jogo com a tela só para ele: a tecla passa");
        assert!(!frozen, "travada: a tecla passa");
        assert!(fine || down(VK_CONTROL), "respondendo: o Rovy atende");
    }

    #[test]
    fn janela_ocupada_nao_prende() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || unsafe {
            use windows::core::w;
            // cria a janela e some, como um jogo carregando
            let p = Some(HWND_MESSAGE);
            let h = CreateWindowExW(Default::default(), w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1, p, None, None, None);
            let _ = tx.send(h.map_or(0, |h| h.0 as isize));
            std::thread::sleep(std::time::Duration::from_secs(2));
        });
        let h = rx.recv().unwrap();
        let t = std::time::Instant::now();
        assert!(h != 0 && !crate::wins::answers(h));
        assert!(t.elapsed().as_millis() < 1000);
    }
}
