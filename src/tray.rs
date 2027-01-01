//! A bandeja: os ícones que os programas deixam perto do relógio.
//!
//! Um programa registra o ícone mandando uma mensagem à janela "Shell_TrayWnd". Uma janela
//! nossa, invisível e com esse mesmo nome, fica na frente da do Explorer: anota o pedido e o
//! repassa inteiro. O Explorer continua sabendo de tudo, então se o Rovy fechar (ou
//! morrer) a barra do Windows volta com todos os ícones no lugar.

use crate::gfx::Img;
use crate::guarda::hold;
use crate::model::Tray;
use crate::parse::clean;
use crate::services::{Msg, Out};
use crate::{taskbar, wins};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

/// O nome que nos distingue da janela de verdade, que não tem nenhum.
pub const TITLE: &str = "Rovy: Bandeja";
const MARK: u32 = 0x3475_3423;
const MAX: usize = 200;
/// Volume, rede e bateria: o Rovy já mostra os seus.
const OWN: [u128; 3] = [
    0x7820ae73_23e3_4229_82c1_e41cb67d5b9c,
    0x7820ae74_23e3_4229_82c1_e41cb67d5b9c,
    0x7820ae75_23e3_4229_82c1_e41cb67d5b9c,
];

/// Um pedido, já lido. Os campos têm o tamanho de 32 bits até no Windows de 64.
#[derive(Default, Clone)]
struct Ask {
    msg: u32,
    hwnd: isize,
    id: u32,
    flags: u32,
    call: u32,
    icon: isize,
    tip: String,
    state: u32,
    mask: u32,
    ver: u32,
    guid: u128,
}

fn num(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn guid(b: &[u8], at: usize) -> u128 {
    let Some(g) = b.get(at..at + 16) else { return 0 };
    let short = |i: usize| u16::from_le_bytes([g[i], g[i + 1]]);
    let first = u32::from_le_bytes([g[0], g[1], g[2], g[3]]);
    let mut last = [0u8; 8];
    last.copy_from_slice(&g[8..]);
    GUID { data1: first, data2: short(4), data3: short(6), data4: last }.to_u128()
}

/// Qualquer programa pode mandar qualquer coisa aqui: nada é lido fora do que chegou.
fn read(b: &[u8]) -> Option<Ask> {
    if num(b, 0)? != MARK {
        return None;
    }
    let text = |from: usize, chars: usize| {
        let raw = b.get(from..(from + chars * 2).min(b.len())).unwrap_or(&[]);
        let u: Vec<u16> =
            raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        clean(&String::from_utf16_lossy(&u), 200)
    };
    let flags = num(b, 20)?;
    Some(Ask {
        msg: num(b, 4)?,
        hwnd: num(b, 12)? as i32 as isize,
        id: num(b, 16)?,
        flags,
        call: num(b, 24)?,
        icon: num(b, 28)? as i32 as isize,
        tip: text(32, 128),
        state: num(b, 288).unwrap_or(0),
        mask: num(b, 292).unwrap_or(0),
        ver: num(b, 808).unwrap_or(0),
        guid: if flags & NIF_GUID.0 != 0 { guid(b, 944) } else { 0 },
    })
}

/// Aplica um pedido à lista. Devolve se ele foi aceito.
fn apply(
    list: &mut Vec<Tray>,
    a: Ask,
    img: impl Fn(isize) -> Option<Arc<Img>>,
    who: impl Fn(isize) -> (String, String),
) -> bool {
    if OWN.contains(&a.guid) {
        return true;
    }
    let at = list.iter().position(|t| if a.guid != 0 { t.guid == a.guid } else { (t.hwnd, t.id) == (a.hwnd, a.id) });
    let has = |f: NOTIFY_ICON_DATA_FLAGS| a.flags & f.0 != 0;
    let i = match (NOTIFY_ICON_MESSAGE(a.msg), at) {
        (NIM_DELETE, Some(i)) => {
            list.remove(i);
            return true;
        }
        (NIM_SETVERSION, Some(i)) => {
            list[i].ver = a.ver;
            return true;
        }
        (NIM_SETFOCUS, _) => return true,
        (NIM_ADD | NIM_MODIFY, Some(i)) => i,
        // "mudar" um que não conhecemos: já existia antes de nós, e veio completo
        (m, None) if m == NIM_ADD || (m == NIM_MODIFY && has(NIF_MESSAGE) && has(NIF_ICON)) => {
            if list.len() >= MAX || a.hwnd == 0 {
                return false;
            }
            let (app, exe) = who(a.hwnd);
            list.push(Tray { hwnd: a.hwnd, id: a.id, guid: a.guid, app, exe, ..Default::default() });
            list.len() - 1
        }
        _ => return false,
    };
    let t = &mut list[i];
    (t.hwnd, t.id) = (a.hwnd, a.id);
    if has(NIF_MESSAGE) {
        t.call = a.call;
    }
    if has(NIF_ICON) {
        t.img = img(a.icon).or(t.img.take());
    }
    if has(NIF_TIP) {
        t.tip = a.tip;
    }
    if has(NIF_STATE) && a.mask & NIS_HIDDEN.0 != 0 {
        t.hidden = a.state & NIS_HIDDEN.0 != 0;
    }
    true
}

/// Copia o desenho de um ícone de outro programa.
pub fn pixels(icon: isize) -> Option<Arc<Img>> {
    unsafe {
        let ic = CopyIcon(HICON(icon as *mut _)).ok()?;
        let mut info = ICONINFO::default();
        let mut bm = BITMAP::default();
        if GetIconInfo(ic, &mut info).is_ok() {
            let of = if info.hbmColor.is_invalid() { info.hbmMask } else { info.hbmColor };
            GetObjectW(of.into(), size_of::<BITMAP>() as i32, Some((&raw mut bm).cast()));
            let _ = DeleteObject(info.hbmColor.into());
            let _ = DeleteObject(info.hbmMask.into());
        }
        let n = bm.bmWidth.clamp(16, 64);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: n,
                biHeight: -n,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let draw = |how: DI_FLAGS| -> Option<Vec<u8>> {
            let mut bits = std::ptr::null_mut();
            let bmp = CreateDIBSection(Some(dc), &bi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bmp.into());
            let ok = DrawIconEx(dc, 0, 0, ic, n, n, 0, None, how).is_ok();
            let _ = GdiFlush();
            let px = ok.then(|| std::slice::from_raw_parts(bits as *const u8, (n * n * 4) as usize).to_vec());
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            px
        };
        let mut px = draw(DI_NORMAL);
        if let Some(p) = &mut px
            && p.chunks_exact(4).all(|c| c[3] == 0)
            && let Some(mask) = draw(DI_MASK)
        {
            // ícone antigo, sem canal alfa: o que a máscara não apaga é opaco
            for (c, m) in p.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                if m[0] == 0 {
                    c[3] = 255;
                } else {
                    c.fill(0);
                }
            }
        }
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(ic);
        Some(Img::new(n as u32, n as u32, px?))
    }
}

struct Host {
    out: Out,
    list: Vec<Tray>,
    dirty: bool,
    calls: Calls,
    born: Instant,
    file: std::path::PathBuf,
}

/// "programa.exe|número" → como ele quer ser avisado de um clique. Ele só conta ao registrar o
/// ícone; guardado, o clique funciona mesmo se o Rovy abrir depois dele.
type Calls = HashMap<String, (u32, u32)>;

fn file(exe: &str) -> String {
    exe.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

fn calls_at() -> std::path::PathBuf {
    crate::model::home().join("bandeja.json")
}

fn load_calls() -> Calls {
    let mut c: Calls = std::fs::read(calls_at()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // abaixo disso são mensagens do próprio Windows, e nenhum programa as usa para isto
    c.retain(|_, v| (WM_USER..0xFFFF).contains(&v.0));
    c
}

impl Host {
    /// Aprende com quem se registrou e completa quem não contou.
    fn learn(&mut self) {
        let mut new = false;
        for t in self.list.iter_mut().filter(|t| !t.exe.is_empty()) {
            let k = format!("{}|{}", t.exe, t.id);
            if t.call != 0 {
                if self.calls.len() < 500 && self.calls.get(&k) != Some(&(t.call, t.ver)) {
                    self.calls.insert(k, (t.call, t.ver));
                    new = true;
                }
            } else if let Some(c) = self.calls.get(&k) {
                (t.call, t.ver) = *c;
            }
        }
        if new && let Ok(b) = serde_json::to_vec(&self.calls) {
            let _ = std::fs::write(&self.file, b);
        }
    }
}

thread_local!(static HOST: RefCell<Option<Host>> = const { RefCell::new(None) });

/// Nunca segura a lista enquanto fala com outra janela: a resposta pode trazer outro pedido.
fn with<T>(f: impl FnOnce(&mut Host) -> T) -> Option<T> {
    HOST.with(|h| h.try_borrow_mut().ok()?.as_mut().map(f))
}

fn forward(msg: u32, w: WPARAM, l: LPARAM) -> isize {
    let mut got = 0usize;
    if let Some(real) = taskbar::real() {
        unsafe { SendMessageTimeoutW(real, msg, w, l, SMTO_ABORTIFHUNG, 2000, Some(&mut got)) };
    }
    got as isize
}

fn copydata(me: HWND, w: WPARAM, l: LPARAM) -> isize {
    let c = l.0 as *const COPYDATASTRUCT;
    let b = unsafe {
        if c.is_null() || (*c).lpData.is_null() || (*c).cbData > 65_536 {
            return 0;
        }
        std::slice::from_raw_parts((*c).lpData as *const u8, (*c).cbData as usize)
    };
    match unsafe { (*c).dwData } {
        1 => {
            let Some(a) = read(b) else { return forward(WM_COPYDATA, w, l) };
            let who = |h: isize| {
                let exe = wins::exe_of(wins::hwnd(h));
                (wins::friendly(&exe), file(&exe))
            };
            let ours = with(|h| {
                // o relógio só começa na primeira mudança: rearmado a cada quadro de um ícone
                // animado, ele nunca chegaria ao fim
                if !std::mem::replace(&mut h.dirty, true) {
                    unsafe { SetTimer(Some(me), 1, 80, None) };
                }
                apply(&mut h.list, a, pixels, who)
            });
            let theirs = forward(WM_COPYDATA, w, l);
            isize::from(ours == Some(true)).max(theirs)
        }
        // "Onde está o meu ícone?" Quem pergunta quer abrir algo ao lado: responde com o mouse.
        3 => {
            let mut p = POINT::default();
            let _ = unsafe { GetCursorPos(&mut p) };
            let d = if num(b, 4) == Some(2) { 1 } else { 0 };
            (((p.y + d) as u32 & 0xFFFF) << 16 | ((p.x + d) as u32 & 0xFFFF)) as i32 as isize
        }
        _ => forward(WM_COPYDATA, w, l),
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COPYDATA => {
                let mut r = 0;
                hold(|| r = copydata(h, w, l));
                return LRESULT(r);
            }
            WM_TIMER if w.0 == 1 => {
                // Ícone animado muda dez vezes por segundo: a interface recebe só o último estado.
                let _ = KillTimer(Some(h), 1);
                hold(|| {
                    with(|x| {
                        if std::mem::take(&mut x.dirty) {
                            x.learn();
                            x.out.send(Msg::Tray(x.list.iter().filter(|t| !t.hidden).cloned().collect()));
                        }
                    });
                });
                return LRESULT(0);
            }
            WM_TIMER if w.0 == 3 => {
                let _ = KillTimer(Some(h), 3);
                call_all();
                SetTimer(Some(h), 4, 2500, None);
                return LRESULT(0);
            }
            WM_TIMER if w.0 == 4 => {
                hold(|| {
                    let have = with(|x| (x.list.clone(), x.born.elapsed().as_secs()));
                    let Some((have, age)) = have else { return };
                    let more = leftovers(&have);
                    if !more.is_empty() {
                        with(|x| {
                            // enquanto perguntávamos, algum pode ter chegado sozinho
                            for t in more {
                                if x.list.len() < MAX && !x.list.iter().any(|o| (o.hwnd, o.id) == (t.hwnd, t.id)) {
                                    x.list.push(t);
                                }
                            }
                            x.dirty = true;
                        });
                        SetTimer(Some(h), 1, 10, None);
                    }
                    // uma segunda chamada: na primeira, a barra do Explorer às vezes passa na frente
                    if age < 6 {
                        call_all();
                    }
                    SetTimer(Some(h), 4, if age < 12 { 5000 } else { 60_000 }, None);
                    if age >= 12 {
                        SetTimer(Some(h), 2, 1000, None);
                    }
                });
                return LRESULT(0);
            }
            WM_TIMER => {
                tag(h);
                // no meio de um pedido nosso, a ordem fica como está
                if ASIDE.try_lock().is_ok() {
                    on_top(h);
                }
                // programa que morreu sem tirar o ícone
                let gone = with(|x| {
                    let n = x.list.len();
                    x.list.retain(|t| IsWindow(Some(wins::hwnd(t.hwnd))).as_bool());
                    x.list.len() != n && !std::mem::replace(&mut x.dirty, true)
                });
                if gone == Some(true) {
                    SetTimer(Some(h), 1, 10, None);
                }
                return LRESULT(0);
            }
            // Comandos que outros programas dão à barra do Windows ("minimizar tudo", por exemplo).
            m if m == WM_COMMAND || (WM_USER..0x8000).contains(&m) => return LRESULT(forward(m, w, l)),
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}

static ME: AtomicIsize = AtomicIsize::new(0);
static ASIDE: Mutex<()> = Mutex::new(());

/// Roda `f` com a janela do Explorer na frente da nossa, por alguns milésimos.
pub fn aside<T>(f: impl FnOnce() -> T) -> T {
    let _one = ASIDE.lock();
    let me = ME.load(Relaxed);
    let to = |z| unsafe {
        let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOSENDCHANGING;
        let _ = SetWindowPos(wins::hwnd(me), Some(z), 0, 0, 0, 0, flags);
    };
    if me == 0 {
        return f();
    }
    to(HWND_BOTTOM);
    let r = f();
    to(HWND_TOPMOST);
    r
}

/// A barra de verdade leva uma etiqueta que diz qual janela cuida dos botões, e o `ITaskbarList`
/// do Windows a procura na primeira barra que acha: a nossa. Sem ela, ele responde "não
/// implementado", e há programa que fecha com esse erro (o Fishstrap, que abre o Roblox).
fn tag(me: HWND) {
    let name = w!("TaskbandHWND");
    unsafe {
        let theirs = taskbar::real().map(|r| GetPropW(r, name)).unwrap_or_default();
        // com o Explorer reiniciando, a antiga ainda serve: falhar é pior do que não fazer nada
        if !theirs.is_invalid() && theirs != GetPropW(me, name) {
            let _ = SetPropW(me, name, Some(theirs));
        }
    }
}

/// Quem procura a barra acha a primeira da pilha: precisa ser a nossa.
fn on_top(me: HWND) {
    unsafe {
        if FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|h| h != me) {
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOSENDCHANGING;
            let _ = SetWindowPos(me, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }
}

/// Pede a todos que registrem o ícone de novo, como quando o Explorer reinicia. A marca diz à
/// nossa barra que ele não reiniciou.
fn call_all() {
    unsafe {
        let m = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, m, WPARAM(OURS), LPARAM(0));
    }
}
pub const OURS: usize = MARK as usize;

/// O Explorer tem este ícone? Nem todo programa registra o dele de novo quando pedimos.
fn known(real: HWND, hwnd: isize, id: u32) -> bool {
    let mut b = [0u8; 40];
    for (at, v) in [(0, MARK), (4, 1), (8, 32), (16, hwnd as u32), (20, id)] {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    let c = COPYDATASTRUCT { dwData: 3, cbData: b.len() as u32, lpData: b.as_mut_ptr().cast() };
    let mut got = 0usize;
    let l = LPARAM(&raw const c as isize);
    unsafe { SendMessageTimeoutW(real, WM_COPYDATA, WPARAM(hwnd as usize), l, SMTO_ABORTIFHUNG, 300, Some(&mut got)) };
    got != 0
}

/// Um ícone que o Windows já viu: o fim do caminho do programa, o número e o desenho.
struct Seen {
    exe: String,
    id: u32,
    tip: String,
    png: Vec<u8>,
}

/// O que o Windows anota para a tela "Outros ícones da bandeja" das Configurações.
fn seen() -> Vec<Seen> {
    use windows::Win32::System::Registry::*;
    let root = w!("Control Panel\\NotifyIconSettings");
    let mut v = vec![];
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, root, None, KEY_READ, &mut key).is_err() {
            return v;
        }
        for i in 0..500 {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if RegEnumKeyExW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, None, None).is_err() {
                break;
            }
            let get = |what: PCWSTR, how: REG_ROUTINE_FLAGS| -> Option<Vec<u8>> {
                let sub = PCWSTR(name.as_ptr());
                let mut n = 0u32;
                RegGetValueW(key, sub, what, how, None, None, Some(&mut n)).ok().ok()?;
                let mut b = vec![0u8; n.min(1 << 20) as usize];
                let mut n = b.len() as u32;
                RegGetValueW(key, sub, what, how, None, Some(b.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
                b.truncate(n as usize);
                Some(b)
            };
            let text = |b: Vec<u8>| {
                let u: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                clean(String::from_utf16_lossy(&u).trim_end_matches('\0'), 600)
            };
            let id = get(w!("UID"), RRF_RT_REG_DWORD).and_then(|b| num(&b, 0));
            let exe = get(w!("ExecutablePath"), RRF_RT_REG_SZ).map(text).unwrap_or_default();
            if let (Some(id), false) = (id, exe.is_empty()) {
                let tip = get(w!("InitialTooltip"), RRF_RT_REG_SZ).map(text).unwrap_or_default();
                let png = get(w!("IconSnapshot"), RRF_RT_REG_BINARY).unwrap_or_default();
                v.push(Seen { exe: exe.to_lowercase(), id, tip, png });
            }
        }
        let _ = RegCloseKey(key);
    }
    v
}

/// Todas as janelas, também as invisíveis e as que só recebem mensagens.
fn everyone() -> Vec<HWND> {
    unsafe extern "system" fn each(h: HWND, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut v as isize));
        let mut last = None;
        while let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), last, None, None) {
            v.push(h);
            last = Some(h);
            if v.len() > 5000 {
                break;
            }
        }
    }
    v
}

/// Ícones que o Explorer mostra e não estão em `have`: os de quem não atende ao nosso chamado.
/// Sem o número do aviso de clique, que só o dono sabe.
fn leftovers(have: &[Tray]) -> Vec<Tray> {
    let Some(real) = taskbar::real() else { return vec![] };
    let seen = seen();
    let mut exes: HashMap<u32, String> = Default::default();
    let mut out: Vec<Tray> = vec![];
    for h in everyone() {
        let exe = exes.entry(wins::pid_of(h)).or_insert_with_key(|p| wins::exe_of_pid(*p).to_lowercase());
        if exe.is_empty() {
            continue;
        }
        for s in &seen {
            // o Windows troca o começo do caminho por um código: {7C5A…}\Steam\steam.exe
            let end = s.exe.rsplit_once('}').map_or(s.exe.as_str(), |x| x.1);
            let me = (h.0 as isize, s.id);
            let listed = have.iter().chain(&out).any(|t| (t.hwnd, t.id) == me);
            if end.is_empty() || !exe.ends_with(end) || listed || !known(real, me.0, me.1) {
                continue;
            }
            out.push(Tray {
                hwnd: me.0,
                id: me.1,
                app: wins::friendly(exe),
                exe: file(exe),
                tip: s.tip.clone(),
                img: crate::gfx::decode(crate::gfx::Src::Bytes(&s.png), 64).ok(),
                ..Default::default()
            });
        }
    }
    out
}

/// Começa a receber os ícones, na área de trabalho de quem chama (a do autoteste é outra).
pub fn start(out: Out) {
    if crate::app::medir::AWAY.load(std::sync::atomic::Ordering::Relaxed) {
        return; // a bandeja de verdade está em uso por outra cópia
    }
    let desk = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.map(|d| d.0 as isize).unwrap_or(0);
    std::thread::spawn(move || unsafe {
        if desk == 0 || SetThreadDesktop(HDESK(desk as *mut _)).is_err() {
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); // para abrir os desenhos guardados
        let Ok(inst) = GetModuleHandleW(None) else { return };
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: inst.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let mut r = RECT::default();
        if let Some(real) = taskbar::real() {
            let _ = GetWindowRect(real, &mut r);
        }
        HOST.with(|h| {
            *h.borrow_mut() = Some(Host {
                out,
                list: vec![],
                dirty: false,
                calls: load_calls(),
                born: Instant::now(),
                file: calls_at(),
            })
        });
        let (w, h, ex) = (r.right - r.left, r.bottom - r.top, WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE);
        let title = HSTRING::from(TITLE);
        let me = CreateWindowExW(
            ex,
            class.lpszClassName,
            &title,
            WS_POPUP,
            r.left,
            r.top,
            w,
            h,
            None,
            None,
            Some(inst.into()),
            None,
        );
        let Ok(me) = me else { return };
        tag(me);
        on_top(me);
        SetTimer(Some(me), 2, 60, None); // no começo o Explorer disputa a frente; depois, uma vez por segundo
        ME.store(me.0 as isize, Relaxed);
        SetTimer(Some(me), 3, 600, None); // depois de a barra reservar o lugar dela
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
pub enum Click {
    Left,
    Double,
    Right,
}

/// Avisa o dono do ícone que ele foi clicado, do jeito que o Explorer avisaria.
pub fn click(t: &Tray, how: Click) {
    if t.hwnd == 0 || t.call == 0 {
        return;
    }
    unsafe {
        let h = wins::hwnd(t.hwnd);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid); // o menu ou a janela dele pode vir para a frente
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let send = |event: u32| {
            let (w, l) = if t.ver >= NOTIFYICON_VERSION_4 {
                (((p.y as u32 & 0xFFFF) << 16 | (p.x as u32 & 0xFFFF)) as usize, (t.id << 16 | event) as i32 as isize)
            } else {
                (t.id as usize, event as isize)
            };
            let _ = PostMessageW(Some(h), t.call, WPARAM(w), LPARAM(l));
        };
        match how {
            Click::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if t.ver >= NOTIFYICON_VERSION {
                    send(NIN_SELECT);
                }
            }
            Click::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Click::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if t.ver >= NOTIFYICON_VERSION {
                    send(WM_CONTEXTMENU);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(msg: u32, hwnd: u32, id: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 964];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        for (at, v) in [(0, MARK), (4, msg), (8, 956), (12, hwnd), (16, id), (20, flags), (24, 0x8001), (28, 7)] {
            put(at, v);
        }
        put(808, 4);
        for (i, u) in tip.encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    fn go(list: &mut Vec<Tray>, b: &[u8]) -> bool {
        read(b)
            .is_some_and(|a| apply(list, a, |_| Some(Img::new(1, 1, vec![9; 4])), |_| ("App".into(), "app.exe".into())))
    }

    #[test]
    fn vida_de_um_icone() {
        let mut l = vec![];
        let all = (NIF_MESSAGE | NIF_ICON | NIF_TIP).0;
        assert!(go(&mut l, &packet(0, 5, 1, all, "Olá")));
        assert!(go(&mut l, &packet(0, 5, 2, all, "Outro")));
        assert!(go(&mut l, &packet(4, 5, 1, 0, "")));
        assert_eq!((l.len(), l[0].tip.as_str(), l[0].ver, l[0].call), (2, "Olá", 4, 0x8001));
        // mudar só o texto não perde o desenho nem o aviso de clique
        assert!(go(&mut l, &packet(1, 5, 1, NIF_TIP.0, "Novo")));
        assert!(l[0].tip == "Novo" && l[0].img.is_some() && l[0].call == 0x8001);
        assert!(!go(&mut l, &packet(1, 6, 9, NIF_TIP.0, "desconhecido")), "mudança incompleta não cria ícone");
        assert!(go(&mut l, &packet(2, 5, 1, 0, "")) && l.len() == 1);
        assert!(!go(&mut l, &packet(2, 5, 1, 0, "")));
    }

    #[test]
    #[ignore = "pergunta ao Explorer de verdade; só lê"]
    fn quem_ficou_de_fora() {
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let t = std::time::Instant::now();
        let v = leftovers(&[]);
        println!("{} janelas, {} anotados, {:?}", everyone().len(), seen().len(), t.elapsed());
        for t in v {
            println!("{} | {} | {} {} | desenho {}", t.app, t.tip, t.hwnd, t.id, t.img.is_some());
        }
    }

    #[test]
    fn aprende_como_avisar_cada_programa() {
        let dir = std::env::temp_dir().join(format!("rovy-avisos-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (tx, _rx) = std::sync::mpsc::channel();
        let icon = |hwnd, call| Tray { hwnd, id: 1, exe: "jogo.exe".into(), call, ver: 4, ..Default::default() };
        let mut h = Host {
            out: Out::new(tx),
            list: vec![icon(5, 0x8001)],
            dirty: false,
            calls: Calls::default(),
            file: dir.join("bandeja.json"),
            born: Instant::now(),
        };
        h.learn();
        h.list = vec![icon(9, 0)]; // outra vez aberto, e desta vez quem chegou depois fomos nós
        h.learn();
        assert_eq!((h.list[0].call, h.list[0].ver), (0x8001, 4));
        let saved: Calls = serde_json::from_slice(&std::fs::read(&h.file).unwrap()).unwrap();
        assert_eq!(saved, h.calls);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn pacotes_hostis() {
        let whole = packet(0, 5, 1, u32::MAX, &"x".repeat(127));
        let mut l = vec![];
        for n in 0..whole.len() {
            go(&mut l, &whole[..n]);
        }
        let mut z = 0x1234_5678u32;
        for _ in 0..20_000 {
            let mut b = whole.clone();
            for _ in 0..8 {
                z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = 4 + (z >> 8) as usize % (b.len() - 4);
                b[i] = z as u8;
            }
            go(&mut l, &b);
        }
        assert!(l.len() <= MAX, "enxurrada de ícones tem teto");
    }
}
