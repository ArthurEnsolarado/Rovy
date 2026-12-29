//! Esconder a barra do Windows com segurança, e reservar o espaço da nossa.
//!
//! Enquanto a barra está escondida existe um arquivo-trava com o estado original dela.
//! Um processo guardião espera o nosso morrer (até travado ou morto à força) e devolve tudo.

use crate::model::home;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// O Explorer engasgado prende quem fala com ele. Os pedidos vão por uma fila própria, na ordem, e
/// a interface nunca espera.
fn later(f: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static LINE: std::sync::Mutex<Option<std::sync::mpsc::Sender<Job>>> = std::sync::Mutex::new(None);
    let Ok(mut l) = LINE.lock() else { return };
    let tx = l.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::spawn(move || rx.into_iter().for_each(|f| _ = crate::guarda::hold(f)));
        tx
    });
    let _ = tx.send(Box::new(f));
}

/// Espera a fila esvaziar, mas não para sempre: o guardião termina o serviço se o Explorer sumiu.
pub fn finish() {
    let (tx, rx) = std::sync::mpsc::channel();
    later(move || _ = tx.send(()));
    let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
}

pub fn hide() {
    later(hide_now);
}

pub fn unhide() {
    later(restore);
}

pub fn keep_hidden() {
    static WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    use std::sync::atomic::Ordering::Relaxed;
    if !WAITING.swap(true, Relaxed) {
        later(|| {
            WAITING.store(false, Relaxed);
            keep_hidden_now();
        });
    }
}

fn lock() -> std::path::PathBuf {
    home().join("barra-escondida")
}

/// A barra do Explorer, e não a janela de mesmo nome que recebe os ícones da bandeja.
pub fn real() -> Option<HWND> {
    let mut after = None;
    while let Ok(h) = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), None) } {
        let mut t = [0u16; 64];
        let n = unsafe { GetWindowTextW(h, &mut t) } as usize;
        if String::from_utf16_lossy(&t[..n]) != crate::tray::TITLE {
            return Some(h);
        }
        after = Some(h);
    }
    None
}

fn trays() -> Vec<HWND> {
    unsafe {
        let mut v: Vec<HWND> = real().into_iter().collect();
        let mut after = None;
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), None) {
            v.push(h);
            after = Some(h);
        }
        v
    }
}

fn data(hwnd: HWND) -> APPBARDATA {
    APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
}

/// Fala com o Explorer sem passar pela nossa bandeja: um pedido que sai e volta pelo mesmo
/// processo recebe "ok", mas o espaço não é reservado.
fn appbar(msg: u32, d: &mut APPBARDATA) -> usize {
    crate::tray::aside(|| unsafe { SHAppBarMessage(msg, d) })
}

fn hide_now() {
    let Some(tray) = real() else { return };
    let mut d = data(tray);
    if !lock().exists() {
        let state = appbar(ABM_GETSTATE, &mut d);
        let _ = std::fs::create_dir_all(home());
        // Sem trava gravada não há como desfazer depois: melhor não esconder.
        if std::fs::write(lock(), state.to_string()).is_err() {
            return;
        }
    }
    d.lParam = LPARAM(ABS_AUTOHIDE as isize); // devolve o espaço dela às janelas
    appbar(ABM_SETSTATE, &mut d);
    show(false);
}

/// Mostra ou esconde sem mexer no estado salvo.
fn show(on: bool) {
    for h in trays() {
        unsafe {
            let _ = ShowWindow(h, if on { SW_SHOWNA } else { SW_HIDE });
        }
    }
}

fn keep_hidden_now() {
    if !lock().exists() {
        return hide_now(); // alguém apagou a trava: refaz, senão não haveria como devolver a barra
    }
    if trays().iter().any(|h| unsafe { IsWindowVisible(*h) }.as_bool()) {
        show(false);
    }
}

/// Devolve a barra do Windows como estava. Não faz nada se ela não foi escondida por nós.
pub fn restore() {
    let Ok(s) = std::fs::read_to_string(lock()) else { return };
    show(true);
    if let Some(tray) = real() {
        let mut d = data(tray);
        d.lParam = LPARAM(s.trim().parse::<isize>().unwrap_or(0) & 3);
        appbar(ABM_SETSTATE, &mut d);
    }
    let _ = std::fs::remove_file(lock());
}

pub fn spawn_guard() {
    use std::os::windows::process::CommandExt;
    if let Ok(exe) = std::env::current_exe() {
        let child = std::process::Command::new(exe)
            .args(["--guard", &std::process::id().to_string()])
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn();
        if let Ok(mut g) = GUARD.lock() {
            *g = child.ok();
        }
    }
}

static GUARD: std::sync::Mutex<Option<std::process::Child>> = std::sync::Mutex::new(None);

/// Se mataram o guardião, põe outro no lugar.
pub fn watch_guard() {
    let dead = GUARD.lock().is_ok_and(|mut g| g.as_mut().is_none_or(|c| !matches!(c.try_wait(), Ok(None))));
    if dead {
        spawn_guard();
    }
}

pub fn guard(pid: u32) {
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(p, INFINITE);
            let _ = CloseHandle(p);
        }
    }
    restore();
}

/// Registra a faixa do topo para as janelas maximizadas não ficarem embaixo.
pub fn reserve(hwnd: HWND, callback: u32, monitor: RECT, height: i32) {
    let h = hwnd.0 as isize;
    later(move || {
        let mut d = data(crate::wins::hwnd(h));
        d.uCallbackMessage = callback;
        appbar(ABM_NEW, &mut d);
        d.uEdge = ABE_TOP;
        d.rc = RECT { bottom: monitor.top + height, ..monitor };
        appbar(ABM_QUERYPOS, &mut d);
        d.rc.bottom = d.rc.top + height;
        appbar(ABM_SETPOS, &mut d);
    });
}

pub fn release(hwnd: HWND) {
    let h = hwnd.0 as isize;
    later(move || _ = appbar(ABM_REMOVE, &mut data(crate::wins::hwnd(h))));
}
