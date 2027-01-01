//! Junta tudo: cria as janelas, recebe eventos, muda o `Model` e redesenha.
//!
//! O wndproc só enfileira. Quem trata é o laço principal, com o `App` inteiro na mão,
//! então uma mensagem que chega no meio de outra nunca encontra estado pela metade.

use crate::caixa;
use crate::edit::Edit;
use crate::gfx::*;
use crate::guarda::system;
use crate::idioma::tr;
use crate::input::{self, WM_LAUNCHER, WM_SWITCH, WM_SWITCH_KEY};
use crate::model::*;
use crate::papel::{self, Find, Onde, PaperCmd};
use crate::parse::{self, Command, clean};
use crate::ritmo;
use crate::search::{self, Index};
use crate::services::{self, AudioCmd, LinkCmd, LoadCmd, MediaCmd, Msg, NetCmd, Services, WM_SVC};
use crate::sonda;
use crate::tf;
use crate::theme::{Col, Palette};
use crate::ui::{self, Act, BAR_H, DIAL_W, Hit, Set, Ui};
use crate::vivo;
use crate::{taskbar, wins};
use chrono::{Datelike, Local, Months};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL,
};
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::*;
use windows::Win32::System::Power::SetSuspendState;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

#[path = "ataque.rs"]
pub mod ataque;
#[path = "medir.rs"]
pub mod medir;

/// Só nasce dentro do app: o wndproc não aceita este número vindo de fora.
const WM_DROPPED: u32 = WM_APP + 90;
const WM_APPBAR: u32 = WM_APP + 20;
const WM_FOREGROUND: u32 = WM_APP + 21;
/// Intervalo entre dois passos das barras do player.
const BEAT: Duration = Duration::from_millis(28);
const WM_TASKBAR: u32 = WM_APP + 22;
const WM_MOUSELEAVE: u32 = 0x02A3;

thread_local! {
    static QUEUE: RefCell<VecDeque<(isize, u32, usize, isize)>> = RefCell::default();
    static DROPS: RefCell<Vec<String>> = RefCell::default();
    static TASKBAR_CREATED: u32 = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
}

fn push(h: HWND, msg: u32, w: usize, l: isize) {
    let e = (h.0 as isize, msg, w, l);
    QUEUE.with_borrow_mut(|q| {
        // Avisos repetidos valem por um: uma enxurrada não vira trabalho.
        let once = matches!(msg, WM_SVC | WM_TIMER | WM_SETTINGCHANGE | WM_DISPLAYCHANGE)
            || matches!(msg, WM_APPBAR | WM_FOREGROUND | WM_TASKBAR);
        if once && q.iter().any(|x| (x.0, x.1) == (e.0, e.1)) {
            return;
        }
        if msg == WM_MOUSEMOVE
            && let Some(last) = q.back_mut().filter(|x| (x.0, x.1) == (e.0, e.1))
        {
            *last = e;
            return;
        }
        if q.len() < 4096 {
            q.push_back(e);
        }
    });
}

/// Arquivos soltos na barra. Pelo OLE o Windows confere os dados; o WM_DROPFILES antigo é um
/// ponteiro solto que qualquer programa poderia forjar.
#[implement(IDropTarget)]
struct Catch(isize);

const HDROP_FMT: FORMATETC = FORMATETC {
    cfFormat: CF_HDROP.0,
    ptd: std::ptr::null_mut(),
    dwAspect: DVASPECT_CONTENT.0,
    lindex: -1,
    tymed: TYMED_HGLOBAL.0 as u32,
};

impl Catch_Impl {
    fn effect(&self, e: *mut DROPEFFECT, ok: bool) {
        if !e.is_null() {
            unsafe { *e = if ok { DROPEFFECT_LINK } else { DROPEFFECT_NONE } };
        }
    }
}

impl IDropTarget_Impl for Catch_Impl {
    fn DragEnter(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e, d.as_ref().is_some_and(|d| unsafe { d.QueryGetData(&HDROP_FMT) }.is_ok()));
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e, true);
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }
    fn Drop(&self, d: Ref<IDataObject>, _: MODIFIERKEYS_FLAGS, _: &POINTL, e: *mut DROPEFFECT) -> Result<()> {
        self.effect(e, true);
        unsafe {
            let mut m = d.ok()?.GetData(&HDROP_FMT)?;
            let h = HDROP(m.u.hGlobal.0);
            for i in 0..DragQueryFileW(h, u32::MAX, None).min(200) {
                let mut b = vec![0u16; DragQueryFileW(h, i, None) as usize + 1];
                let n = DragQueryFileW(h, i, Some(&mut b)) as usize;
                DROPS.with_borrow_mut(|v| v.push(String::from_utf16_lossy(&b[..n])));
            }
            ReleaseStgMedium(&mut m);
        }
        push(wins::hwnd(self.0), WM_DROPPED, 0, 0);
        Ok(())
    }
}

unsafe extern "system" fn wndproc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            // Alt com uma letra: o Windows apitaria por não achar um menu
            WM_SYSCHAR | WM_MENUCHAR => {
                return LRESULT(if msg == WM_MENUCHAR { (MNC_CLOSE as isize) << 16 } else { 0 });
            }
            WM_MOUSEACTIVATE if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 => {
                return LRESULT(MA_NOACTIVATE as isize);
            }
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                push(h, msg, w.0, l.0);
                return LRESULT(0);
            }
            // Sessão terminando: não dá tempo de passar pela fila.
            WM_ENDSESSION if w.0 != 0 => {
                crate::model::flush(); // depois desta resposta o Windows encerra o programa
                taskbar::restore();
            }
            WM_CLOSE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_MOUSELEAVE | WM_MOUSEWHEEL
            | WM_CHAR | WM_KEYDOWN | WM_TIMER => {
                push(h, msg, w.0, l.0);
                return LRESULT(0);
            }
            WM_DROPFILES => return LRESULT(0),
            WM_ACTIVATE | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => push(h, msg, w.0, l.0),
            m if m >= WM_APP && m <= WM_TASKBAR => {
                push(h, msg, w.0, l.0);
                return LRESULT(0);
            }
            m if m == TASKBAR_CREATED.with(|x| *x) && w.0 != crate::tray::OURS => push(h, WM_TASKBAR, 0, 0),
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}

thread_local!(
    /// As janelas por ordem de uso, a mais recente primeiro. A ordem de empilhamento do Windows não
    /// serve: joga as minimizadas para o fim e deixa as "sempre no topo" na frente.
    static USED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
);

fn used(h: HWND) {
    if h.is_invalid() {
        return;
    }
    // usar um diálogo conta como usar a janela dona dele
    let owner = unsafe { GetAncestor(h, GA_ROOTOWNER) }.0 as isize;
    USED.with_borrow_mut(|v| {
        for h in [owner, h.0 as isize] {
            v.retain(|x| *x != h);
            v.insert(0, h);
        }
        v.truncate(400);
    });
}

thread_local!(
    /// A última janela que veio para a frente, quando, e a ordem de antes dela.
    static CAME: RefCell<Option<(isize, Instant, Vec<isize>)>> = const { RefCell::new(None) };
    /// A que a pessoa escolheu aqui e ainda está a caminho, e a ordem que vale quando chegar.
    static CHOSEN: RefCell<Option<(isize, Instant, Vec<isize>)>> = const { RefCell::new(None) };
);

/// A pessoa escolheu esta janela: conta como uso já, antes de ela chegar.
fn choose(h: isize) {
    used(wins::hwnd(h));
    CAME.set(None);
    CHOSEN.set(Some((h, Instant::now(), USED.with_borrow(Vec::clone))));
}

fn go_to(h: isize) {
    choose(h);
    wins::focus(h);
}

/// Uma janela veio para a frente. Na troca de foco o Windows às vezes passa por outra (a pasta que
/// estava atrás da que saiu): quem só esteve de passagem não conta como usada.
fn came(h: HWND, now: Instant) {
    let chosen = CHOSEN.with_borrow_mut(|c| {
        let mine = c.as_ref().is_some_and(|c| c.0 == h.0 as isize);
        let old = c.as_ref().is_some_and(|c| now.duration_since(c.1) > Duration::from_secs(2));
        if mine || old { c.take().filter(|_| !old) } else { None }
    });
    if let Some((.., order)) = chosen {
        CAME.set(None);
        return USED.set(order);
    }
    let last = CAME.take().filter(|c| c.0 != h.0 as isize);
    if let Some((.., before)) = last.filter(|c| now.duration_since(c.1) < Duration::from_millis(200)) {
        USED.set(before);
    }
    CAME.set(Some((h.0 as isize, now, USED.with_borrow(Vec::clone))));
    used(h);
}

/// Ordena como o Alt+Tab do Windows. Quem ainda não foi usada desde que abrimos fica depois, na
/// ordem em que estava.
fn by_use(list: &mut [Win], used: &[isize]) {
    list.sort_by_key(|w| used.iter().position(|h| *h == w.hwnd).unwrap_or(usize::MAX));
}

unsafe extern "system" fn foreground(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    if !wins::arrumando() {
        came(h, Instant::now());
    }
    push(HWND::default(), WM_FOREGROUND, 0, 0);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    /// Cada monitor tem a sua barra e o seu mostrador; o 0 é o principal.
    Bar(usize),
    Dial(usize),
    // estes três existem uma vez só e aparecem no monitor em uso
    Panel,
    Search,
    Switch,
    /// O que há sob o mouse na barra.
    Peek,
}
/// Quanto tempo por volta vai para ler avisos, e quanto para atendê-los, antes de desenhar.
const PUMP: Duration = Duration::from_millis(25);
const BAR: K = K::Bar(0);
const DIAL: K = K::Dial(0);
const FLOATS: [K; 4] = [K::Panel, K::Search, K::Switch, K::Peek];
const MAX_MONITORS: usize = 8;
/// Folga em volta da forma, para a mola poder passar do ponto sem ser cortada.
const SLACK: f32 = 14.0;

impl K {
    /// Posição em `App::s`: barra, mostrador, painel, busca, janelas, prévia e depois os outros monitores.
    fn i(self) -> usize {
        match self {
            K::Bar(0) => 0,
            K::Dial(0) => 1,
            K::Panel => 2,
            K::Search => 3,
            K::Switch => 4,
            K::Peek => 5,
            K::Bar(n) => 4 + 2 * n,
            K::Dial(n) => 5 + 2 * n,
        }
    }
    fn of(i: usize) -> K {
        match i {
            0 => BAR,
            1 => DIAL,
            2 => K::Panel,
            3 => K::Search,
            4 => K::Switch,
            5 => K::Peek,
            i if i % 2 == 0 => K::Bar((i - 4) / 2),
            i => K::Dial((i - 5) / 2),
        }
    }
    fn floats(self) -> bool {
        matches!(self, K::Panel | K::Search | K::Switch | K::Peek)
    }
}

/// Um monitor e o mostrador dele.
struct Mon {
    rc: RECT,
    scale: f32,
    /// Há algo em tela cheia aqui: barra e mostrador saem do caminho.
    hidden: bool,
    /// Abertura do mostrador: onde está, velocidade e destino.
    open: f32,
    open_v: f32,
    to: f32,
    /// Largura do mostrador fechado, idem.
    w: f32,
    w_v: f32,
    want: f32,
    /// Altura do mostrador aberto: onde está e a que o conteúdo pede. Cada monitor tem a sua: o player
    /// pode caber na barra de um e não na do outro.
    dial_h: f32,
    dial_to: f32,
    hover: Option<Instant>,
    away: Option<Instant>,
    /// O mouse já estava aqui quando algo abriu por cima: só vale depois que ele sair e voltar.
    stale: bool,
}

impl Surf {
    /// Opacidade de quem só esmaece: rápido no começo da entrada, e no da saída também.
    fn seen(&self) -> f32 {
        if self.leaving { self.enter * self.enter } else { 1.0 - (1.0 - self.enter) * (1.0 - self.enter) }
    }
}

impl Mon {
    fn new(rc: RECT, scale: f32) -> Mon {
        let (hover, away, stale) = (None, None, false);
        Mon {
            rc,
            scale,
            hidden: false,
            open: 0.0,
            open_v: 0.0,
            to: 0.0,
            w: 200.0,
            w_v: 0.0,
            want: 200.0,
            dial_h: 300.0,
            dial_to: 300.0,
            hover,
            away,
            stale,
        }
    }
    fn size(&self) -> (f32, f32) {
        ((self.rc.right - self.rc.left) as f32 / self.scale, (self.rc.bottom - self.rc.top) as f32 / self.scale)
    }
    /// A pílula central, fechada.
    fn pill(&self) -> R {
        r((self.size().0 - self.w) / 2.0, 0.0, self.w, ui::PLATE_H)
    }
}

/// A forma de um painel, com uma mola em cada lado: vira outra forma sem corte no meio.
#[derive(Default)]
struct Shape {
    x: [f32; 4],
    v: [f32; 4],
}

impl Shape {
    fn at(q: R) -> Shape {
        Shape { x: [q.x, q.y, q.w, q.h], v: [0.0; 4] }
    }
    fn r(&self) -> R {
        r(self.x[0], self.x[1], self.x[2].max(8.0), self.x[3].max(8.0))
    }
    /// Um passo até `to`. Verdadeiro enquanto se mexe.
    fn step(&mut self, to: R, dt: f32, w: f32, z: f32) -> bool {
        let mut moving = false;
        for (i, to) in [to.x, to.y, to.w, to.h].into_iter().enumerate() {
            moving |= ui::spring(&mut self.x[i], &mut self.v[i], to, w, z, dt, 0.4);
        }
        moving
    }
}

/// Os monitores ligados, com o principal primeiro.
fn monitors() -> Vec<(RECT, f32)> {
    if medir::AWAY.load(Relaxed) {
        return vec![(medir::FAR, 1.0)];
    }
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        unsafe { (*(out.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    let mut all: Vec<HMONITOR> = Vec::new();
    let mut v: Vec<(bool, RECT, f32)> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut all as isize));
        for m in all {
            let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if !GetMonitorInfoW(m, &mut mi).as_bool() {
                continue;
            }
            use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
            let (mut x, mut y) = (0, 0);
            let ok = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_ok();
            let dpi = if ok { x } else { GetDpiForSystem() };
            v.push((mi.dwFlags & 1 == 0, mi.rcMonitor, dpi.max(96) as f32 / 96.0));
        }
    }
    v.sort_by_key(|(other, rc, _)| (*other, rc.left, rc.top));
    v.truncate(MAX_MONITORS);
    if v.is_empty() {
        v.push((false, RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, 1.0));
    }
    v.into_iter().map(|(_, rc, s)| (rc, s)).collect()
}

/// Cria a janela da posição `i`, escondida.
fn surface(g: &Gfx, i: usize) -> Result<Surf> {
    let k = K::of(i);
    let name = match k {
        K::Bar(_) => tr("Barra"),
        K::Dial(_) => tr("Mostrador"),
        K::Panel => tr("Painel"),
        K::Search => tr("Busca"),
        K::Switch => tr("Janelas abertas"),
        K::Peek => tr("Prévia"),
    };
    unsafe {
        let inst = GetModuleHandleW(None)?;
        let title = HSTRING::from(format!("Rovy: {name}"));
        let (class, inst) = (w!("Rovy"), Some(inst.into()));
        let hwnd = CreateWindowExW(flags_for(k), class, &title, WS_POPUP, 0, 0, 1, 1, None, None, inst, None)?;
        if !k.floats() {
            let _ = RegisterDragDrop(hwnd, &IDropTarget::from(Catch(hwnd.0 as isize)));
        }
        Ok(Surf {
            t: Some(g.target(hwnd, 1, 1)?),
            hwnd,
            rc: (0, 0, 1, 1),
            shown: false,
            dirty: false,
            hits: vec![],
            mouse: None,
            press: None,
            focus: None,
            enter: 1.0,
            leaving: false,
            flow: false,
            tw: Default::default(),
            h: 200.0,
            to: R::default(),
            from: R::default(),
            shape: Shape::default(),
            win: R::default(),
            off: (0.0, 0.0),
            slide: (0.0, 0.0),
            zoom: 1.0,
            films: HashMap::new(),
            at_films: vec![],
            fresh: true,
            rgn: None,
        })
    }
}

struct Surf {
    hwnd: HWND,
    t: Option<Target>,
    /// Posição e tamanho em pixels.
    rc: (i32, i32, i32, i32),
    shown: bool,
    dirty: bool,
    hits: Vec<Hit>,
    mouse: Option<(f32, f32)>,
    press: Option<(Act, (f32, f32))>,
    focus: Option<usize>,
    /// Entrada, de 0 (fora) a 1 (no lugar).
    enter: f32,
    /// Já fechou para o app, mas a imagem ainda está saindo da tela.
    leaving: bool,
    /// Só falta terminar uma transição: redesenha sem medir de novo.
    flow: bool,
    tw: ui::Tweens,

    // Só painel, busca e janelas; tudo em unidades lógicas a partir do canto do monitor.
    /// Altura que o conteúdo pede.
    h: f32,
    /// Onde a forma descansa, e de que pílula ela nasceu (é para lá que volta).
    to: R,
    from: R,
    shape: Shape,
    /// A janela em si: uma faixa transparente e maior, que não muda de canto enquanto a forma anda.
    win: R,
    /// Onde o conteúdo está dentro da janela.
    off: (f32, f32),
    /// De que lado o conteúdo entra.
    slide: (f32, f32),
    /// Enquanto a forma cresce, o conteúdo cresce junto em vez de aparecer cortado.
    zoom: f32,
    /// Miniaturas vivas (janela -> DWM) e onde elas estão.
    /// Miniatura de cada janela e o último lugar e opacidade avisados ao Windows.
    films: HashMap<isize, (isize, Option<(RECT, u8, bool)>)>,
    at_films: Vec<(isize, R)>,
    fresh: bool,
    /// Recorte que recebe o mouse, em pixels.
    rgn: Option<[i32; 4]>,
}

/// Um item da barra com o mouse em cima.
struct Over {
    n: usize,
    act: Act,
    name: String,
    /// Chave do app, quando é um.
    key: String,
    rc: R,
    /// Quando mostrar. `None` depois de clicado: já se sabe o que é.
    due: Option<Instant>,
}

pub struct App {
    g: Gfx,
    pub m: Model,
    svc: Services,
    rx: Receiver<Msg>,
    ix: Index,
    s: Vec<Surf>,
    mons: Vec<Mon>,
    /// O monitor em uso: onde painel, busca e Alt+Tab aparecem.
    at: usize,
    /// Monitores de mentira, no autoteste.
    fake: Option<Vec<(RECT, f32)>>,
    /// Película do programa de print: enquanto ela está aberta, ficamos atrás dela.
    film: Option<HWND>,
    /// O que o botão de minimizar guardou, por monitor.
    stowed: std::collections::HashMap<usize, wins::Monte>,
    /// Quantas vezes cada janela foi tirada de baixo da barra há pouco.
    sunk: std::collections::HashMap<isize, (u8, Instant)>,
    /// Quando os arquivos foram relidos: os do usuário e os outros discos.
    read: (Instant, Instant),
    /// A pílula que acabou de ser clicada.
    origin: Option<R>,
    /// Falso no autoteste: não mexe na barra do Windows, no teclado nem abre programas.
    live: bool,
    motion: bool,
    last_frame: Instant,
    /// Quando o último quadro foi entregue, para o `--medir`.
    quadro: Instant,
    anchor: f32,
    /// Para onde a rolagem vai e onde ela está agora.
    scroll: f32,
    scroll_at: f32,
    scroll_v: f32,
    /// Paleta antiga, enquanto as cores mudam: (de, para, 0 a 1).
    skins: Option<(crate::theme::Skin, crate::theme::Skin, f32)>,
    /// O item da barra sob o mouse.
    over: Option<Over>,
    /// Desde quando o mouse não está nem no item nem na prévia.
    over_away: Option<Instant>,
    /// O que um clique prendeu aberto (player ou mostrador) e quem estava na frente antes.
    /// Preso, só fecha com outro clique, Esc ou a troca de programa.
    pinned: Option<(K, isize)>,
    /// Último programa aberto pela barra, para um clique duplo valer por um.
    last_act: Option<(K, Act, Instant)>,
    last_icon: Option<(isize, u32, Instant)>,
    /// O estado que acabamos de pedir ao player, até ele confirmar.
    media_ask: Option<(bool, Instant)>,
    /// Volume e mudo do player no misturador do Windows.
    mix: Option<(f32, bool)>,
    /// O volume pedido ao Spotify, até ele responder.
    vol_ask: Option<(f32, Instant)>,
    /// O painel do Spotify está à vista.
    sees_spotify: bool,
    /// Pedido de posição que o player ainda não confirmou.
    seek_ask: Option<Instant>,
    /// Dono do ícone clicado na bandeja (processo e .exe): enquanto o menu dele está aberto, ela fica.
    guest: Option<(u32, String)>,
    beat_at: Instant,
    /// Com ROVY_TEMPO definida, mede cada animação: quadros, início, pior intervalo, desenho.
    tempo: Option<(u32, Instant, Duration, Duration)>,
    /// Piso e teto recentes do som: a música alta e a baixa mexem as barras igual.
    loud: (f32, f32),
    beat_seen: [i32; 3],
    /// Nos testes, faz as vezes da área de transferência, que é a mesma do usuário.
    clip: String,
    /// Desde quando um painel está aberto sem ter o teclado.
    lost_since: Option<Instant>,
    came_from: isize,
    asked: HashSet<String>,
    lyrics_for: String,
    seen_volume: bool,
    seen_links: bool,
    seen_notifs: bool,
    screen_at: Instant,
    screen_acc: f32,
    save_at: Instant,
    unsaved: bool,
    /// Quando o animado trocou pela última vez.
    troca_at: Instant,
    /// Quantos seguidos não abriram.
    pulos: u32,
    /// O texto da busca mudou e os resultados ainda são os antigos.
    stale: bool,
    gpu_lost: Option<Instant>,
    /// Alt+Tab: a última tecla e onde o mouse estava parado desde então.
    keyed: (Instant, Option<(f32, f32)>),
    /// A ordem em que cada ícone da bandeja apareceu: o lugar dele não muda.
    tray_at: Vec<(String, u32)>,
    /// A última janela escolhida no Alt+Tab.
    heading: Option<(isize, Instant)>,
    ticks: u32,
    pub quit: bool,
}

fn flags_for(k: K) -> WINDOW_EX_STYLE {
    let base = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    match k {
        K::Panel | K::Search => base,
        _ => base | WS_EX_NOACTIVATE,
    }
}

fn w_gen(m: &Model) -> u64 {
    m.walls.gen_
}

impl App {
    pub fn new(live: bool) -> Result<App> {
        unsafe {
            let inst = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: inst.into(),
                lpszClassName: w!("Rovy"),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            };
            RegisterClassW(&class);
            let g = Gfx::new()?;
            let s = (0..6).map(|i| surface(&g, i)).collect::<Result<Vec<_>>>()?;
            let cfg = Config::load();
            let (svc, rx) = services::start(s[0].hwnd);
            let mut motion = BOOL(1);
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut motion).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
            let now = Instant::now();
            let mut a = App {
                g,
                m: Model::new(cfg, State::load()),
                svc,
                rx,
                ix: Index::default(),
                s,
                mons: vec![],
                at: 0,
                fake: None,
                film: None,
                sunk: Default::default(),
                stowed: Default::default(),
                read: (now, now),
                origin: None,
                live,
                motion: motion.as_bool(),
                last_frame: now,
                quadro: now,
                anchor: 0.0,
                scroll: 0.0,
                scroll_at: 0.0,
                scroll_v: 0.0,
                skins: None,
                over: None,
                over_away: None,
                beat_seen: [0; 3],
                pinned: None,
                last_act: None,
                last_icon: None,
                media_ask: None,
                mix: None,
                vol_ask: None,
                sees_spotify: false,
                seek_ask: None,
                guest: None,
                beat_at: Instant::now(),
                tempo: std::env::var_os("ROVY_TEMPO").map(|_| (0, Instant::now(), Duration::ZERO, Duration::ZERO)),
                loud: (0.0, 0.0),
                clip: String::new(),
                lost_since: None,
                came_from: 0,
                asked: HashSet::new(),
                lyrics_for: String::new(),
                seen_volume: false,
                seen_links: false,
                seen_notifs: false,
                screen_at: now,
                screen_acc: 0.0,
                save_at: now,
                unsaved: false,
                troca_at: now,
                pulos: 0,
                stale: false,
                gpu_lost: None,
                keyed: (now, None),
                tray_at: vec![],
                heading: None,
                ticks: 0,
                quit: false,
            };
            a.m.dark = services::is_dark();
            a.m.autostart = services::autostart();
            a.place();
            SetTimer(Some(a.s[0].hwnd), 1, 500, None);
            if live {
                SetWinEventHook(
                    EVENT_SYSTEM_FOREGROUND,
                    EVENT_SYSTEM_FOREGROUND,
                    None,
                    Some(foreground),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                );
                input::start(a.s[0].hwnd);
                crate::alvo::start();
                let _ = a.svc.load.send(LoadCmd::Disks); // só para valer: no autoteste, os discos ficam em paz
                a.apply_config();
                a.svc.config(&a.m);
                a.play_vivos();
            }
            a.refresh_windows();
            if live && !home().join("config.toml").exists() {
                // primeira vez: começa pela escolha do tema, que também ensina os atalhos
                a.m.cfg.save();
                a.open_panel(Panel::Temas, a.screen().0 / 2.0);
            }
            Ok(a)
        }
    }

    // ------------------------------------------------------------ geometria

    /// Descobre os monitores e põe uma barra em cada um. Roda de novo quando um entra ou sai.
    fn place(&mut self) {
        let now = self.fake.clone().unwrap_or_else(monitors);
        ritmo::monitores();
        let known = !self.mons.is_empty();
        if known
            && (now.len() != self.mons.len() || now.iter().zip(&self.mons).any(|(a, b)| a.0 != b.rc || a.1 != b.scale))
        {
            for k in FLOATS {
                self.vanish(k);
            }
        }
        self.mons.truncate(now.len());
        for (i, (rc, scale)) in now.into_iter().enumerate() {
            match self.mons.get_mut(i) {
                Some(m) => (m.rc, m.scale) = (rc, scale),
                None => self.mons.push(Mon::new(rc, scale)),
            }
        }
        while self.s.len() < 4 + 2 * self.mons.len() {
            match surface(&self.g, self.s.len()) {
                Ok(s) => self.s.push(s),
                Err(_) => self.mons.truncate((self.s.len() - 4) / 2), // sem recurso para mais uma barra
            }
        }
        if self.at >= self.mons.len() {
            self.at = 0;
        }
        let screens: Vec<_> = self.mons.iter().map(|m| [m.rc.left, m.rc.top, m.rc.right, m.rc.bottom]).collect();
        let w = &mut self.m.walls;
        if w.screens != screens {
            w.current.clear();
            w.screens = screens;
            if matches!(w.at, Onde::Um(q) if !w.screens.contains(&q)) || w.screens.len() < 2 {
                w.at = Onde::Todos;
            }
        }
        for i in (0..self.s.len()).filter(|i| !K::of(*i).floats()) {
            let k = K::of(i);
            let (K::Bar(n) | K::Dial(n)) = k else { continue };
            if self.barred(n) && !self.mons[n].hidden {
                self.show(k);
            } else if self.s[i].shown {
                self.vanish(k);
            }
            if self.live && !self.barred(n) && matches!(k, K::Bar(_)) {
                taskbar::release(self.s[i].hwnd);
            }
        }
    }

    /// Este monitor tem barra?
    fn barred(&self, n: usize) -> bool {
        n < self.mons.len() && (n == 0 || self.m.cfg.barra_em_todos_os_monitores)
    }

    /// Todas as janelas que valem agora.
    fn all(&self) -> Vec<K> {
        (0..self.s.len()).map(K::of).filter(|k| !matches!(k, K::Bar(n) | K::Dial(n) if *n >= self.mons.len())).collect()
    }

    fn mon(&self, k: K) -> &Mon {
        match k {
            K::Bar(n) | K::Dial(n) => &self.mons[n],
            _ => &self.mons[self.at],
        }
    }

    /// O monitor onde o mouse está: é para ele que a pessoa está olhando.
    fn under_mouse(&self) -> usize {
        let mut p = POINT::default();
        if !self.live || unsafe { GetCursorPos(&mut p) }.is_err() {
            return self.at;
        }
        let has = |m: &Mon| (m.rc.left..m.rc.right).contains(&p.x) && (m.rc.top..m.rc.bottom).contains(&p.y);
        self.mons.iter().position(has).unwrap_or(self.at)
    }

    /// Passa a usar outro monitor. O que estava aberto no anterior sai.
    fn go(&mut self, n: usize) {
        if n != self.at && n < self.mons.len() {
            for k in FLOATS {
                self.vanish(k);
            }
            self.at = n;
        }
    }

    fn screen(&self) -> (f32, f32) {
        self.mons[self.at].size()
    }

    /// Retângulo desejado de cada janela, em unidades lógicas a partir do monitor.
    fn want(&self, k: K) -> R {
        let (w, h) = self.mon(k).size();
        let tall = self.s[k.i()].h;
        match k {
            K::Bar(_) => r(0.0, 0.0, w, BAR_H),
            K::Dial(n) => {
                let m = &self.mons[n];
                let open = m.open > 0.0 || m.to > 0.0;
                r(
                    (w - DIAL_W) / 2.0,
                    0.0,
                    DIAL_W,
                    if open { m.dial_h.max(m.dial_to).max(BAR_H) + SLACK } else { BAR_H },
                )
            }
            // as configurações são uma janela própria, no meio do que a barra deixa livre
            K::Panel if self.m.panel == Panel::Config => {
                let (pw, free) = (ui::ajustes::WIDE.min(w - 16.0), h - BAR_H);
                let ph = ui::ajustes::TALL.min(free - 24.0);
                r((w - pw) / 2.0, BAR_H + (free - ph) / 2.0, pw, ph)
            }
            K::Panel => {
                let pw = ui::panels::width(&self.m.panel).min(w - 16.0);
                let x = (self.anchor - pw / 2.0).clamp(8.0, (w - pw - 8.0).max(8.0));
                r(x, BAR_H + 4.0, pw, tall.min(h - BAR_H - 16.0))
            }
            K::Search => r((w - ui::search::SEARCH_W) / 2.0, h * 0.14, ui::search::SEARCH_W, tall.min(h * 0.8)),
            K::Switch => {
                let n = self.m.switch.shown().len();
                let (sw, sh) = ui::switch::size(n, w * 0.92, h * 0.86);
                r((w - sw) / 2.0, (h - sh) / 2.0, sw, sh)
            }
            K::Peek => {
                let pw = ui::peek::width(&self.g, &self.m, w);
                let mid = self.over.as_ref().map(|o| o.rc.x + o.rc.w / 2.0).unwrap_or(self.s[k.i()].to.x + pw / 2.0);
                r((mid - pw / 2.0).clamp(8.0, (w - pw - 8.0).max(8.0)), BAR_H + 4.0, pw, tall)
            }
        }
    }

    /// Ajusta a janela ao retângulo desejado.
    fn fit(&mut self, k: K) {
        let to = self.want(k);
        let (m, scale) = (self.mon(k).rc, self.mon(k).scale);
        let (sw, sh) = self.mon(k).size();
        let motion = self.motion;
        let s = &mut self.s[k.i()];
        let mut win = to;
        if k.floats() {
            s.to = to;
            if !motion {
                s.shape = Shape::at(to);
            }
            win = if k == K::Switch {
                to.inset(-SLACK)
            } else if k == K::Peek {
                // começa abaixo da barra: por cima dela, tiraria o mouse do item apontado
                r(0.0, BAR_H, sw, (to.bottom().max(s.shape.r().bottom()) + SLACK).min(sh) - BAR_H)
            } else {
                r(0.0, 0.0, sw, (to.bottom().max(s.shape.r().bottom()) + SLACK).min(sh))
            };
            // Enquanto está aberta, a janela só cresce: mudar o canto dela no meio do caminho treme.
            if !std::mem::replace(&mut s.fresh, false) {
                let (x, y) = (win.x.min(s.win.x), win.y.min(s.win.y));
                win = r(x, y, win.right().max(s.win.right()) - x, win.bottom().max(s.win.bottom()) - y);
            }
            s.win = win;
        }
        let px = |v: f32| (v * scale).round() as i32;
        let rc = (m.left + px(win.x), m.top + px(win.y), px(win.w).max(1), px(win.h).max(1));
        if s.rc != rc {
            s.rc = rc;
            s.dirty = true;
            unsafe {
                let _ = SetWindowPos(s.hwnd, None, rc.0, rc.1, rc.2, rc.3, SWP_NOACTIVATE | SWP_NOZORDER);
            }
        }
    }

    /// Com a forma parada, só ela recebe o mouse: o resto da faixa transparente deixa clicar atrás.
    fn cut(&mut self, k: K) {
        let scale = self.mon(k).scale;
        let s = &mut self.s[k.i()];
        let q = R { x: s.to.x - s.win.x, y: s.to.y - s.win.y, ..s.to }.inset(-1.0);
        let px = |v: f32| (v * scale).round() as i32;
        let still = !s.leaving && s.shape.x == [s.to.x, s.to.y, s.to.w, s.to.h];
        let area = |q: R| [px(q.x), px(q.y), px(q.right()), px(q.bottom())];
        let mut want = still.then(|| area(q));
        if k == K::Peek && !still {
            // passa rápido e muitas vezes: nem em movimento cobre mais que o caminho dela
            let (a, b, c) = (s.to, s.from, s.shape.r());
            let (x, y) = (a.x.min(b.x).min(c.x), a.y.min(b.y).min(c.y));
            let (e, f) = (a.right().max(b.right()).max(c.right()), a.bottom().max(b.bottom()).max(c.bottom()));
            want = Some(area(r(x - s.win.x, y - s.win.y, e - x, f - y).inset(-SLACK)));
        }
        if want != s.rgn {
            s.rgn = want;
            unsafe {
                // a região passa a ser do Windows, que a apaga
                let h = want.map(|q| CreateRectRgn(q[0], q[1], q[2], q[3]));
                SetWindowRgn(s.hwnd, h, false);
            }
        }
    }

    fn show(&mut self, k: K) {
        if k.floats() && k != K::Peek {
            self.unpeek();
        }
        let motion = self.motion;
        let rest = self.want(k);
        let origin = self.origin.take();
        let pill = self.mon(k).pill();
        let s = &mut self.s[k.i()];
        if !s.shown {
            s.shown = true;
            (s.mouse, s.press, s.focus) = (None, None, None);
            // Reabriu enquanto fechava? Continua de onde a forma estava.
            if !std::mem::replace(&mut s.leaving, false) {
                s.enter = if motion { 0.0 } else { 1.0 };
                s.fresh = true;
                s.tw.clear();
                if k.floats() {
                    s.from = match (origin, k) {
                        (Some(o), _) => o,
                        (_, K::Switch) => rest, // só esmaece: nada muda de lugar
                        _ => pill,
                    };
                    s.shape = Shape::at(s.from);
                }
                if k == K::Search {
                    // estilingue: a pílula se encolhe e só então dispara
                    s.shape.v = [420.0, 0.0, -840.0, -160.0];
                }
            } else if let Some(o) = origin {
                s.from = o;
            }
            self.last_frame = Instant::now();
        }
        self.s[k.i()].dirty = true;
        self.paint(k); // o primeiro quadro fica pronto antes de a janela aparecer
        self.pose(k);
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.s[k.i()].hwnd, Some(self.level()), 0, 0, 0, 0, flags);
        }
    }

    /// Atrás de quem as nossas janelas ficam: de ninguém, a não ser durante um print.
    fn level(&self) -> HWND {
        self.film.filter(|h| unsafe { IsWindow(Some(*h)) }.as_bool()).unwrap_or(HWND_TOPMOST)
    }

    fn check_film(&mut self) {
        let screens: Vec<_> = self.mons.iter().map(|m| m.rc).collect();
        self.stay_behind(wins::film(&screens));
    }

    fn stay_behind(&mut self, film: Option<HWND>) {
        if film.is_none() && self.film.is_none() {
            return;
        }
        self.film = film;
        for s in self.s.iter().filter(|s| s.shown) {
            unsafe {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                let _ = SetWindowPos(s.hwnd, Some(self.level()), 0, 0, 0, 0, flags);
            }
        }
    }

    fn hide(&mut self, k: K) {
        let s = &mut self.s[k.i()];
        if s.shown {
            s.shown = false;
            s.hits.clear();
            s.leaving = self.motion;
            if !s.leaving {
                self.vanish(k);
            }
        }
    }

    /// Tira da tela na hora, sem animação.
    fn vanish(&mut self, k: K) {
        let s = &mut self.s[k.i()];
        (s.shown, s.leaving) = (false, false);
        s.hits.clear();
        unsafe {
            let _ = ShowWindow(s.hwnd, SW_HIDE);
        }
        s.at_films.clear();
        for (_, (t, _)) in s.films.drain() {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
        }
    }

    /// Barra e mostrador entram deslizando de trás da borda da tela.
    fn pose(&mut self, k: K) {
        if k == K::Switch {
            let s = &self.s[k.i()];
            let seen = s.seen();
            if let Some(t) = &s.t {
                self.g.pose(t, seen, 0.0);
            }
            return self.place_thumbs(k, seen);
        }
        let s = &self.s[k.i()];
        if let (false, Some(t)) = (k.floats(), &s.t) {
            // entra freando; sai acelerando
            let e = if s.leaving { s.enter * s.enter * (3.0 - 2.0 * s.enter) } else { 1.0 - (1.0 - s.enter).powi(3) };
            self.g.pose(t, 1.0, -((1.0 - e) * BAR_H * self.mon(k).scale).round());
        }
    }

    /// Troca o conteúdo de um painel aberto: o novo entra deslizando de um lado.
    fn slide_in(&mut self, k: K, dx: f32) {
        let s = &mut self.s[k.i()];
        if self.motion && s.shown {
            (s.slide, s.enter) = ((dx, 0.0), s.enter.min(0.3));
            s.tw.clear();
        }
    }

    pub fn shown(&self, k: K) -> bool {
        self.s[k.i()].shown
    }

    /// Pede redesenho. Barra e mostrador mostram o mesmo em todos os monitores.
    fn dirty(&mut self, k: K) {
        for (i, s) in self.s.iter_mut().enumerate() {
            if K::of(i) == k || matches!((K::of(i), k), (K::Bar(_), K::Bar(_)) | (K::Dial(_), K::Dial(_))) {
                s.dirty = true;
            }
        }
    }

    // ------------------------------------------------------------ desenho

    /// Roda um desenho sem alvo visível, só para saber o tamanho que ele pede.
    fn measure(&self, bar: bool, f: impl FnOnce(&mut Ui) -> f32) -> f32 {
        let mut out = 0.0;
        let mut ui = Ui::new(&self.g, &self.m, bar);
        let _ = self.g.offscreen(8, 8, 1.0, || out = f(&mut ui));
        out
    }

    fn measure_dial(&mut self, n: usize) {
        let m = &self.m;
        let screen = self.mons[n].size();
        let to = self.measure(true, |ui| {
            ui.screen = screen; // o player só entra aqui se não coube na barra desse monitor
            ui::dial::draw(ui, m, None, 1.0, DIAL_W, 2000.0).open_h
        });
        let m = &mut self.mons[n];
        m.dial_to = to;
        if !self.motion || m.open == 0.0 {
            m.dial_h = to;
        }
    }

    fn paint(&mut self, k: K) {
        if self.s[k.i()].dirty && !self.s[k.i()].leaving {
            match k {
                K::Panel => {
                    // numa fresta de nada: a altura é a mesma, e o que não se vê não é desenhado
                    self.s[k.i()].h = self.measure(false, |ui| ui::panels::draw(ui, &self.m, 4.0, 0.0));
                    self.fit(k);
                    let (tall, view) = (self.s[k.i()].h, self.s[k.i()].to.h);
                    let end = (tall - view).max(0.0);
                    self.scroll = self.scroll.clamp(0.0, end);
                    self.scroll_at = if self.motion { self.scroll_at.clamp(0.0, end) } else { self.scroll };
                    let w = &self.m.walls;
                    let near = tall - view - self.scroll < 700.0;
                    if self.m.panel == Panel::Papeis && near && w.more && !w.loading && w.items.len() < 600 {
                        self.load_walls(false);
                    }
                }
                K::Search => {
                    self.s[k.i()].h = self.measure(false, |ui| ui::search::draw(ui, &self.m, 2000.0));
                    self.fit(k);
                }
                K::Peek => {
                    let w = ui::peek::width(&self.g, &self.m, self.mon(k).size().0);
                    self.s[k.i()].h = self.measure(false, |ui| ui::peek::draw(ui, &self.m, w));
                    self.fit(k);
                }
                K::Dial(n) if self.mons[n].to > 0.0 => {
                    self.measure_dial(n);
                    self.fit(k);
                }
                _ => self.fit(k),
            }
        }
        if k.floats() {
            self.cut(k);
        }
        if matches!(k, K::Switch | K::Peek) {
            self.reels(k);
        }
        let (screen, scale) = (self.mon(k).size(), self.mon(k).scale);
        let at = self.want(k);
        let s = &mut self.s[k.i()];
        s.dirty = false;
        let Some(mut t) = s.t.take() else { return };
        let (w, h) = (s.rc.2 as u32, s.rc.3 as u32);
        let tw = std::mem::take(&mut s.tw);
        tw.begin();
        // A pele aparece logo, ainda do tamanho da pílula; o conteúdo vem um pouco depois.
        let ease = |v: f32| 1.0 - (1.0 - v.clamp(0.0, 1.0)).powi(3);
        let (skin, ink) = match s.leaving {
            true => ((s.enter * 2.2).min(1.0), ((s.enter - 0.35) / 0.65).clamp(0.0, 1.0)),
            false => ((s.enter * 6.0).min(1.0), ease((s.enter - 0.15) / 0.85)),
        };
        // as miniaturas são do Windows e não seguem a forma: só entram quando ela já chegou
        let film = ((s.enter - 0.55) / 0.45).clamp(0.0, 1.0);
        // o Alt+Tab é desenhado inteiro uma vez, e `pose` esmaece janela e miniaturas juntas
        let (skin, ink, film) = if k == K::Switch { (1.0, 1.0, 1.0) } else { (skin, ink, film) };
        let shape = s.shape.r();
        let shape = R { x: shape.x - s.win.x, y: shape.y - s.win.y, ..shape };
        // o conteúdo vai de carona no meio da forma
        let zoom = if k.floats() { (shape.w / s.to.w.max(1.0)).clamp(0.6, 1.03) } else { 1.0 };
        let off =
            (shape.x + (shape.w - s.to.w * zoom) / 2.0 + s.slide.0 * (1.0 - ink), shape.y + s.slide.1 * (1.0 - ink));
        let (body, win) = (s.to, s.win);
        // em pixels inteiros: quebrada, as letras pulariam de um em um e as imagens não
        let roll = (self.scroll_at * scale).round() / scale;

        let mut ui = Ui::new(&self.g, &self.m, matches!(k, K::Bar(_) | K::Dial(_)));
        (ui.mouse, ui.focus, ui.live, ui.down) =
            (s.mouse, s.focus, self.live || medir::AWAY.load(Relaxed), s.press.is_some());
        (ui.at, ui.screen) = (if k.floats() { (win.x, win.y) } else { (at.x, at.y) }, screen);
        (ui.bare, ui.veil) = (k.floats(), 1.0 - film);
        ui.tw = self.motion.then_some(&tw);
        let mut want = None;
        let g = &self.g;
        let done = g.paint(&mut t, w, h, scale, || match k {
            K::Bar(_) => ui::bar::draw(&mut ui, &self.m, at.w),
            K::Dial(n) => {
                let m = &self.mons[n];
                let hint = self
                    .over
                    .as_ref()
                    .filter(|o| self.m.cfg.nomes_no_centro && o.n == n && !o.name.is_empty())
                    .map(|o| o.name.as_str());
                let (open, wide) = (m.open.max(0.0), m.w.clamp(60.0, DIAL_W));
                let s = ui::dial::draw(&mut ui, &self.m, hint, open, wide, m.dial_h);
                want = Some(s.closed_w);
                ui.focus_ring();
            }
            _ => {
                g.fade(skin, || ui.surface(shape, 12.0));
                g.clip(shape.inset(1.0), || {
                    g.fade(skin * ink, || {
                        g.shift(off.0, off.1, || {
                            g.zoom(zoom, || {
                                match k {
                                    K::Panel => drop(ui::panels::draw(&mut ui, &self.m, body.h, roll)),
                                    K::Search => drop(ui::search::draw(&mut ui, &self.m, body.h)),
                                    K::Peek => drop(ui::peek::draw(&mut ui, &self.m, body.w)),
                                    _ => ui::switch::draw(&mut ui, &self.m, body.w, body.h, screen.0 * 0.92),
                                }
                                ui.windows();
                                ui.focus_ring();
                            })
                        })
                    })
                });
            }
        });
        let (hits, thumbs) = (std::mem::take(&mut ui.hits), std::mem::take(&mut ui.thumbs));
        drop(ui);
        let s = &mut self.s[k.i()];
        s.hits = if s.leaving { vec![] } else { hits };
        s.t = Some(t);
        if k.floats() {
            (s.off, s.zoom) = (off, zoom);
        }
        s.flow = tw.end();
        s.tw = tw;
        if let (Some(w), K::Dial(n)) = (want, k) {
            self.mons[n].want = w;
        }
        if matches!(k, K::Switch | K::Peek) {
            self.s[k.i()].at_films = thumbs;
            let film = if k == K::Switch { self.s[k.i()].seen() } else { film };
            self.place_thumbs(k, film);
        }
        if done.is_err() {
            self.recover();
        }
    }

    /// Driver reiniciou ou a placa sumiu: refaz tudo que vivia nela.
    pub fn recover(&mut self) {
        for s in &mut self.s {
            s.t = None;
        }
        let fresh = Gfx::new().and_then(|g| {
            for s in &mut self.s {
                s.t = Some(g.target(s.hwnd, 1, 1)?);
                (s.dirty, s.enter) = (s.shown, 1.0);
            }
            Ok(g)
        });
        match fresh {
            Ok(g) => {
                // trocando de driver, a placa some por uns segundos: até ela voltar, desenha o processador
                self.gpu_lost = if g.soft { self.gpu_lost.or(Some(Instant::now())) } else { None };
                self.g = g;
            }
            Err(_) => {
                self.s.iter_mut().for_each(|s| s.t = None);
                let since = *self.gpu_lost.get_or_insert_with(Instant::now);
                // melhor devolver a barra do Windows que ficar sem nenhuma
                self.quit |= since.elapsed() > Duration::from_secs(30);
            }
        }
    }

    /// Tenta de novo a placa que sumiu: sempre, enquanto nada desenha; por dois minutos, se o
    /// processador está cobrindo.
    fn gpu_back(&mut self) {
        let Some(since) = self.gpu_lost else { return };
        let blind = self.s.iter().any(|s| s.t.is_none());
        if !blind && since.elapsed() > Duration::from_secs(120) {
            self.gpu_lost = None;
        } else if blind || self.ticks.is_multiple_of(20) {
            self.recover();
        }
    }

    /// Liga as miniaturas das janelas desta superfície e anota o tamanho de cada uma.
    fn reels(&mut self, k: K) {
        if !self.live && !medir::AWAY.load(Relaxed) {
            return;
        }
        let list = if k == K::Peek { &self.m.peek.wins } else { &self.m.switch.wins };
        // o Windows guarda a última imagem das minimizadas; as que não têm voltam só o tamanho do título
        let want: HashMap<isize, bool> = list.iter().map(|w| (w.hwnd, w.min)).collect();
        let scale = self.mon(k).scale;
        let s = &mut self.s[k.i()];
        let dst = s.hwnd;
        s.films.retain(|h, t| {
            let on = want.contains_key(h);
            if !on {
                unsafe {
                    let _ = DwmUnregisterThumbnail(t.0);
                }
            }
            on
        });
        for (h, min) in want {
            unsafe {
                let id = match s.films.get(&h) {
                    // pergunta de novo só quando algo mudou, não a cada quadro
                    Some(_) if !s.dirty => continue,
                    Some(t) => t.0,
                    None => {
                        let Ok(t) = DwmRegisterThumbnail(dst, wins::hwnd(h)) else { continue };
                        s.films.insert(h, (t, None));
                        t
                    }
                };
                match DwmQueryThumbnailSourceSize(id) {
                    Ok(z) if z.cx > 0 && z.cy > if min { 60 } else { 0 } => {
                        self.m.sizes.insert(h, (z.cx as f32 / scale, z.cy as f32 / scale));
                    }
                    _ => drop(self.m.sizes.remove(&h)),
                }
            }
        }
        if self.m.sizes.len() > 500 {
            self.m.sizes.clear();
        }
    }

    fn place_thumbs(&mut self, k: K, film: f32) {
        let scale = self.mon(k).scale;
        let s = &mut self.s[k.i()];
        for (h, (t, last)) in &mut s.films {
            let at = s.at_films.iter().find(|x| x.0 == *h).map(|x| x.1);
            let rc = at.unwrap_or_default();
            let px = |v: f32, off: f32| ((off + v * s.zoom) * scale).round() as i32;
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT {
                    left: px(rc.x, s.off.0),
                    top: px(rc.y, s.off.1),
                    right: px(rc.right(), s.off.0),
                    bottom: px(rc.bottom(), s.off.1),
                },
                opacity: (film * 255.0) as u8,
                fVisible: at.is_some().into(),
                ..Default::default()
            };
            let new = (p.rcDestination, p.opacity, p.fVisible.as_bool());
            if last.replace(new) != Some(new) {
                unsafe {
                    let _ = DwmUpdateThumbnailProperties(*t, &p);
                }
            }
        }
    }

    // ------------------------------------------------------------ prévia

    /// Mostra o que está sob o mouse na barra, se nada mais estiver aberto.
    fn peek(&mut self) {
        let busy = [K::Panel, K::Search, K::Switch].iter().any(|k| self.shown(*k));
        let Some(o) = self.over.as_ref().filter(|_| !busy) else { return self.unpeek() };
        let (n, from) = (o.n, R { y: BAR_H + 4.0, h: 8.0, ..o.rc });
        let music = o.act == Act::Music;
        let new = Peek { music, name: o.name.clone(), key: o.key.clone(), wins: self.wins_of(&o.key) };
        if !music && new.wins.is_empty() && self.m.cfg.nomes_no_centro {
            return self.hide(K::Peek); // o nome já está no mostrador
        }
        self.go(n);
        if self.shown(K::Peek) {
            let dx = if from.x < self.s[K::Peek.i()].from.x { -20.0 } else { 20.0 };
            self.m.peek = new;
            self.slide_in(K::Peek, dx);
            self.s[K::Peek.i()].from = from;
            self.last_frame = Instant::now();
            self.dirty(K::Peek);
        } else {
            self.m.peek = new;
            self.s[K::Peek.i()].slide = (0.0, -6.0);
            self.origin = Some(from);
            self.show(K::Peek);
        }
    }

    fn unpeek(&mut self) {
        self.over_away = None;
        if let Some(o) = &mut self.over {
            o.due = None;
        }
        if self.pin() == Some(K::Peek) {
            self.unpin();
        }
        self.hide(K::Peek);
    }

    fn pin(&self) -> Option<K> {
        self.pinned.map(|p| p.0)
    }

    /// Prende aberto o que o usuário clicou. A janela passa a ter o foco: é perdendo ele que
    /// ela sabe que houve um clique fora ou uma troca de programa.
    fn pin_down(&mut self, k: K) {
        if self.pin() == Some(k) {
            return;
        }
        self.unpin();
        let fg = unsafe { GetForegroundWindow() };
        let ours = self.s.iter().any(|s| s.hwnd == fg);
        self.pinned = Some((k, if ours { 0 } else { fg.0 as isize }));
        if self.live {
            unsafe {
                let _ = SetForegroundWindow(self.s[k.i()].hwnd);
            }
        }
    }

    /// Solta, devolvendo o foco se ele ainda estiver aqui.
    fn unpin(&mut self) {
        let Some((k, back)) = self.pinned.take() else { return };
        unsafe {
            if self.live && back != 0 && GetForegroundWindow() == self.s[k.i()].hwnd {
                let _ = SetForegroundWindow(wins::hwnd(back));
            }
        }
    }

    /// Fecha o que estiver preso.
    fn let_go(&mut self) {
        match self.pin() {
            Some(K::Dial(n)) => self.set_dial(n, false),
            Some(_) => self.unpeek(),
            None => {}
        }
    }

    fn wins_of(&self, key: &str) -> Vec<Win> {
        let Some(a) = self.m.apps.iter().find(|a| a.key == key && !key.is_empty()) else { return vec![] };
        a.wins.iter().filter_map(|h| self.m.wins.iter().find(|w| w.hwnd == *h).cloned()).collect()
    }

    /// O mouse está na barra, ou na música dentro do mostrador fechado.
    fn over_bar(&mut self, k: K, at: (f32, f32)) {
        let (K::Bar(n) | K::Dial(n)) = k else { return };
        let hit = self.hit_at(k, at).map(|h| (h.act.clone(), h.name.clone(), h.r));
        // os botões do player são parte dele: o painel não fecha ao passar por eles
        let hit = hit.map(|h| match h.0 {
            Act::Music | Act::Media(_) => {
                let whole = self.s[k.i()].hits.iter().find(|h| h.act == Act::Music).map_or(h.2, |h| h.r);
                (Act::Music, String::new(), whole)
            }
            _ => h,
        });
        // no mostrador só a música tem prévia, e o lugar dela conta a partir da beirada da tela
        let dx = if k == K::Dial(n) { (self.mons[n].size().0 - DIAL_W) / 2.0 } else { 0.0 };
        let hit = hit.filter(|h| k == K::Bar(n) || h.0 == Act::Music);
        let (hit, at) = (hit.map(|h| (h.0, h.1, R { x: h.2.x + dx, ..h.2 })), (at.0 + dx, at.1));
        if self.pin() == Some(K::Peek) {
            return; // preso por um clique: passar o mouse por outro item não o troca
        }
        let Some((act, name, rc)) = hit else {
            self.over_away.get_or_insert_with(Instant::now);
            return self.wake(230);
        };
        self.over_away = None;
        // CPU e memória abrem o mesmo painel: a ação sozinha não diz em qual item o mouse está
        if self.over.as_ref().is_some_and(|o| o.n == n && o.act == act && (o.name == name || o.rc.has(at))) {
            return;
        }
        let key = match &act {
            Act::App(i) => self.m.apps.get(*i).map(|a| a.key.clone()).unwrap_or_default(),
            _ => String::new(),
        };
        self.over = Some(Over { n, act, name, key, rc, due: Some(Instant::now() + Duration::from_millis(380)) });
        if self.m.cfg.nomes_no_centro {
            self.dirty(DIAL);
        }
        if self.shown(K::Peek) {
            // já aberta: passa direto para o vizinho, sem repetir a entrada quando a hora chegar
            if let Some(o) = &mut self.over {
                o.due = None;
            }
            self.peek();
        } else {
            self.wake(390);
        }
    }

    /// Um tique extra, para não esperar o próximo de meio segundo.
    fn wake(&self, ms: u32) {
        unsafe { SetTimer(Some(self.s[0].hwnd), 3, ms, None) };
    }

    // ------------------------------------------------------------ laço

    /// Uma volta do laço: espera, trata o que chegou, anima e redesenha.
    pub fn turn(&mut self, max_wait: Duration) {
        let moving = self.animate();
        let beat = self.beats();
        let max_wait = if beat { max_wait.min(BEAT) } else { max_wait };
        unsafe {
            let idle = QUEUE.with_borrow(|q| q.is_empty());
            if idle && !moving && !self.s.iter().any(|s| s.shown && (s.dirty || s.flow)) {
                caixa::step(caixa::PARADO);
                MsgWaitForMultipleObjectsEx(None, max_wait.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                // a espera não é tempo de animação: o primeiro quadro anda um passo, sem salto
                self.last_frame = Instant::now() - Duration::from_secs_f32(ritmo::periodo());
            }
            caixa::step(caixa::AVISOS);
            // uma enxurrada de avisos não segura o quadro: o resto fica para a próxima volta
            let began = Instant::now();
            let mut m = MSG::default();
            while began.elapsed() < PUMP && PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                // Nunca pedimos WM_QUIT a nós mesmos: se chegou, foi outro programa.
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        let began = Instant::now();
        while let Some(e) = QUEUE.with_borrow_mut(|q| q.pop_front()) {
            self.on(e.0, e.1, e.2, e.3);
            if began.elapsed() > PUMP {
                break;
            }
        }
        self.fresh();
        if beat && self.beat_at.elapsed() >= BEAT {
            self.beat();
        }
        let see = self.m.panel == Panel::Spotify && self.shown(K::Panel) || self.near_spotify();
        if see != self.sees_spotify {
            self.sees_spotify = see;
            if self.live {
                let _ = self.svc.spotify.send(crate::spotify::Cmd::Olhar(see));
            }
        }
        let watch = self.live && matches!(self.m.panel, Panel::Sistema(_)) && self.shown(K::Panel);
        if sonda::WATCH.swap(watch, Relaxed) != watch && watch {
            sonda::wake();
        }
        caixa::step(caixa::DESENHO);
        let began = Instant::now();
        for k in self.all() {
            let s = &self.s[k.i()];
            if (s.shown || s.leaving && k.floats()) && (s.dirty || s.flow) {
                self.paint(k);
            }
        }
        let spent = began.elapsed();
        if medir::AWAY.load(Relaxed) && moving {
            let gap = self.quadro.elapsed().as_secs_f32() * 1000.0;
            medir::QUADROS
                .with_borrow_mut(|q| q.push((if q.is_empty() { 0.0 } else { gap }, spent.as_secs_f32() * 1000.0)));
        }
        self.quadro = Instant::now();
        if moving || self.s.iter().any(|s| s.shown && s.flow) {
            caixa::step(caixa::TELA);
            let on = |k: &K| {
                let s = &self.s[k.i()];
                s.shown && (s.flow || s.enter < 1.0) || s.leaving
            };
            let at: Vec<RECT> = self.all().into_iter().filter(on).map(|k| self.mon(k).rc).collect();
            ritmo::espera(&at); // um quadro por atualização do monitor
        }
        caixa::step(caixa::PARADO);
        self.time(moving, spent);
    }

    fn time(&mut self, moving: bool, spent: Duration) {
        let open: Vec<K> = FLOATS.into_iter().filter(|k| self.shown(*k)).collect();
        let Some((n, last, worst, paint)) = &mut self.tempo else { return };
        if moving {
            if *n > 0 {
                *worst = (*worst).max(last.elapsed());
            }
            (*n, *last, *paint) = (*n + 1, Instant::now(), *paint + spent);
        } else if *n > 3 {
            let ms = |d: Duration| d.as_secs_f32() * 1000.0;
            eprintln!(
                "{open:?}: {n} quadros, pior {:.1} ms, desenho {:.2} ms por quadro",
                ms(*worst),
                ms(*paint) / *n as f32
            );
            (*n, *worst, *paint) = (0, Duration::ZERO, Duration::ZERO);
        } else {
            (*n, *worst, *paint) = (0, Duration::ZERO, Duration::ZERO);
        }
    }

    /// As barras do player têm para que se mexer?
    fn beats(&self) -> bool {
        let on = self.motion
            && self.m.media.as_ref().is_some_and(|m| m.playing || self.m.beat != [0.0; 3])
            && (0..self.mons.len()).any(|n| self.has_player(n) || self.has_song(n));
        services::LISTEN.store(on, Relaxed);
        on
    }

    fn has_player(&self, n: usize) -> bool {
        self.shown(K::Bar(n)) && !self.mons[n].hidden && ui::player::room(&self.m, self.mons[n].size().0).is_some()
    }

    /// A música está na pílula da hora deste monitor, e ela está fechada e à vista?
    fn has_song(&self, n: usize) -> bool {
        let m = &self.mons[n];
        self.shown(K::Dial(n)) && !m.hidden && m.open == 0.0 && ui::player::center(&self.m, m.size().0)
    }

    /// Um passo das barras: 30 por segundo bastam e poupam a placa de vídeo.
    fn beat(&mut self) {
        self.beat_at = Instant::now();
        let v = f32::from_bits(services::LEVEL.load(Relaxed)).clamp(0.0, 1.0);
        let v = if self.m.media.as_ref().is_some_and(|m| m.playing) { v } else { 0.0 };
        let to = height(v, &mut self.loud);
        let old = self.m.beat;
        let ease = |x: f32, to: f32| {
            let x = x + (to - x) * if to > x { 0.48 } else { 0.22 };
            if (x - to).abs() < 0.01 { to } else { x }
        };
        self.m.beat = [ease(old[0], to), ease(old[1], old[0]), ease(old[2], old[1])];
        // só redesenha a barra quando alguma barrinha anda pelo menos meio ponto na tela
        let step = |v: [f32; 3]| v.map(|x| (x * 42.0).round() as i32);
        if step(self.m.beat) != self.beat_seen {
            self.beat_seen = step(self.m.beat);
            for n in 0..self.mons.len() {
                if self.has_player(n) {
                    self.s[K::Bar(n).i()].flow = true; // só redesenha: nada mudou de tamanho
                }
                if self.has_song(n) {
                    self.s[K::Dial(n).i()].flow = true;
                }
            }
        }
    }

    fn seek(&mut self, t: f32, tell: bool) {
        let Some(m) = &mut self.m.media else { return };
        (m.pos, m.at) = (t.clamp(0.0, m.dur.max(0.0)), Instant::now());
        self.seek_ask = Some(Instant::now());
        if tell && self.live {
            let _ = self.svc.media.send(MediaCmd::Seek(t));
        }
        self.dirty(K::Peek);
        self.dirty(DIAL);
    }

    fn animate(&mut self) -> bool {
        let dt = ritmo::passo(self.last_frame.elapsed().as_secs_f32().min(0.05));
        self.last_frame = Instant::now();
        let mut moving = false;
        // com letra o tamanho muda a cada verso: cresce e encolhe liso, sem tranco
        let verse = self.m.media.as_ref().is_some_and(|m| m.playing) && self.m.lyric_at().is_some();
        for n in 0..self.mons.len() {
            let (m, i) = (&mut self.mons[n], K::Dial(n).i());
            if !self.motion {
                let was = (m.open, m.w);
                (m.open, m.w) = (m.to, m.want);
                self.s[i].dirty |= was != (m.open, m.w);
                continue;
            }
            // abre com um tranco de estilingue; fecha sem quicar
            let (w, z) = if m.to > 0.0 { (19.0, 0.74) } else { (24.0, 1.0) };
            let a = ui::spring(&mut m.open, &mut m.open_v, m.to, w, z, dt, 0.003);
            let (w, z) = if verse { (24.0, 1.0) } else { (23.0, 0.68) };
            let b = ui::spring(&mut m.w, &mut m.w_v, m.want, w, z, dt, 0.4);
            if (a || b) && self.s[i].shown {
                // no começo e no fim a janela muda de tamanho; no meio, só o desenho
                self.s[i].dirty |= a && (m.open == m.to || m.open < 0.1);
                self.s[i].flow = true;
                moving = true;
            }
        }
        for n in 0..self.mons.len() {
            let m = &mut self.mons[n];
            if m.dial_h == m.dial_to {
                continue;
            }
            let h = m.dial_h + (m.dial_to - m.dial_h) * (1.0 - (-dt * 16.0).exp());
            m.dial_h = if (h - m.dial_to).abs() < 0.5 { m.dial_to } else { h };
            if m.open > 0.0 {
                self.s[K::Dial(n).i()].flow = true;
                moving = true;
            }
        }
        let mut at = self.scroll_at;
        if self.shown(K::Panel) && at != self.scroll {
            // mola sem quique: outro clique da roda soma embalo, em vez de dar um tranco
            ui::spring(&mut at, &mut self.scroll_v, self.scroll, 27.0, 1.0, dt, 0.25);
            let s = &self.s[K::Panel.i()];
            self.scroll_at = at.clamp(0.0, (s.h - s.to.h).max(self.scroll));
            self.s[K::Panel.i()].flow = true;
            moving = true;
        }
        if let Some((from, to, t)) = self.skins.take() {
            let t = t + dt / 0.35;
            self.m.skin = if t < 1.0 { from.mix(to, t) } else { to };
            self.skins = (t < 1.0).then_some((from, to, t));
            self.s.iter_mut().for_each(|s| s.flow = true);
            moving = true;
        }
        for k in self.all() {
            let (into, out) = match k {
                K::Panel => (0.28, 0.17),
                K::Search => (0.28, 0.16),
                K::Switch => (0.12, 0.08),
                K::Peek => (0.18, 0.11),
                K::Bar(_) | K::Dial(_) => (0.38, 0.20),
            };
            let s = &mut self.s[k.i()];
            if !s.shown && !s.leaving {
                continue;
            }
            if k.floats() {
                let (goal, w, z) = match (s.leaving, k) {
                    (true, _) => (s.from, 27.0, 1.0),
                    (_, K::Switch) => (s.to, 40.0, 0.78),
                    (_, K::Peek) => (s.to, 30.0, 0.85),
                    _ => (s.to, 21.0, 0.76),
                };
                if s.shape.step(goal, dt, w, z) {
                    s.flow = true;
                    moving = true;
                }
            }
            if s.leaving {
                s.enter -= dt / out;
                if s.enter <= 0.0 {
                    s.enter = 0.0;
                    self.vanish(k);
                    continue;
                }
            } else if s.enter < 1.0 {
                s.enter = (s.enter + dt / into).min(1.0);
            } else {
                continue;
            }
            s.flow |= k.floats() && k != K::Switch; // o Alt+Tab esmaece na placa, sem redesenhar
            moving = true;
            self.pose(k);
        }
        moving
    }

    /// Ponto do conteúdo de uma janela no formato das mensagens de mouse.
    fn lp(&self, k: K, x: f32, y: f32) -> isize {
        let (scale, off, zoom) = (self.mon(k).scale, self.s[k.i()].off, self.s[k.i()].zoom);
        let (x, y) = (((x * zoom + off.0) * scale) as i32, ((y * zoom + off.1) * scale) as i32);
        ((y << 16) | (x & 0xFFFF)) as isize
    }

    // ------------------------------------------------------------ eventos

    pub fn on(&mut self, h: isize, msg: u32, w: usize, l: isize) {
        caixa::heard(msg);
        let k = self.all().into_iter().find(|k| self.s[k.i()].hwnd.0 as isize == h);
        let input = (WM_KEYFIRST..=WM_KEYLAST).contains(&msg) || (WM_MOUSEFIRST..=WM_MOUSELAST).contains(&msg);
        if input && k.is_some_and(|k| !self.shown(k)) {
            return; // ainda se vê, mas já está fechando
        }
        let one = (1.0, (0.0, 0.0), 1.0);
        let (scale, off, zoom) = k.map_or(one, |k| (self.mon(k).scale, self.s[k.i()].off, self.s[k.i()].zoom));
        let at = |v: i16, off: f32| (v as f32 / scale - off) / zoom;
        let at = (at(l as i16, off.0), at((l >> 16) as i16, off.1));
        match (msg, k) {
            (WM_SVC, _) => {
                while let Ok(m) = self.rx.try_recv() {
                    // no teste, a música que estiver tocando no PC não entra na conta
                    if self.live || !matches!(m, Msg::Media(_)) {
                        self.news(m);
                    }
                }
            }
            (WM_TIMER, _) => self.tick(),
            (WM_FOREGROUND, _) => {
                if self.live {
                    self.check_film();
                }
                self.refresh_windows();
                self.check_fullscreen();
                if let Some(k) = self.pin().filter(|_| self.live) {
                    self.on(self.s[k.i()].hwnd.0 as isize, WM_ACTIVATE, 0, 0);
                }
                if self.guest.is_some() && !self.hosting() {
                    self.guest = None;
                    if self.shown(K::Panel) && unsafe { GetForegroundWindow() } != self.s[K::Panel.i()].hwnd {
                        self.hide(K::Panel);
                    }
                }
            }
            (WM_LAUNCHER, _) => {
                if !self.shown(K::Search) {
                    self.go(self.under_mouse());
                }
                self.toggle_search()
            }
            (WM_SWITCH, _) => self.switching(w),
            (WM_SWITCH_KEY, _) => {
                self.keyed = (Instant::now(), None);
                if self.m.switch.q.chars().count() > 60 && w != 8 {
                    return;
                }
                if w == 8 {
                    self.m.switch.q.pop();
                } else if let Some(c) = char::from_u32(unsafe { MapVirtualKeyW(w as u32, MAPVK_VK_TO_CHAR) } & 0x7FFF)
                    && !c.is_control()
                {
                    self.m.switch.q.extend(c.to_lowercase());
                }
                self.m.switch.sel = 0;
                self.dirty(K::Switch);
            }
            (WM_DISPLAYCHANGE, Some(K::Bar(0))) => {
                self.place();
                self.reserve();
            }
            (WM_SETTINGCHANGE, Some(K::Bar(0))) => {
                self.m.dark = services::is_dark();
                let _ = self.svc.load.send(LoadCmd::Wallpaper);
            }
            (WM_TASKBAR, Some(K::Bar(0))) if self.live => {
                // O Explorer reiniciou e trouxe a barra dele de volta.
                self.reserve();
                self.apply_config();
                crate::alvo::again();
            }
            (WM_APPBAR, _) => self.check_fullscreen(),
            (WM_CLOSE, Some(K::Panel | K::Search)) => self.dismiss(),
            (WM_ACTIVATE, Some(k)) if w & 0xFFFF == 0 && self.live && self.pin() == Some(k) => {
                if unsafe { GetForegroundWindow() } != self.s[k.i()].hwnd {
                    self.pinned = None; // o foco já foi para onde o usuário quis
                    match k {
                        K::Dial(n) => self.set_dial(n, false),
                        _ => self.unpeek(),
                    }
                }
            }
            (WM_ACTIVATE, Some(K::Search)) if w & 0xFFFF != 0 => {
                self.m.search.deaf = false;
                self.dirty(K::Search);
            }
            (WM_ACTIVATE, Some(k @ (K::Panel | K::Search))) if w & 0xFFFF == 0 && self.live => {
                // Aviso atrasado: ao trocar de painel, a mesma janela já voltou para a frente.
                if unsafe { GetForegroundWindow() } == self.s[k.i()].hwnd || !self.shown(k) {
                    return;
                }
                if k == K::Panel && self.hosting() {
                    return;
                }
                self.came_from = 0; // o foco já foi para outro lugar por escolha do usuário
                self.commit_input(false);
                self.hide(k);
            }
            (WM_MOUSEMOVE, Some(k)) => self.mouse_move(k, at),
            (WM_MOUSELEAVE, Some(k)) => {
                self.s[k.i()].mouse = None;
                self.s[k.i()].dirty = true;
                if let K::Dial(n) = k {
                    self.mons[n].stale = false;
                    (self.mons[n].hover, self.mons[n].away) = (None, Some(Instant::now()));
                    unsafe { SetTimer(Some(self.s[0].hwnd), 2, 310, None) };
                }
                if let K::Bar(_) | K::Dial(_) | K::Peek = k {
                    self.over_away.get_or_insert_with(Instant::now);
                    self.wake(230);
                }
            }
            (WM_LBUTTONDOWN, Some(k)) => {
                // clicar no player ou no mostrador aberto, mesmo num vão, prende; no vazio da barra, solta
                match k {
                    K::Peek if self.shown(k) && self.m.peek.music => self.pin_down(k),
                    K::Dial(n) if self.mons[n].to > 0.0 => self.pin_down(k),
                    K::Bar(_) if self.hit_at(k, at).is_none() => self.let_go(),
                    _ => {}
                }
                let Some(act) = self.hit_at(k, at).map(|h| h.act.clone()) else { return };
                unsafe { SetCapture(self.s[k.i()].hwnd) };
                self.s[k.i()].press = Some((act.clone(), at));
                self.s[k.i()].dirty = true;
                self.s[k.i()].focus = None;
                if act.slides() {
                    let had = self.m.edit.from;
                    self.slide(k, &act, at.0);
                    let shift = self.held(VK_SHIFT);
                    self.m.edit.from = if act == Act::Text && !shift { self.m.edit.at } else { had };
                }
            }
            (WM_LBUTTONUP, Some(k)) => {
                let Some((act, _)) = self.s[k.i()].press.take() else { return };
                self.s[k.i()].dirty = true;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if act.slides() {
                    if act == Act::Seek {
                        let f = self.frac(k, &act, at.0);
                        if let Some(d) = self.m.media.as_ref().map(|m| m.dur) {
                            self.seek(d * f, true);
                        }
                    }
                } else if self.hit_at(k, at).is_some_and(|h| h.act == act) {
                    self.act(k, act);
                }
            }
            (WM_RBUTTONUP, Some(k)) if let Some(Act::Icon(h, id)) = self.hit_at(k, at).map(|h| h.act.clone()) => {
                self.unpeek();
                self.icon(h, id, crate::tray::Click::Right);
            }
            (WM_RBUTTONUP, Some(K::Search))
                if let Some(Act::Found(i)) = self.hit_at(K::Search, at).map(|h| h.act.clone()) =>
            {
                match self.m.search.found.get(i).map(|f| &f.act) {
                    Some(Do::Open(_)) => self.reveal(i),
                    _ => self.act(K::Search, Act::PinFound(i)),
                }
            }
            (WM_RBUTTONUP, Some(k)) if let Some(a @ Act::Proc(_)) = self.hit_at(k, at).map(|h| h.act.clone()) => {
                self.act(k, a);
            }
            (WM_RBUTTONUP, Some(k @ K::Bar(_))) if self.hit_at(k, at).is_some_and(|h| h.act == Act::Desktop) => {
                self.came_from = 0;
                self.dismiss();
                self.stowed.clear();
                if self.live {
                    wins::desktop();
                }
            }
            (WM_RBUTTONUP, Some(k @ K::Bar(n))) => {
                let hit = self.hit_at(k, at).map(|h| (h.act.clone(), h.r));
                self.go(n);
                self.origin = hit.as_ref().map(|h| h.1);
                match hit {
                    Some((Act::App(i), rc)) => {
                        if let Some(a) = self.m.apps.get(i) {
                            let p = Panel::App(a.key.clone());
                            self.open_panel(p, rc.x + rc.w / 2.0);
                        }
                    }
                    // como o botão direito no Iniciar do Windows
                    _ => self.open_panel(Panel::Atalhos, at.0),
                }
                self.origin = None;
            }
            (WM_MBUTTONUP, Some(k @ K::Bar(_))) => {
                if let Some(Act::App(i)) = self.hit_at(k, at).map(|h| h.act.clone())
                    && let Some(key) = self.m.apps.get(i).map(|a| a.key.clone())
                {
                    self.act(k, Act::NewWindow(key));
                }
            }
            (WM_MOUSEWHEEL, Some(k)) => {
                let d = (w >> 16) as i16 as f32 / 120.0;
                match k {
                    K::Panel => {
                        let walls = self.m.panel == Panel::Papeis;
                        let end = (self.s[k.i()].h - self.s[k.i()].to.h).max(0.0);
                        self.scroll = (self.scroll - d * if walls { 140.0 } else { 60.0 }).clamp(0.0, end);
                        // rolar não muda o tamanho de nada; só perto do fim a galeria busca mais
                        if walls && end - self.scroll < 700.0 {
                            self.dirty(k);
                        }
                        self.s[k.i()].flow = true;
                    }
                    // em cima do player, só a música; no resto da barra, o PC todo
                    K::Bar(_) | K::Peek if self.on_music(k) => self.step_music(d * 0.04),
                    K::Dial(n) if self.mons[n].to == 0.0 && self.hits_media(k) => self.step_music(d * 0.04),
                    K::Bar(_) | K::Dial(_) => self.set_volume(self.m.vol + d * 0.02),
                    _ => {}
                }
            }
            (WM_CHAR, Some(k)) => self.typed(k, w as u32),
            // Enter segurado se repete sozinho e confirmaria “Desligar” sem ninguém querer.
            // Só vale onde há esse risco: quando a janela fecha no Enter, o "soltar" vai para outro
            // programa e o próximo Enter, legítimo, também chega marcado como repetido.
            (WM_KEYDOWN, Some(k))
                if w == VK_RETURN.0 as usize
                    && l & (1 << 30) != 0
                    && (k != K::Search || self.m.search.confirm || self.m.search.q.trim().is_empty()) => {}
            (WM_KEYDOWN, Some(k)) => self.key(k, VIRTUAL_KEY(w as u16)),
            (WM_DROPPED, _) => self.dropped(DROPS.take()),
            _ => {}
        }
    }

    fn hit_at(&self, k: K, at: (f32, f32)) -> Option<&Hit> {
        // o último desenhado está por cima
        self.s[k.i()].hits.iter().rev().find(|h| h.has(at))
    }

    fn mouse_move(&mut self, k: K, at: (f32, f32)) {
        self.s[k.i()].mouse = Some(at);
        // nestes, passar o mouse só acende: não há o que medir de novo
        let still = k == K::Panel && matches!(self.m.panel, Panel::Papeis | Panel::Temas | Panel::Config);
        if still {
            self.s[k.i()].flow = true;
        } else {
            self.s[k.i()].dirty = true;
        }
        if let Some((act, from)) = self.s[k.i()].press.clone() {
            if act.slides() {
                self.slide(k, &act, at.0);
            } else if let Act::Stash(i) = act
                && (at.0 - from.0).hypot(at.1 - from.1) > 6.0
            {
                self.s[k.i()].press = None;
                self.drag_out(i);
            }
            return;
        }
        match k {
            K::Dial(n) if self.mons[n].to == 0.0 => {
                let free = !self.mons[n].stale && !FLOATS.iter().any(|k| *k != K::Peek && self.shown(*k));
                // nos botões da música o mostrador fica fechado: abrir os tiraria de baixo do mouse
                // na música quem desce é o player, e não o calendário
                let music = |a: &Act| matches!(a, Act::Media(_) | Act::Music);
                let inside = free && self.hit_at(k, at).is_some_and(|h| !music(&h.act));
                if !inside {
                    self.mons[n].hover = None;
                } else if self.mons[n].hover.is_none() {
                    self.mons[n].hover = Some(Instant::now());
                    // acorda o laço para abrir na hora certa, sem esperar o próximo tique
                    unsafe { SetTimer(Some(self.s[0].hwnd), 2, 410, None) };
                }
                self.mons[n].away = None;
                self.over_bar(k, at);
            }
            K::Dial(n) => self.mons[n].away = None,
            K::Bar(_) => self.over_bar(k, at),
            K::Peek => self.over_away = None,
            // parado onde a lista abriu, o mouse não escolhe nada: quem digita manda
            K::Search if !self.mouse_leads(at, 14.0) => self.s[k.i()].mouse = None,
            K::Switch if !self.mouse_leads(at, 48.0) => {}
            K::Search | K::Switch => {
                if let Some(Act::Found(i) | Act::Switch(i)) = self.hit_at(k, at).map(|h| h.act.clone()) {
                    if k == K::Search {
                        self.m.search.confirm &= self.m.search.sel == i;
                        self.m.search.sel = i;
                    } else {
                        self.m.switch.sel = i;
                    }
                }
            }
            K::Panel => {}
        }
    }

    /// No Alt+Tab e na busca o teclado manda: uma esbarrada no mouse não troca a janela escolhida. Ele só
    /// assume depois de um respiro sem teclas e de um movimento de verdade, até a próxima tecla.
    fn mouse_leads(&mut self, at: (f32, f32), far: f32) -> bool {
        let (key, from) = &mut self.keyed;
        if key.elapsed() < Duration::from_millis(250) {
            *from = Some(at);
            return false;
        }
        let f = from.get_or_insert(at);
        if (at.0 - f.0).hypot(at.1 - f.1) < far {
            return false;
        }
        *from = Some((f32::MIN, f32::MIN)); // já assumiu: segue o mouse
        true
    }

    /// Uma tecla na busca tira a vez do mouse, até ele andar de verdade.
    fn keys_lead(&mut self) {
        self.keyed = (Instant::now(), None);
        self.s[K::Search.i()].mouse = None;
    }

    fn frac(&self, k: K, act: &Act, x: f32) -> f32 {
        let hit = self.s[k.i()].hits.iter().find(|h| h.act == *act);
        hit.map(|h| ((x - h.r.x) / h.r.w).clamp(0.0, 1.0)).unwrap_or(0.0)
    }

    fn slide(&mut self, k: K, act: &Act, x: f32) {
        let f = self.frac(k, act, x);
        match act {
            Act::Volume => self.set_volume(f),
            Act::MusicVol => self.set_music(f, false),
            Act::Text => {
                let Some(rc) = self.s[k.i()].hits.iter().find(|h| h.act == Act::Text).map(|h| h.r) else { return };
                let (s, size) = if k == K::Search { (&self.m.search.q, 20.0) } else { (&self.m.typed, 14.0) };
                self.m.edit.at = ui::text_at(&self.g, s, &self.m.edit, rc, txt(size), x);
            }
            Act::VivoVol => {
                self.tune(|v| v.volume = (f * 100.0).round() as u32);
                self.unsaved = true;
            }
            Act::Bright => {
                self.m.bright = Some(f);
                if self.live {
                    let _ = self.svc.bright.send(f);
                }
            }
            Act::Seek => {
                let dur = self.m.media.as_ref().map_or(0.0, |m| m.dur);
                self.seek(dur * f, false);
            }
            _ => {}
        }
        self.dirty(k);
    }

    /// O mouse está na plaqueta do player ou no que desce dela, e dá para mudar o volume dele?
    /// O mostrador fechado está com os botões da música?
    fn hits_media(&self, k: K) -> bool {
        self.m.music_vol.is_some() && self.s[k.i()].hits.iter().any(|h| matches!(h.act, Act::Media(_)))
    }

    fn on_music(&self, k: K) -> bool {
        self.m.music_vol.is_some() && if k == K::Peek { self.m.peek.music } else { self.over_music(k) }
    }

    fn over_music(&self, k: K) -> bool {
        let mine = |a: &Act| matches!(a, Act::Music | Act::Media(_));
        self.s[k.i()].mouse.and_then(|at| self.hit_at(k, at)).is_some_and(|h| mine(&h.act))
    }

    /// Alguém vai mexer na música do Spotify ligado? Só então vale perguntar o volume dele.
    fn near_spotify(&self) -> bool {
        self.m.spotify.fase == crate::spotify::Fase::Dentro
            && self.m.media.is_some()
            && crate::services::is_spotify()
            && (self.shown(K::Peek) && self.m.peek.music
                || (0..self.mons.len()).any(|n| self.over_music(K::Bar(n)) || self.over_music(K::Dial(n))))
    }

    /// O volume do próprio Spotify, quando a conta ligada deixa mexer nele.
    fn spotify_vol(&self) -> Option<f32> {
        self.m.spotify.volume.filter(|_| !self.m.spotify.aqui && crate::services::is_spotify())
    }

    /// O volume que se ouve. Com a conta ligada é o do Spotify, descontado o que o misturador do
    /// Windows ainda baixa por cima.
    fn blend(&mut self) {
        if self.m.spotify.aqui || self.vol_ask.is_some_and(|a| a.1.elapsed() < Duration::from_secs(3)) {
            return;
        }
        let to = match self.spotify_vol() {
            Some(v) => {
                let (k, mute) = self.mix.unwrap_or((1.0, false));
                Some(((v * k * 100.0).round() / 100.0, mute))
            }
            None => self.mix,
        };
        if to != self.m.music_vol {
            self.m.music_vol = to;
            self.dirty(K::Peek);
        }
    }

    /// O Spotify respondeu ao volume pedido: o misturador volta ao máximo, para os dois não se somarem.
    /// Se ele negou, o pedido vale no misturador.
    fn vol_done(&mut self) {
        let Some((want, _)) = self.vol_ask else { return };
        let to = match self.m.spotify.volume {
            Some(v) if (v - want).abs() < 0.011 => 1.0,
            Some(_) => return, // resposta de antes do pedido
            None => want,
        };
        self.vol_ask = None;
        if self.mix.is_some_and(|m| m != (to, false)) {
            self.mix = Some((to, false));
            if self.live {
                let _ = self.svc.audio.send(AudioCmd::Music(to, false));
            }
        }
    }

    /// Um passo a partir do que se ouve: aumentar no mudo volta baixinho, sem susto.
    fn step_music(&mut self, d: f32) {
        let Some((v, mute)) = self.m.music_vol else { return };
        let v = if mute { 0.0 } else { v };
        if !(mute && d <= 0.0) {
            self.set_music(v + d, false);
        }
    }

    fn set_music(&mut self, v: f32, mute: bool) {
        if self.m.music_vol.is_none() {
            return;
        }
        let v = v.clamp(0.0, 1.0);
        let was = self.m.music_vol.replace((v, mute));
        if self.live && self.m.spotify.aqui {
            let _ = self.svc.spotify.send(crate::spotify::Cmd::Volume(if mute { 0.0 } else { v }));
        } else if self.spotify_vol().is_some() && self.mix.is_some() && was.is_some_and(|w| w.0 == v && w.1 != mute) {
            // só o mudo: fica no misturador, e o volume do Spotify não se perde
            let (k, _) = self.mix.unwrap_or_default();
            self.mix = Some((k, mute));
            if self.live {
                let _ = self.svc.audio.send(AudioCmd::Music(k, mute));
            }
        } else if self.spotify_vol().is_some() {
            let v = if mute { 0.0 } else { v };
            self.vol_ask = Some((v, Instant::now()));
            if self.live {
                let _ = self.svc.spotify.send(crate::spotify::Cmd::Volume(v));
            }
        } else if self.live {
            let _ = self.svc.audio.send(AudioCmd::Music(v, mute));
        }
        self.dirty(K::Peek);
    }

    fn set_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        (self.m.vol, self.m.mute) = (v, false);
        if self.live {
            let _ = self.svc.audio.send(AudioCmd::Set(v));
        }
        if !self.shown(K::Panel) {
            self.flash(Flash::Volume);
        }
        self.dirty(BAR);
    }

    fn flash(&mut self, f: Flash) {
        // Um código esperando para ser copiado não some por causa do volume.
        if let Some((Flash::Code(_), at)) = &self.m.flash
            && at.elapsed().as_secs() < 45
            && !matches!(f, Flash::Code(_) | Flash::Copied)
        {
            return;
        }
        self.m.flash = Some((f, Instant::now()));
        self.dirty(DIAL);
    }

    // ------------------------------------------------------------ teclado

    /// O texto do campo que tem o teclado, com o cursor dele.
    fn field(&mut self, k: K) -> Option<(&mut String, &mut Edit)> {
        match k {
            K::Search => Some((&mut self.m.search.q, &mut self.m.edit)),
            K::Panel if self.m.input.is_some() => Some((&mut self.m.typed, &mut self.m.edit)),
            _ => None,
        }
    }

    fn edited(&mut self, k: K) {
        if k == K::Search {
            self.stale = true;
            self.keys_lead();
        }
        self.dirty(k);
    }

    fn typed(&mut self, k: K, c: u32) {
        let live = self.live;
        let mut clip = std::mem::take(&mut self.clip);
        self.write(k, c, live, &mut clip);
        self.clip = clip;
    }

    fn write(&mut self, k: K, c: u32, live: bool, clip: &mut String) {
        // o endereço da agenda é segredo: copiado, fica fora do histórico e da nuvem
        let secret = k == K::Panel && self.m.input == Some(Input::Ics);
        let Some((buf, edit)) = self.field(k) else { return };
        match c {
            1 => {
                edit.all();
                return self.dirty(k);
            }
            3 | 24 => {
                let t = edit.picked(buf).to_string();
                // sem conseguir copiar, recortar não apaga
                if t.is_empty() || live && !set_clipboard(&t, secret) {
                    return;
                }
                if !live {
                    clip.clone_from(&t);
                }
                if c == 3 {
                    return;
                }
                edit.put(buf, "");
            }
            8 | 127 => edit.erase(buf, false, c == 127),
            22 => {
                let room = 2000usize.saturating_sub(buf.len());
                let from = if live { clipboard().unwrap_or_default() } else { clip.clone() };
                let t: String = from.chars().filter(|c| !c.is_control()).take(room).collect();
                edit.put(buf, &t);
            }
            _ => {
                // letras fora do BMP chegam em dois pedaços; guardamos o primeiro
                thread_local!(static HIGH: RefCell<u32> = const { RefCell::new(0) });
                let full = HIGH.with_borrow_mut(|h| match c {
                    0xD800..0xDC00 => {
                        *h = c;
                        None
                    }
                    0xDC00..0xE000 => char::from_u32(0x10000 + ((std::mem::take(h) & 0x3FF) << 10) + (c & 0x3FF)),
                    c => char::from_u32(c),
                });
                match full.filter(|c| !c.is_control()) {
                    Some(c) if buf.len() <= 2000 => edit.put(buf, c.encode_utf8(&mut [0; 4])),
                    _ => return,
                }
            }
        }
        self.edited(k);
    }

    /// A tecla está apertada? Nos testes não vale o teclado de quem está usando o PC.
    fn held(&self, k: VIRTUAL_KEY) -> bool {
        self.live && unsafe { GetKeyState(k.0 as i32) } < 0
    }

    fn key(&mut self, k: K, vk: VIRTUAL_KEY) {
        let shift = self.held(VK_SHIFT);
        if vk == VK_ESCAPE && self.m.input.is_none() {
            self.let_go();
            return self.dismiss();
        }
        let ctrl = self.held(VK_CONTROL);
        // na busca vazia, as setas andam pela grade de apps
        if (k != K::Search || !self.m.search.q.is_empty())
            && let Some((buf, edit)) = self.field(k)
        {
            let before = buf.len();
            if edit.key(buf, vk, shift, ctrl) {
                let same = before == buf.len();
                return if same { self.dirty(k) } else { self.edited(k) };
            }
        }
        self.fresh();
        match k {
            K::Search => {
                self.keys_lead();
                if vk == VK_TAB {
                    return self.only(self.m.search.only.step(shift));
                }
                if vk == VK_RETURN && ctrl {
                    return self.reveal(self.m.search.sel);
                }
                let s = &mut self.m.search;
                let n = s.found.len();
                if n == 0 {
                    return;
                }
                let grid = s.grid();
                let down = if grid { ui::search::COLS } else { 1 };
                s.sel = match vk {
                    VK_DOWN if s.sel + down < n => s.sel + down,
                    VK_DOWN if !grid => 0,
                    VK_UP if s.sel >= down => s.sel - down,
                    VK_UP if !grid => n - 1,
                    VK_RIGHT if grid => (s.sel + 1) % n,
                    VK_LEFT if grid => (s.sel + n - 1) % n,
                    VK_RETURN => {
                        let i = s.sel;
                        return self.run(i);
                    }
                    _ => return,
                };
                s.confirm = false;
            }
            K::Panel => {
                if self.m.input.is_some() {
                    match vk {
                        VK_RETURN => self.commit_input(true),
                        VK_ESCAPE | VK_TAB => self.commit_input(false),
                        _ => return,
                    }
                    if vk != VK_TAB {
                        return self.dirty(k);
                    }
                }
                let s = &self.s[k.i()];
                let n = s.hits.len();
                let cur = s.focus.filter(|i| *i < n);
                if n == 0 {
                    return;
                }
                match vk {
                    VK_TAB | VK_DOWN | VK_UP => {
                        let back = vk == VK_UP || (vk == VK_TAB && shift);
                        let i = match (cur, back) {
                            (None, false) => 0,
                            (None, true) => n - 1,
                            (Some(i), false) => (i + 1) % n,
                            (Some(i), true) => (i + n - 1) % n,
                        };
                        let rc = s.hits[i].r;
                        let fixed = self.m.panel == Panel::Config;
                        // nas configurações, a lateral e o rodapé não rolam, e cobrem o que rola
                        let (top, view) =
                            if fixed { (ui::ajustes::TOP, s.to.h - ui::ajustes::FOOT) } else { (0.0, s.to.h) };
                        let still = fixed && s.hits[i].see == ui::ALL_SEEN;
                        let photo = matches!(s.hits[i].act, Act::WallUse(_));
                        if still {
                        } else if rc.y < if photo { 190.0 } else { top + 8.0 } {
                            // a galeria tem um cabeçalho parado por cima
                            let head = if self.m.panel == Panel::Papeis { 200.0 } else { top.max(44.0) + 16.0 };
                            self.scroll = (self.scroll_at + rc.y - head).max(0.0);
                        } else if rc.bottom() > view - 8.0 {
                            self.scroll = self.scroll_at + rc.bottom() - view + 24.0;
                        }
                        self.s[k.i()].focus = Some(i);
                    }
                    VK_LEFT | VK_RIGHT => {
                        let d = if vk == VK_LEFT { -0.05 } else { 0.05 };
                        match cur.map(|i| s.hits[i].act.clone()) {
                            Some(Act::Volume) => self.set_volume(self.m.vol + d),
                            Some(Act::MusicVol) => self.step_music(d),
                            Some(Act::VivoVol) => {
                                self.tune(|v| v.volume = v.volume.saturating_add_signed((d * 100.0) as i32).min(100));
                                self.unsaved = true;
                            }
                            Some(a @ Act::Bright) => {
                                let h = s.hits[cur.unwrap_or(0)].r;
                                let f = (self.m.bright.unwrap_or(0.5) + d).clamp(0.0, 1.0);
                                self.slide(k, &a, h.x + h.w * f);
                            }
                            _ => return,
                        }
                    }
                    VK_RETURN | VK_SPACE => {
                        let Some(a) = cur.map(|i| s.hits[i].act.clone()) else { return };
                        self.act(k, a);
                    }
                    _ => return,
                }
            }
            _ => return,
        }
        self.dirty(k);
    }

    fn commit_input(&mut self, ok: bool) {
        let Some(kind) = self.m.input.take() else { return };
        let t = std::mem::take(&mut self.m.typed).trim().to_string();
        if !ok {
            return;
        }
        match kind {
            Input::Todo if !t.is_empty() => {
                self.m.st.todos.push(Todo::new(t, Local::now().naive_local()));
                self.keep_typing(kind);
            }
            Input::Event if !t.is_empty() => {
                // sem dia no texto, vale o dia escolhido no calendário
                let d = self.m.day;
                let now = self.m.now.naive_local();
                let e = parse::event(&t, now)
                    .filter(|_| {
                        d == now.date() || parse::event(&t, now) == parse::event(&t, now + chrono::Duration::days(1))
                    })
                    .or_else(|| parse::event(&format!("{t} {}/{}/{}", d.day(), d.month(), d.year()), now));
                match e {
                    Some(e) => {
                        (self.m.day, self.m.month) = (e.start.date(), e.start.date());
                        self.m.st.events.push(e);
                    }
                    None => self.flash(Flash::Info(tr("Falta o nome do evento").into())),
                }
            }
            Input::Wall => {
                self.m.walls.q = clean(&t, 80);
                return self.load_walls(true);
            }
            Input::Vivo if !t.is_empty() => return self.use_vivo(&t),
            Input::SpotifyId if !t.is_empty() => {
                if !crate::spotify::id_certo(&t) {
                    let say = tr("O Client ID tem 32 letras e números. Confira se copiou inteiro.");
                    return self.flash(Flash::Info(say.into()));
                }
                self.m.cfg.spotify = t;
            }
            Input::SpotifyBusca => {
                self.m.spotify.busca = clean(&t, 80);
                return self.act(K::Panel, Act::Spotify(crate::spotify::Cmd::Buscar(clean(&t, 80))));
            }
            Input::City => self.m.cfg.cidade = t,
            Input::Github => self.m.cfg.github = t.trim_start_matches('@').into(),
            Input::Ics if t.starts_with("https://") || t.starts_with("webcal://") => self.m.cfg.calendarios.push(t),
            Input::Ics if !t.is_empty() => self.flash(Flash::Info(tr("O endereço ICS começa com https://").into())),
            _ => return,
        }
        self.saved();
        self.dirty(BAR);
    }

    fn keep_typing(&mut self, k: Input) {
        self.m.input = Some(k);
        self.m.typed.clear();
        self.m.edit = Edit::default();
    }

    /// Grava estado e configuração e avisa os serviços.
    fn saved(&mut self) {
        self.m.st.save();
        self.m.cfg = std::mem::take(&mut self.m.cfg).checked();
        self.m.cfg.save();
        if self.live {
            self.svc.config(&self.m);
        }
        self.play_vivos();
        for k in [BAR, DIAL, K::Panel] {
            self.dirty(k);
        }
    }

    // ------------------------------------------------------------ busca

    pub fn toggle_search(&mut self) {
        if self.shown(K::Search) {
            return self.dismiss();
        }
        self.dismiss();
        self.refresh_windows();
        self.m.search = Search::default();
        self.m.edit = Edit::default();
        self.search();
        if self.live {
            self.reread();
        }
        self.shut_dials();
        self.take_focus(K::Search);
        self.keys_lead();
        self.check_fullscreen();
    }

    /// Refaz a busca se o texto mudou. Uma rajada de teclas custa uma busca só, mas Enter
    /// nunca age sobre um resultado velho.
    fn fresh(&mut self) {
        if self.stale {
            self.search();
        }
    }

    fn search(&mut self) {
        self.stale = false;
        self.m.now = Local::now();
        self.m.search.found = search::find(&self.m, &self.ix);
        (self.m.search.sel, self.m.search.confirm) = (0, false);
        let keys: Vec<String> = self
            .m
            .search
            .found
            .iter()
            .filter_map(|f| if let Ico::App(k) = &f.icon { Some(k.clone()) } else { None })
            .collect();
        self.want_icons(keys);
    }

    fn only(&mut self, so: crate::acha::So) {
        self.m.search.only = so;
        self.search();
        self.dirty(K::Search);
    }

    /// Mostra na pasta o arquivo de um resultado.
    fn reveal(&mut self, i: usize) {
        let Some(p) = self.m.search.found.get(i).and_then(|f| search::place(&f.act)) else { return };
        if self.live {
            self.came_from = 0;
            search::reveal(p);
        }
        self.dismiss();
    }

    /// Chegou um índice novo: refaz a lista sem tirar a seleção de cima do que a pessoa olhava.
    fn refound(&mut self) {
        if !self.shown(K::Search) {
            return;
        }
        let was = self.m.search.found.get(self.m.search.sel).map(|f| f.act.clone());
        let confirm = self.m.search.confirm;
        self.search();
        if let Some(i) = self.m.search.found.iter().position(|f| Some(&f.act) == was.as_ref()) {
            (self.m.search.sel, self.m.search.confirm) = (i, confirm);
        }
        self.dirty(K::Search);
    }

    /// Arquivo novo precisa aparecer: ao abrir a busca, as pastas do usuário são relidas se faz um
    /// minuto; os outros discos, se faz uma hora e não há jogo na tela.
    fn reread(&mut self) {
        let (near, far) = &mut self.read;
        if near.elapsed() > Duration::from_secs(60) {
            *near = Instant::now();
            let _ = self.svc.load.send(LoadCmd::Index);
        }
        if far.elapsed() > Duration::from_secs(3600) && !input::FULLSCREEN.load(Relaxed) {
            *far = Instant::now();
            let _ = self.svc.load.send(LoadCmd::Disks);
        }
    }

    fn want_icons(&mut self, keys: impl IntoIterator<Item = String>) {
        for k in keys {
            if !self.m.icons.contains_key(&k) && self.asked.insert(k.clone()) {
                let _ = self.svc.load.send(LoadCmd::Icon(k));
            }
        }
    }

    fn run(&mut self, i: usize) {
        let Some(f) = self.m.search.found.get(i).cloned() else { return };
        self.m.search.sel = i;
        if let Do::Run(Command::Restart | Command::Shutdown | Command::SignOut) = f.act
            && !std::mem::replace(&mut self.m.search.confirm, true)
        {
            return self.dirty(K::Search);
        }
        let goes_away = matches!(f.act, Do::Launch(_) | Do::Open(_) | Do::Focus(_));
        if goes_away {
            self.came_from = 0;
        }
        // lembra do que se abriu com estas letras
        let q = crate::parse::fold(self.m.search.q.trim());
        if let Some(id) = search::ident(&f.act).filter(|_| (2..=24).contains(&q.chars().count())) {
            let all = &mut self.m.st.escolhas;
            if all.len() >= 400 {
                all.pop_first();
            }
            all.insert(q, id);
            self.unsaved = true;
        }
        match f.act {
            Do::Launch(p) => self.launch(&p),
            Do::Open(u) => {
                // o que se abre sempre sobe na lista; endereços da web não são guardados
                if search::place(&Do::Open(u.clone())).is_some() {
                    let l = &mut self.m.st.launches;
                    if l.len() > 600 {
                        l.retain(|_, n| *n > 1);
                    }
                    let n = l.entry(u.clone()).or_default();
                    *n = n.saturating_add(1);
                    self.unsaved = true;
                }
                self.open(&u)
            }
            Do::Focus(h) => go_to(h),
            Do::Copy(s) => self.copy(&s, false),
            Do::Run(c) => self.command(c),
            Do::Theme(l) => self.theme(l),
            Do::Vivo(None) => {
                self.dismiss();
                return self.act(K::Search, Act::VivoOff);
            }
            Do::Vivo(Some(f)) => {
                self.dismiss();
                return self.use_vivo(&f);
            }
            Do::Walls(q) => {
                self.dismiss();
                self.m.walls.q = clean(&q, 80);
                self.load_walls(true);
                return self.open_panel(Panel::Papeis, self.screen().0 / 2.0);
            }
        }
        self.dismiss();
    }

    fn launch(&mut self, p: &Pin) {
        *self.m.st.launches.entry(p.id.clone()).or_default() += 1;
        self.unsaved = true;
        self.start(search::ways(p), tf!("Não deu para abrir {}", p.name));
    }

    fn open(&mut self, target: &str) {
        self.start(vec![target.into()], tr("Não deu para abrir").into());
    }

    fn start(&self, targets: Vec<String>, sorry: String) {
        if self.live {
            let out = self.svc.out.clone();
            search::open(targets, move || out.send(Msg::Info(sorry)));
        }
    }

    fn copy(&mut self, s: &str, secret: bool) {
        if !self.live || set_clipboard(s, secret) {
            self.flash(Flash::Copied);
        } else {
            self.flash(Flash::Info(tr("Outro app está usando a área de transferência").into()));
        }
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::Timer { secs, focus } => self.start_timer(secs, focus),
            Command::Todo(text) => {
                let now = Local::now().naive_local();
                let t = Todo::new(text, now);
                let said = t.at.map(|a| tf!("Lembro {}", ui::when(a, now)));
                self.m.st.todos.push(t);
                self.saved();
                self.flash(Flash::Info(said.unwrap_or(tr("Anotado nas tarefas").into())));
            }
            Command::Event(e) => {
                self.flash(Flash::Info(tf!("Marcado para {}", ui::day_name(e.start.date()))));
                self.m.st.events.push(e);
                self.saved();
            }
            _ if !self.live => {}
            Command::Lock => unsafe {
                let _ = LockWorkStation();
            },
            Command::Sleep => unsafe {
                SetSuspendState(false, false, false);
            },
            Command::Restart => power("/r"),
            Command::Shutdown => power("/s"),
            Command::SignOut => power("/l"),
        }
    }

    fn start_timer(&mut self, secs: u64, focus: bool) {
        let d = Duration::from_secs(secs);
        self.m.timer = Some(Timer { total: d, left: d, since: Some(Instant::now()), focus, what: String::new() });
        self.m.flash = None;
    }

    // ------------------------------------------------------------ foco e painéis

    fn take_focus(&mut self, k: K) {
        unsafe {
            if self.live {
                let fg = GetForegroundWindow();
                if !self.s.iter().any(|s| s.hwnd == fg) {
                    self.came_from = fg.0 as isize;
                }
            }
            // o foco passa direto do que estava preso para cá, sem voltar ao outro programa
            if let Some((p, back)) = self.pinned.take() {
                self.came_from = back;
                if let K::Dial(n) = p {
                    self.set_dial(n, false);
                }
            }
            self.show(k);
            if self.live {
                wins::tap(&[(wins::NOOP, false), (wins::NOOP, true)]);
                let (h, fg) = (self.s[k.i()].hwnd, GetForegroundWindow());
                let _ = SetForegroundWindow(h);
                if GetForegroundWindow() != h && wins::answers(fg.0 as isize) {
                    // O Windows recusou. Dividindo a fila de teclado com quem está na frente, ele aceita.
                    let (me, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(fg, None));
                    if AttachThreadInput(me, other, true).as_bool() {
                        let _ = SetForegroundWindow(h);
                        let _ = AttachThreadInput(me, other, false);
                    }
                }
                self.lost_since = None;
                self.m.search.deaf = k == K::Search && GetForegroundWindow() != h;
            }
        }
    }

    /// Fecha painel e busca e devolve o foco a quem o tinha.
    pub fn dismiss(&mut self) {
        let had = self.shown(K::Panel) || self.shown(K::Search);
        // galeria muito rolada pesa na memória; a próxima abertura recomeça do topo
        if self.m.walls.items.len() > 150 {
            self.m.walls.items.clear();
            self.m.walls.thumbs.clear();
        }
        self.commit_input(false);
        let back = std::mem::take(&mut self.came_from);
        if had && back != 0 && self.live {
            if wins::answers(back) {
                unsafe {
                    let _ = SetForegroundWindow(wins::hwnd(back));
                }
            } else {
                wins::focus(back); // está ocupado: noutra thread, sem prender a interface
            }
        }
        self.hide(K::Panel);
        self.hide(K::Search);
        self.unpeek();
        if had {
            self.check_fullscreen();
        }
    }

    pub fn open_panel(&mut self, p: Panel, x: f32) {
        // a pílula vizinha que abre o mesmo painel o traz para baixo dela, em vez de fechar
        if self.shown(K::Panel) && self.m.panel == p && (x - self.anchor).abs() < 24.0 {
            return self.dismiss();
        }
        let from = self.came_from;
        if self.shown(K::Search) {
            // a busca vira o painel
            self.origin = Some(self.s[K::Search.i()].shape.r());
            self.vanish(K::Search);
        }
        self.commit_input(false);
        self.came_from = from;
        if p == Panel::Agenda {
            (self.m.day, self.m.month) = (self.m.now.date_naive(), self.m.now.date_naive());
        }
        if p == Panel::Papeis {
            self.look_walls();
            if self.m.walls.items.is_empty() && !self.m.walls.loading {
                self.load_walls(true);
            }
        }
        // a página de uma peça já abre com quem mais usa essa peça em cima
        let by = match p {
            Panel::Sistema(Parte::Cpu) => Some(Sort::Cpu),
            Panel::Sistema(Parte::Mem) => Some(Sort::Mem),
            Panel::Sistema(Parte::Gpu) => Some(Sort::Gpu),
            _ => None,
        };
        by.into_iter().for_each(|by| self.sort_procs(by));
        self.m.panel = p;
        self.m.proc_open = None;
        if self.shown(K::Panel) {
            // já aberto: a mesma forma anda até a pílula nova, e o conteúdo troca no caminho
            self.slide_in(K::Panel, if x < self.anchor { -30.0 } else { 30.0 });
            let s = &mut self.s[K::Panel.i()];
            (s.mouse, s.press, s.focus) = (None, None, None);
            s.hits.clear();
            if let Some(o) = self.origin.take() {
                s.from = o;
            }
        } else {
            self.s[K::Panel.i()].slide = (0.0, -12.0);
        }
        self.scroll_v = 0.0;
        (self.anchor, self.scroll, self.scroll_at) = (if x.is_finite() { x } else { 0.0 }, 0.0, 0.0);
        self.shut_dials();
        self.take_focus(K::Panel);
        self.check_fullscreen();
    }

    fn sort_procs(&mut self, by: Sort) {
        self.m.proc_sort = by;
        sonda::SORT.store(by as u8, Relaxed);
        self.m.sys.procs.sort_by(|a, b| by.cmp(a, b));
        sonda::wake();
    }

    /// Só uma coisa aberta por vez. Com o mouse ainda na pílula, ela não reabre sozinha.
    fn shut_dials(&mut self) {
        for n in 0..self.mons.len() {
            self.set_dial(n, false);
            self.mons[n].hover = None;
            self.mons[n].stale = self.s[K::Dial(n).i()].mouse.is_some();
        }
    }

    pub fn set_dial(&mut self, n: usize, open: bool) {
        if open {
            self.unpeek();
            if self.shown(K::Panel) || self.shown(K::Search) {
                self.dismiss();
            }
        }
        if !open && self.pin() == Some(K::Dial(n)) {
            self.unpin();
        }
        let to = f32::from(u8::from(open));
        if n < self.mons.len() && self.mons[n].to != to {
            self.mons[n].to = to;
            if open {
                (self.m.day, self.m.month) = (self.m.now.date_naive(), self.m.now.date_naive());
                self.measure_dial(n);
            }
            self.last_frame = Instant::now();
            self.s[K::Dial(n).i()].dirty = true;
        }
    }

    pub fn dial(&self) -> f32 {
        self.mons[0].open
    }

    // ------------------------------------------------------------ ações

    /// Dois cliques no ícone de um programa fechado abririam o programa duas vezes. Só aí o segundo
    /// não conta; no resto, todo clique vale na hora.
    fn again(&mut self, k: K, a: &Act) -> bool {
        let same = self.last_act.as_ref();
        if self.motion && same.is_some_and(|l| l.0 == k && l.1 == *a && l.2.elapsed() < Duration::from_millis(300)) {
            return true;
        }
        self.last_act = Some((k, a.clone(), Instant::now()));
        false
    }

    /// Clique num ícone da bandeja.
    /// A frente está com o menu do ícone clicado? Uma janela de verdade dele já não conta.
    fn hosting(&self) -> bool {
        let Some((pid, exe)) = self.guest.as_ref().filter(|_| self.shown(K::Panel) && self.m.panel == Panel::Bandeja)
        else {
            return false;
        };
        let f = unsafe { GetForegroundWindow() };
        if f.is_invalid() {
            return true; // no meio da troca; o aviso seguinte decide
        }
        let of = wins::pid_of(f);
        (of == *pid || wins::same_home(exe, &wins::exe_of_pid(of))) && !wins::wanted(f)
    }

    fn icon(&mut self, h: isize, id: u32, how: crate::tray::Click) {
        if let Some(t) = self.m.tray.iter().find(|t| (t.hwnd, t.id) == (h, id)).cloned() {
            if t.call == 0 {
                // já estava aberto antes de nós e não contou como avisar do clique
                let of = |w: &&Win| w.exe.to_lowercase().ends_with(&format!("\\{}", t.exe));
                let Some(w) = self.m.wins.iter().find(of).map(|w| w.hwnd) else {
                    return self.flash(Flash::Info(tf!("Reabra {} para usar este ícone", t.app)));
                };
                let key = self.m.apps.iter().find(|a| a.wins.contains(&w)).map(|a| a.key.clone());
                return match key.filter(|_| how == crate::tray::Click::Right) {
                    Some(key) => self.open_panel(Panel::App(key), self.anchor_of(h, id)),
                    None => {
                        self.came_from = 0;
                        self.dismiss();
                        if self.live {
                            go_to(w);
                        }
                    }
                };
            }
            if self.live {
                let pid = wins::pid_of(wins::hwnd(h));
                self.guest = Some((pid, wins::exe_of_pid(pid)));
            }
            self.came_from = 0; // o menu ou a janela dele é que vai ter o foco
            crate::tray::click(&t, how);
        }
    }

    fn anchor_of(&self, h: isize, id: u32) -> f32 {
        if self.shown(K::Panel) {
            return self.anchor;
        }
        self.place_of(K::Bar(self.at), &Act::Icon(h, id)).map_or(self.screen().0, |r| r.x + r.w / 2.0)
    }

    /// Onde está o botão usado. Mais de um pode abrir o mesmo painel: vale o que está sob o
    /// mouse, ou com o foco do teclado, e não o primeiro da lista.
    fn place_of(&self, k: K, a: &Act) -> Option<R> {
        let s = &self.s[k.i()];
        let same = |h: &&Hit| h.act == *a;
        let under = |h: &&Hit| s.mouse.is_some_and(|(x, _)| x >= h.r.x && x < h.r.right());
        let hit = s.hits.iter().filter(same).find(under);
        let hit = hit.or(s.focus.and_then(|i| s.hits.get(i)).filter(same));
        hit.or(s.hits.iter().find(same)).map(|h| h.r)
    }

    pub fn act(&mut self, k: K, a: Act) {
        caixa::doing(&a);
        self.origin = None;
        if matches!(k, K::Bar(_) | K::Dial(_))
            && matches!(a, Act::App(i) if self.m.apps.get(i).is_some_and(|a| a.wins.is_empty()))
            && self.again(k, &a)
        {
            return;
        }
        if matches!(k, K::Bar(_)) && !matches!(a, Act::Music | Act::Media(_)) {
            self.unpeek();
        }
        if let K::Bar(n) | K::Dial(n) = k {
            self.go(n);
            let m = &self.mons[n];
            // o que abrir agora nasce daqui
            self.origin = match k {
                K::Dial(_) if m.to > 0.0 => {
                    Some(r((m.size().0 - DIAL_W) / 2.0, 0.0, DIAL_W, m.dial_h * m.open.clamp(0.1, 1.0)))
                }
                K::Dial(_) => Some(m.pill()),
                _ => self.place_of(k, &a),
            };
            // o ícone recua e salta, como num estilingue
            match &a {
                Act::Launcher => self.s[k.i()].tw.kick(ui::id("marca"), 190.0),
                Act::App(i) => {
                    if let Some(a) = self.m.apps.get(*i) {
                        self.s[k.i()].tw.kick(ui::id((10, &a.key)), 190.0);
                    }
                }
                _ => {}
            }
        }
        match a {
            Act::Launcher => self.toggle_search(),
            Act::App(i) => self.app_click(i),
            // ainda abrindo: o primeiro clique prende, o segundo fecha
            Act::Panel(_) if matches!(k, K::Dial(n) if self.mons[n].to > 0.0 && self.mons[n].open < 0.5) => {
                let K::Dial(n) = k else { return };
                if self.pin() == Some(k) {
                    self.set_dial(n, false);
                    self.mons[n].stale = true;
                } else {
                    self.pin_down(k);
                }
            }
            Act::Panel(_) if matches!(k, K::Dial(n) if self.mons[n].to == 0.0) => {
                let K::Dial(n) = k else { return };
                if self.shown(K::Panel) || self.shown(K::Search) {
                    // clicar na pílula com algo aberto fecha, em vez de empilhar outra coisa
                    self.mons[n].stale = true;
                    return self.dismiss();
                }
                self.set_dial(n, true);
                self.pin_down(k);
            }
            // a página em que já se está
            Act::Panel(p) if k == K::Panel && self.m.panel == p => {}
            Act::Aba(x) => {
                self.commit_input(false);
                self.scroll_v = 0.0;
                (self.m.aba, self.scroll, self.scroll_at) = (x, 0.0, 0.0);
                self.dirty(K::Panel);
            }
            Act::Fechar => self.dismiss(),
            Act::Panel(p) => {
                let x = match k {
                    K::Dial(_) => self.screen().0 / 2.0,
                    K::Panel if matches!(p, Panel::Papeis) => self.screen().0 / 2.0,
                    K::Panel => self.anchor,
                    _ => {
                        let r = self.place_of(k, &Act::Panel(p.clone()));
                        r.map(|r| r.x + r.w / 2.0).unwrap_or(0.0)
                    }
                };
                self.open_panel(p, x);
            }
            Act::Music => {
                if [K::Panel, K::Search].iter().any(|k| self.shown(*k)) {
                    self.dismiss();
                }
                if self.pin() == Some(K::Peek) {
                    return self.unpeek(); // segundo clique fecha
                }
                if self.shown(K::Peek) && !self.m.peek.music {
                    self.unpeek();
                }
                if !self.shown(K::Peek) {
                    let rc = self.s[k.i()].hits.iter().find(|h| h.act == Act::Music).map(|h| h.r).unwrap_or_default();
                    let at = (rc.x + 12.0, rc.y + 12.0);
                    if let K::Bar(_) | K::Dial(_) = k {
                        self.over = None;
                        self.over_bar(k, at);
                        self.over_away = None;
                        if let Some(o) = &mut self.over {
                            o.due = None;
                        }
                        self.peek();
                    }
                }
                if self.shown(K::Peek) {
                    self.pin_down(K::Peek);
                }
            }
            Act::Spotify(c) => {
                if self.live {
                    let _ = self.svc.spotify.send(c);
                }
            }
            Act::SemConvite => {
                self.m.cfg.sem_convite_do_spotify = true;
                self.saved();
                self.dirty(K::Peek);
            }
            Act::SeekTo(ms, _) => self.seek(ms as f32 / 1000.0 + 0.01, true),
            Act::Media(c) => {
                if self.live {
                    let _ = self.svc.media.send(c);
                }
                if let (MediaCmd::Toggle, Some(m)) = (c, &mut self.m.media) {
                    (m.pos, m.at) = (m.now(), Instant::now());
                    m.playing = !m.playing;
                    self.media_ask = Some((m.playing, Instant::now()));
                }
            }
            Act::ProcSort(by) => self.sort_procs(by),
            Act::MusicMute => {
                if let Some((v, mute)) = self.m.music_vol {
                    self.set_music(v, !mute);
                }
            }
            Act::Mute => {
                self.m.mute = !self.m.mute;
                if self.live {
                    let _ = self.svc.audio.send(AudioCmd::Mute);
                }
                self.dirty(BAR);
            }
            Act::Link(l) => {
                if self.live {
                    let _ = self.svc.links.send(l);
                }
                let v = if l == LinkCmd::Wifi { &mut self.m.links.wifi } else { &mut self.m.links.bt };
                *v = v.map(|v| !v);
            }
            Act::Dark => {
                self.m.dark = !self.m.dark;
                if self.live {
                    services::set_dark(self.m.dark);
                }
            }
            Act::Code(c) => self.copy(&c, true),
            Act::Timer(s, f) => self.start_timer(s, f),
            Act::TimerPause => {
                if let Some(t) = &mut self.m.timer {
                    t.left = t.left();
                    t.since = if t.since.is_some() { None } else { Some(Instant::now()) };
                }
            }
            Act::TimerStop => (self.m.timer, self.m.flash) = (None, None),
            Act::TodoMenu(i) => self.m.todo_open = if self.m.todo_open == Some(i) { None } else { Some(i) },
            Act::Remind(i, secs) => {
                let now = Local::now().naive_local();
                if let Some(t) = self.m.st.todos.get_mut(i) {
                    t.told = false;
                    t.at = match secs {
                        0 => None,
                        -1 => now.date().succ_opt().and_then(|d| d.and_hms_opt(9, 0, 0)),
                        s => Some(now + chrono::Duration::seconds(s)),
                    };
                }
                self.m.todo_open = None;
                if matches!(self.m.flash, Some((Flash::Due(_), _))) {
                    self.m.flash = None;
                }
                self.saved();
            }
            Act::Work(i) => {
                if let Some(t) = self.m.st.todos.get(i).map(|t| t.text.clone()) {
                    self.start_timer(25 * 60, true);
                    if let Some(x) = &mut self.m.timer {
                        x.what = t;
                    }
                    self.m.todo_open = None;
                    self.dismiss();
                }
            }
            Act::Locate if !self.m.locating => {
                self.m.place_error = None;
                if self.live {
                    self.m.locating = true;
                    let _ = self.svc.load.send(LoadCmd::Place);
                }
            }
            Act::Todo(i) => {
                if let Some(t) = self.m.st.todos.get_mut(i) {
                    t.done = !t.done;
                }
                self.saved();
            }
            Act::TodoDel(i) if i < self.m.st.todos.len() => {
                self.m.st.todos.remove(i);
                self.m.todo_open = None;
                self.saved();
            }
            Act::TodoClear => {
                self.m.st.todos.retain(|t| !t.done);
                self.saved();
            }
            Act::EventDel(i) if i < self.m.st.events.len() => {
                self.m.st.events.remove(i);
                self.saved();
            }
            Act::Stash(i) => {
                if let Some(p) = self.m.st.stash.get(i).cloned() {
                    self.open(&p);
                }
            }
            // Só esquece o caminho; o arquivo nunca saiu do lugar.
            Act::StashDel(i) if i < self.m.st.stash.len() => {
                self.m.st.stash.remove(i);
                self.saved();
            }
            Act::Month(d) => {
                let m = self.m.month.with_day(1).unwrap_or(self.m.month);
                self.m.month = if d > 0 { m + Months::new(1) } else { m - Months::new(1) };
                self.slide_in(K::Panel, d.signum() as f32 * 34.0);
                self.dirty(DIAL);
            }
            Act::Day(d) => {
                self.m.day = d;
                self.dirty(DIAL);
            }
            Act::Toggle(s) => self.toggle(s),
            Act::Widget(id) => {
                let w = &mut self.m.cfg.widgets;
                match w.iter().position(|x| *x == id) {
                    Some(i) => drop(w.remove(i)),
                    None => w.push(id),
                }
                self.saved();
            }
            Act::Input(i) => {
                if self.m.input != Some(i) {
                    self.m.input = Some(i);
                    self.m.edit = Edit::default();
                    // o endereço da agenda é segredo: nunca volta para a tela
                    self.m.typed = match i {
                        Input::City => self.m.cfg.cidade.clone(),
                        Input::Github => self.m.cfg.github.clone(),
                        Input::Wall => self.m.walls.q.clone(),
                        Input::SpotifyId => self.m.cfg.spotify.clone(),
                        Input::SpotifyBusca => self.m.spotify.busca.clone(),
                        _ => String::new(),
                    };
                }
            }
            Act::IcsDel => {
                self.m.cfg.calendarios.clear();
                self.saved();
            }
            Act::Found(i) => self.run(i),
            Act::Switch(i) => {
                self.m.switch.sel = i;
                input::SWITCHING.store(false, Relaxed);
                self.switching(2);
            }
            Act::Focus(h) => {
                self.came_from = 0;
                self.dismiss();
                go_to(h);
            }
            Act::Close(h) => {
                if self.live {
                    wins::close(h);
                }
                if k == K::Switch {
                    self.drop_card(h);
                }
            }
            Act::NewWindow(key) => {
                let Some(a) = self.m.apps.iter().find(|a| a.key == key) else { return };
                let p = self.pin_for(a);
                self.came_from = 0;
                self.dismiss();
                self.launch(&p);
            }
            Act::Pin(key) => {
                let Some(a) = self.m.apps.iter().find(|a| a.key == key).cloned() else { return };
                let p = self.pin_for(&a);
                self.toggle_pin(p);
                // fixado, o app muda de identidade: o painel aberto vai atrás dele
                if self.m.panel == Panel::App(key) {
                    match self.m.apps.iter().find(|x| a.wins.iter().any(|h| x.wins.contains(h))) {
                        Some(x) => self.m.panel = Panel::App(x.key.clone()),
                        None => self.dismiss(),
                    }
                }
            }
            Act::PinFound(i) => {
                if let Some(Do::Launch(p)) = self.m.search.found.get(i).map(|f| f.act.clone()) {
                    self.toggle_pin(p);
                    self.dirty(K::Search);
                }
            }
            Act::IconMenu(h, id) => {
                self.unpeek();
                self.icon(h, id, crate::tray::Click::Right);
            }
            Act::Tool(i) => {
                if let Some(t) = search::TOOLS.get(i) {
                    self.came_from = 0;
                    self.dismiss();
                    self.open(&search::tool(t.1));
                }
            }
            Act::Folder => {
                self.came_from = 0;
                self.dismiss();
                self.open(&wins::explorer());
            }
            Act::Icon(h, id) => {
                use crate::tray::Click;
                let fast = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                let twice = self.last_icon.take().is_some_and(|l| (l.0, l.1) == (h, id) && l.2.elapsed() < fast);
                if !twice {
                    self.last_icon = Some((h, id, Instant::now()));
                }
                self.icon(h, id, if twice { Click::Double } else { Click::Left });
            }
            Act::Desktop => {
                self.came_from = 0;
                self.dismiss();
                if self.live {
                    self.stow();
                }
            }
            Act::Only(so) => self.only(so),
            Act::ConfigFile => {
                self.m.cfg.save();
                self.dismiss();
                self.open(&home().join("config.toml").to_string_lossy());
            }
            Act::Open(u) => {
                self.came_from = 0;
                self.dismiss();
                self.open(u);
            }
            Act::Theme(l) => self.theme(l),
            Act::Idioma(c) => {
                self.m.cfg.idioma = c.into();
                crate::idioma::usar(c);
                self.saved();
                [BAR, DIAL, K::Panel].into_iter().for_each(|k| self.dirty(k));
            }
            Act::Vidro(c) => {
                self.m.cfg.cor_do_vidro = c;
                self.reskin();
                self.saved();
            }
            Act::Pasta(p) => {
                self.m.walls.pasta = p;
                self.load_walls(true);
            }
            Act::WallUse(i) => {
                if let Some(w) = self.m.walls.items.get(i).cloned() {
                    self.use_wall(w);
                }
            }
            Act::WallRandom => {
                let n = self.m.walls.items.len();
                if n > 0 {
                    let i = Local::now().timestamp_subsec_nanos() as usize / 100 % n;
                    let w = self.m.walls.items[i].clone();
                    self.use_wall(w);
                }
            }
            Act::WallBack => {
                if self.live && self.m.walls.busy.is_none() {
                    self.m.walls.busy = Some((String::new(), 0.0));
                    let _ = self.svc.paper.send(PaperCmd::Back(self.m.cfg.papel_original.clone(), self.wavy()));
                }
            }
            Act::Cat(c) => {
                self.commit_input(false);
                let at = |c| papel::Cat::ALL.iter().position(|x| *x == c);
                self.slide_in(K::Panel, if at(c) < at(self.m.walls.cat) { -40.0 } else { 40.0 });
                (self.m.walls.cat, self.m.walls.q, self.m.walls.canal) = (c, String::new(), None);
                self.m.walls.pasta = None;
                if !matches!(c, papel::Cat::Vivos | papel::Cat::Baixados) {
                    self.m.walls.last = c;
                }
                self.load_walls(true);
            }
            Act::WallAt(at) => {
                self.m.walls.at = at;
                self.dirty(K::Panel);
            }
            Act::WallTint => {
                self.m.cfg.papel_nas_cores_do_tema ^= true;
                self.saved();
                self.load_walls(true);
            }
            Act::Proc(name) => {
                self.m.proc_open =
                    if self.m.proc_open.as_ref().is_some_and(|o| o.0 == name) { None } else { Some((name, false)) };
            }
            Act::ProcShow(name) => {
                let to = self.m.sys.procs.iter().find(|q| q.name == name).and_then(|q| self.m.window_of(q));
                if let Some(h) = to {
                    self.act(k, Act::Focus(h));
                }
            }
            Act::ProcFolder(name) => {
                let exe = self.m.sys.procs.iter().find(|q| q.name == name).map(|q| q.exe.clone());
                if let Some((dir, _)) = exe.as_deref().and_then(|e| e.rsplit_once('\\')) {
                    self.dismiss();
                    self.open(dir);
                }
            }
            Act::ProcKill(name) => {
                if self.m.proc_open != Some((name.clone(), true)) {
                    self.m.proc_open = Some((name, true)); // perde o que não foi salvo: pergunta antes
                } else {
                    self.m.proc_open = None;
                    if self.live {
                        let out = self.svc.out.clone();
                        std::thread::spawn(move || {
                            let (done, denied) = wins::kill(&name);
                            out.send(Msg::Killed(name, done, denied));
                        });
                    }
                }
            }
            Act::Manager => {
                self.dismiss();
                self.open(&system("taskmgr.exe").to_string_lossy());
            }
            Act::VivoFile => {
                self.commit_input(false);
                if self.live {
                    let out = self.svc.out.clone();
                    std::thread::spawn(move || {
                        if let Some(p) = vivo::pedir() {
                            out.send(Msg::VivoFile(p));
                        }
                    });
                }
            }
            Act::VivoOff => {
                self.m.cfg.vivos.clear();
                (self.m.walls.opening, self.m.walls.error) = (None, None);
                self.saved();
            }
            Act::VivoStop => {
                self.no_vivo();
                self.saved();
            }
            Act::VivoDel(i) => {
                let w = &self.m.walls;
                if i < w.items.len() && w.cat == papel::Cat::Vivos && w.canal.is_none() {
                    let gone = self.m.walls.items.remove(i).id;
                    self.m.st.vivos.retain(|v| v.fonte != gone);
                    if self.live {
                        let _ = std::fs::remove_file(vivo::retrato(&gone)); // a miniatura e a cópia que nós baixamos;
                        vivo::link::esquecer(&gone); // um vídeo do PC nunca
                    }
                    self.saved();
                }
            }
            Act::Canal(c) => {
                self.commit_input(false);
                self.open_canal(c);
            }
            Act::CanalDel => {
                if let Some(id) = self.m.walls.canal.clone() {
                    self.m.st.canais.retain(|c| c.id != id);
                    self.open_canal(None);
                    self.saved();
                }
            }
            Act::VivoHide => {
                self.m.cfg.esconder_miniaturas ^= true;
                self.saved();
            }
            Act::VivoSet(ui::Ajuste::Troca(n)) => {
                self.m.cfg.trocar_animado = n;
                self.troca_at = Instant::now();
                self.saved();
            }
            Act::VivoMute => {
                let to = if self.m.vivo().is_some_and(|v| v.volume > 0) { 0 } else { 50 };
                self.tune(|v| v.volume = to);
                self.saved();
            }
            Act::VivoSet(a) => {
                use ui::Ajuste::*;
                self.tune(|v| match a {
                    Velocidade(n) => v.velocidade = n,
                    Quadros(n) => v.quadros = n,
                    Qualidade(n) => v.qualidade = n,
                    Encaixe(e) => v.encaixe = e,
                    Pausa(p) => v.pausa = p,
                    Troca(_) => {}
                });
                self.saved();
            }
            Act::WallDel(i) => {
                let w = &mut self.m.walls;
                if w.cat == papel::Cat::Baixados && w.q.is_empty() && i < w.items.len() && self.live {
                    let gone = w.items.remove(i);
                    w.mine.remove(papel::chave(&gone.id));
                    let (vivos, out) = (self.m.cfg.vivos.clone(), self.svc.out.clone());
                    std::thread::spawn(move || {
                        papel::apagar(&gone);
                        papel::agora(vivos, out);
                    });
                }
            }
            Act::WallFolder => {
                let _ = std::fs::create_dir_all(papel::folder());
                self.dismiss();
                self.open(&papel::folder().to_string_lossy());
            }
            Act::Allow(i) => {
                if let Some(c) = self.m.cfg.personalizados.get(i) {
                    self.m.st.comandos_permitidos.push(c.comando.clone());
                    self.saved();
                }
            }
            Act::Quit => self.quit = true,
            _ => {}
        }
        self.dirty(k);
        self.dirty(DIAL);
    }

    fn toggle(&mut self, s: Set) {
        let c = &mut self.m.cfg;
        match s {
            Set::HideTaskbar => c.esconder_barra_do_windows ^= true,
            Set::WinKey => c.tecla_win ^= true,
            Set::Names => c.nomes_no_centro ^= true,
            Set::AltTab => c.alt_tab ^= true,
            Set::Music => c.musica_na_barra ^= true,
            Set::Middle => c.musica_no_centro ^= true,
            Set::Web => {
                c.navegador_no_player ^= true;
                self.svc.config(&self.m);
            }
            Set::Lyrics => {
                c.letras_de_musica ^= true;
                self.m.lyrics_busy = c.letras_de_musica && self.live;
                self.lyrics_for.clear();
                self.m.lyrics.clear();
            }
            Set::AllMonitors => {
                c.barra_em_todos_os_monitores ^= true;
                self.place();
            }
            Set::Notifs => {
                c.ler_notificacoes ^= true;
                self.m.notif_error = None;
                self.m.notifs.clear();
                self.seen_notifs = false;
            }
            Set::Autostart => {
                if self.live && !services::set_autostart(!self.m.autostart) {
                    return self.flash(Flash::Info(tr("O Windows não deixou mudar o início automático").into()));
                }
                self.m.autostart ^= true;
            }
        }
        self.saved();
        self.apply_config();
    }

    /// Aplica ao Windows o que está na configuração.
    fn apply_config(&mut self) {
        if !self.live {
            return;
        }
        input::WIN_KEY.store(self.m.cfg.tecla_win, Relaxed);
        input::ALT_TAB.store(self.m.cfg.alt_tab, Relaxed);
        self.reserve();
        crate::alvo::ON.store(self.m.cfg.esconder_barra_do_windows, Relaxed);
        if self.m.cfg.esconder_barra_do_windows {
            taskbar::hide();
        } else {
            taskbar::unhide();
        }
    }

    fn reserve(&self) {
        if !self.live {
            return;
        }
        for (n, m) in self.mons.iter().enumerate().filter(|(n, _)| self.barred(*n)) {
            taskbar::reserve(self.s[K::Bar(n).i()].hwnd, WM_APPBAR, m.rc, (BAR_H * m.scale).round() as i32);
        }
    }

    // ------------------------------------------------------------ janelas dos outros

    fn toggle_pin(&mut self, p: Pin) {
        let say = match self.m.cfg.pinned(&p) {
            Some(i) => tf!("{} saiu da barra", self.m.cfg.fixados.remove(i).name),
            None if self.m.cfg.fixados.len() >= 60 => tr("A barra já tem fixados demais").into(),
            None => {
                self.m.cfg.fixados.push(p.clone());
                tf!("{} fixado na barra", p.name)
            }
        };
        self.saved();
        self.refresh_windows();
        self.flash(Flash::Info(say));
    }

    /// Na primeira vez, a barra começa com o que já estava fixado na do Windows.
    fn adopt_pins(&mut self) {
        if self.m.cfg.versao >= 2 || self.ix.apps.is_empty() {
            return;
        }
        self.m.cfg.versao = 2;
        if self.m.cfg.fixados.is_empty() {
            self.m.cfg.fixados = self.ix.pinned.clone();
        }
        self.saved();
    }

    fn pin_for(&self, a: &BarApp) -> Pin {
        if let Some(p) = a.pin.and_then(|i| self.m.cfg.fixados.get(i)) {
            return p.clone();
        }
        let w = a.wins.first().and_then(|h| self.m.wins.iter().find(|w| w.hwnd == *h)).cloned().unwrap_or_default();
        // O menu Iniciar sabe abrir melhor que o caminho do .exe.
        let known = self.ix.apps.iter().map(|x| &x.1).find(|p| same(p, &w));
        known.cloned().unwrap_or(Pin {
            name: a.name.clone(),
            id: if w.aumid.is_empty() { w.exe.clone() } else { w.aumid.clone() },
            exe: w.exe,
        })
    }

    fn refresh_windows(&mut self) {
        let mut list = wins::list();
        // Nome bonito do menu Iniciar no lugar do nome do .exe.
        for w in &mut list {
            if let Some((_, p)) = self.ix.apps.iter().find(|a| same(&a.1, w)) {
                w.app = p.name.clone();
            } else if !w.aumid.contains("_crx_")
                && !w.exe.ends_with("ApplicationFrameHost.exe")
                && let Some(p) = wins::owner(&w.exe)
            {
                // janela de um auxiliar (steamwebhelper): conta como o app principal
                (w.app, w.key, w.exe) = (p.name, wins::key(&p.id, &p.exe), p.exe);
            }
        }
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let apps = group(&self.m.cfg.fixados, &list, &self.m.apps, fg);
        let sig = |v: &[BarApp]| -> Vec<(String, usize, bool, bool)> {
            v.iter().map(|a| (a.key.clone(), a.wins.len(), a.active, a.pin.is_some())).collect()
        };
        if sig(&apps) != sig(&self.m.apps) {
            self.dirty(BAR);
            self.dirty(DIAL); // mais um app pode tirar o player da barra
            if matches!(self.m.panel, Panel::App(_)) {
                self.dirty(K::Panel);
            }
        }
        self.want_icons(
            apps.iter().map(|a| a.key.clone()).chain(list.iter().map(|w| w.key.clone())).collect::<Vec<_>>(),
        );
        (self.m.apps, self.m.wins) = (apps, list);
        // a prévia aberta acompanha títulos novos e janelas fechadas
        if self.shown(K::Peek) && !self.m.peek.key.is_empty() {
            let wins = self.wins_of(&self.m.peek.key);
            if wins != self.m.peek.wins {
                self.m.peek.wins = wins;
                self.dirty(K::Peek);
            }
        }
    }

    fn app_click(&mut self, i: usize) {
        let Some(a) = self.m.apps.get(i).cloned() else { return };
        if !self.live {
            return;
        }
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        match a.wins.as_slice() {
            [] => {
                let p = self.pin_for(&a);
                self.launch(&p);
            }
            [one] if *one == fg => _ = wins::minimize(*one),
            // já na frente: passa para a próxima janela do mesmo app
            all if all.contains(&fg) => go_to(all[all.len() - 1]),
            all => go_to(all[0]),
        }
    }

    /// Tira uma janela do Alt+Tab, sem mudar qual está escolhida.
    fn drop_card(&mut self, h: isize) {
        let sw = &mut self.m.switch;
        let shown = sw.shown();
        let at = shown.iter().position(|w| w.hwnd == h);
        let n = shown.len();
        if at.is_some_and(|i| i < sw.sel) {
            sw.sel -= 1;
        }
        sw.sel = sw.sel.min(n.saturating_sub(2));
        sw.wins.retain(|w| w.hwnd != h);
        self.dirty(K::Switch);
    }

    pub fn switching(&mut self, what: usize) {
        self.keyed = (Instant::now(), None);
        if !self.shown(K::Switch) {
            if what > 1 {
                return;
            }
            self.dismiss();
            self.refresh_windows();
            let mut w = self.m.wins.clone();
            // a janela recém-escolhida pode ainda estar vindo para a frente
            let coming = self.heading.filter(|x| x.1.elapsed() < Duration::from_millis(700)).map(|x| x.0);
            let fg = coming.map_or_else(|| unsafe { GetForegroundWindow() }, wins::hwnd);
            if self.live {
                used(fg);
            }
            USED.with_borrow(|u| by_use(&mut w, u));
            if w.is_empty() {
                input::SWITCHING.store(false, Relaxed);
                return self.flash(Flash::Info(tr("Nenhuma janela aberta").into()));
            }
            // A primeira da lista só é "a atual" se ela estiver mesmo na frente.
            let owner = unsafe { GetAncestor(fg, GA_ROOTOWNER) };
            let sel = match what {
                1 => w.len() - 1,
                _ if [fg, owner].contains(&wins::hwnd(w[0].hwnd)) => 1.min(w.len() - 1),
                _ => 0,
            };
            self.m.switch = Switch { q: String::new(), sel, wins: w };
            self.go(self.under_mouse());
            return self.show(K::Switch);
        }
        let shown = self.m.switch.shown();
        let (n, sel) = (shown.len(), self.m.switch.sel);
        let cur = shown.get(sel).map(|w| w.hwnd);
        let c = ui::switch::cols(n, self.screen().0 * 0.92);
        match what {
            2 | 3 => {
                self.hide(K::Switch);
                if let (2, Some(h), true) = (what, cur, self.live) {
                    self.heading = Some((h, Instant::now()));
                    go_to(h);
                }
                return;
            }
            6 => {
                if let Some(h) = cur {
                    if self.live {
                        wins::close(h);
                    }
                    self.drop_card(h);
                }
            }
            _ if n == 0 => {}
            0 => self.m.switch.sel = (sel + 1) % n,
            1 => self.m.switch.sel = (sel + n - 1) % n,
            4 if sel + c < n => self.m.switch.sel = sel + c,
            5 if sel >= c => self.m.switch.sel = sel - c,
            _ => {}
        }
        self.dirty(K::Switch);
    }

    /// Cada monitor e onde acaba a barra dele.
    fn tops(&self) -> Vec<(RECT, i32)> {
        let bar = |(n, m): (usize, &Mon)| {
            let h = if self.barred(n) && !m.hidden { (BAR_H * m.scale).ceil() as i32 } else { 0 };
            (m.rc, m.rc.top + h)
        };
        self.mons.iter().enumerate().map(bar).collect()
    }

    /// Tira de baixo da barra as janelas que caíram lá.
    fn unsink(&mut self) {
        if wins::arrumando() {
            return;
        }
        // programa que insiste em voltar para lá ganha: não brigamos com ele
        self.sunk.retain(|_, v| v.1.elapsed() < Duration::from_secs(60));
        let tops: Vec<_> = self.tops().into_iter().filter(|t| t.1 > t.0.top).collect();
        for w in self.m.wins.iter().filter(|w| !w.min) {
            if self.sunk.get(&w.hwnd).is_none_or(|v| v.0 < 4) && tops.iter().any(|t| wins::unsink(w.hwnd, t.0, t.1)) {
                self.sunk.entry(w.hwnd).or_insert((0, Instant::now())).0 += 1;
            }
        }
    }

    /// Minimiza o que está no monitor em uso; se já está limpo, traz tudo de volta.
    fn stow(&mut self) {
        let (n, mon) = (self.at, self.mons[self.at].rc);
        self.refresh_windows();
        let mine = self.m.wins.iter().filter(|w| !w.min && wins::within(w.hwnd, mon));
        let mine: Vec<isize> = mine.map(|w| w.hwnd).collect();
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        let tops = self.tops();
        if self.stowed.entry(n).or_default().clique(&mine, tops).contains(&fg) {
            wins::rest();
        }
    }

    /// Conta ao Windows onde está o ícone de cada janela: é de lá que ela sai.
    fn tell_spots(&self) {
        let mut v: std::collections::HashMap<isize, Vec<RECT>> = Default::default();
        for (n, m) in self.mons.iter().enumerate().filter(|(n, m)| self.barred(*n) && !m.hidden) {
            for h in &self.s[K::Bar(n).i()].hits {
                let Act::App(i) = h.act else { continue };
                let px = |v: f32| (v * m.scale).round() as i32;
                let (x, y) = (m.rc.left + px(h.r.x), m.rc.top + px(h.r.y));
                let rc = RECT { left: x, top: y, right: x + px(h.r.w), bottom: y + px(h.r.h) };
                for w in self.m.apps.get(i).into_iter().flat_map(|a| &a.wins) {
                    v.entry(*w).or_default().push(rc);
                }
            }
        }
        crate::alvo::spots(v);
    }

    fn check_fullscreen(&mut self) {
        if !self.live {
            return;
        }
        input::EXCLUSIVE.store(wins::exclusive(), Relaxed);
        input::FULLSCREEN.store(self.mons.iter().any(|m| wins::fullscreen(m.rc)), Relaxed);
        for n in 0..self.mons.len() {
            // Com o foco noutro monitor, o jogo deste continua em tela cheia.
            let m = &self.mons[n];
            let full = wins::fullscreen(m.rc) || m.hidden && wins::covered(&self.m.wins, m.rc);
            // a busca ou um painel aberto por cima do jogo traz a barra junto
            let full = full && !(self.at == n && (self.shown(K::Search) || self.shown(K::Panel)));
            if full != m.hidden {
                self.mons[n].hidden = full;
                if full && self.at == n {
                    self.vanish(K::Peek);
                }
                for k in [K::Bar(n), K::Dial(n)] {
                    // num jogo, sai do caminho sem gastar um quadro
                    if full {
                        self.vanish(k)
                    } else if self.barred(n) {
                        self.show(k)
                    }
                }
            }
        }
        self.unsink();
    }

    // ------------------------------------------------------------ arquivos

    fn dropped(&mut self, paths: Vec<String>) {
        let mut added = 0;
        for p in paths {
            if !p.is_empty() && self.m.st.stash.len() < 200 && !self.m.st.stash.contains(&p) {
                self.m.st.stash.push(p);
                added += 1;
            }
        }
        if added > 0 {
            self.saved();
            self.flash(Flash::Stashed(added));
        }
    }

    fn drag_out(&mut self, i: usize) {
        let Some(path) = self.m.st.stash.get(i).cloned().filter(|_| self.live) else { return };
        let hwnd = self.s[DIAL.i()].hwnd;
        let done = (|| unsafe {
            let _ = ReleaseCapture();
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&path), None)?;
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject)?;
            caixa::step(caixa::PARADO); // arrastar segura esta volta o quanto a pessoa quiser
            SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK)
        })();
        match done {
            // movido para outra pasta: o caminho guardado não vale mais
            Ok(_) if !std::path::Path::new(&path).exists() => {
                self.m.st.stash.retain(|p| *p != path);
                self.saved();
            }
            Ok(_) => {}
            Err(_) => self.flash(Flash::Info(tr("Esse arquivo não está mais lá").into())),
        }
        self.dirty(DIAL);
    }

    // ------------------------------------------------------------ tempo e notícias

    fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        self.gpu_back();
        if self.live {
            wins::mend();
            taskbar::watch_guard();
            self.check_film();
            self.hold_place();
            self.tell_spots();
            // um jogo carregando pode ter segurado o teclado quando a busca abriu
            if self.shown(K::Search) && self.m.search.deaf {
                wins::focus(self.s[K::Search.i()].hwnd.0 as isize);
            }
            // Painel aberto sem teclado nem mouse em cima (um programa de administrador na frente
            // não cede o foco) não fica preso na tela.
            let mine = |s: &Surf| s.shown && unsafe { GetForegroundWindow() } == s.hwnd;
            let open = [K::Panel, K::Search].map(|k| &self.s[k.i()]);
            if open.iter().any(|s| s.shown) && !open.iter().any(|s| mine(s) || s.mouse.is_some()) {
                if self.lost_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(4) {
                    self.came_from = 0;
                    self.dismiss();
                }
            } else {
                self.lost_since = None;
            }
        }
        let now = Instant::now();
        unsafe {
            let _ = KillTimer(Some(self.s[0].hwnd), 2);
            let _ = KillTimer(Some(self.s[0].hwnd), 3);
        }
        // o aviso de que o mouse saiu da barra pode chegar depois de ele já estar no painel
        if self.s[K::Peek.i()].mouse.is_some() && self.shown(K::Peek) || self.pin() == Some(K::Peek) {
            self.over_away = None;
        }
        if self.over_away.is_some_and(|t| now - t >= Duration::from_millis(220)) {
            self.unpeek();
            self.over = None;
            self.dirty(DIAL);
        } else if let Some(o) = self.over.as_mut().filter(|o| o.due.is_some_and(|t| now >= t)) {
            o.due = None;
            self.peek();
        }
        for n in 0..self.mons.len() {
            if self.mons[n].hover.is_some_and(|t| now - t >= Duration::from_millis(400)) {
                self.mons[n].hover = None;
                if !FLOATS.iter().any(|k| *k != K::Peek && self.shown(*k)) {
                    self.set_dial(n, true);
                }
            }
            if self.mons[n].away.is_some_and(|t| now - t >= Duration::from_millis(300)) {
                self.mons[n].away = None;
                if self.s[K::Dial(n).i()].mouse.is_none() && self.pin() != Some(K::Dial(n)) {
                    self.set_dial(n, false);
                }
            }
        }
        // este tique pode ter chegado antes da hora de alguém: remarca o que ainda espera
        let ms = Duration::from_millis;
        let mut wait: Vec<Instant> = self.mons.iter().filter_map(|m| m.hover.map(|t| t + ms(400))).collect();
        wait.extend(self.mons.iter().filter_map(|m| m.away.map(|t| t + ms(300))));
        wait.extend(self.over_away.map(|t| t + ms(220)));
        wait.extend(self.over.as_ref().and_then(|o| o.due));
        wait.extend(self.m.next_lyric().map(|d| now + d)); // o verso troca na hora dele
        if let Some(t) = wait.into_iter().min() {
            self.wake(t.saturating_duration_since(now).as_millis() as u32 + 10);
        }
        let old = std::mem::replace(&mut self.m.now, Local::now());
        let minute = old.format("%H%M").to_string() != self.m.now.format("%H%M").to_string();
        if minute {
            self.dirty(BAR);
        }
        if self.m.flash.as_ref().is_some_and(|(f, at)| at.elapsed().as_secs() >= f.secs()) {
            self.m.flash = None;
            self.dirty(DIAL);
        }
        let clock = self.m.now.naive_local();
        let due = |t: &Todo| t.late(clock) && !t.told;
        if self.m.st.todos.iter().any(due) {
            let mut names = Vec::new();
            for t in self.m.st.todos.iter_mut().filter(|t| due(t)) {
                t.told = true;
                names.push(t.text.clone());
            }
            let more = if names.len() > 1 { format!(" (+{})", names.len() - 1) } else { String::new() };
            self.flash(Flash::Due(format!("{}{more}", names[0])));
            self.saved();
            if self.live {
                unsafe {
                    let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                }
            }
        }
        if let Some(t) = &self.m.timer {
            if t.since.is_some() && t.left().is_zero() {
                let (focus, what) = (t.focus, t.what.clone());
                self.m.timer = None;
                self.flash(Flash::TimerDone { focus, what });
                if self.live {
                    unsafe {
                        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONASTERISK);
                    }
                }
            }
            self.dirty(DIAL);
            self.dirty(BAR);
            if self.m.panel == Panel::Foco {
                self.dirty(K::Panel);
            }
        }
        if self.m.media.as_ref().is_some_and(|m| m.playing) && self.shown(K::Peek) && self.m.peek.music {
            self.dirty(K::Peek);
        }
        if minute || self.mons.iter().any(|m| m.open > 0.0) || self.m.media.as_ref().is_some_and(|m| m.playing) {
            self.dirty(DIAL);
        }
        self.refresh_windows();
        self.check_fullscreen();
        self.screen_time();
        if self.live && self.m.cfg.esconder_barra_do_windows {
            taskbar::keep_hidden(); // o Explorer às vezes a mostra por conta própria
        }
        // Alt solto fora do nosso alcance (tela do UAC, por exemplo): não fica preso aberto.
        if self.live && self.shown(K::Switch) && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0 {
            input::SWITCHING.store(false, Relaxed);
            self.switching(3);
        }
        // com jogo ou tela cheia, ninguém vê a troca e ela só atrapalharia
        let every = Duration::from_secs(u64::from(self.m.cfg.trocar_animado) * 60);
        if every.is_zero() || self.m.cfg.vivos.is_empty() {
            self.troca_at = now;
        } else if now.duration_since(self.troca_at) >= every && !self.mons.iter().any(|m| m.hidden) {
            self.pulos = 0;
            self.proximo_vivo();
        }
        if self.unsaved && now >= self.save_at {
            self.save_at = now + Duration::from_secs(60);
            self.unsaved = false;
            self.m.st.save();
            self.m.cfg.save();
        }
    }

    /// Outro programa escondeu, minimizou ou empurrou a barra? Ela volta para o lugar.
    fn hold_place(&mut self) {
        for s in self.s.iter().filter(|s| s.shown) {
            unsafe {
                // minimizada ainda conta como visível: é preciso perguntar as duas coisas
                if IsIconic(s.hwnd).as_bool() || !IsWindowVisible(s.hwnd).as_bool() {
                    let _ = ShowWindow(s.hwnd, SW_SHOWNOACTIVATE);
                }
                let mut r = RECT::default();
                let _ = GetWindowRect(s.hwnd, &mut r);
                let q = s.rc;
                if (r.left, r.top, r.right - r.left, r.bottom - r.top) != q {
                    let _ = SetWindowPos(s.hwnd, Some(self.level()), q.0, q.1, q.2, q.3, SWP_NOACTIVATE);
                }
            }
        }
    }

    /// Pergunta o que está em cada monitor e o que já foi baixado.
    fn look_walls(&self) {
        if self.live {
            papel::agora(self.m.cfg.vivos.clone(), self.svc.out.clone());
        }
    }

    fn load_walls(&mut self, fresh: bool) {
        let w = &mut self.m.walls;
        if fresh {
            w.gen_ += 1;
            w.items.clear();
            w.thumbs.clear();
            (w.page, w.more, w.error, w.corrigido) = (0, false, None, None);
            (self.scroll, self.scroll_at, self.scroll_v) = (0.0, 0.0, 0.0);
        }
        w.page += 1;
        w.loading = self.live;
        papel::LATEST.store(w.gen_, Relaxed);
        if self.live {
            let _ =
                self.svc.find.send(Find {
                    cat: w.cat,
                    look: self.m.cfg.tema,
                    q: w.corrigido.clone().unwrap_or(w.q.clone()),
                    tint: self.m.cfg.papel_nas_cores_do_tema,
                    page: w.page,
                    gen_: w.gen_,
                    vivos: self.m.st.vivos.clone(),
                    canal: w.canal.clone().filter(|_| w.cat == papel::Cat::Vivos && w.q.is_empty()),
                    so: w.pasta.as_ref().filter(|_| w.cat == papel::Cat::Baixados).map(|p| {
                        w.mine.iter().filter(|k| papel::assunto(&self.m.st.papeis, k) == *p).cloned().collect()
                    }),
                });
        }
        self.dirty(K::Panel);
    }

    fn use_wall(&mut self, w: papel::Wall) {
        if self.m.walls.cat == papel::Cat::Vivos && self.m.walls.q.is_empty() && self.m.walls.items.contains(&w) {
            return self.use_vivo(&w.id);
        }
        // uma troca por vez: a onda anterior termina antes
        if self.m.walls.busy.is_some() || !self.live {
            return;
        }
        // o parado ficaria escondido atrás do animado
        if !self.m.cfg.vivos.is_empty() {
            self.no_vivo();
            self.saved();
        }
        // de onde veio: nos baixados, cada um fica com os do seu assunto
        let at = &self.m.walls;
        if matches!(w.from, papel::From::Net { .. }) {
            let what = if at.q.is_empty() { at.cat.name().into() } else { papel::BUSCAS.to_string() };
            self.m.st.papeis.insert(w.id.clone(), (what, w.about.clone()));
            self.m.st.save();
        }
        self.m.walls.busy = Some((w.id.clone(), -1.0));
        self.m.walls.sent = self.m.walls.at;
        let _ = self.svc.paper.send(PaperCmd::Use(w, self.m.walls.at, self.wavy()));
    }

    // ------------------------------------------------------------ papel animado

    /// Toca isto no monitor escolhido, com os ajustes de quem estava lá.
    pub fn use_vivo(&mut self, what: &str) {
        let fonte = what.trim().trim_matches('"').to_string();
        if let Some(c) = vivo::canal(&fonte) {
            let known = self.m.st.canais.iter().any(|k| k.id == c);
            if !known && self.m.st.canais.len() >= 12 {
                self.m.walls.error = Some(tr("Já são 12 canais. Tire um para pôr outro").into());
                return self.dirty(K::Panel);
            }
            (self.m.walls.cat, self.m.walls.q) = (papel::Cat::Vivos, String::new());
            return self.open_canal(Some(c));
        }
        if let Err(e) = vivo::ler(&fonte) {
            self.m.walls.error = Some(e.into());
            return self.dirty(K::Panel);
        }
        let at = self.m.walls.at;
        let base = self.m.vivo().cloned().unwrap_or_default();
        let same = base.fonte == fonte;
        let new = vivo::Vivo { fonte: fonte.clone(), monitor: vec![], estender: at == Onde::Estender, ..base };
        self.m.walls.before = Some(self.m.cfg.vivos.clone());
        self.put_vivo(Some(new));
        let known = self.m.st.vivos.iter().position(|v| v.fonte == fonte).map(|i| self.m.st.vivos.remove(i));
        let known = known.unwrap_or(vivo::Salvo { nome: vivo::nome(&fonte), fonte: fonte.clone() });
        let w = &mut self.m.walls;
        let shown = w.items.iter().any(|i| i.id == fonte);
        if w.cat == papel::Cat::Vivos && w.canal.is_none() && !shown {
            w.items.insert(0, papel::vivo(&known));
        }
        self.m.st.vivos.insert(0, known);
        // colou um link com um canal aberto: mostra a lista em que ele entrou
        let elsewhere = w.canal.is_some() && !shown;
        w.error = None;
        self.troca_at = Instant::now();
        (w.opening, w.baixando) = ((!same).then_some(fonte), 0);
        if elsewhere {
            self.open_canal(None);
        }
        self.saved();
    }

    fn open_canal(&mut self, c: Option<String>) {
        self.m.walls.canal = c;
        self.load_walls(true);
        // o que já se sabe do canal aparece na hora, e a rede só atualiza
        if let Some(k) = self.m.st.canais.iter().find(|k| Some(&k.id) == self.m.walls.canal.as_ref()) {
            self.m.walls.items = papel::do_canal(k);
        }
    }

    /// O próximo da turma em cada monitor, sem mexer nos ajustes.
    fn proximo_vivo(&mut self) {
        self.troca_at = Instant::now();
        let mut to = self.m.cfg.vivos.clone();
        for v in &mut to {
            let all = self.m.turma(&v.fonte);
            let i = all.iter().position(|s| s.fonte == v.fonte).map_or(0, |i| i + 1);
            if let Some(s) = all.get(i % all.len().max(1)) {
                v.fonte = s.fonte.clone();
            }
        }
        if to != self.m.cfg.vivos {
            self.m.cfg.vivos = to;
            self.m.walls.opening = None;
            self.unsaved = true;
            self.play_vivos();
            self.dirty(K::Panel);
        }
    }

    fn put_vivo(&mut self, new: Option<vivo::Vivo>) {
        let at = if let Onde::Um(q) = self.m.walls.at { Some(q) } else { None };
        self.m.cfg.vivos = vivo::encaixar(&self.m.cfg.vivos, &self.m.walls.screens, at, new);
    }

    fn no_vivo(&mut self) {
        self.put_vivo(None);
        (self.m.walls.opening, self.m.walls.error) = (None, None);
    }

    /// Muda o animado do monitor escolhido; com "Todos", todos eles.
    fn tune(&mut self, f: impl Fn(&mut vivo::Vivo)) {
        let one = if let Onde::Um(q) = self.m.walls.at { Some(q) } else { None };
        let own = one.is_some_and(|q| self.m.cfg.vivos.iter().any(|v| v.monitor == q));
        for v in &mut self.m.cfg.vivos {
            if one.is_none_or(|q| if own { v.monitor == q } else { v.monitor.is_empty() }) {
                f(v);
            }
        }
        self.play_vivos();
    }

    /// Conta ao motor o que deve tocar e segue as cores do que está no monitor principal.
    fn play_vivos(&mut self) {
        if !self.live {
            return;
        }
        let _ = self.svc.vivo.send(self.m.cfg.vivos.clone());
        let main = self.m.walls.screens.first().copied().unwrap_or_default();
        let on = self.m.cfg.vivos.iter().find(|v| v.monitor == main);
        let on = on.or(self.m.cfg.vivos.iter().find(|v| v.monitor.is_empty()));
        let pic = on.map(|v| vivo::retrato(&v.fonte)).filter(|p| p.is_file());
        let new = vivo::PRINCIPAL.lock().is_ok_and(|mut p| std::mem::replace(&mut *p, pic.clone()) != pic);
        if new {
            let _ = self.svc.load.send(LoadCmd::Wallpaper);
        }
    }

    fn vivo_news(&mut self, c: vivo::Conta) {
        use vivo::Conta::*;
        let w = &mut self.m.walls;
        match c {
            Pronto(f) => {
                self.pulos = 0;
                if w.opening.as_ref() == Some(&f) {
                    (w.opening, w.error, w.before) = (None, None, None);
                }
                self.look_walls();
            }
            Erro(f, why) => {
                if !self.m.cfg.vivos.iter().any(|v| v.fonte == f) {
                    return; // já trocaram por outro
                }
                // no revezamento, o que não abre dá a vez ao próximo; poucos, para não correr sem internet
                if self.m.cfg.trocar_animado > 0 && w.opening.is_none() && self.pulos < 4 {
                    self.pulos += 1;
                    return self.proximo_vivo();
                }
                w.error = Some(why.clone());
                // acabou de ser escolhido e não abre: some da lista e volta o que tocava
                if w.opening.take().as_ref() == Some(&f)
                    && let Some(old) = w.before.take()
                {
                    let known = old.iter().any(|v| v.fonte == f) || vivo::retrato(&f).is_file();
                    if !known {
                        w.items.retain(|i| i.id != f);
                        self.m.st.vivos.retain(|v| v.fonte != f);
                    }
                    self.m.cfg.vivos = old;
                    self.saved();
                }
                if !self.shown(K::Panel) {
                    self.flash(Flash::Info(why));
                }
            }
            Baixando(f, n) => {
                if w.opening.as_ref() == Some(&f) {
                    w.baixando = n;
                }
            }
            Nome(f, n) => {
                w.items.iter_mut().filter(|i| i.id == f).for_each(|i| i.about = n.clone());
                self.m.st.vivos.iter_mut().filter(|v| v.fonte == f).for_each(|v| v.nome = n.clone());
                self.unsaved = true;
            }
            Retrato(f) => {
                if let Ok(mut p) = vivo::PRINCIPAL.lock() {
                    *p = None; // o arquivo tem o mesmo nome, mas a imagem é outra
                }
                self.play_vivos();
                if self.live {
                    let (out, g) = (self.svc.out.clone(), w_gen(&self.m));
                    std::thread::spawn(move || {
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        }
                        let p = vivo::retrato(&f);
                        let img = crate::gfx::decode(crate::gfx::Src::Path(&p.to_string_lossy()), 320).ok();
                        out.send(Msg::Thumb(g, f, img));
                    });
                }
            }
        }
        self.dirty(K::Panel);
    }

    fn wavy(&self) -> bool {
        self.motion && !input::FULLSCREEN.load(Relaxed)
    }

    fn screen_time(&mut self) {
        let dt = std::mem::replace(&mut self.screen_at, Instant::now()).elapsed().as_secs_f32();
        let mut li = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let idle = unsafe {
            let _ = GetLastInputInfo(&mut li);
            GetTickCount().wrapping_sub(li.dwTime)
        };
        // Pulo grande = o PC dormiu. Dois minutos sem tocar em nada = ninguém olhando.
        if dt > 5.0 || idle > 120_000 {
            return;
        }
        self.screen_acc += dt;
        if self.screen_acc < 1.0 {
            return;
        }
        let secs = self.screen_acc as u32;
        self.screen_acc -= secs as f32;
        let fg = unsafe { GetForegroundWindow() }.0 as isize;
        if let Some(app) = self.m.wins.iter().find(|w| w.hwnd == fg).map(|w| w.app.clone()) {
            *self.m.st.screen.entry(self.m.now.date_naive()).or_default().entry(app).or_default() += secs;
            self.unsaved = true;
            if self.m.panel == Panel::Tela {
                self.dirty(K::Panel);
            }
        }
    }

    fn news(&mut self, msg: Msg) {
        match scrub(msg) {
            Msg::Sys(mut s) => {
                if let Some((open, _)) = &self.m.proc_open {
                    // com as opções abertas, a lista não troca de ordem embaixo do mouse
                    let old = &self.m.sys.procs;
                    let at = |q: &Proc| old.iter().position(|o| o.name == q.name).unwrap_or(usize::MAX);
                    if !s.procs.iter().any(|q| q.name == *open) {
                        s.procs.truncate(5);
                        s.procs.extend(old.iter().find(|q| q.name == *open).cloned());
                    }
                    s.procs.sort_by_key(at);
                }
                self.m.sys = s;
                if self.shown(K::Panel) && matches!(self.m.panel, Panel::Sistema(_)) {
                    self.want_icons(
                        self.m.sys.procs.iter().map(|p| p.key.clone()).filter(|k| !k.is_empty()).collect::<Vec<_>>(),
                    );
                }
            }
            Msg::Place(r) => {
                self.m.locating = false;
                match r {
                    Ok(c) => {
                        self.commit_input(false);
                        self.m.cfg.cidade = c;
                        self.saved();
                    }
                    Err(e) => self.m.place_error = Some(e),
                }
            }
            Msg::Killed(name, done, denied) => self.flash(Flash::Info(match (done, denied) {
                (_, 1..) => tf!("{} é de administrador: use o Gerenciador", name),
                (0, _) => tf!("{} já tinha fechado", name),
                _ => tf!("{} encerrado", name),
            })),
            Msg::Tray(mut t) => {
                // cada ícone tem lugar fixo: quem sai e volta não empurra os outros
                for x in &t {
                    let k = (x.exe.clone(), x.id);
                    if self.tray_at.len() < 500 && !self.tray_at.contains(&k) {
                        self.tray_at.push(k);
                    }
                }
                t.sort_by_key(|x| self.tray_at.iter().position(|k| k.0 == x.exe && k.1 == x.id));
                self.m.tray = t;
                self.dirty(BAR);
            }
            Msg::Volume(v, mute) => {
                let same = (self.m.vol - v).abs() < 0.015 && self.m.mute == mute;
                (self.m.vol, self.m.mute) = (v, mute);
                if std::mem::replace(&mut self.seen_volume, true) && !same && !self.shown(K::Panel) {
                    self.flash(Flash::Volume);
                }
            }
            Msg::Hitch(mut h) => {
                let s = &self.m.sys;
                if let Some(p) = s.procs.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu)).filter(|p| p.cpu >= 0.05) {
                    h.top = tf!("{}, {:.0}% da CPU", p.name, p.cpu * 100.0);
                }
                if self.live {
                    let mem = s.mem_used as f64 / s.mem_total.max(1) as f64 * 100.0;
                    let line = format!(
                        "{} | {} | CPU {:.0}%, memória {mem:.0}%",
                        h.at.format("%d/%m/%Y %H:%M:%S"),
                        h.text() + &if h.whole { String::new() } else { format!(" [{}]", h.what) },
                        s.cpu * 100.0
                    );
                    std::thread::spawn(move || caixa::keep(&line)); // o disco pode ser quem está travado
                }
                self.m.hitch = Some(h);
                if matches!(self.m.panel, Panel::Sistema(_)) {
                    self.dirty(K::Panel);
                }
            }
            Msg::Spotify(t) => {
                if t.aqui && !self.m.spotify.aqui {
                    self.m.music_vol = Some((0.6, false)); // como o aparelho nasce
                    self.m.lyrics.clear();
                }
                self.m.spotify = *t;
                self.vol_done();
                self.blend();
                self.dirty(K::Peek);
                self.dirty(K::Panel);
            }
            Msg::MusicVol(v) => {
                self.mix = v;
                self.blend();
            }
            Msg::Media(mut m) => {
                // O player demora a confirmar o play/pause: até lá vale o que foi pedido, sem piscar.
                if let (Some((want, at)), Some(x)) = (self.media_ask, &mut m) {
                    if x.playing == want || at.elapsed() > Duration::from_secs(2) {
                        self.media_ask = None;
                    } else {
                        x.playing = want;
                    }
                }
                let id = m.as_ref().map(|m| format!("{}\n{}", m.title, m.artist)).unwrap_or_default();
                if let (Some(old), Some(x)) = (&self.m.media, &mut m)
                    && (&old.title, &old.artist) == (&x.title, &x.artist)
                {
                    let (was, off) = (old.now(), x.now() - old.now());
                    let asked = self.seek_ask.is_some_and(|t| t.elapsed() < Duration::from_millis(1800));
                    if asked && off.abs() > 1.5 {
                        (x.pos, x.at) = (was, Instant::now()); // ainda não pulou: não volta atrás
                    } else if x.playing && old.playing && off.abs() < 0.6 {
                        // cada leitura erra um pouco: corrige aos poucos, sem a letra tremer
                        // atrasada, espera parada: voltar faria o verso ir e vir
                        let fix = off * 0.3;
                        let hold = Duration::from_secs_f32((-fix).max(0.0));
                        (x.pos, x.at) = (was + fix.max(0.0), Instant::now() + hold);
                    }
                }
                if m.is_none() && self.m.peek.music {
                    self.unpeek();
                }
                let words = self.live && self.m.cfg.letras_de_musica && !self.m.spotify.aqui;
                let known = m.as_ref().is_none_or(|m| m.dur > 0.0); // a duração chega depois do nome
                if id != self.lyrics_for {
                    self.m.lyrics.clear();
                    self.m.lyrics_busy = words && m.as_ref().is_some_and(|m| !m.web);
                }
                if id != self.lyrics_for && known {
                    self.lyrics_for = id;
                    if let Some(m) = m.as_ref().filter(|m| words && !m.web) {
                        let _ = self.svc.net.send(NetCmd::Lyrics(m.title.clone(), m.artist.clone(), m.dur));
                    }
                }
                self.m.media = m;
                self.blend();
            }
            // a resposta pode ser da música que já passou
            Msg::Lyrics(id, l) if id == self.lyrics_for => {
                (self.m.lyrics, self.m.lyrics_busy) = (l, false);
                self.wake(10);
            }
            Msg::Lyrics(..) => {}
            Msg::Links(l) => {
                let new = l.devices.iter().find(|d| !self.m.links.devices.iter().any(|o| o.0 == d.0)).cloned();
                self.m.links = l;
                if let (true, Some(d)) = (std::mem::replace(&mut self.seen_links, true), new) {
                    self.flash(Flash::Device(d.0, d.1));
                }
            }
            Msg::Weather(w) => self.m.weather = w,
            Msg::Coins(c) => self.m.coins = c,
            Msg::Github(g) => self.m.github = g,
            Msg::Ics(e, err) => (self.m.ics, self.m.ics_error) = (e, err),
            Msg::Notifs(Ok(v)) => {
                let new = v.iter().find(|n| !self.m.notifs.iter().any(|o| o.id == n.id)).cloned();
                self.m.notifs = v;
                if let (true, Some(n)) = (std::mem::replace(&mut self.seen_notifs, true), new) {
                    self.flash(services::code_in(&n).map(Flash::Code).unwrap_or(Flash::Message(n)));
                }
            }
            Msg::Notifs(Err(e)) => self.m.notif_error = Some(e),
            Msg::Custom(i, s) => drop(self.m.custom.insert(i, s)),
            Msg::Icon(k, i) => {
                if let Some(i) = i {
                    self.m.icons.insert(k, i);
                }
                for k in [K::Search, K::Switch, K::Peek, BAR, K::Panel] {
                    self.dirty(k);
                }
            }
            Msg::Index(ix) => {
                let far = std::mem::take(&mut self.ix.far);
                self.ix = Index { far, ..ix };
                self.adopt_pins();
                // fixado antes de o atalho dele ser achado: ganha o desenho certo
                for p in self.m.cfg.fixados.iter_mut().filter(|p| p.id.contains("://")) {
                    if let Some((_, n)) = self.ix.apps.iter().find(|a| a.1.id == p.id) {
                        p.exe = n.exe.clone();
                    }
                }
                wins::learn(self.ix.apps.iter().map(|a| &a.1));
                self.refresh_windows();
                self.refound();
            }
            Msg::Disks(f) => {
                self.ix.far = f;
                self.refound();
            }
            Msg::Photo(mut p, blur) => {
                if let Some(c) = Col::hex(&self.m.cfg.destaque) {
                    let (_, ch, h) = crate::theme::to_oklch(c);
                    p.accent = Palette::new((0.0, h), (ch, h)).accent;
                }
                (self.m.photo, self.m.blur) = (p, blur);
                self.reskin();
            }
            Msg::Bright(b) => self.m.bright = Some(b),
            Msg::Info(s) => self.flash(Flash::Info(s)),
            Msg::Walls(g, _) | Msg::Thumb(g, _, _) | Msg::WallBit(g, _) if g != self.m.walls.gen_ => return,
            Msg::WallBit(_, v) => {
                let w = &mut self.m.walls;
                for (i, img) in v {
                    if w.items.len() < 600 && !w.items.iter().any(|x| x.id == i.id) {
                        img.map(|t| w.thumbs.insert(i.id.clone(), t));
                        w.items.push(i);
                    }
                }
                return self.dirty(K::Panel);
            }
            Msg::WallNow(a) => {
                let w = &mut self.m.walls;
                w.faces.clear();
                // depois de reabrir, o que está em uso vem do Windows
                if w.current.iter().all(String::is_empty) {
                    let on = |s: &[i32; 4]| a.telas.iter().find(|t| t.0 == *s).map(|t| t.1.clone()).unwrap_or_default();
                    w.current = w.screens.iter().map(on).collect();
                }
                w.faces.extend(a.telas.into_iter().filter_map(|(rc, _, i)| Some((rc, i?))));
                (w.mine, w.bytes) = (a.baixados, a.bytes);
                return self.dirty(K::Panel);
            }
            Msg::Corrigido(g, q) => {
                if g == self.m.walls.gen_ {
                    self.m.walls.corrigido = Some(q);
                }
                return self.dirty(K::Panel);
            }
            Msg::Canal(g, c) => {
                if let (true, Some(c)) = (g == self.m.walls.gen_, c.checked()) {
                    // a lista chega em seguida: a de agora sai para a ordem ser a nova
                    self.m.walls.items.clear();
                    self.m.walls.canal = Some(c.id.clone());
                    match self.m.st.canais.iter_mut().find(|k| k.id == c.id) {
                        Some(k) => *k = c,
                        None => self.m.st.canais.push(c),
                    }
                    self.m.st.canais.truncate(12);
                    self.m.st.save();
                }
                return self.dirty(K::Panel);
            }
            Msg::Walls(_, got) => {
                let w = &mut self.m.walls;
                w.loading = false;
                match got {
                    Ok((v, more)) => {
                        // página vazia no meio do caminho não pode virar um laço de pedidos
                        w.more = more && (!v.is_empty() || !w.items.is_empty());
                        for i in v {
                            if w.items.len() < 600 && !w.items.iter().any(|x| x.id == i.id) {
                                w.items.push(i);
                            }
                        }
                    }
                    Err(e) => (w.error, w.more) = (Some(e), false),
                }
                return self.dirty(K::Panel);
            }
            Msg::Thumb(_, id, img) => {
                if let Some(i) = img {
                    self.m.walls.thumbs.insert(id, i);
                }
                return self.dirty(K::Panel);
            }
            Msg::Vivo(c) => return self.vivo_news(c),
            Msg::VivoFile(p) => {
                self.use_vivo(&p);
                if !self.shown(K::Panel) {
                    self.open_panel(Panel::Papeis, self.screen().0 / 2.0);
                }
                return;
            }
            Msg::WallBusy(id, f) => {
                self.m.walls.busy = Some((id, f));
                return self.dirty(K::Panel);
            }
            Msg::WallBefore(v) => {
                let ours = home().to_string_lossy().to_lowercase();
                let foreign = v.iter().all(|a| !a.papel.to_lowercase().starts_with(&ours));
                if self.m.cfg.papel_original.is_empty() && foreign && !v.is_empty() {
                    self.m.cfg.papel_original = v;
                    self.saved();
                }
            }
            Msg::WallDone(r) => {
                self.m.walls.busy = None;
                match r {
                    Ok(id) => {
                        if id.is_empty() {
                            self.m.cfg.papel_original.clear();
                            self.saved();
                        }
                        let w = &mut self.m.walls;
                        w.current.resize(w.screens.len().max(1), String::new());
                        match w.sent {
                            Onde::Um(q) if !id.is_empty() => {
                                if let Some(i) = w.screens.iter().position(|s| *s == q) {
                                    w.current[i] = id;
                                }
                            }
                            _ => w.current.fill(id),
                        }
                        let _ = self.svc.load.send(LoadCmd::Wallpaper);
                        self.look_walls();
                    }
                    Err(e) => self.flash(Flash::Info(e)),
                }
            }
        }
        for k in [BAR, DIAL, K::Panel] {
            self.dirty(k);
        }
    }

    fn reskin(&mut self) {
        let (from, to) = (self.m.skin, self.m.skin_for(self.m.cfg.tema));
        if !self.motion {
            self.m.skin = to;
        } else if from.look == to.look {
            // mesmo tema com outro papel: as cores passam de uma para a outra
            self.skins = Some((from, to, 0.0));
        } else {
            (self.m.skin, self.skins) = (to, None);
            for s in self.s.iter_mut().filter(|s| s.shown) {
                s.enter = s.enter.min(0.3);
                s.tw.clear();
            }
        }
        for k in self.all() {
            self.dirty(k);
        }
    }

    pub fn theme(&mut self, look: crate::theme::Look) {
        self.m.cfg.tema = look;
        // as sugestões da galeria seguem o tema
        self.m.walls.items.clear();
        self.m.walls.thumbs.clear();
        self.m.walls.loading = false;
        self.reskin();
        self.saved();
    }

    /// Desfaz tudo que mexemos no Windows.
    pub fn shutdown(&mut self) {
        self.m.st.save();
        if self.unsaved {
            self.m.cfg.save();
        }
        crate::model::flush(); // antes de tudo: num desligamento o Windows dá poucos segundos
        for k in FLOATS {
            self.vanish(k);
        }
        for k in self.all().into_iter().filter(|k| !k.floats()) {
            self.hide(k);
        }
        let end = Instant::now() + Duration::from_millis(400);
        while self.live && self.s.iter().any(|s| s.leaving) && Instant::now() < end {
            self.animate();
            unsafe {
                let _ = DwmFlush();
            }
        }
        if self.live {
            for n in 0..self.mons.len() {
                taskbar::release(self.s[K::Bar(n).i()].hwnd);
            }
            taskbar::unhide();
            taskbar::finish();
        }
    }
}

/// Altura das barrinhas para um nível de som, medida contra o mais alto de há pouco. Música quase
/// sem variação fica alta e calma: ampliar o tremor dela parecia reação a outro som.
fn height(v: f32, (lo, hi): &mut (f32, f32)) -> f32 {
    *lo = if v < *lo { v } else { *lo + (v - *lo) * 0.012 };
    *hi = if v > *hi { v } else { *hi + (v - *hi) * 0.012 };
    let span = (*hi - *lo).max(*hi * 0.4).max(0.02);
    if v < 0.002 { 0.0 } else { (1.0 - (*hi - v) / span).clamp(0.08, 1.0) }
}

#[cfg(test)]
mod order_tests {
    use super::*;

    #[test]
    fn explorador_e_um_icone_so() {
        let exe = wins::explorer();
        let win = |h: isize, aumid: &str| Win {
            hwnd: h,
            aumid: aumid.into(),
            key: wins::key(aumid, &exe),
            exe: exe.clone(),
            ..Default::default()
        };
        let list = [win(1, search::FILES), win(2, "")];
        let loose = group(&[], &list, &[], 0);
        assert_eq!(loose.len(), 1, "com e sem identidade própria, é o mesmo app");
        let pin = Pin { name: "Explorador".into(), id: search::FILES.into(), exe };
        let v = group(&[pin], &list, &[], 0);
        assert!(v.len() == 1 && v[0].wins.len() == 2, "fixado, as pastas abertas ficam nele");
    }

    #[test]
    fn alt_tab_por_ordem_de_uso() {
        let win = |h: isize, min| Win { hwnd: h, min, ..Default::default() };
        let order = |list: &[Win]| {
            let mut l = list.to_vec();
            USED.with_borrow(|u| by_use(&mut l, u));
            l.iter().map(|w| w.hwnd).collect::<Vec<_>>()
        };
        let (roblox, google, discord) = (101, 102, 103);
        // o empilhamento do Windows: o Discord, minimizado, no fim
        let list = [win(google, false), win(roblox, false), win(discord, true), win(104, false)];
        [discord, google, roblox].into_iter().for_each(|h| used(wins::hwnd(h)));
        assert_eq!(order(&list), [roblox, google, discord, 104]);
        used(wins::hwnd(discord));
        assert_eq!(order(&list), [discord, roblox, google, 104], "o escolhido vai para a frente");
        used(wins::hwnd(roblox));
        assert_eq!(order(&list), [roblox, discord, google, 104], "um Alt+Tab rápido alterna entre os dois");
        // do Roblox para o Google, e o Windows passa pelo Discord no caminho
        let (t, ms) = (Instant::now(), Duration::from_millis);
        came(wins::hwnd(discord), t);
        came(wins::hwnd(google), t + ms(60));
        assert_eq!(order(&list), [google, roblox, discord, 104], "quem só passou não conta");
        came(wins::hwnd(discord), t + ms(2000));
        came(wins::hwnd(roblox), t + ms(3000));
        assert_eq!(order(&list), [roblox, discord, google, 104], "quem ficou na frente conta");
        // escolhida aqui, mas demorou a chegar: um jogo saindo da tela cheia
        choose(google);
        came(wins::hwnd(discord), Instant::now());
        came(wins::hwnd(google), Instant::now() + ms(900));
        assert_eq!(order(&list), [google, roblox, discord, 104], "nem quando a troca demora");
    }
}

#[cfg(test)]
mod height_tests {
    use super::height;

    #[test]
    fn barrinhas_seguem_a_musica_sem_ampliar_tremor() {
        let mut gain = (0.0, 0.0);
        let mut go = |v: f32| height(v, &mut gain);
        for i in 0..200 {
            go(0.46 + 0.03 * (i % 2) as f32);
        }
        let (a, b) = (go(0.49), go(0.46));
        assert!(a - b < 0.25, "tremor de {}", a - b);
        assert!(go(0.25) < b - 0.3, "uma queda de verdade aparece");
        assert_eq!(go(0.0), 0.0);
    }
}

fn power(flag: &str) {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(system("shutdown.exe"));
    c.arg(flag).creation_flags(0x0800_0000);
    if flag != "/l" {
        c.args(["/t", "0"]);
    }
    let _ = c.spawn();
}

/// Tudo que veio de outro programa ou da internet passa por aqui antes de chegar à tela.
fn scrub(mut m: Msg) -> Msg {
    let fix = |s: &mut String, n: usize| *s = clean(s, n);
    let num = |v: &mut f32| *v = if v.is_finite() { v.clamp(-1e6, 1e6) } else { 0.0 };
    match &mut m {
        Msg::Media(Some(x)) => {
            fix(&mut x.title, 200);
            fix(&mut x.artist, 200);
            num(&mut x.pos);
            num(&mut x.dur);
        }
        Msg::Spotify(t) => {
            t.erro.iter_mut().for_each(|e| fix(e, 160));
            t.itens.truncate(60);
            t.itens.iter_mut().chain(&mut t.faixa).for_each(|i| {
                fix(&mut i.nome, 120);
                fix(&mut i.sub, 120);
            });
        }
        Msg::Lyrics(_, l) => {
            l.truncate(5000);
            l.iter_mut().for_each(|x| fix(&mut x.1, 300));
        }
        Msg::Links(l) => {
            l.net.iter_mut().for_each(|s| fix(s, 80));
            l.devices.truncate(30);
            l.devices.iter_mut().for_each(|d| fix(&mut d.0, 80));
        }
        Msg::Weather(Some(w)) => {
            fix(&mut w.city, 80);
            [&mut w.temp, &mut w.feels, &mut w.humidity, &mut w.wind].into_iter().for_each(num);
            w.hours.truncate(48);
            w.days.truncate(14);
            w.hours.iter_mut().for_each(|h| (num(&mut h.1), num(&mut h.2)).0);
            w.days.iter_mut().for_each(|d| (num(&mut d.2), num(&mut d.3)).0);
        }
        Msg::Tray(t) => t.truncate(60),
        Msg::Sys(s) => {
            s.procs.truncate(6);
            s.procs.iter_mut().for_each(|p| (fix(&mut p.name, 60), num(&mut p.cpu), num(&mut p.gpu)).0);
            if let Some(l) = &mut s.live {
                num(&mut l.ghz);
                l.busy.iter_mut().for_each(num);
                l.video.iter_mut().for_each(|v| (num(&mut v.load), v.temp.iter_mut().for_each(num)).0);
            }
        }
        Msg::Canal(_, c) => {
            fix(&mut c.nome, 60);
            c.videos.iter_mut().for_each(|v| fix(&mut v.nome, 120));
        }
        Msg::Vivo(c) => {
            if let vivo::Conta::Nome(_, n) | vivo::Conta::Erro(_, n) = c {
                fix(n, 160);
            }
        }
        Msg::Coins(c) => c.retain(|c| c.1.is_finite() && c.2.is_finite()),
        Msg::Notifs(Ok(v)) => {
            v.truncate(100);
            for n in v {
                fix(&mut n.app, 80);
                fix(&mut n.title, 200);
                fix(&mut n.body, 600);
            }
        }
        Msg::Volume(v, _) | Msg::Bright(v) | Msg::MusicVol(Some((v, _))) => {
            num(v);
            *v = v.clamp(0.0, 1.0);
        }
        Msg::Custom(_, s) | Msg::Info(s) => fix(s, 200),
        _ => {}
    }
    m
}

/// A janela pertence a este app do menu Iniciar?
fn same(p: &Pin, w: &Win) -> bool {
    if !w.aumid.is_empty() && p.id.eq_ignore_ascii_case(&w.aumid) {
        return true;
    }
    // Sites instalados como app usam o mesmo .exe do navegador, mas são outro app.
    let site = w.aumid.contains("_crx_") || p.id.contains("_crx_");
    let hosted = w.exe.ends_with("ApplicationFrameHost.exe");
    !site
        && !hosted
        && !w.key.starts_with('#')
        && !w.exe.is_empty()
        && (p.exe.eq_ignore_ascii_case(&w.exe) || p.id.eq_ignore_ascii_case(&w.exe))
}

/// Fixados primeiro, depois os abertos na ordem em que apareceram.
fn group(pins: &[Pin], list: &[Win], before: &[BarApp], fg: isize) -> Vec<BarApp> {
    let mut out: Vec<BarApp> = pins
        .iter()
        .enumerate()
        .map(|(i, p)| BarApp {
            key: wins::key(&p.id, &p.exe),
            name: p.name.clone(),
            pin: Some(i),
            ..Default::default()
        })
        .collect();
    let mut rest: Vec<BarApp> = Vec::new();
    for w in list {
        let a = match pins.iter().position(|p| same(p, w)) {
            Some(i) => &mut out[i],
            // pastas abertas às vezes têm identidade própria, às vezes não: é tudo o Explorador
            None => match rest.iter().position(|a| a.key == w.key || files(&a.key) && files(&w.key)) {
                Some(i) => &mut rest[i],
                None => {
                    rest.push(BarApp { key: w.key.clone(), name: w.app.clone(), ..Default::default() });
                    let n = rest.len() - 1;
                    &mut rest[n]
                }
            },
        };
        a.wins.push(w.hwnd);
        a.active |= w.hwnd == fg;
    }
    let place = |a: &BarApp| before.iter().position(|b| b.key == a.key).unwrap_or(usize::MAX);
    rest.sort_by_key(place);
    out.extend(rest);
    out
}

fn files(key: &str) -> bool {
    key.rsplit('|').next().is_some_and(|exe| exe.eq_ignore_ascii_case(&wins::explorer()))
}

fn clipboard() -> Option<String> {
    unsafe {
        OpenClipboard(None).ok()?;
        let s = GetClipboardData(CF_UNICODETEXT.0 as u32).ok().and_then(|h| {
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let s = PCWSTR(p).to_string().ok();
            let _ = GlobalUnlock(g);
            s
        });
        let _ = CloseClipboard();
        s
    }
}

/// `secret`: fica fora do histórico (Win+V) e da área de transferência na nuvem.
fn set_clipboard(s: &str, secret: bool) -> bool {
    let u: Vec<u16> = s.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let ok = (|| {
            EmptyClipboard()?;
            let g = GlobalAlloc(GMEM_MOVEABLE, u.len() * 2)?;
            let p = GlobalLock(g) as *mut u16;
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            std::ptr::copy_nonoverlapping(u.as_ptr(), p, u.len());
            let _ = GlobalUnlock(g);
            if secret {
                for f in [
                    w!("ExcludeClipboardContentFromMonitorProcessing"),
                    w!("CanIncludeInClipboardHistory"),
                    w!("CanUploadToCloudClipboard"),
                ] {
                    let z = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, 4)?;
                    let _ = SetClipboardData(RegisterClipboardFormatW(f), Some(HANDLE(z.0)));
                }
            }
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(g.0)))
        })()
        .is_ok();
        let _ = CloseClipboard();
        ok
    }
}

// ---------------------------------------------------------------- autoteste

/// Dirige a interface de verdade (janelas, placa de vídeo, serviços) numa área de
/// trabalho invisível. Devolve o que falhou.
pub fn selftest(a: &mut App) -> Vec<String> {
    let mut bad = Vec::new();
    let mut check = |ok: bool, what: &str| {
        println!("{} {what}", if ok { "ok    " } else { "FALHOU" });
        if !ok {
            bad.push(what.to_string());
        }
    };
    let run = |a: &mut App, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            a.turn(Duration::from_millis(20));
        }
    };
    let hwnd = |a: &App, k: K| a.s[k.i()].hwnd.0 as isize;
    let click = |a: &mut App, k: K, act: &Act| -> bool {
        let Some(rc) = a.s[k.i()].hits.iter().find(|h| h.act == *act).map(|h| h.r) else { return false };
        let (h, l) = (hwnd(a, k), a.lp(k, rc.x + rc.w / 2.0, rc.y + rc.h / 2.0));
        for m in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP] {
            a.on(h, m, 0, l);
        }
        true
    };
    let write = |a: &mut App, k: K, s: &str| {
        for c in s.encode_utf16() {
            let h = hwnd(a, k);
            a.on(h, WM_CHAR, c as usize, 0);
        }
    };
    let press = |a: &mut App, k: K, vk: VIRTUAL_KEY| {
        let h = hwnd(a, k);
        a.on(h, WM_KEYDOWN, vk.0 as usize, 0);
    };

    // Espera de verdade pelo que vem das threads, com teto.
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end && (a.ix.apps.is_empty() || a.m.sys.cpu_hist.len() < 2) {
        a.turn(Duration::from_millis(50));
    }
    check(!a.ix.apps.is_empty(), "índice de apps do menu Iniciar");
    check(a.m.sys.mem_total > 0 && a.m.sys.cpu_hist.len() >= 2, "leitura de CPU e memória");
    check(a.shown(BAR) && !a.s[0].hits.is_empty(), "barra desenhada com áreas clicáveis");
    check(a.m.photo != Palette::default(), "paleta tirada do papel de parede");
    for look in crate::theme::Look::ALL {
        a.theme(look);
        a.open_panel(Panel::Temas, 900.0);
        run(a, 40);
        check(a.m.skin.look == look && a.shown(K::Panel) && !a.quit, &format!("tema {}", look.name()));
        a.dismiss();
    }

    a.theme(crate::theme::Look::Aero);
    a.open_panel(Panel::Temas, 900.0);
    run(a, 900);
    let was = a.m.skin.panel.bg;
    let red = click(a, K::Panel, &Act::Vidro(Some(7)));
    run(a, 900);
    check(red && a.m.skin.panel.bg != was && a.m.skin.panel.bg.r > a.m.skin.panel.bg.b, "o vidro muda de cor");
    let back = click(a, K::Panel, &Act::Vidro(None));
    run(a, 900);
    check(back && a.m.skin.panel.bg == was, "e volta a seguir o papel");
    a.dismiss();

    check(click(a, BAR, &Act::Launcher) && a.shown(K::Search), "clique na marca abre a busca");
    write(a, K::Search, "18% de 240");
    run(a, 300);
    check(a.m.search.found.first().is_some_and(|f| f.title == "43,2"), "conta na busca");
    check(!a.m.icons.is_empty(), "ícones carregados");
    press(a, K::Search, VK_ESCAPE);
    check(!a.shown(K::Search), "Esc fecha a busca");

    check(a.motion && a.s[K::Search.i()].leaving, "a busca sai com animação");
    run(a, 400);
    check(!unsafe { IsWindowVisible(a.s[K::Search.i()].hwnd) }.as_bool(), "e some no fim");
    a.open_panel(Panel::Config, 600.0);
    check(a.s[K::Panel.i()].enter < 1.0, "o painel entra com animação");
    a.on(hwnd(a, K::Panel), WM_MOUSEWHEEL, (-240i16 as u16 as usize) << 16, 0);
    a.turn(Duration::ZERO);
    let (to, at) = (a.scroll, a.scroll_at);
    run(a, 900);
    check(to == 0.0 || (at < to && a.scroll_at == a.scroll), "a rolagem desliza e chega");
    // parada há tempo, a roda chega no meio da espera, como na vida real
    (a.scroll, a.scroll_at) = (0.0, 0.0);
    run(a, 100);
    let h = a.s[K::Panel.i()].hwnd.0 as isize;
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(90));
        let _ = unsafe {
            PostMessageW(Some(wins::hwnd(h)), WM_MOUSEWHEEL, WPARAM((-240i16 as u16 as usize) << 16), LPARAM(0))
        };
    });
    let end = Instant::now() + Duration::from_secs(2);
    while a.scroll == 0.0 && Instant::now() < end {
        a.turn(Duration::from_millis(400));
    }
    a.turn(Duration::ZERO);
    check(a.scroll > 60.0 && a.scroll_at < a.scroll * 0.45, "e sai do lugar devagar, sem salto no primeiro quadro");
    run(a, 600);
    let end = Instant::now() + Duration::from_secs(4);
    let mut still = 0;
    while Instant::now() < end && still < 5 {
        still = if a.animate() || a.s.iter().any(|s| s.shown && s.flow) { 0 } else { still + 1 };
        a.turn(Duration::from_millis(10));
    }
    check(still >= 5, "parado, não gasta quadro nenhum");

    // papel animado: colar, ajustar, errar, guardar e desligar, sempre pela tela
    a.open_panel(Panel::Papeis, 960.0);
    run(a, 60);
    let link = "https://youtu.be/dQw4w9WgXcQ";
    let paste = |a: &mut App, s: &str| {
        click(a, K::Panel, &Act::Input(Input::Vivo));
        write(a, K::Panel, s);
        press(a, K::Panel, VK_RETURN);
        run(a, 60);
    };
    check(click(a, K::Panel, &Act::Cat(papel::Cat::Vivos)), "a galeria tem a aba dos animados");
    run(a, 200);
    paste(a, "isto não é um link");
    check(a.m.cfg.vivos.is_empty() && a.m.walls.error.is_some(), "texto que não é link vira aviso");
    paste(a, link);
    check(a.m.cfg.vivos.len() == 1 && a.m.walls.items.iter().any(|i| i.id == link), "link colado toca e fica guardado");
    a.news(Msg::Vivo(vivo::Conta::Pronto(link.into())));
    run(a, 60);
    let half = Act::VivoSet(ui::Ajuste::Velocidade(50));
    check(click(a, K::Panel, &half) && a.m.cfg.vivos[0].velocidade == 50, "velocidade muda num clique");
    check(click(a, K::Panel, &Act::VivoMute) && a.m.cfg.vivos[0].volume > 0, "o som liga num clique");
    let fps = Act::VivoSet(ui::Ajuste::Quadros(30));
    check(!click(a, K::Panel, &fps), "limite de quadros fica desligado no YouTube, onde não vale");
    paste(a, "https://exemplo.com/quebrado.mp4");
    check(a.m.cfg.vivos[0].fonte != link, "o novo entra no lugar do antigo");
    a.news(Msg::Vivo(vivo::Conta::Erro("https://exemplo.com/quebrado.mp4".into(), "Não abriu".into())));
    let back = a.m.cfg.vivos.len() == 1 && a.m.cfg.vivos[0].fonte == link;
    check(back && a.m.st.vivos.len() == 1, "se o novo não abre, volta o que tocava");
    run(a, 60);
    check(click(a, K::Panel, &Act::VivoStop) && a.m.cfg.vivos.is_empty(), "desligar tira o animado");
    run(a, 60);
    let one = a.m.walls.items.iter().position(|i| i.id == link);
    let again = one.is_some_and(|i| click(a, K::Panel, &Act::WallUse(i)));
    check(again && a.m.cfg.vivos.len() == 1, "o guardado volta num clique na miniatura");
    a.open_panel(Panel::Rapido, 1800.0);
    run(a, 60);
    check(click(a, K::Panel, &Act::VivoOff) && a.m.cfg.vivos.is_empty(), "dá para desligar pelo acesso rápido");
    a.open_panel(Panel::Papeis, 960.0);
    run(a, 60);
    let gone = click(a, K::Panel, &Act::VivoDel(0)) && a.m.st.vivos.is_empty();
    check(gone && a.m.walls.items.is_empty(), "o × tira da lista");
    // canais do YouTube
    paste(a, "https://www.youtube.com/@Exemplo/videos");
    check(a.m.walls.canal.as_deref() == Some("@Exemplo") && a.m.cfg.vivos.is_empty(), "link de canal abre o canal");
    let c = "UCSMOQeBJ2RAnuFungnQOxLg";
    let video = |i: usize| format!("https://www.youtube.com/watch?v=dQw4w9WgXc{i}");
    let videos = (0..3).map(|i| vivo::Salvo { fonte: video(i), nome: format!("Vídeo {i}") }).collect();
    let got = vivo::Canal { id: c.into(), nome: "Exemplo".into(), videos };
    let g = a.m.walls.gen_;
    a.news(Msg::Canal(g, got.clone()));
    a.news(Msg::Walls(g, Ok((papel::do_canal(&got), false))));
    run(a, 60);
    check(a.m.st.canais.len() == 1 && a.m.walls.items.len() == 3, "o canal fica guardado com os vídeos");
    check(click(a, K::Panel, &Act::WallUse(2)) && a.m.cfg.vivos[0].fonte == video(2), "vídeo do canal toca num clique");
    a.news(Msg::Vivo(vivo::Conta::Pronto(video(2))));
    run(a, 60);
    let every = Act::VivoSet(ui::Ajuste::Troca(15));
    check(click(a, K::Panel, &every) && a.m.cfg.trocar_animado == 15, "troca sozinho a cada 15 minutos");
    a.proximo_vivo();
    check(a.m.cfg.vivos[0].fonte == video(0), "depois do último, volta ao primeiro do canal");
    a.news(Msg::Vivo(vivo::Conta::Erro(video(0), "O dono não deixa".into())));
    check(a.m.cfg.vivos[0].fonte == video(1), "no revezamento, o que não abre dá a vez ao próximo");
    for i in [1, 2, 0, 1, 2, 0] {
        a.news(Msg::Vivo(vivo::Conta::Erro(video(i), "Sem internet".into())));
    }
    check(a.pulos == 4 && a.m.walls.error.is_some(), "sem internet, ele para de pular e avisa");
    run(a, 60);
    check(click(a, K::Panel, &Act::VivoHide) && a.m.cfg.esconder_miniaturas, "dá para esconder as miniaturas");
    run(a, 60);
    let home = click(a, K::Panel, &Act::Canal(None)) && a.m.walls.canal.is_none();
    run(a, 60);
    let back = click(a, K::Panel, &Act::Canal(Some(c.into()))) && a.m.walls.items.len() == 3;
    check(home && back, "vai e volta entre os guardados e o canal");
    run(a, 60);
    check(click(a, K::Panel, &Act::CanalDel) && a.m.st.canais.is_empty(), "tirar o canal");
    a.act(K::Panel, Act::VivoOff);
    (a.m.cfg.trocar_animado, a.m.cfg.esconder_miniaturas) = (0, false);
    let cat = |a: &mut App, c| {
        run(a, 200);
        click(a, K::Panel, &Act::Cat(c)) && a.m.walls.cat == c
    };
    check(cat(a, papel::Cat::Tema) && cat(a, papel::Cat::Espaco), "categorias ficam em Descobrir");
    check(cat(a, papel::Cat::Baixados), "os baixados têm aba própria");
    a.m.walls.items =
        ["local:a1.jpg", "local:b2.png"].map(|i| papel::Wall { id: i.into(), ..Default::default() }).into();
    a.m.walls.current = vec!["a1".into()];
    a.dirty(K::Panel);
    run(a, 200);
    let bin = |a: &App, i| a.s[K::Panel.i()].hits.iter().any(|h| h.act == Act::WallDel(i));
    check(!bin(a, 0) && bin(a, 1), "dá para apagar um baixado, menos o que está na tela");
    a.m.walls.mine = ["nasa-1", "nasa-2", "museu-3"].map(String::from).into();
    a.dirty(K::Panel);
    run(a, 200);
    let some = click(a, K::Panel, &Act::Pasta(Some("Espaço".into())));
    check(some && a.m.walls.pasta.is_some(), "os baixados se separam por assunto");
    a.news(Msg::Corrigido(a.m.walls.gen_, "naruto".into()));
    check(a.m.walls.corrigido.as_deref() == Some("naruto"), "a busca conta que corrigiu a palavra");
    (a.m.walls.items, a.m.walls.current) = (vec![], vec![]);
    check(cat(a, papel::Cat::Espaco), "Descobrir volta à última categoria");
    cat(a, papel::Cat::Tema);
    a.dismiss();
    run(a, 300);
    a.dismiss();

    // um Ctrl preso no teclado de verdade, de quem está usando o PC, não entra no teste
    let mut keys = [0u8; 256];
    keys[VK_CONTROL.0 as usize] = 0x80;
    let held = unsafe { SetKeyboardState(&keys) }.is_ok() && unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    check(held, "o teste segura o Ctrl");
    a.toggle_search();
    write(a, K::Search, "tarefa comprar pão");
    press(a, K::Search, VK_RETURN);
    check(a.m.st.todos.last().is_some_and(|t| t.text == "comprar pão"), "tarefa criada pela busca, com acento");
    a.toggle_search();
    write(a, K::Search, "desligar");
    press(a, K::Search, VK_RETURN);
    check(a.m.search.confirm && a.shown(K::Search), "desligar pede confirmação");
    a.dismiss();

    a.toggle_search();
    write(a, K::Search, "timer 1s");
    press(a, K::Search, VK_RETURN);
    check(a.m.timer.is_some(), "timer começa");
    run(a, 2100);
    check(matches!(a.m.flash, Some((Flash::TimerDone { .. }, _))), "timer avisa quando acaba");
    a.m.flash = None;

    a.set_dial(0, true);
    run(a, 700);
    check(a.dial() == 1.0 && a.s[1].hits.len() > 3, "mostrador abre");
    check(click(a, DIAL, &Act::Timer(600, false)) && a.m.timer.is_some(), "botão de timer no mostrador");
    a.act(DIAL, Act::TimerStop);
    a.set_dial(0, false);
    run(a, 700);
    check(
        a.dial() == 0.0 && a.s[1].rc.3 == (BAR_H * a.mons[0].scale).round() as i32,
        "mostrador fecha e libera a tela",
    );

    for p in [
        Panel::Agenda,
        Panel::Clima,
        Panel::Sistema(Parte::Tudo),
        Panel::Tarefas,
        Panel::Foco,
        Panel::Tela,
        Panel::Relogios,
        Panel::Moedas,
        Panel::Github,
        Panel::Rapido,
        Panel::Config,
        Panel::Temas,
        Panel::Papeis,
        Panel::Custom(9),
        Panel::App("x".into()),
    ] {
        let name = format!("painel {p:?}");
        a.open_panel(p, 900.0);
        run(a, 60);
        for _ in 0..40 {
            press(a, K::Panel, VK_TAB);
        }
        run(a, 40);
        check(a.shown(K::Panel) && a.s[2].rc.3 > 60 && !a.quit, &name);
        a.dismiss();
    }
    a.open_panel(Panel::Agenda, 900.0);
    run(a, 60);
    check(click(a, K::Panel, &Act::Input(Input::Event)), "campo de evento");
    write(a, K::Panel, "Dentista amanhã 14h30");
    press(a, K::Panel, VK_RETURN);
    check(a.m.st.events.iter().any(|e| e.title == "Dentista"), "evento criado na agenda");
    a.dismiss();

    a.open_panel(Panel::Rapido, 900.0);
    run(a, 200);
    let rc = a.s[2].hits.iter().find(|h| h.act == Act::Volume).map(|h| h.r).unwrap_or_default();
    let (h, l) = (hwnd(a, K::Panel), a.lp(K::Panel, rc.x + rc.w * 0.25, rc.y + 5.0));
    a.on(h, WM_LBUTTONDOWN, 0, l);
    check((a.m.vol - 0.25).abs() < 0.02, "régua de volume arrasta");
    a.on(h, WM_LBUTTONUP, 0, l);
    a.dismiss();

    // Janelas inventadas: a área de trabalho invisível não tem nenhuma.
    let w = |n: usize, t: &str| Win {
        hwnd: n as isize,
        title: t.into(),
        app: t.into(),
        key: t.into(),
        ..Default::default()
    };
    a.m.search.deaf = true;
    a.on(a.s[K::Search.i()].hwnd.0 as isize, WM_ACTIVATE, 1, 0);
    check(!a.m.search.deaf, "clicar na busca devolve o teclado a ela");
    a.m.switch = Switch { q: String::new(), sel: 1, wins: (0..14).map(|i| w(i + 1, &format!("Janela {i}"))).collect() };
    a.show(K::Switch);
    a.on(0, WM_SWITCH, 0, 0);
    run(a, 60);
    // cada janela tem o cartão e o seu botão de fechar
    let cards = |a: &App| {
        let n = |f: fn(&Act) -> bool| a.s[4].hits.iter().filter(|h| f(&h.act)).count();
        (n(|x| matches!(x, Act::Switch(_))), n(|x| matches!(x, Act::Close(_))))
    };
    check(a.m.switch.sel == 2 && cards(a) == (14, 14), "Alt+Tab mostra e avança");
    for c in b"13" {
        a.on(0, WM_SWITCH_KEY, *c as usize, 0);
    }
    run(a, 60);
    check(a.m.switch.shown().len() == 1 && cards(a) == (1, 1), "Alt+Tab filtra pelo nome");
    a.on(0, WM_SWITCH, 3, 0);
    check(!a.shown(K::Switch), "Alt+Tab cancela");

    // ---- formas: nascem da pílula, chegam ao lugar e só recebem mouse onde estão
    let pill = a.s[0].hits.iter().find(|h| h.act == Act::Panel(Panel::Rapido)).map(|h| h.r).unwrap_or_default();
    run(a, 400);
    check(click(a, BAR, &Act::Panel(Panel::Rapido)), "clique na pílula de status");
    let q = a.s[2].shape.r();
    check(
        (q.x - pill.x).abs() < 20.0 && q.w < pill.w + 40.0 && a.s[2].from == pill,
        "o painel nasce da pílula clicada",
    );
    let (mut wide, mut n) = (0.0f32, 0);
    while (a.s[2].shape.r() != a.s[2].to || a.s[2].enter < 1.0) && n < 200 {
        a.turn(Duration::from_millis(5));
        (wide, n) = (wide.max(a.s[2].shape.r().w), n + 1);
    }
    let to = a.s[2].to;
    check(a.s[2].shape.r() == to && wide > to.w && wide < to.w + SLACK * 2.0, "passa um pouco do ponto e assenta");
    run(a, 100);
    let m = (a.mons[0].rc, a.mons[0].scale);
    let under = |x: f32, y: f32| unsafe {
        WindowFromPoint(POINT { x: m.0.left + (x * m.1) as i32, y: m.0.top + (y * m.1) as i32 }).0 as isize
    };
    check(under(to.x + to.w / 2.0, to.y + 60.0) == hwnd(a, K::Panel), "o painel recebe o mouse");
    check(under(to.x - 60.0, to.y + 60.0) != hwnd(a, K::Panel), "ao lado dele, o clique passa para trás");
    check(under(pill.x + 5.0, 10.0) == hwnd(a, BAR), "e a barra continua clicável");
    a.open_panel(Panel::Papeis, 960.0);
    check(a.s[2].shape.r().w < 500.0 && a.s[2].to.w > 900.0, "de um painel para outro, a forma se transforma");
    a.dismiss();
    a.turn(Duration::ZERO);
    a.toggle_search();
    a.toggle_search();
    a.toggle_search();
    run(a, 700);
    check(a.shown(K::Search) && a.s[3].shape.r() == a.s[3].to, "abrir e fechar no meio da animação não trava");
    a.dismiss();
    run(a, 400);

    usability(a, &mut check);

    // ---- monitores: três, com escalas e posições diferentes
    let real = a.mons.len();
    println!("       {real} monitor(es) de verdade");
    let rc = |x: i32, y: i32, w: i32, h: i32| RECT { left: x, top: y, right: x + w, bottom: y + h };
    let three = vec![(rc(0, 0, 1920, 1080), 1.0), (rc(-1920, 0, 1920, 1080), 1.25), (rc(1920, -400, 1440, 2560), 1.5)];
    a.fake = Some(three.clone());
    a.place();
    run(a, 700);
    let fits = |a: &App, n: usize| {
        let (rc, s) = &three[n];
        let b = &a.s[K::Bar(n).i()];
        b.shown && !b.hits.is_empty() && b.rc == (rc.left, rc.top, rc.right - rc.left, (BAR_H * s).round() as i32)
    };
    check((0..3).all(|n| fits(a, n)), "uma barra por monitor, cada uma na sua escala");
    for n in [1, 2, 0] {
        a.act(K::Bar(n), Act::Panel(Panel::Rapido));
        run(a, 700);
        let (rc, _) = &three[n];
        let (p, q) = (&a.s[2], a.s[2].rc);
        let inside = q.0 >= rc.left && q.1 >= rc.top && q.0 + q.2 <= rc.right && q.1 + q.3 <= rc.bottom;
        check(
            a.at == n && p.shown && inside && p.to.right() <= a.mons[n].size().0,
            &format!("painel abre no monitor {n}"),
        );
        let v = [Act::Volume, Act::Mute].iter().all(|x| p.hits.iter().any(|h| h.act == *x));
        check(v && click(a, K::Panel, &Act::Mute), &format!("e responde ao clique no monitor {n}"));
    }
    unsafe {
        let (bar, was) = (a.s[BAR.i()].hwnd, a.s[BAR.i()].rc);
        let _ = ShowWindow(bar, SW_MINIMIZE);
        let min = IsIconic(bar).as_bool();
        a.hold_place();
        let mut r = RECT::default();
        let _ = GetWindowRect(bar, &mut r);
        let back = !IsIconic(bar).as_bool() && (r.left, r.top, r.right - r.left, r.bottom - r.top) == was;
        check(min && back, "barra minimizada por outro programa volta sozinha");

        // quem está na frente de quem, de cima para baixo
        let above = |x: HWND, y: HWND| {
            let mut h = GetTopWindow(None).unwrap_or_default();
            while !h.is_invalid() && h != x && h != y {
                h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
            }
            h == x
        };
        for ex in [WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST] {
            let kind = if ex.contains(WS_EX_TOPMOST) { "no topo" } else { "comum" };
            let film = CreateWindowExW(ex, w!("Static"), None, WS_POPUP, 0, 0, 1, 1, None, None, None, None);
            let Ok(film) = film else {
                check(false, "película de teste");
                continue;
            };
            a.stay_behind(Some(film));
            a.hold_place();
            check(above(film, bar), &format!("programa de print ({kind}) fica na frente da barra"));
            let _ = DestroyWindow(film);
            a.stay_behind(None);
            let top = GetWindowLongPtrW(bar, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            check(top && a.film.is_none(), &format!("e a barra volta ao topo depois ({kind})"));
        }
    }
    let n = (0..3).filter(|n| a.s[K::Bar(*n).i()].hits.iter().any(|h| h.act == Act::Desktop)).count();
    check(n == 3, "cada monitor tem o botão de minimizar tudo");
    a.set_dial(2, true);
    run(a, 700);
    check(a.mons[2].open == 1.0 && a.mons[0].open == 0.0, "cada mostrador abre sozinho");
    // ---- música com dois mostradores abertos: só no monitor estreito o player vai para dentro
    a.m.cfg.musica_no_centro = false;
    a.news(Msg::Media(Some(Media {
        web: false,
        title: "Uma".into(),
        artist: "Banda".into(),
        playing: true,
        pos: 1.0,
        dur: 200.0,
        at: Instant::now(),
        cover: None,
    })));
    a.set_dial(0, true);
    run(a, 900);
    let inside = |n: usize| a.s[K::Dial(n).i()].hits.iter().all(|h| h.r.y + h.r.h <= a.mons[n].dial_h);
    let next = |n: usize| a.s[K::Dial(n).i()].hits.iter().any(|h| h.act == Act::Media(MediaCmd::Next));
    check(next(2) && !next(0), "o player entra só no mostrador do monitor em que não cabe na barra");
    check(inside(0) && inside(2), "e nenhum dos dois mostradores corta o que tem dentro");
    // tudo cheio num monitor baixo: entra o que cabe, e nada fica para fora da tela
    let (rc, st) = (a.mons[2].rc, a.m.st.clone());
    a.mons[2].rc.bottom = rc.top + (864.0 * a.mons[2].scale) as i32;
    a.m.st.stash = (0..6).map(|i| format!("C:\\x\\{i}.txt")).collect();
    a.m.st.todos = (0..6).map(|i| Todo { text: format!("t{i}"), ..Default::default() }).collect();
    let note = |id| Notif { id, app: "App".into(), title: "Oi".into(), body: "texto".into() };
    a.m.notifs = (0..3).map(note).collect();
    a.measure_dial(2);
    let (tall, screen) = (a.mons[2].dial_to, a.mons[2].size().1);
    check(tall > screen * 0.7 && tall <= screen, "mostrador cheio cabe num monitor baixo");
    a.m.notifs.clear();
    (a.mons[2].rc, a.m.st) = (rc, st);
    a.news(Msg::Media(None));
    a.set_dial(0, false);
    a.act(K::Bar(2), Act::Launcher);
    run(a, 300);
    a.fake = Some(three[..1].to_vec());
    a.on(hwnd(a, BAR), WM_DISPLAYCHANGE, 0, 0);
    run(a, 100);
    let gone = a.s[6..].iter().all(|s| !s.shown && !unsafe { IsWindowVisible(s.hwnd) }.as_bool());
    check(a.at == 0 && !a.shown(K::Search) && gone, "monitor desligado com a busca aberta nele: tudo sai");
    a.toggle_search();
    run(a, 60);
    check(a.shown(K::Search) && a.s[3].rc.0 >= 0, "e a busca volta no que sobrou");
    a.dismiss();
    a.fake = Some(three.clone());
    a.place();
    a.act(K::Panel, Act::Toggle(Set::AllMonitors));
    check(a.shown(BAR) && !a.shown(K::Bar(1)) && !a.shown(K::Dial(2)), "dá para deixar a barra só no principal");
    a.act(K::Panel, Act::Toggle(Set::AllMonitors));
    a.fake = None;
    a.place();
    run(a, 500);
    check(a.mons.len() == real && a.shown(K::Bar(real - 1)), "monitores de verdade de volta");

    let before = cpu();
    let end = Instant::now() + Duration::from_secs(6);
    let mut busy: HashMap<String, usize> = HashMap::new();
    let mine = || unsafe {
        let (mut c, mut x, mut k, mut u) = Default::default();
        let me = windows::Win32::System::Threading::GetCurrentThread();
        let _ = windows::Win32::System::Threading::GetThreadTimes(me, &mut c, &mut x, &mut k, &mut u);
        (k.dwLowDateTime as u64 + u.dwLowDateTime as u64) as f64 / 1e7
    };
    let (mine0, mut turns) = (mine(), 0);
    while Instant::now() < end {
        a.turn(Duration::from_secs(1));
        turns += 1;
        for k in a.all().into_iter().filter(|k| a.s[k.i()].shown && a.s[k.i()].flow) {
            *busy.entry(format!("{k:?}")).or_default() += 1;
        }
    }
    let used = (cpu() - before) / 6.0 * 100.0;
    println!(
        "       parado: {used:.1}% de um núcleo; {turns} voltas; interface {:.1}%; quadros de animação: {busy:?}",
        (mine() - mine0) / 6.0 * 100.0
    );
    check(used < 15.0, "parado, quase não usa o processador");
    // custo de um quadro no meio das animações mais pesadas
    for (name, k) in
        [("painel", K::Panel), ("busca", K::Search), ("troca", K::Switch), ("barra", BAR), ("mostrador", DIAL)]
    {
        match k {
            K::Panel => a.open_panel(Panel::Temas, 900.0),
            K::Search => a.toggle_search(),
            K::Switch => a.show(K::Switch),
            _ => {}
        }
        let mut t: Vec<f64> = Vec::new();
        for _ in 0..40 {
            a.last_frame = Instant::now() - Duration::from_millis(7);
            a.animate();
            let t0 = Instant::now();
            a.paint(k);
            t.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        t.sort_by(f64::total_cmp);
        println!("       quadro de {name}: {:.1} ms no meio, {:.1} ms no pior", t[20], t[39]);
        if k.floats() {
            a.vanish(k);
        }
    }
    // rolar só redesenha; medir tudo de novo a cada quadro é o que fazia a rolagem engasgar
    a.open_panel(Panel::Temas, 900.0);
    run(a, 700);
    let mut cost = |again: bool| {
        let mut t: Vec<f64> = Vec::new();
        for i in 0..60 {
            a.scroll_at = i as f32 * 8.0;
            a.scroll = a.scroll_at;
            a.s[K::Panel.i()].dirty = again;
            let t0 = Instant::now();
            a.paint(K::Panel);
            t.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        t.sort_by(f64::total_cmp);
        (t[30], t[57])
    };
    let (only, both) = (cost(false), cost(true));
    println!(
        "       rolar em Temas: {:.1} ms no meio, {:.1} ms no p95; medindo junto: {:.1} e {:.1}",
        only.0, only.1, both.0, both.1
    );
    a.vanish(K::Panel);
    if let Ok(dir) = std::env::var("ROVY_FILME") {
        film(a, &dir);
    }
    a.recover();
    run(a, 100);
    check(!a.quit && a.s.iter().all(|s| s.t.is_some()), "sobrevive à perda da placa de vídeo");
    crate::gfx::BROKEN.store(2, Relaxed);
    a.recover();
    check(!a.quit && a.s.iter().all(|s| s.t.is_none()), "sem placa nenhuma, espera em vez de fechar");
    run(a, 1800);
    check(!a.quit && a.s.iter().all(|s| s.t.is_some()), "a placa volta e tudo volta a desenhar");

    // CPU, memória e rede: cada uma abre a própria página, embaixo de si
    let twins = |a: &App| -> Vec<R> {
        a.s[0].hits.iter().filter(|h| matches!(h.act, Act::Panel(Panel::Sistema(_)))).map(|h| h.r).collect()
    };
    check(twins(a).len() > 1, "mais de uma pílula abre o painel do sistema");
    let mut pages = vec![];
    for i in 0..twins(a).len() {
        // lida na hora do clique: a da rede muda de largura com a velocidade e empurra as outras
        let Some(rc) = twins(a).get(i).copied() else { break };
        let (h, x) = (hwnd(a, BAR), rc.x + rc.w / 2.0);
        let l = a.lp(BAR, x, rc.y + rc.h / 2.0);
        a.on(h, WM_MOUSEMOVE, 0, l);
        a.on(h, WM_LBUTTONDOWN, 0, l);
        a.on(h, WM_LBUTTONUP, 0, l);
        run(a, 60);
        check(a.shown(K::Panel) && (a.anchor - x).abs() < 1.0, "o painel abre embaixo da pílula clicada");
        check(!pages.contains(&a.m.panel), "e cada pílula abre uma página diferente");
        pages.push(a.m.panel.clone());
        a.dismiss();
        run(a, 400);
    }
    a.open_panel(Panel::Sistema(Parte::Cpu), 900.0);
    run(a, 400);
    let moved = click(a, K::Panel, &Act::Panel(Panel::Sistema(Parte::Mem)));
    check(moved && a.m.panel == Panel::Sistema(Parte::Mem), "as abas trocam de página sem fechar");
    check(a.m.proc_sort == Sort::Mem, "e a de memória põe na frente quem mais usa memória");
    run(a, 400);
    check(click(a, K::Panel, &Act::Panel(Panel::Sistema(Parte::Mem))) && a.shown(K::Panel), "a própria aba não fecha");
    a.act(K::Panel, Act::ProcSort(Sort::Cpu));
    a.dismiss();
    run(a, 300);
    // as configurações são uma janela no meio da tela, com rodapé que não rola
    a.open_panel(Panel::Config, 1800.0);
    run(a, 700);
    let (to, (w, h)) = (a.s[2].to, a.screen());
    let mid = (to.x + to.w / 2.0 - w / 2.0).abs() < 1.0 && to.y > BAR_H && to.bottom() < h;
    check(mid, "as configurações abrem no meio da tela");
    for x in Aba::ALL {
        check(click(a, K::Panel, &Act::Aba(x)) && a.m.aba == x && a.shown(K::Panel), "cada seção abre");
        run(a, 60);
        // pelo teclado chega-se a tudo, e o que tem o foco nunca fica embaixo do rodapé
        let (n, mut ok) = (a.s[2].hits.len(), true);
        for _ in 0..n {
            press(a, K::Panel, VK_TAB);
            a.scroll_at = a.scroll;
            a.dirty(K::Panel);
            run(a, 20);
            let Some(h) = a.s[2].focus.and_then(|i| a.s[2].hits.get(i)) else { continue };
            ok &= h.r.y >= h.see.0 - 1.0 && h.r.y + h.r.h.min(36.0) <= h.see.1 + 1.0;
        }
        check(ok, "e o teclado alcança tudo à vista");
    }
    a.act(K::Panel, Act::Aba(Aba::Aparencia));
    run(a, 60);
    let y = a.s[2].to.h - ui::ajustes::FOOT + 3.0;
    let under = a.s[2].hits.iter().any(|h| h.r.has((500.0, y)));
    check(under && a.hit_at(K::Panel, (500.0, y)).is_none(), "o que rola por baixo do rodapé não recebe clique");
    check(click(a, K::Panel, &Act::Fechar) && !a.shown(K::Panel), "e o X fecha");
    run(a, 300);
    // encerrar um programa pede confirmação, e o do Windows nem oferece
    let old = std::mem::take(&mut a.m.sys.procs);
    let q = |n: &str, exe: &str| Proc { name: n.into(), exe: exe.into(), ..Default::default() };
    a.m.sys.procs = vec![q("Jogo", "C:\\Jogos\\jogo.exe"), q("Sistema", "C:\\Windows\\explorer.exe")];
    a.open_panel(Panel::Sistema(Parte::Tudo), 900.0);
    run(a, 400);
    let kill = |n: &str| Act::ProcKill(n.into());
    let find = |a: &App, x: &Act| a.s[2].hits.iter().any(|h| h.act == *x);
    a.act(K::Panel, Act::Proc("Sistema".into()));
    a.dirty(K::Panel);
    run(a, 60);
    check(!find(a, &kill("Sistema")), "programa do Windows não oferece encerrar");
    a.m.sys.procs = vec![q("Jogo", "C:\\Jogos\\jogo.exe")];
    a.act(K::Panel, Act::Proc("Jogo".into()));
    a.dirty(K::Panel);
    run(a, 60);
    check(find(a, &kill("Jogo")), "um programa comum oferece encerrar");
    a.act(K::Panel, kill("Jogo"));
    check(a.m.proc_open == Some(("Jogo".into(), true)), "encerrar pergunta antes");
    a.act(K::Panel, kill("Jogo"));
    check(a.m.proc_open.is_none(), "e o segundo clique encerra");
    a.dismiss();
    a.m.sys.procs = old;
    run(a, 400);
    // dois cliques seguidos, sem esperar: abre e fecha
    let rc = a.place_of(BAR, &Act::Panel(Panel::Rapido)).unwrap_or_default();
    let (h, l) = (hwnd(a, BAR), a.lp(BAR, rc.x + rc.w / 2.0, rc.y + rc.h / 2.0));
    for open in [true, false, true, false] {
        a.on(h, WM_LBUTTONDOWN, 0, l);
        a.on(h, WM_LBUTTONUP, 0, l);
        check(a.shown(K::Panel) == open, "todo clique rápido conta");
        run(a, 40);
    }
    run(a, 400);
    // o calendário do mostrador anda e mostra o dia escolhido
    a.set_dial(0, true);
    run(a, 700);
    let was = a.m.month;
    check(click(a, DIAL, &Act::Month(1)) && a.m.month > was, "o mostrador troca de mês");
    run(a, 300);
    let day = a.m.month;
    check(click(a, DIAL, &Act::Day(day)) && a.m.day == day && a.dial() > 0.9, "clicar num dia o escolhe ali mesmo");
    a.set_dial(0, false);
    run(a, 500);
    // no Alt+Tab o teclado manda, e o mouse só assume com um movimento de propósito
    let win = |i: isize| Win { hwnd: i, title: format!("janela {i}"), app: "app".into(), ..Default::default() };
    a.m.switch = Switch { q: String::new(), sel: 1, wins: (1..=4).map(win).collect() };
    a.show(K::Switch);
    a.switching(0);
    run(a, 60);
    let first = a.place_of(K::Switch, &Act::Switch(0)).unwrap_or_default();
    let (h, x, y) = (hwnd(a, K::Switch), first.x + 40.0, first.y + 90.0);
    let go = |a: &mut App, x: f32| {
        let l = a.lp(K::Switch, x, y);
        a.on(h, WM_MOUSEMOVE, 0, l);
    };
    go(a, x);
    go(a, x + 90.0);
    check(a.m.switch.sel == 2, "mouse mexendo junto com o Tab não rouba a escolha");
    run(a, 300);
    go(a, x + 100.0);
    check(a.m.switch.sel == 2, "nem uma esbarrada depois");
    go(a, x + 20.0);
    check(a.m.switch.sel == 0, "um movimento de propósito escolhe com o mouse");
    a.switching(0);
    go(a, x + 90.0);
    check(a.m.switch.sel == 1, "e a próxima tecla devolve a vez ao teclado");
    a.vanish(K::Switch);
    // fechar no Alt+Tab tira só aquela janela e deixa o seletor aberto
    let win = |i: isize| Win { hwnd: i, title: format!("janela {i}"), app: "app".into(), ..Default::default() };
    a.m.switch = Switch { q: String::new(), sel: 2, wins: (1..=4).map(win).collect() };
    a.show(K::Switch);
    run(a, 200);
    check(click(a, K::Switch, &Act::Close(2)) && a.shown(K::Switch), "botão de fechar no Alt+Tab");
    let left: Vec<isize> = a.m.switch.wins.iter().map(|w| w.hwnd).collect();
    check(left == [1, 3, 4] && a.m.switch.sel == 1, "fecha só aquela, e a escolhida continua a mesma");
    a.vanish(K::Switch);
    let back = wins::returns();
    check(back.is_ok(), &format!("minimizar tudo devolve ordem, lugar e tamanho {back:?}"));
    check(wins::mends(), "janela invisível minimizada por engano volta, e o rótulo do canto some");
    bad
}

/// Queixas de uso que já apareceram: cada uma aqui para não voltar.
fn usability(a: &mut App, check: &mut dyn FnMut(bool, &str)) {
    let run = |a: &mut App, ms: u64| {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            a.turn(Duration::from_millis(10));
        }
    };
    let send = |a: &mut App, k: K, msg: u32, w: usize| {
        let h = a.s[k.i()].hwnd.0 as isize;
        a.on(h, msg, w, 0);
    };
    let write = |a: &mut App, k: K, s: &str| s.encode_utf16().for_each(|c| send(a, k, WM_CHAR, c as usize));
    let has = |a: &App, k: K, act: &Act| a.s[k.i()].hits.iter().any(|h| h.act == *act);
    let spot = |a: &App, k: K, act: &Act| {
        let rc = a.s[k.i()].hits.iter().find(|h| h.act == *act).map(|h| h.r).unwrap_or_default();
        (rc.x + rc.w / 2.0, rc.y + rc.h / 2.0)
    };

    // ---- campo de texto
    a.toggle_search();
    write(a, K::Search, "água fria");
    send(a, K::Search, WM_CHAR, 1);
    send(a, K::Search, WM_CHAR, 3);
    write(a, K::Search, "x");
    check(a.m.search.q == "x" && a.clip == "água fria", "Ctrl+A seleciona tudo, Ctrl+C copia, digitar substitui");
    send(a, K::Search, WM_CHAR, 22);
    send(a, K::Search, WM_KEYDOWN, VK_HOME.0 as usize);
    write(a, K::Search, "é ");
    check(a.m.search.q == "é xágua fria", "Ctrl+V cola e Home leva o cursor ao começo");
    send(a, K::Search, WM_CHAR, 1);
    send(a, K::Search, WM_CHAR, 24);
    check(a.m.search.q.is_empty() && a.clip == "é xágua fria", "Ctrl+X recorta");
    write(a, K::Search, "seleção");
    run(a, 500);
    let rc = a.s[3].hits.iter().find(|h| h.act == Act::Text).map(|h| h.r).unwrap_or_default();
    let h = a.s[3].hwnd.0 as isize;
    let (l, q) = (a.lp(K::Search, rc.x + 1.0, rc.y + 30.0), a.lp(K::Search, rc.x + rc.w - 2.0, rc.y + 30.0));
    a.on(h, WM_LBUTTONDOWN, 0, l);
    a.on(h, WM_MOUSEMOVE, 1, q);
    a.on(h, WM_LBUTTONUP, 0, q);
    check(a.m.edit.picked(&a.m.search.q) == "seleção", "arrastar o mouse seleciona o texto");
    a.dismiss();
    run(a, 400);

    // ---- idiomas
    for (code, q, want) in
        [("en", "task manager", "Task Manager"), ("es", "administrador de tareas", "Administrador de tareas")]
    {
        a.act(K::Panel, Act::Idioma(code));
        a.toggle_search();
        write(a, K::Search, q);
        run(a, 60);
        let first = a.m.search.found.first().map(|i| i.title.clone()).unwrap_or_default();
        check(first == want && a.m.cfg.idioma == code, "trocar o idioma troca a busca na hora");
        a.dismiss();
        run(a, 300);
    }
    a.act(K::Panel, Act::Idioma("en"));
    check(crate::parse::calc("1,200.5 * 2") == Some(2401.0), "em inglês a vírgula separa os milhares");
    a.act(K::Panel, Act::Idioma("pt"));

    // ---- Spotify
    a.open_panel(Panel::Spotify, 900.0);
    run(a, 400);
    check(has(a, K::Panel, &Act::Input(Input::SpotifyId)), "sem conta, o painel do Spotify ensina a ligar");
    check(!has(a, K::Panel, &Act::Spotify(crate::spotify::Cmd::Ligar)), "sem Client ID não há o que ligar");
    for (id, ok) in [("torto", false), ("0123456789abcdef0123456789abcdef", true)] {
        a.act(K::Panel, Act::Input(Input::SpotifyId));
        send(a, K::Panel, WM_CHAR, 1);
        write(a, K::Panel, id);
        send(a, K::Panel, WM_CHAR, 13);
        send(a, K::Panel, WM_KEYDOWN, VK_RETURN.0 as usize);
        run(a, 60);
        check((a.m.cfg.spotify == id) == ok, "o Client ID é conferido antes de guardar");
    }
    check(has(a, K::Panel, &Act::Spotify(crate::spotify::Cmd::Ligar)), "com Client ID aparece o botão de entrar");
    a.news(Msg::Spotify(Box::new(crate::spotify::Tela {
        fase: crate::spotify::Fase::Dentro,
        itens: vec![crate::spotify::Item { nome: "Lista".into(), lista: true, ..Default::default() }],
        ..Default::default()
    })));
    run(a, 60);
    check(has(a, K::Panel, &Act::Spotify(crate::spotify::Cmd::Item(0))), "ligado, as listas aparecem para tocar");
    a.news(Msg::Spotify(Box::default()));
    a.m.cfg.spotify.clear();
    a.dismiss();
    run(a, 300);

    // ---- uma coisa aberta por vez, e cliques demais
    a.set_dial(0, true);
    run(a, 500);
    a.open_panel(Panel::Agenda, 960.0);
    check(a.mons[0].to == 0.0 && a.shown(K::Panel), "abrir um painel fecha o mostrador");
    a.set_dial(0, true);
    check(!a.shown(K::Panel), "abrir o mostrador fecha o painel");
    a.set_dial(0, false);
    run(a, 700);
    for _ in 0..9 {
        a.act(BAR, Act::Panel(Panel::Rapido));
        a.turn(Duration::ZERO);
    }
    check(a.shown(K::Panel), "cliques em rajada valem por um");
    a.dismiss();
    run(a, 400);

    // ---- mostrador: o timer troca de lugar com os botões, sem pulo
    a.m.timer = None;
    a.set_dial(0, true);
    run(a, 900);
    let before = a.mons[0].dial_h;
    a.act(DIAL, Act::Timer(600, false));
    a.turn(Duration::ZERO);
    check(!has(a, DIAL, &Act::Timer(600, false)) && has(a, DIAL, &Act::TimerStop), "o timer assume os cliques na hora");
    check((a.mons[0].dial_h - before).abs() < 30.0, "e a altura do mostrador não salta");
    run(a, 900);
    a.act(DIAL, Act::TimerStop);
    run(a, 900);
    check(
        has(a, DIAL, &Act::Timer(600, false)) && a.mons[0].dial_h == a.mons[0].dial_to,
        "ao encerrar, os botões voltam",
    );
    a.set_dial(0, false);
    run(a, 700);

    // ---- nome do item: embaixo dele por padrão, no centro só se pedirem
    let rapido = Act::Panel(Panel::Rapido);
    let (x, y) = spot(a, BAR, &rapido);
    a.over = None; // o mouse chega de fora
    a.over_bar(BAR, (x, y));
    run(a, 700);
    check(a.shown(K::Peek), "parar o mouse mostra o nome embaixo do item");
    a.act(BAR, rapido.clone());
    check(!a.shown(K::Peek), "clicar esconde o nome");
    a.dismiss();
    a.over = None;
    a.act(K::Panel, Act::Toggle(Set::Names));
    a.over_bar(BAR, (x, y));
    run(a, 700);
    check(a.m.cfg.nomes_no_centro && !a.shown(K::Peek), "com o nome no centro, nada aparece embaixo");
    a.act(K::Panel, Act::Toggle(Set::Names));
    a.over = None;

    // ---- música: o estado pedido vale até o player confirmar
    // ---- player na barra
    let bar = BAR;
    let faixa = |t: &str, pos: f32| {
        Msg::Media(Some(Media {
            web: false,
            title: t.into(),
            artist: "Banda".into(),
            playing: true,
            pos,
            dur: 200.0,
            at: Instant::now(),
            cover: None,
        }))
    };
    a.m.cfg.musica_no_centro = false; // primeiro ao lado dos apps, depois junto da hora
    a.news(faixa("Uma", 10.0));
    run(a, 500);
    check(
        has(a, bar, &Act::Music) && has(a, bar, &Act::Media(MediaCmd::Next)),
        "a música aparece no vão da barra, com os botões",
    );
    a.news(Msg::Lyrics("Outra\nBanda".into(), vec![(0.0, "errada".into())]));
    check(a.m.lyrics.is_empty(), "letra de outra música é descartada");
    a.news(Msg::Lyrics(
        "Uma\nBanda".into(),
        vec![(5.0, "antes".into()), (10.9, "agora".into()), (60.0, "depois".into())],
    ));
    check(a.m.lyric() == Some("antes"), "o verso certo está em uso");
    a.act(bar, Act::Music);
    run(a, 600);
    check(a.shown(K::Peek) && a.m.peek.music && has(a, K::Peek, &Act::Seek), "o player desce da barra");
    check(a.m.lyric() == Some("agora"), "o verso troca na hora dele");
    let pular = a.s[K::Peek.i()].hits.iter().find(|h| matches!(h.act, Act::SeekTo(60000, 2))).map(|h| h.act.clone());
    check(pular.is_some(), "os versos podem ser clicados");
    // fixar pela busca, com o botão direito, e tirar pelo botão
    let had = a.m.cfg.fixados.clone();
    a.m.cfg.fixados.clear();
    a.toggle_search();
    run(a, 300);
    let app = a.m.search.found.iter().position(|f| matches!(f.act, Do::Launch(_)));
    let spot = app.and_then(|i| a.s[K::Search.i()].hits.iter().find(|h| h.act == Act::Found(i))).map(|h| h.r);
    if let (Some(i), Some(c)) = (app, spot) {
        let (h, l) = (a.s[K::Search.i()].hwnd.0 as isize, a.lp(K::Search, c.x + 8.0, c.y + c.h - 8.0));
        a.on(h, WM_MOUSEMOVE, 0, l);
        a.on(h, WM_RBUTTONUP, 0, l);
        run(a, 60);
        check(a.m.cfg.fixados.len() == 1, "botão direito num app da busca o fixa na barra");
        check(a.m.apps.iter().any(|x| x.pin.is_some()), "e ele aparece nela, mesmo fechado");
        check(
            a.shown(K::Search) && has(a, K::Search, &Act::PinFound(i)),
            "a busca continua aberta, com o botão de tirar",
        );
        a.act(K::Search, Act::PinFound(i));
        check(a.m.cfg.fixados.is_empty(), "que tira da barra");
    } else {
        check(false, "a busca mostra apps para fixar");
    }
    a.dismiss();
    a.m.cfg.fixados = had;
    a.refresh_windows();
    // filtros da busca
    a.toggle_search();
    a.on(a.s[K::Search.i()].hwnd.0 as isize, WM_KEYDOWN, VK_TAB.0 as usize, 0);
    check(a.m.search.only == crate::acha::So::Apps, "Tab troca o que a busca procura");
    run(a, 60);
    let to = Act::Only(crate::acha::So::Projetos);
    check(has(a, K::Search, &to), "os filtros aparecem para o clique");
    a.act(K::Search, to);
    a.ix.far = Default::default();
    a.ix.near = crate::acha::Files::sample(&[("D:\\Projetos\\Jardim", crate::acha::Tipo::Projeto)]);
    a.refound();
    run(a, 60);
    check(a.m.search.found.len() == 1, "sem digitar nada, ela lista os projetos");
    a.run(0);
    let kept = a.m.st.launches.remove("D:\\Projetos\\Jardim");
    check(!a.shown(K::Search) && kept == Some(1), "abrir fecha a busca e conta o uso");
    a.toggle_search();
    check(a.m.search.only == crate::acha::So::Tudo, "e a próxima busca recomeça em Tudo");
    a.dismiss();
    a.ix.near = Default::default();
    // a lista de programas troca de ordem no clique da coluna
    a.act(bar, Act::Panel(Panel::Sistema(Parte::Tudo)));
    run(a, 400);
    let first = |a: &App| a.m.sys.procs.first().map(|p| p.name.clone()).unwrap_or_default();
    let mut s = a.m.sys.clone();
    if let Some(p) = s.procs.last_mut() {
        (p.name, p.gpu, p.mem) = ("Jogo".into(), 0.8, 1);
    }
    a.news(Msg::Sys(s.clone()));
    run(a, 60);
    let before = first(a);
    // de novo: uma leitura de verdade do PC pode ter chegado no meio
    a.news(Msg::Sys(s));
    check(before != "Jogo" && has(a, K::Panel, &Act::ProcSort(Sort::Gpu)), "a lista começa pelo processador");
    a.act(K::Panel, Act::ProcSort(Sort::Gpu));
    check(first(a) == "Jogo", "clicar em Vídeo põe na frente quem mais usa a placa");
    a.act(K::Panel, Act::ProcSort(Sort::Cpu));
    check(first(a) == before, "e clicar em CPU volta à ordem de antes");
    a.dismiss();
    a.act(bar, Act::Music);
    run(a, 600);
    // volume só da música: a roda no player e a régua não mexem no do PC
    a.news(Msg::MusicVol(None));
    run(a, 60);
    check(!has(a, K::Peek, &Act::MusicVol), "sem saber quais sons são do player, não há régua");
    a.news(Msg::MusicVol(Some((0.5, false))));
    run(a, 60);
    let (pc, spot) = (a.m.vol, |a: &App, k: K, act: &Act| a.place_of(k, act).unwrap_or_default());
    let wheel = |a: &mut App, k: K, act: &Act, turns: i16| {
        let c = spot(a, k, act);
        let (h, l) = (a.s[k.i()].hwnd.0 as isize, a.lp(k, c.x + 12.0, c.y + 8.0));
        a.on(h, WM_MOUSEMOVE, 0, l);
        a.on(h, WM_MOUSEWHEEL, ((turns * 120) as u16 as usize) << 16, 0);
    };
    let vol = |a: &App| a.m.music_vol.unwrap_or_default();
    wheel(a, K::Peek, &Act::Seek, 1);
    let up = vol(a).0;
    wheel(a, bar, &Act::Music, -2);
    check(up > 0.5 && vol(a).0 < 0.5 && a.m.vol == pc, "a roda no player muda só o volume da música");
    let c = spot(a, K::Peek, &Act::MusicVol);
    let (h, l) = (a.s[K::Peek.i()].hwnd.0 as isize, a.lp(K::Peek, c.x + c.w * 0.25, c.y + c.h / 2.0));
    a.on(h, WM_LBUTTONDOWN, 0, l);
    a.on(h, WM_LBUTTONUP, 0, l);
    check((vol(a).0 - 0.25).abs() < 0.03 && a.m.vol == pc, "a régua do volume da música arrasta");
    let was = vol(a).0;
    a.act(K::Peek, Act::MusicMute);
    let quiet = vol(a);
    a.act(K::Peek, Act::MusicMute);
    check(quiet == (was, true) && vol(a) == (was, false), "silenciar a música volta no mesmo volume");
    // com a conta ligada, a mesma régua move a do Spotify
    *crate::services::PLAYER.lock().unwrap() = "Spotify.exe".into();
    let diz = |a: &mut App, volume: Option<f32>| {
        let fase = crate::spotify::Fase::Dentro;
        a.news(Msg::Spotify(Box::new(crate::spotify::Tela { fase, volume, ..Default::default() })));
    };
    a.news(Msg::MusicVol(Some((0.5, false))));
    diz(a, Some(0.8));
    check(vol(a) == (0.4, false), "o volume mostrado é o que se ouve: o do Spotify pelo do Windows");
    a.set_music(0.6, false);
    diz(a, Some(0.8));
    check(vol(a) == (0.6, false), "resposta velha do Spotify não puxa a régua de volta");
    diz(a, Some(0.6));
    check(vol(a) == (0.6, false) && a.mix == Some((1.0, false)), "ele confirma, e o do Windows deixa de descontar");
    a.act(K::Peek, Act::MusicMute);
    check(a.mix == Some((1.0, true)) && a.vol_ask.is_none(), "o mudo não mexe no volume do Spotify");
    a.act(K::Peek, Act::MusicMute);
    a.set_music(0.3, false);
    diz(a, None);
    check(vol(a) == (0.3, false) && a.mix == Some((0.3, false)), "se o Spotify nega, vale o volume do Windows");
    diz(a, Some(0.9));
    crate::services::PLAYER.lock().unwrap().clear();
    a.news(Msg::MusicVol(Some((0.7, false))));
    check(vol(a) == (0.7, false), "com outro player, o volume do Spotify não conta");
    a.news(Msg::Spotify(Box::default()));
    a.act(K::Peek, Act::SeekTo(60000, 2));
    a.news(faixa("Uma", 12.0));
    check(a.m.lyric() == Some("depois"), "clicar num verso pula para ele e não volta atrás");
    let t = a.m.media.as_ref().map_or(0.0, |m| m.now());
    a.seek_ask = None;
    a.news(faixa("Uma", t - 0.3));
    let d = a.m.media.as_ref().map_or(9.0, |m| t - m.now());
    check((-0.05..0.2).contains(&d), "leitura um pouco atrasada não puxa a letra para trás de uma vez");
    // tocando, com leituras que erram um pouco: nada parado pode mudar de um quadro para outro
    a.seek_ask = None;
    a.news(faixa("Uma", 3.0));
    run(a, 900);
    let shot = |a: &App| {
        let mut v = Vec::new();
        for (k, q) in [(bar, a.s[bar.i()].hits.iter().find(|h| h.act == Act::Music).map(|h| R { w: 90.0, ..h.r })), {
            let s = &a.s[K::Peek.i()];
            (K::Peek, Some(R { x: s.to.x - s.win.x, y: s.to.y - s.win.y, w: s.to.w, h: 90.0 }))
        }] {
            let (s, scale) = (&a.s[k.i()], a.mon(k).scale);
            let (Some(q), Some(t)) = (q, &s.t) else { continue };
            let Ok(px) = a.g.grab(t) else { continue };
            let (w, q) = (s.rc.2 as usize, [q.x, q.y, q.right(), q.bottom()].map(|v| (v * scale) as usize));
            for y in q[1]..q[3].min(px.len() / 4 / w) {
                v.extend_from_slice(&px[(y * w + q[0]) * 4..(y * w + q[2].min(w)) * 4]);
            }
        }
        v
    };
    let (first, t0) = (shot(a), Instant::now());
    let (mut odd, mut back, mut verse, mut n) = (0, 0, a.m.lyric_at(), 0);
    while t0.elapsed() < Duration::from_millis(4000) {
        if t0.elapsed().as_millis() as u64 / 200 > n {
            n += 1;
            a.news(faixa("Uma", 3.9 + t0.elapsed().as_secs_f32() + [0.0, -0.3, 0.2, -0.2][n as usize % 4]));
        }
        a.turn(Duration::from_millis(16));
        odd += usize::from(shot(a) != first);
        back += usize::from(a.m.lyric_at() < verse);
        verse = a.m.lyric_at();
    }
    check(!first.is_empty() && odd == 0, &format!("o player não pisca enquanto toca ({odd} quadros diferentes)"));
    check(back == 0 && verse == Some(0), "o verso nunca volta atrás sozinho");

    let hwnd = |a: &App, k: K| a.s[k.i()].hwnd.0 as isize;
    let sair = |a: &mut App| {
        a.on(hwnd(a, bar), WM_MOUSELEAVE, 0, 0);
        a.on(hwnd(a, K::Peek), WM_MOUSELEAVE, 0, 0);
        run(a, 900);
    };
    sair(a);
    check(a.shown(K::Peek), "player aberto com clique fica quando o mouse sai");
    a.act(bar, Act::Music);
    run(a, 300);
    check(!a.shown(K::Peek), "outro clique nele fecha");
    // clicar antes de a dica abrir, com o mouse ainda andando em cima: uma entrada só
    let rc = a.s[bar.i()].hits.iter().find(|h| h.act == Act::Music).map(|h| h.r).unwrap_or_default();
    a.over = None;
    a.over_bar(BAR, (rc.x + 60.0, 12.0));
    run(a, 60);
    a.act(bar, Act::Music);
    let (mut last, mut again) = (0.0, false);
    for i in 0..60 {
        a.over_bar(BAR, (rc.x + 60.0 + i as f32 * 0.5, 12.0));
        a.turn(Duration::from_millis(16));
        let now = a.s[K::Peek.i()].enter;
        again |= now < last;
        last = now;
    }
    check(a.shown(K::Peek) && last == 1.0 && !again, "clicar com o mouse em cima abre o player uma vez só");
    a.act(bar, Act::Music);
    run(a, 300);
    let meio = |a: &App, name: &str| {
        a.s[bar.i()].hits.iter().find(|h| h.name == name).map(|h| (h.r.x + h.r.w / 2.0, h.r.y + 10.0))
    };
    if let (Some(x), Some(y)) = (meio(a, "Processador"), meio(a, "Memória")) {
        a.over_bar(BAR, x);
        run(a, 700);
        check(a.shown(K::Peek) && a.m.peek.name == "Processador", "a dica aparece");
        a.over_bar(BAR, y);
        check(a.m.peek.name == "Memória", "a dica acompanha o mouse até o vizinho");
        run(a, 250);
        let again = (0..30).any(|_| {
            a.turn(Duration::from_millis(16));
            a.s[K::Peek.i()].enter < 1.0
        });
        check(!again, "e não repete a entrada depois");
        sair(a);
        check(!a.shown(K::Peek), "só com o mouse, some quando ele sai");
    } else {
        check(false, "CPU e memória na barra");
    }
    a.act(bar, Act::Music);
    run(a, 300);
    a.on(hwnd(a, bar), WM_LBUTTONDOWN, 0, a.lp(bar, a.screen().0 * 0.36, 2.0));
    run(a, 300);
    check(!a.shown(K::Peek), "clicar no vazio da barra fecha o que estava preso");
    a.news(Msg::Media(None));
    run(a, 500);
    check(!a.shown(K::Peek) && !has(a, bar, &Act::Music), "sem música o player some");

    let song = |playing| {
        Msg::Media(Some(Media {
            web: false,
            title: "Faixa".into(),
            artist: String::new(),
            playing,
            pos: 0.0,
            dur: 0.0,
            at: Instant::now(),
            cover: None,
        }))
    };
    a.news(song(true));
    a.media_ask = Some((false, Instant::now()));
    a.news(song(true));
    check(a.m.media.as_ref().is_some_and(|m| !m.playing), "pausar não pisca enquanto o player responde");
    a.news(song(false));
    a.news(song(true));
    check(a.m.media.as_ref().is_some_and(|m| m.playing), "e tocar por fora aparece na hora");
    a.news(Msg::Media(None));

    // ---- lembretes
    let old = std::mem::take(&mut a.m.st.todos);
    a.open_panel(Panel::Tarefas, 900.0);
    a.act(K::Panel, Act::Input(Input::Todo));
    write(a, K::Panel, "regar as plantas em 2 horas");
    send(a, K::Panel, WM_KEYDOWN, VK_RETURN.0 as usize);
    let ok = a.m.st.todos.first().is_some_and(|t| t.text == "regar as plantas" && t.at.is_some());
    check(ok, "tarefa com hora no texto vira lembrete");
    a.act(K::Panel, Act::Remind(0, 1));
    run(a, 2200);
    check(matches!(&a.m.flash, Some((Flash::Due(t), _)) if t == "regar as plantas"), "o lembrete avisa na hora");
    a.m.flash = None;
    run(a, 1200);
    check(a.m.flash.is_none() && has(a, K::Panel, &Act::Work(0)), "avisa uma vez e oferece adiar ou focar");
    a.act(K::Panel, Act::Work(0));
    check(
        a.m.timer.as_ref().is_some_and(|t| t.focus && t.what == "regar as plantas"),
        "focar numa tarefa leva o nome dela",
    );
    a.act(DIAL, Act::TimerStop);
    a.dismiss();
    a.m.st.todos = old;

    // ---- o mouse parado onde a busca abriu não escolhe nada, e digitar tira a vez dele
    a.toggle_search();
    write(a, K::Search, "a");
    run(a, 320);
    let line = |a: &App| a.s[K::Search.i()].hits.iter().find(|h| h.act == Act::Found(1)).map(|h| h.r);
    if let Some(rc) = line(a) {
        let at = (rc.x + 80.0, rc.y + 20.0);
        (0..3).for_each(|_| a.mouse_move(K::Search, at));
        check(a.m.search.sel == 0, "mouse parado não rouba a escolha da busca");
        a.mouse_move(K::Search, (at.0 + 40.0, at.1));
        check(a.m.search.sel == 1, "mexer o mouse de verdade escolhe");
        write(a, K::Search, "a");
        run(a, 40);
        a.mouse_move(K::Search, (at.0 + 41.0, at.1));
        check(a.m.search.sel == 0, "e digitar devolve a vez ao teclado");
    } else {
        check(false, "a busca tem uma segunda linha");
    }
    a.dismiss();
    // ---- os números mudam e nada na barra anda
    let places = |a: &App| -> Vec<i32> { a.s[0].hits.iter().map(|h| h.r.x as i32).collect() };
    let sys = (a.m.sys.cpu, a.m.sys.down);
    let mut seen = Vec::new();
    for (cpu, down) in [(0.05, 900), (0.42, 5_300_000), (1.0, 88_000)] {
        (a.m.sys.cpu, a.m.sys.down) = (cpu, down);
        a.dirty(BAR);
        run(a, 400);
        seen.push(places(a));
    }
    (a.m.sys.cpu, a.m.sys.down) = sys;
    check(seen.iter().all(|p| *p == seen[0]), "de 5% a 100% nada na barra muda de lugar");
    // ---- sem lugar para o player, o mostrador fica com os botões
    let was = std::mem::replace(&mut a.m.cfg.musica_na_barra, false);
    a.news(song(true));
    a.dirty(DIAL);
    run(a, 400);
    check(has(a, DIAL, &Act::Media(MediaCmd::Next)), "o mostrador ganha os botões da música");
    a.m.cfg.musica_na_barra = was;
    // ---- a música junto da hora: nela desce o player, na hora desce o calendário
    a.m.cfg.musica_no_centro = true;
    a.dirty(BAR);
    a.dirty(DIAL);
    run(a, 600);
    let find = |a: &App, x: &Act| a.s[DIAL.i()].hits.iter().find(|h| h.act == *x).map(|h| h.r).unwrap_or_default();
    check(!has(a, BAR, &Act::Music) && find(a, &Act::Music).w > 100.0, "a música vai para a pílula da hora");
    let (song, pill) = (find(a, &Act::Music), find(a, &Act::Panel(Panel::Agenda)));
    check(pill.right() - song.right() > 40.0, "e a hora continua ao lado dela");
    // verso de uma nota só: com o mouse em cima os botões cabem dentro da pílula
    let (words, l) = (std::mem::take(&mut a.m.lyrics), vec![(0.0, String::new())]);
    a.m.lyrics = l;
    a.dirty(DIAL);
    run(a, 700);
    check(!has(a, DIAL, &Act::Media(MediaCmd::Prev)), "com letra, os botões saem para o verso caber");
    a.s[DIAL.i()].mouse = Some((DIAL_W / 2.0, 12.0));
    a.dirty(DIAL);
    run(a, 700);
    let (first, pill) = (find(a, &Act::Media(MediaCmd::Prev)), find(a, &Act::Music));
    check(first.w > 0.0 && first.x >= pill.x + 30.0, "e voltam com o mouse, sem sair da pílula");
    a.s[DIAL.i()].mouse = None;
    a.m.lyrics = words;
    a.dirty(DIAL);
    run(a, 700);
    let song = find(a, &Act::Music);
    a.over = None; // o mouse chega de fora
    a.mouse_move(DIAL, (song.x + 20.0, 12.0));
    run(a, 700);
    check(a.shown(K::Peek) && a.m.peek.music && a.dial() == 0.0, "parar na música desce o player, não o calendário");
    let mid = a.s[K::Peek.i()].to;
    check((mid.x + mid.w / 2.0 - a.screen().0 / 2.0).abs() < 120.0, "embaixo da pílula");
    a.on(hwnd(a, DIAL), WM_MOUSELEAVE, 0, 0);
    run(a, 700);
    check(!a.shown(K::Peek), "e ele some quando o mouse sai");
    a.act(DIAL, Act::Music);
    check(a.pin() == Some(K::Peek), "clicar na música prende o player");
    a.act(DIAL, Act::Music);
    run(a, 400);
    a.act(DIAL, Act::Panel(Panel::Agenda));
    run(a, 800);
    check(a.dial() > 0.9 && !a.shown(K::Peek), "clicar na hora abre o calendário");
    a.set_dial(0, false);
    run(a, 1200);
    // os pixels andam liso sem pesar: 3 segundos de som inventado
    let (t0, c0, mut n) = (Instant::now(), cpu(), 0);
    while t0.elapsed() < Duration::from_secs(3) {
        let v = (t0.elapsed().as_secs_f32() * 7.0).sin().abs() * 0.6;
        services::LEVEL.store(v.to_bits(), Relaxed);
        let was = a.beat_seen;
        a.turn(Duration::from_millis(40));
        n += usize::from(a.beat_seen != was && a.has_song(0));
    }
    let used = (cpu() - c0) / t0.elapsed().as_secs_f64() * 100.0;
    println!("       música na pílula: {used:.1}% de um núcleo, {n} quadros em 3 s");
    check((45..130).contains(&n) && used < 20.0, "os pixels da música andam liso e custam pouco");
    a.news(Msg::Media(None));
    run(a, 200);

    // ---- barra cheia: o que não cabe fica em "+N", nada some
    let was = std::mem::replace(&mut a.m.cfg.widgets, WIDGETS.iter().map(|w| w.0.to_string()).collect());
    let one = |w: i32| Some(vec![(RECT { left: 0, top: 0, right: w, bottom: 800 }, 1.0)]);
    for w in [1024, 1366, 1920] {
        a.fake = one(w);
        a.place();
        run(a, 500);
        let hits = &a.s[0].hits;
        let mid = hits.iter().filter(|h| matches!(h.act, Act::Panel(_)));
        let dial = a.mons[0].pill();
        let clear = mid.clone().all(|h| h.r.x >= dial.right());
        let n = mid.filter(|h| h.act != Act::Panel(Panel::Mais)).count();
        let all = a.m.cfg.widgets.iter().filter(|w| ui::bar::gauge(&a.m, w).is_some()).count() + 1;
        let more = hits.iter().any(|h| h.act == Act::Panel(Panel::Mais));
        check(clear && (n >= all || more), &format!("barra de {w} px: {n} de {all} à vista, o resto em +N"));
    }
    a.open_panel(Panel::Mais, 900.0);
    run(a, 200);
    check(
        has(a, K::Panel, &Act::Panel(Panel::Github)) || has(a, K::Panel, &Act::Panel(Panel::Moedas)),
        "e a lista +N tem todos",
    );
    a.dismiss();
    a.m.cfg.widgets = was;
    a.fake = None;
    a.place();
    run(a, 400);

    // ---- bandeja: um ícone de verdade, registrado como qualquer programa faria
    static HEARD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    unsafe extern "system" fn owner(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_APP + 9 {
            HEARD.store(l.0 as u32 & 0xFFFF, Relaxed);
        }
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(owner), lpszClassName: w!("RovyTeste"), ..Default::default() };
        RegisterClassW(&class);
        let Ok(me) = CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            None,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        ) else {
            return check(false, "janela de teste da bandeja");
        };
        // progresso e avisos no ícone: o Windows procura a barra e tem de achar os botões por ela
        let list = || {
            use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
            CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER).and_then(|t| t.HrInit())
        };
        let before = list().is_err();
        let bar = CreateWindowExW(
            Default::default(),
            w!("Shell_TrayWnd"),
            None,
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        );
        if let Ok(bar) = bar {
            SetWindowLongPtrW(bar, GWLP_WNDPROC, owner as *const () as isize);
            let _ = SetPropW(bar, w!("TaskbandHWND"), Some(HANDLE(me.0)));
            run(a, 1300);
            check(before && list().is_ok(), "programa que usa a barra do Windows acha os botões dela");
            let _ = RemovePropW(bar, w!("TaskbandHWND"));
            let _ = DestroyWindow(bar);
        } else {
            check(false, "barra de teste");
        }
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: me,
            uID: 7,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP + 9,
            hIcon: LoadIconW(None, IDI_APPLICATION).unwrap_or_default(),
            ..Default::default()
        };
        let tip = |d: &mut NOTIFYICONDATAW, s: &str| {
            d.szTip = [0; 128];
            s.encode_utf16().enumerate().for_each(|(i, c)| d.szTip[i] = c);
        };
        let find = |a: &App| a.m.tray.iter().find(|t| t.id == 7 && t.hwnd == me.0 as isize).cloned();
        tip(&mut d, "Programa de teste");
        let ok = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
        run(a, 400);
        check(
            ok && find(a).is_some_and(|t| t.img.is_some() && t.tip == "Programa de teste"),
            "ícone de outro programa entra na bandeja",
        );
        // um ícone que muda sem parar não pode segurar a bandeja
        for i in 0..20 {
            tip(&mut d, &format!("quadro {i}"));
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
            run(a, 30);
        }
        check(find(a).is_some_and(|t| t.tip.starts_with("quadro")), "ícone animado atualiza enquanto se mexe");
        a.icon(me.0 as isize, 7, crate::tray::Click::Right);
        run(a, 100);
        check(HEARD.load(Relaxed) == WM_RBUTTONUP, "o clique chega ao dono do ícone");
        let _ = Shell_NotifyIconW(NIM_DELETE, &d);
        run(a, 400);
        check(find(a).is_none(), "e sai quando o programa tira");
        let _ = DestroyWindow(me);
    }
}

/// Grava os quadros de verdade das animações, a cada 1/60 s, para olhar uma por uma.
fn film(a: &mut App, dir: &str) {
    let _ = std::fs::create_dir_all(dir);
    let shoot = |a: &mut App, name: &str, k: K, n: usize| {
        for i in 0..n {
            if i > 0 {
                a.last_frame = Instant::now() - Duration::from_micros(16_667);
                a.animate();
                a.paint(k);
            }
            let s = &a.s[k.i()];
            if let Some(px) = s.t.as_ref().and_then(|t| a.g.grab(t).ok()) {
                let _ = save_png(&format!("{dir}\\{name}-{i:02}.png"), s.rc.2 as u32, s.rc.3 as u32, &px);
            }
        }
    };
    a.theme(crate::theme::Look::Frutiger);
    a.skins = None;
    for _ in 0..80 {
        a.turn(Duration::from_millis(10));
    }
    a.act(BAR, Act::Panel(Panel::Rapido));
    shoot(a, "1-abre", K::Panel, 26);
    a.act(K::Panel, Act::Panel(Panel::Config));
    shoot(a, "2-troca", K::Panel, 26);
    a.dismiss();
    shoot(a, "3-fecha", K::Panel, 12);
    a.vanish(K::Panel);
    a.toggle_search();
    shoot(a, "4-busca", K::Search, 26);
    a.vanish(K::Search);
    a.show(K::Switch);
    shoot(a, "5-alttab", K::Switch, 14);
    a.vanish(K::Switch);
    a.set_dial(0, true);
    shoot(a, "6-mostrador", DIAL, 26);
    a.set_dial(0, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(h: isize, aumid: &str, exe: &str) -> Win {
        Win {
            hwnd: h,
            aumid: aumid.into(),
            exe: exe.into(),
            key: wins::key(aumid, exe),
            app: wins::stem(exe),
            ..Default::default()
        }
    }

    #[test]
    fn apps_agrupam_e_nao_trocam_de_lugar() {
        let pins = [Pin { name: "Chrome".into(), id: "Chrome".into(), exe: "C:\\chrome.exe".into() }];
        let a = [
            win(1, "Chrome", "C:\\Chrome.exe"),
            win(2, "", "C:\\a.exe"),
            win(3, "", "C:\\b.exe"),
            win(4, "", "C:\\a.exe"),
        ];
        let first = group(&pins, &a, &[], 4);
        assert_eq!(first.iter().map(|x| x.wins.len()).collect::<Vec<_>>(), [1, 2, 1]);
        assert!(first[1].active && !first[0].active);
        // a ordem das janelas muda a cada foco; a da barra, não
        let b = [a[2].clone(), a[3].clone(), a[0].clone(), a[1].clone()];
        let keys = |v: &[BarApp]| v.iter().map(|x| x.key.clone()).collect::<Vec<_>>();
        assert_eq!(keys(&group(&pins, &b, &first, 3)), keys(&first));
        // site instalado não cai dentro do navegador fixado
        let site = [win(5, "Chrome._crx_abc", "C:\\chrome.exe")];
        assert_eq!(group(&pins, &site, &[], 0).len(), 2);
    }
}

/// Segundos de processador que o Rovy já gastou.
fn cpu() -> f64 {
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut c, mut x, mut k, mut u) = Default::default();
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut x, &mut k, &mut u) };
    (k.dwLowDateTime as u64 + u.dwLowDateTime as u64) as f64 / 1e7
}
