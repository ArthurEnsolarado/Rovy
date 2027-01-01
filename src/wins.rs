//! Janelas abertas: listar, focar, fechar, descobrir de que app são.

use crate::idioma::tr;
use crate::model::{Pin, Win};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, HDESK, SetThreadDesktop};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

pub fn hwnd(h: isize) -> HWND {
    HWND(h as *mut _)
}

fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) } as usize;
    crate::parse::clean(&String::from_utf16_lossy(&b[..n]), 300)
}

/// (AUMID do pacote, caminho do .exe)
pub fn process(pid: u32) -> (String, String) {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return Default::default() };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n)
            .map(|_| String::from_utf16_lossy(&b[..n as usize]))
            .unwrap_or_default();
        let mut n = b.len() as u32;
        let id = if GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS {
            String::from_utf16_lossy(&b[..(n as usize).saturating_sub(1)])
        } else {
            String::new()
        };
        let _ = CloseHandle(p);
        (id, exe)
    }
}

pub fn stem(path: &str) -> String {
    let f = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let f = f.strip_suffix(".exe").or_else(|| f.strip_suffix(".EXE")).unwrap_or(f);
    let mut c = f.chars();
    c.next().map(|x| x.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// O caminho do .exe de um processo; vazio se ele não deixa ler.
pub fn exe_of_pid(pid: u32) -> String {
    process(pid).1
}

pub fn exe_of(h: HWND) -> String {
    identity(h).1
}

pub fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid
}

/// Dois programas da mesma instalação? O menu do Steam, por exemplo, vem de um ajudante dele.
pub fn same_home(a: &str, b: &str) -> bool {
    let (Some(a), Some(b)) = (folder(a), folder(b)) else { return false };
    let in_ = |x: &str, y: &str| x == y || x.strip_prefix(y).is_some_and(|r| r.starts_with('\\'));
    in_(&a, &b) || in_(&b, &a)
}

/// Os apps do menu Iniciar que têm pasta própria: (pasta em minúsculas, app).
static HOMES: Mutex<Vec<(String, Pin)>> = Mutex::new(Vec::new());

pub fn learn<'a>(apps: impl Iterator<Item = &'a Pin>) {
    let v = apps.filter(|p| !p.id.contains("_crx_")).filter_map(|p| Some((folder(&p.exe)?, p.clone()))).collect();
    if let Ok(mut h) = HOMES.lock() {
        *h = v;
    }
}

/// A pasta de um .exe, se ela for só daquele programa.
fn folder(exe: &str) -> Option<String> {
    let low = exe.to_lowercase();
    let (dir, _) = low.rsplit_once('\\')?;
    let parts: Vec<&str> = dir.split('\\').collect();
    let shared = [
        "common files",
        "programs",
        "local",
        "locallow",
        "roaming",
        "desktop",
        "downloads",
        "documents",
        "windowsapps",
    ];
    let own = parts.len() >= 3
        && parts[0].ends_with(':')
        && parts[1] != "windows"
        && !(parts[1] == "users" && parts.len() < 4)
        && !shared.contains(parts.last()?);
    own.then(|| dir.to_string())
}

/// De que app é este .exe? Um auxiliar ("steamwebhelper") mora na pasta do app principal.
pub fn owner(exe: &str) -> Option<Pin> {
    owner_in(&HOMES.lock().ok()?, exe)
}

fn owner_in(homes: &[(String, Pin)], exe: &str) -> Option<Pin> {
    if exe.is_empty() {
        return None;
    }
    if let Some((_, p)) = homes.iter().find(|(_, p)| p.exe.eq_ignore_ascii_case(exe)) {
        return Some(p.clone());
    }
    let low = exe.to_lowercase();
    // os jogos ficam dentro da pasta da loja, mas são outro programa
    if low.contains("\\steamapps\\") {
        return None;
    }
    let mine = |d: &str| low.strip_prefix(d).is_some_and(|r| r.starts_with('\\'));
    let best = homes.iter().filter(|(d, _)| mine(d)).map(|(d, _)| d.len()).max()?;
    let mut near = homes.iter().filter(|(d, _)| d.len() == best && mine(d)).map(|(_, p)| p);
    let first = near.next()?;
    // vários programas na mesma pasta (Office): não dá para saber de qual é
    near.all(|p| p.exe.eq_ignore_ascii_case(&first.exe)).then(|| first.clone())
}

/// O nome que o próprio programa dá a si mesmo, nas propriedades do arquivo.
fn description(exe: &str) -> Option<String> {
    // um caminho de rede mandaria a credencial do Windows para lá
    if exe.is_empty() || exe.starts_with("\\\\") {
        return None;
    }
    unsafe {
        let path = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&path, None);
        if n == 0 || n > 1 << 20 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&path, None, n, b.as_mut_ptr().cast()).ok()?;
        let ask = |what: &str| -> Option<Vec<u16>> {
            let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
            let ok = VerQueryValueW(b.as_ptr().cast(), &HSTRING::from(what), &mut p, &mut len).as_bool();
            // o ponteiro é para dentro de `b`; confere, porque o arquivo pode estar estragado
            let at = (p as usize).checked_sub(b.as_ptr() as usize)?;
            let bytes = b.get(at..at.checked_add(len as usize)?)?;
            (ok && !p.is_null()).then(|| {
                let wide = b.get(at..(at + len as usize * 2).min(b.len())).unwrap_or(bytes);
                wide.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
            })
        };
        let lang =
            ask("\\VarFileInfo\\Translation").filter(|t| t.len() >= 2).map(|t| (t[0], t[1])).unwrap_or((0x409, 0x4B0));
        let s = ask(&format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.0, lang.1))?;
        let s: Vec<u16> = s.into_iter().take_while(|c| *c != 0).collect();
        let s = crate::parse::clean(&String::from_utf16_lossy(&s), 60).trim().to_string();
        (s.chars().count() > 1).then_some(s)
    }
}

/// Chave do ícone de um .exe: a do app dono dele, se houver.
pub fn icon_key(exe: &str) -> String {
    owner(exe).map(|p| key(&p.id, &p.exe)).unwrap_or_else(|| if exe.is_empty() { String::new() } else { key("", exe) })
}

/// Nomes já lidos dos arquivos. Vazio por dentro: alguém está lendo.
static KNOWN: LazyLock<Mutex<HashMap<String, Option<String>>>> = LazyLock::new(Default::default);

/// O nome que se sabe sem abrir o arquivo.
fn handy(exe: &str) -> Option<String> {
    if let Some(p) = owner(exe) {
        return Some(p.name);
    }
    match stem(exe).to_lowercase().as_str() {
        "svchost" => Some(tr("Serviços do Windows").into()),
        "system" => Some(tr("Sistema").into()),
        "registry" => Some(tr("Registro").into()),
        r if r.starts_with("rovy") => Some("Rovy".into()),
        _ => KNOWN.lock().ok()?.get(exe)?.clone(),
    }
}

/// Um nome que gente entende, no lugar do nome do arquivo. Pode esperar o disco: um HD dormindo
/// leva segundos para acordar, e ninguém fica preso na trava enquanto isso.
pub fn friendly(exe: &str) -> String {
    handy(exe).unwrap_or_else(|| {
        let n = description(exe).unwrap_or_else(|| stem(exe));
        if let Ok(mut known) = KNOWN.lock() {
            if known.len() > 2000 {
                known.clear();
            }
            known.insert(exe.into(), Some(n.clone()));
        }
        n
    })
}

/// O mesmo, para a interface: responde na hora com o nome do arquivo e, no tique seguinte, o bom.
fn friendly_soon(exe: &str) -> String {
    static LINE: OnceLock<Mutex<Sender<String>>> = OnceLock::new();
    if let Some(n) = handy(exe) {
        return n;
    }
    let ask = KNOWN.lock().is_ok_and(|mut k| !k.contains_key(exe) && k.insert(exe.into(), None).is_none());
    if ask {
        let line = LINE.get_or_init(|| {
            let (tx, rx) = channel::<String>();
            std::thread::spawn(move || rx.into_iter().for_each(|e| _ = friendly(&e)));
            Mutex::new(tx)
        });
        if let Ok(tx) = line.lock() {
            let _ = tx.send(exe.into());
        }
    }
    stem(exe)
}

/// (aumid, exe) de uma janela, com cache: a resposta não muda enquanto ela existe.
pub fn identity(h: HWND) -> (String, String) {
    thread_local!(static CACHE: RefCell<HashMap<(isize, u32), (String, String)>> = RefCell::default());
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let k = (h.0 as isize, pid);
    if let Some(v) = CACHE.with_borrow(|c| c.get(&k).cloned()) {
        return v;
    }
    let explicit = unsafe {
        SHGetPropertyStoreForWindow::<IPropertyStore>(h)
            .and_then(|s| s.GetValue(&PKEY_AppUserModel_ID))
            .map(|v| v.to_string())
            .unwrap_or_default()
    };
    let (pkg, exe) = process(pid);
    let v = (if explicit.is_empty() { pkg } else { explicit }, exe);
    CACHE.with_borrow_mut(|c| {
        if c.len() > 500 {
            c.clear();
        }
        c.insert(k, v.clone())
    });
    v
}

pub fn wanted(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
        let forced = ex.contains(WS_EX_APPWINDOW);
        if ex.contains(WS_EX_TOOLWINDOW) || (ex.contains(WS_EX_NOACTIVATE) && !forced) {
            return false;
        }
        if !forced && GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid()) {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        cloaked == 0 && pid != GetCurrentProcessId() && GetWindowTextLengthW(h) > 0
    }
}

/// Da mais recente para a mais antiga.
pub fn list() -> Vec<Win> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
    }
    all.into_iter()
        .filter(|h| wanted(*h))
        .map(|h| {
            let (aumid, exe) = identity(h);
            let title = title(h);
            // Apps da Loja vivem dentro do ApplicationFrameHost: o nome bom é o do título.
            let hosted = exe.ends_with("ApplicationFrameHost.exe");
            // Alguns programas protegidos não deixam nem ler o caminho do .exe.
            let secret = exe.is_empty();
            // um jogo em Java e um programa em Python não são "Java" nem "Python": cada um é um app
            let loan = aumid.is_empty() && lends(&exe);
            Win {
                hwnd: h.0 as isize,
                app: if hosted || secret || loan { title.clone() } else { friendly_soon(&exe) },
                key: match () {
                    _ if loan => key(&format!("#{}", pid_of(h)), &exe),
                    _ if secret && aumid.is_empty() => key(&title, ""),
                    _ => key(&aumid, &exe),
                },
                title,
                aumid,
                exe,
                min: unsafe { IsIconic(h) }.as_bool(),
            }
        })
        .collect()
}

/// O programa do Explorador de Arquivos.
pub fn explorer() -> String {
    format!("{}\\explorer.exe", std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()))
}

/// Um programa que só roda os outros: o nome e o ícone dele não dizem o que está aberto.
fn lends(exe: &str) -> bool {
    let name = stem(exe).to_lowercase();
    ["java", "javaw", "python", "pythonw", "electron", "node", "crosvm", "wscript", "mshta", "dosbox", "love", "nw"]
        .contains(&name.as_str())
        || name.starts_with("autohotkey")
}

/// O ícone que a própria janela de um app mostra, para quem não tem outro.
pub fn drawn(k: &str) -> Option<std::sync::Arc<crate::gfx::Img>> {
    let h = hwnd(list().into_iter().find(|w| w.key == k)?.hwnd);
    let ask = |which: u32| unsafe {
        let mut got = 0usize;
        let how = SMTO_ABORTIFHUNG | SMTO_BLOCK;
        SendMessageTimeoutW(h, WM_GETICON, WPARAM(which as usize), LPARAM(0), how, 200, Some(&mut got));
        got as isize
    };
    let class = |i| unsafe { GetClassLongPtrW(h, i) } as isize;
    let all = [ask(ICON_BIG), class(GCLP_HICON), ask(ICON_SMALL2), class(GCLP_HICONSM)];
    crate::tray::pixels(all.into_iter().find(|i| *i != 0)?)
}

/// Chave de ícone: "aumid|exe" em minúsculas.
pub fn key(aumid: &str, exe: &str) -> String {
    format!("{aumid}|{exe}").to_lowercase()
}

/// Marca o input que nós mesmos geramos, para o gancho de teclado ignorar.
pub const OURS: usize = 0x0C7A;

pub fn tap(keys: &[(u16, bool)]) {
    let v: Vec<INPUT> = keys
        .iter()
        .map(|(k, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(*k),
                    dwFlags: if *up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                    dwExtraInfo: OURS,
                    ..Default::default()
                },
            },
        })
        .collect();
    unsafe { SendInput(&v, size_of::<INPUT>() as i32) };
}

/// Tecla sem função: satisfaz o Windows sem que nenhum app reaja.
pub const NOOP: u16 = 0xE8;

/// Traz a janela para a frente. Numa thread própria: um programa lento para acordar não segura
/// a interface, e de vários pedidos seguidos só o último interessa.
pub fn focus(h: isize) {
    static LINE: OnceLock<Mutex<Sender<isize>>> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        let (tx, rx) = channel::<isize>();
        std::thread::spawn(move || {
            while let Ok(h) = rx.recv() {
                raise(rx.try_iter().last().unwrap_or(h));
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = line.lock() {
        let _ = tx.send(h);
    }
}

/// Está atendendo? Quem está ocupado (um jogo carregando) prenderia quem mexe no foco dele, e o
/// Windows só o declara travado depois de cinco segundos.
pub fn answers(h: isize) -> bool {
    let flags = SMTO_ABORTIFHUNG | SMTO_BLOCK;
    unsafe { SendMessageTimeoutW(hwnd(h), WM_NULL, WPARAM(0), LPARAM(0), flags, 60, None) }.0 != 0
}

fn raise(h: isize) {
    unsafe {
        let w = hwnd(h);
        if IsIconic(w).as_bool() && !ShowWindowAsync(w, SW_RESTORE).as_bool() {
            // Programa de administrador (o Gerenciador de Tarefas): esse pedido é recusado, este não.
            SwitchToThisWindow(w, true);
        }
        // O Windows só deixa trocar o foco quem recebeu o último input.
        tap(&[(NOOP, false), (NOOP, true)]);
        let _ = SetForegroundWindow(w);
    }
}

/// Devolve se o Windows aceitou: janela de administrador recusa.
pub fn minimize(h: isize) -> bool {
    unsafe { ShowWindowAsync(hwnd(h), SW_MINIMIZE) }.as_bool()
}

/// Quanto a janela precisa descer para o título dela sair de baixo da barra, que acaba em `top`.
fn sunk(rc: RECT, mon: RECT, top: i32) -> i32 {
    let (x, y) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
    let here = x >= mon.left && x < mon.right && y >= mon.top && y < mon.bottom;
    let full = rc.left <= mon.left && rc.right >= mon.right && rc.top <= mon.top && rc.bottom >= mon.bottom;
    if here && !full && rc.top < top { top - rc.top } else { 0 }
}

/// Desce a janela cujo título ficou embaixo da barra: sem ele, não há por onde pegá-la. Não mexe
/// em janela maximizada, em tela cheia, sem borda (jogo, aviso) nem na que está sendo arrastada.
pub fn unsink(h: isize, mon: RECT, top: i32) -> bool {
    unsafe {
        let (w, mut rc) = (hwnd(h), RECT::default());
        let style = WINDOW_STYLE(GetWindowLongPtrW(w, GWL_STYLE) as u32);
        let framed = style.contains(WS_THICKFRAME) || style.contains(WS_CAPTION);
        if !framed || IsIconic(w).as_bool() || IsZoomed(w).as_bool() || GetWindowRect(w, &mut rc).is_err() {
            return false;
        }
        let by = sunk(rc, mon, top);
        if by == 0 || GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 {
            return false;
        }
        let flags = SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS;
        SetWindowPos(w, None, rc.left, rc.top + by, 0, 0, flags).is_ok()
    }
}

/// Uma janela que o botão de minimizar guardou, e como ela estava.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Guardada {
    h: isize,
    rc: RECT,
    max: bool,
}

/// Quantas voltas estão em andamento: o foco que passa pelas janelas nessa hora não é uso.
static VOLTANDO: AtomicU32 = AtomicU32::new(0);

pub fn arrumando() -> bool {
    VOLTANDO.load(Relaxed) > 0
}

/// O botão de minimizar de um monitor: o que ele guardou e em que pé está. Clicar no meio da ida ou
/// da volta inverte o caminho com o que já se sabia; a janela em movimento não é medida de novo.
#[derive(Default)]
pub struct Monte {
    /// Da frente para trás.
    list: Vec<Guardada>,
    fora: bool,
    at: Option<std::time::Instant>,
    /// A volta em andamento; `true` manda parar.
    volta: Option<Arc<Mutex<bool>>>,
}

impl Monte {
    /// `here`: as janelas à vista neste monitor, da frente para trás. Devolve as que saíram agora.
    pub fn clique(&mut self, here: &[isize], tops: Vec<(RECT, i32)>) -> Vec<isize> {
        let known = |l: &[Guardada], h: isize| l.iter().any(|g| g.h == h);
        let just = self.at.replace(std::time::Instant::now()).is_some_and(|t| t.elapsed().as_millis() < 700);
        // logo depois do clique algumas ainda estão saindo: isso não é janela nova
        if self.fora && (here.is_empty() || just && here.iter().all(|h| known(&self.list, *h))) {
            self.fora = false;
            let stop = Arc::new(Mutex::new(false));
            self.volta = Some(stop.clone());
            let list = self.list.clone();
            VOLTANDO.fetch_add(1, Relaxed);
            std::thread::spawn(move || {
                crate::guarda::hold(|| put_back(&list, &tops, &stop));
                std::thread::sleep(std::time::Duration::from_millis(150)); // os últimos avisos de foco
                VOLTANDO.fetch_sub(1, Relaxed);
            });
            return vec![];
        }
        // a volta que não terminou para aqui, e o que ela sabia continua valendo
        let half = self.volta.take().is_some_and(|v| {
            let ran = Arc::strong_count(&v) > 1;
            v.lock().map(|mut s| *s = true).is_ok() && ran
        });
        let old = if half || self.fora { std::mem::take(&mut self.list) } else { vec![] };
        let mut out: Vec<Guardada> =
            here.iter().filter(|h| !half || !known(&old, **h)).filter_map(|h| kept(*h)).collect();
        // no meio da volta a ordem na tela ainda é provisória: vale a guardada
        let rest: Vec<Guardada> = old.into_iter().filter(|g| !known(&out, g.h)).collect();
        let mut gone = vec![];
        let going = out.iter().chain(rest.iter().filter(|_| half)).map(|g| g.h).collect::<Vec<_>>();
        for h in going {
            // de administrador recusa: não conta, senão o segundo clique nunca traria nada de volta
            if unsafe { ShowWindowAsync(hwnd(h), SW_SHOWMINNOACTIVE) }.as_bool() {
                gone.push(h);
            }
        }
        out.retain(|g| gone.contains(&g.h));
        out.extend(rest);
        self.fora = !out.is_empty();
        self.list = out;
        gone
    }
}

fn kept(h: isize) -> Option<Guardada> {
    let (w, mut rc) = (hwnd(h), RECT::default());
    unsafe {
        GetWindowRect(w, &mut rc).ok()?;
        (!IsIconic(w).as_bool()).then(|| Guardada { h, rc, max: IsZoomed(w).as_bool() })
    }
}

/// O foco não fica numa janela que acabou de sumir: vai para a área de trabalho.
pub fn rest() {
    std::thread::spawn(|| unsafe {
        if let Ok(d) = FindWindowW(w!("Progman"), None) {
            tap(&[(NOOP, false), (NOOP, true)]);
            let _ = SetForegroundWindow(d);
        }
    });
}

/// Traz de volta: mesma ordem, mesmo lugar, mesmo tamanho. `tops` diz onde acaba a barra de cada
/// monitor.
fn put_back(list: &[Guardada], tops: &[(RECT, i32)], stop: &Mutex<bool>) {
    let nap = || std::thread::sleep(std::time::Duration::from_millis(5));
    let small = |g: &Guardada| unsafe { IsIconic(hwnd(g.h)) }.as_bool();
    // cada passo confere e age com a trava na mão: um clique novo não é atropelado por um passo velho
    let step = |f: &mut dyn FnMut()| match stop.lock() {
        Ok(s) if !*s => {
            f();
            true
        }
        _ => false,
    };
    let list: Vec<Guardada> = list.iter().copied().filter(|g| unsafe { IsWindow(Some(hwnd(g.h))) }.as_bool()).collect();
    // as que ainda estão saindo terminam de sair
    (0..60).take_while(|_| !list.iter().all(small)).for_each(|_| nap());
    let back: Vec<Guardada> = list.into_iter().filter(small).collect();
    // de trás para a frente, uma esperando a outra: juntas, cada uma entraria na frente quando
    // ficasse pronta. Quem demora não segura as demais
    for g in back.iter().rev() {
        let how = if g.max { SW_SHOWMAXIMIZED } else { SW_SHOWNOACTIVATE };
        if !step(&mut || _ = unsafe { ShowWindowAsync(hwnd(g.h), how) }) {
            return;
        }
        (0..12).take_while(|_| small(g)).for_each(|_| nap());
    }
    (0..100).take_while(|_| back.iter().any(small)).for_each(|_| nap());
    let good: Vec<&Guardada> = back.iter().filter(|g| !small(g) && answers(g.h)).collect();
    for g in good.iter().filter(|g| !g.max) {
        let mut to = g.rc;
        let by: i32 = tops.iter().map(|t| sunk(to, t.0, t.1)).sum();
        (to.top, to.bottom) = (to.top + by, to.bottom + by);
        let go = step(&mut || unsafe {
            let mut now = RECT::default();
            if GetWindowRect(hwnd(g.h), &mut now).is_ok() && now != to {
                let (w, h) = (to.right - to.left, to.bottom - to.top);
                let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER;
                let _ = SetWindowPos(hwnd(g.h), None, to.left, to.top, w, h, flags);
            }
        });
        if !go {
            return;
        }
    }
    if let Some(g) = back.first()
        && !step(&mut || raise(g.h))
    {
        return;
    }
    // a ordem, conferida: cada uma logo atrás da anterior. As "sempre no topo" já têm lugar próprio
    let plain = |g: &&&Guardada| {
        let ex = unsafe { GetWindowLongPtrW(hwnd(g.h), GWL_EXSTYLE) } as u32;
        ex & WS_EX_TOPMOST.0 == 0
    };
    let row: Vec<_> = good.iter().filter(plain).collect();
    for p in row.windows(2) {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
        if !step(&mut || _ = unsafe { SetWindowPos(hwnd(p[1].h), Some(hwnd(p[0].h)), 0, 0, 0, 0, flags) }) {
            return;
        }
    }
}

/// Para o autoteste: guarda quatro janelas de mentira e confere ordem, lugar e tamanho na volta.
pub fn returns() -> std::result::Result<(), String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let desk = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.map(|d| d.0 as isize).unwrap_or(0);
    // cada uma na sua linha de execução, como programas diferentes
    for i in 0..4i32 {
        let tx = tx.clone();
        std::thread::spawn(move || unsafe {
            let _ = SetThreadDesktop(HDESK(desk as *mut _));
            let st = WS_OVERLAPPEDWINDOW | WS_VISIBLE | if i == 2 { WS_MAXIMIZE } else { WINDOW_STYLE(0) };
            let (x, y) = (100 + i * 60, if i == 1 { 5 } else { 100 + i * 40 });
            let h = CreateWindowExW(WS_EX_NOACTIVATE, w!("Static"), None, st, x, y, 400, 300, None, None, None, None);
            let _ = tx.send((i, h.map_or(0, |h| h.0 as isize)));
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
    }
    let mut all: Vec<(i32, isize)> = rx.iter().take(4).collect();
    all.sort();
    let hs: Vec<isize> = all.iter().map(|a| a.1).collect();
    let order = || {
        let mut v = vec![];
        let mut h = unsafe { GetTopWindow(None) };
        while let Ok(w) = h {
            if hs.contains(&(w.0 as isize)) {
                v.push(w.0 as isize);
            }
            h = unsafe { GetWindow(w, GW_HWNDNEXT) };
        }
        v
    };
    let place = |h: isize| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd(h), &mut r);
        (r, IsZoomed(hwnd(h)).as_bool())
    };
    let nap = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    let min = |h: isize| unsafe { IsIconic(hwnd(h)) }.as_bool();
    let mut pile = Monte::default();
    let tops = vec![(RECT { left: 0, top: 0, right: 4000, bottom: 3000 }, 44)];
    let mut click = || {
        let here: Vec<isize> = order().into_iter().filter(|h| !min(*h)).collect();
        pile.clique(&here, tops.clone())
    };
    let calm = || (0..100).take_while(|_| arrumando()).for_each(|_| nap(20));
    nap(120);
    let mut out = Ok(());
    // com calma; depois cada vez mais rápido, invertendo no meio da ida e da volta
    for (round, (clicks, gap)) in
        [(2, 900), (2, 900), (2, 60), (6, 90), (8, 25), (12, 8), (4, 0)].into_iter().enumerate()
    {
        let (was, at): (Vec<isize>, Vec<_>) = (order(), hs.iter().map(|h| place(*h)).collect());
        for i in 0..clicks {
            click();
            nap(gap);
            if gap == 900 && i == 0 && !hs.iter().all(|h| min(*h)) {
                out = Err(format!("volta {round}: nem todas minimizaram"));
            }
        }
        nap(60);
        calm();
        if order() != was {
            out = Err(format!("volta {round}: ordem trocada"));
        }
        for (i, h) in hs.iter().enumerate() {
            let (mut to, now) = (at[i], place(*h));
            if i == 1 && round == 0 {
                (to.0.top, to.0.bottom) = (44, to.0.bottom + 39); // estava embaixo da barra
            }
            if now != to {
                out = Err(format!("volta {round}, janela {i}: era {to:?}, virou {now:?}"));
            }
        }
        if out.is_err() {
            break;
        }
    }
    // a pessoa reabre uma no meio: o próximo clique guarda essa também, e depois voltam todas
    if out.is_ok() {
        let at: Vec<_> = hs.iter().map(|h| place(*h)).collect();
        click();
        nap(900);
        let _ = unsafe { ShowWindowAsync(hwnd(hs[0]), SW_RESTORE) };
        nap(200);
        click();
        nap(900);
        let all = hs.iter().all(|h| min(*h));
        click();
        nap(60);
        calm();
        if !all || hs.iter().map(|h| place(*h)).ne(at) {
            out = Err("reaberta no meio: alguma se perdeu".into());
        }
    }
    for h in &hs {
        let _ = unsafe { PostMessageW(Some(hwnd(*h)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    out
}

/// Um jogo tomou a placa de vídeo para si: nada pode ser mostrado por cima.
pub fn exclusive() -> bool {
    use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

pub fn within(h: isize, mon: RECT) -> bool {
    let mut r = RECT::default();
    let ok = unsafe { GetWindowRect(hwnd(h), &mut r) }.is_ok();
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    ok && (mon.left..mon.right).contains(&x) && (mon.top..mon.bottom).contains(&y)
}

pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn covers(rc: RECT, mon: RECT) -> bool {
    rc.left <= mon.left && rc.top <= mon.top && rc.right >= mon.right && rc.bottom >= mon.bottom
}

/// A janela de cima neste monitor cobre ele inteiro, mesmo sem ter o foco?
pub fn covered(list: &[Win], mon: RECT) -> bool {
    for w in list.iter().filter(|w| !w.min) {
        let mut rc = RECT::default();
        if unsafe { GetWindowRect(hwnd(w.hwnd), &mut rc) }.is_err() {
            continue;
        }
        let (x, y) = ((rc.left + rc.right) / 2, (rc.top + rc.bottom) / 2);
        if (mon.left..mon.right).contains(&x) && (mon.top..mon.bottom).contains(&y) {
            return covers(rc, mon);
        }
    }
    false
}

/// A janela em primeiro plano cobre o monitor inteiro? (jogo, vídeo)
pub fn fullscreen(monitor: RECT) -> bool {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() || h == GetDesktopWindow() || h == GetShellWindow() {
            return false;
        }
        let mut c = [0u16; 64];
        let n = GetClassNameW(h, &mut c) as usize;
        let class = String::from_utf16_lossy(&c[..n]);
        if matches!(
            class.as_str(),
            "WorkerW" | "Progman" | "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow"
        ) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut rc = RECT::default();
        let overlay = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32).contains(WS_EX_TOOLWINDOW);
        pid != GetCurrentProcessId()
            && !overlay
            && GetWindowRect(h, &mut rc).is_ok()
            && covers(rc, monitor)
            && !spans(rc, monitor)
            && !captures(&stem(&exe_of(h)))
    }
}

/// Bem maior que o monitor: é uma película sobre todos eles, não um jogo.
fn spans(rc: RECT, mon: RECT) -> bool {
    let extra = |a: i32, b: i32| a - b > 64;
    extra(rc.right - rc.left, mon.right - mon.left) || extra(rc.bottom - rc.top, mon.bottom - mon.top)
}

/// Programas de tirar print cobrem a tela por um instante; a barra não precisa sair para isso.
fn captures(name: &str) -> bool {
    let name = name.to_lowercase();
    ["lightshot", "sharex", "greenshot", "snippingtool", "screenclippinghost", "screensketch", "flameshot", "picpick"]
        .iter()
        .any(|x| name.starts_with(x))
}

/// A película de um programa de print, se há uma aberta. Com uma por monitor, a que está mais ao
/// fundo: quem ficar atrás dela fica atrás de todas.
pub fn film(monitors: &[RECT]) -> Option<HWND> {
    struct Seek<'a>(&'a [RECT], Option<HWND>);
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let s = &mut *(l.0 as *mut Seek);
            let mut rc = RECT::default();
            if IsWindowVisible(h).as_bool()
                && !IsIconic(h).as_bool()
                && GetWindowRect(h, &mut rc).is_ok()
                && s.0.iter().any(|m| covers(rc, *m))
                && captures(&stem(&exe_of(h)))
            {
                s.1 = Some(h);
            }
        }
        true.into()
    }
    let mut s = Seek(monitors, None);
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut s as isize));
    }
    s.1
}

/// Mostra a área de trabalho; de novo, traz tudo de volta.
pub fn desktop() {
    tap(&[(VK_LWIN.0, false), (VK_D.0, false), (VK_D.0, true), (VK_LWIN.0, true)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn homes(v: &[(&str, &str)]) -> Vec<(String, Pin)> {
        let pin = |(n, e): &(&str, &str)| Pin { name: n.to_string(), id: String::new(), exe: e.to_string() };
        v.iter().map(pin).filter_map(|p| Some((folder(&p.exe)?, p))).collect()
    }

    #[test]
    #[ignore = "mede as janelas abertas de verdade"]
    fn custo_da_lista() {
        for i in 0..4 {
            let t = std::time::Instant::now();
            let n = list().len();
            println!("volta {i}: {n} janelas em {:.2} ms", t.elapsed().as_secs_f32() * 1000.0);
        }
    }

    #[test]
    fn desce_so_quem_esta_embaixo_da_barra() {
        let rc = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let (a, b) = (rc(0, 0, 1920, 1080), rc(-1920, 0, 0, 1080));
        assert_eq!(sunk(rc(400, 0, 1600, 765), a, 33), 33);
        assert_eq!(sunk(rc(400, -20, 1600, 765), a, 33), 53);
        assert_eq!(sunk(rc(400, 33, 1600, 765), a, 33), 0);
        assert_eq!(sunk(rc(400, 0, 1600, 765), b, 41), 0, "a do outro monitor não conta");
        assert_eq!(sunk(a, a, 33), 0, "tela cheia fica como está");
    }

    #[test]
    fn ajudante_do_mesmo_programa() {
        let steam = r"C:\Program Files (x86)\Steam\steam.exe";
        assert!(same_home(steam, r"C:\Program Files (x86)\Steam\bin\cef\cef.win7x64\steamwebhelper.exe"));
        assert!(!same_home(steam, r"C:\Program Files (x86)\SteamOutro\x.exe"));
        assert!(!same_home(r"C:\Windows\explorer.exe", r"C:\Windows\System32\notepad.exe"));
        assert!(!same_home("", ""));
    }

    #[test]
    fn auxiliar_vira_o_app_dele() {
        let h = homes(&[
            ("Steam", r"C:\Program Files (x86)\Steam\Steam.exe"),
            ("Word", r"C:\Program Files\Office\WINWORD.EXE"),
            ("Excel", r"C:\Program Files\Office\EXCEL.EXE"),
            ("Solto", r"C:\Users\eu\Downloads\solto.exe"),
            ("Bloco", r"C:\Windows\System32\notepad.exe"),
        ]);
        let who = |e: &str| owner_in(&h, e).map(|p| p.name).unwrap_or_default();
        assert_eq!(who(r"C:\Program Files (x86)\Steam\bin\cef\steamwebhelper.exe"), "Steam");
        assert_eq!(who(r"C:\Program Files (x86)\Steam\steamapps\common\Jogo\jogo.exe"), "");
        assert_eq!(who(r"C:\Program Files (x86)\SteamOutro\x.exe"), "");
        assert_eq!(who(r"c:\program files\office\excel.exe"), "Excel");
        assert_eq!(who(r"C:\Program Files\Office\ajuda.exe"), "", "pasta de vários apps");
        assert_eq!(who(r"C:\Users\eu\Downloads\outro.exe"), "", "pasta de todo mundo");
        assert_eq!(who(r"C:\Windows\System32\cmd.exe"), "");
    }

    #[test]
    fn nome_vem_das_propriedades_do_arquivo() {
        let n = friendly(r"C:\Windows\explorer.exe");
        assert!(n.contains("Windows") && n != "Explorer", "{n}");
        assert_eq!(friendly(r"C:\nao\existe\coisa.exe"), "Coisa");
    }

    #[test]
    fn a_interface_nao_espera_o_disco_pelo_nome() {
        let exe = r"C:\Windows\regedit.exe";
        assert_eq!(friendly_soon(exe), stem(exe), "a primeira resposta vem sem abrir o arquivo");
        let good = friendly(exe);
        assert!(good != stem(exe) && friendly_soon(exe) == good, "{good}");
    }

    #[test]
    fn print_nao_e_tela_cheia() {
        let rc = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let one = rc(0, 0, 1920, 1080);
        assert!(!spans(one, one) && !spans(rc(-8, -8, 1928, 1088), one), "jogo e janela sem borda");
        assert!(spans(rc(-1920, 0, 1920, 1080), one), "película sobre dois monitores");
        assert!(captures("Lightshot") && captures("ShareX") && !captures("Jogo"));
    }
}

/// Camada que cobre a tela sem receber cliques (a da NVIDIA, a da AMD, a do Discord).
const VEIL: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0);

/// Uma camada dessas minimizada vira um rótulo com o nome dela no canto da tela, que ninguém
/// consegue clicar. Desfaz sem ativar a janela, e desiste de quem insiste em minimizar.
pub fn mend() {
    static TRIED: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());
    unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
        unsafe {
            if IsIconic(h).as_bool()
                && IsWindowVisible(h).as_bool()
                && WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32).contains(VEIL)
                && let Ok(mut t) = TRIED.lock()
                && t.iter().filter(|x| **x == h.0 as isize).count() < 3
            {
                t.push(h.0 as isize);
                let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
            }
        }
        true.into()
    }
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(0));
    }
}

/// Para o autoteste: minimiza uma camada de mentira e vê se ela volta.
pub fn mends() -> bool {
    unsafe {
        let st = WS_POPUP | WS_VISIBLE | WS_DISABLED;
        let Ok(h) = CreateWindowExW(VEIL, w!("Static"), w!("camada"), st, 0, 0, 640, 480, None, None, None, None)
        else {
            return false;
        };
        let _ = ShowWindow(h, SW_MINIMIZE);
        let was = IsIconic(h).as_bool();
        mend();
        let mut m = MSG::default();
        while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
        let back = !IsIconic(h).as_bool();
        let _ = DestroyWindow(h);
        was && back
    }
}

/// Dá para encerrar pela lista de Sistema? O que é do Windows fica de fora: sem ele, a sessão cai.
pub fn killable(exe: &str) -> bool {
    let win = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into()).to_lowercase() + "\\";
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_lowercase()).unwrap_or_default();
    let exe = exe.to_lowercase();
    !exe.is_empty() && !exe.starts_with(&win) && exe != me
}

/// Encerra todos os processos do programa com este nome. Devolve (encerrados, recusados).
pub fn kill(name: &str) -> (usize, usize) {
    let (mut done, mut denied) = (0, 0);
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return (0, 0) };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let pid = e.th32ProcessID;
            let exe = exe_of_pid(pid);
            if killable(&exe) && friendly(&exe) == name {
                let dead = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(|p| {
                    // o número pode já ser de outro programa: confere no mesmo processo que vai cair
                    let same = exe_of_pid(pid) == exe;
                    let r = same && TerminateProcess(p, 1).is_ok();
                    let _ = CloseHandle(p);
                    r
                });
                match dead {
                    Ok(true) => done += 1,
                    Ok(false) => {}
                    Err(_) => denied += 1,
                }
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    (done, denied)
}

#[cfg(test)]
mod kill_tests {
    use super::*;

    #[test]
    fn encerra_so_o_que_pode() {
        let root = std::env::var("SystemRoot").unwrap();
        assert!(!killable(&format!("{root}\\explorer.exe")) && !killable(""));
        assert!(!killable(&std::env::current_exe().unwrap().to_string_lossy()));
        // uma cópia do ping com nome próprio, para nada além dela poder cair
        let dir = std::env::temp_dir().join(format!("rovy-alvo-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(format!("alvo{}.exe", std::process::id()));
        std::fs::copy(format!("{root}\\System32\\ping.exe"), &exe).unwrap();
        let run = || {
            std::process::Command::new(&exe)
                .args(["-n", "30", "127.0.0.1"])
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        };
        let mut two = [run(), run()];
        let name = friendly(&exe.to_string_lossy());
        assert_eq!(kill(&name), (2, 0), "{name}");
        for c in &mut two {
            assert!(!c.wait().unwrap().success());
        }
        assert_eq!(kill(&name), (0, 0));
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tempo_tests {
    use super::*;
    #[test]
    #[ignore = "mede neste PC o que a interface espera"]
    fn quanto_espera() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED)
        };
        let t = |name: &str, n: u32, f: &mut dyn FnMut()| {
            let mut v: Vec<f32> = (0..n)
                .map(|_| {
                    let t = std::time::Instant::now();
                    f();
                    t.elapsed().as_secs_f32() * 1000.0
                })
                .collect();
            let first = v[0];
            v.sort_by(f32::total_cmp);
            println!(
                "{name:<34} primeira {first:>8.2}  mediana {:>8.2}  pior {:>8.2} ms",
                v[v.len() / 2],
                v[v.len() - 1]
            );
        };
        t("lista de janelas", 20, &mut || drop(list()));
        t("tecla neutra", 30, &mut || {
            tap(&[(NOOP, false), (NOOP, true)]);
            std::thread::sleep(std::time::Duration::from_millis(5));
        });
        for w in list() {
            t(&format!("responde? {}", w.app.chars().take(20).collect::<String>()), 8, &mut || _ = answers(w.hwnd));
        }
    }
}
