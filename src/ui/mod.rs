//! Interface: funções que leem o `Model`, desenham e anotam as áreas clicáveis.
//!
//! Tese: a barra é um painel de instrumentos. As plaquetas pendem da borda da tela, os
//! números são Bahnschrift e toda quantidade (dia, música, volume, CPU, timer) usa a
//! mesma régua de tracinhos.

pub mod ajustes;
pub mod bar;
pub mod dial;
pub mod gallery;
pub mod mascote;
pub mod panels;
pub mod peek;
pub mod player;
pub mod search;
pub mod sistema;
pub mod spotify;
pub mod switch;

use crate::edit::Edit;
use crate::gfx::*;
use crate::idioma::tr;
use crate::model::*;
use crate::services::{LinkCmd, MediaCmd};
use crate::tf;
use crate::theme::{Col, Look, Palette, Skin};
use chrono::{Datelike, NaiveDate};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::time::Instant;

pub const BAR_H: f32 = 40.0;
pub const PLATE_H: f32 = 34.0;
pub const DIAL_W: f32 = 460.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Set {
    HideTaskbar,
    AllMonitors,
    WinKey,
    AltTab,
    Lyrics,
    Music,
    /// O player na pílula da hora.
    Middle,
    Web,
    Notifs,
    Autostart,
    Names,
}

/// Como o papel animado toca.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ajuste {
    Velocidade(u32),
    Quadros(u32),
    Qualidade(u32),
    Encaixe(crate::vivo::Encaixe),
    Pausa(crate::vivo::Pausa),
    /// Trocar sozinho a cada tantos minutos.
    Troca(u32),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Launcher,
    App(usize),
    Panel(Panel),
    /// Uma seção das configurações.
    Aba(Aba),
    /// Fecha o que está aberto.
    Fechar,
    Media(MediaCmd),
    Spotify(crate::spotify::Cmd),
    /// Dispensa o convite do Spotify.
    SemConvite,
    /// O player na barra.
    Music,
    /// Pula para um verso: milésimos e o número dele.
    SeekTo(u32, usize),
    Mute,
    MusicMute,
    Link(LinkCmd),
    Dark,
    Code(String),
    Timer(u64, bool),
    TimerPause,
    TimerStop,
    Todo(usize),
    TodoDel(usize),
    TodoClear,
    /// Abre as opções de lembrete de uma tarefa.
    TodoMenu(usize),
    /// Lembrar daqui a tantos segundos; 0 tira o lembrete, -1 é amanhã de manhã.
    Remind(usize, i64),
    /// Foco de 25 min numa tarefa.
    Work(usize),
    /// Descobrir a cidade mais próxima.
    Locate,
    EventDel(usize),
    Stash(usize),
    StashDel(usize),
    Month(i32),
    Day(NaiveDate),
    Toggle(Set),
    Widget(String),
    Input(Input),
    IcsDel,
    Found(usize),
    Switch(usize),
    Focus(isize),
    Close(isize),
    NewWindow(String),
    Pin(String),
    /// Um ícone da bandeja: janela e número dele.
    Icon(isize, u32),
    /// O menu de um programa da bandeja, o mesmo do botão direito.
    IconMenu(isize, u32),
    /// Uma ferramenta do Windows, pelo lugar em `search::TOOLS`.
    Tool(usize),
    /// O Explorador de Arquivos.
    Folder,
    /// Mostra a área de trabalho.
    Desktop,
    Only(crate::acha::So),
    ConfigFile,
    Open(&'static str),
    Theme(Look),
    /// "pt", "en"… ou vazio, para seguir o Windows.
    Idioma(&'static str),
    /// Cor do vidro, pela lista de `VIDROS`.
    Vidro(Option<usize>),
    /// Assunto dos papéis baixados.
    Pasta(Option<String>),
    WallBack,
    Cat(crate::papel::Cat),
    WallUse(usize),
    WallTint,
    /// Em que monitor o próximo papel entra.
    WallAt(crate::papel::Onde),
    WallRandom,
    WallFolder,
    /// Manda um papel baixado para a Lixeira.
    WallDel(usize),
    /// Escolher um arquivo para o papel animado.
    VivoFile,
    VivoStop,
    /// Desliga os animados de todos os monitores, de fora da galeria.
    VivoOff,
    /// Tira da lista dos já usados.
    VivoDel(usize),
    VivoMute,
    /// Um canal do YouTube, ou os guardados.
    Canal(Option<String>),
    CanalDel,
    VivoHide,
    VivoSet(Ajuste),
    /// Gerenciador de Tarefas.
    Manager,
    /// Opções de um programa da lista de Sistema.
    Proc(String),
    ProcShow(String),
    ProcFolder(String),
    ProcKill(String),
    ProcSort(Sort),
    /// Fixa ou tira da barra um app achado na busca.
    PinFound(usize),
    /// Libera o comando de um widget do usuário.
    Allow(usize),
    Quit,
    // arrastáveis: recebem a fração 0..1
    Seek,
    Volume,
    MusicVol,
    Bright,
    VivoVol,
    /// O texto do campo em uso: clicar põe o cursor, arrastar seleciona.
    Text,
}

impl Act {
    pub fn slides(&self) -> bool {
        matches!(self, Act::Seek | Act::Volume | Act::MusicVol | Act::Bright | Act::VivoVol | Act::Text)
    }
}

pub struct Hit {
    pub r: R,
    pub act: Act,
    pub name: String,
    /// De onde até onde, na altura, ele aparece: o que rola por baixo de um rodapé não vale clique.
    pub see: (f32, f32),
}

impl Hit {
    pub fn has(&self, m: (f32, f32)) -> bool {
        self.r.has(m) && m.1 >= self.see.0 && m.1 < self.see.1
    }
}

/// Valores em transição de uma janela: quem desenha pede "indo para X" e recebe onde está
/// agora. O que some da tela é esquecido no quadro seguinte.
#[derive(Default)]
pub struct Tweens {
    /// valor, velocidade (só das molas) e último quadro em que apareceu
    map: RefCell<HashMap<u64, (f32, f32, u32)>>,
    dt: Cell<f32>,
    last: Cell<Option<Instant>>,
    frame: Cell<u32>,
    moving: Cell<bool>,
}

impl Tweens {
    pub fn begin(&self) {
        let now = Instant::now();
        // depois de parada, a janela recomeça num passo normal, sem salto
        let dt = self.last.replace(Some(now)).map_or(1.0, |t| (now - t).as_secs_f32());
        self.dt.set(if dt > 0.1 { crate::ritmo::periodo() } else { crate::ritmo::passo(dt) });
        self.frame.set(self.frame.get().wrapping_add(1));
        self.moving.set(false);
    }
    /// Falta quadro para alguma transição terminar?
    pub fn end(&self) -> bool {
        let f = self.frame.get();
        self.map.borrow_mut().retain(|_, v| v.2 == f);
        self.moving.get()
    }
    pub fn clear(&self) {
        self.map.borrow_mut().clear();
    }
    fn ease(&self, id: u64, start: f32, to: f32, rate: f32, eps: f32) -> f32 {
        if !to.is_finite() {
            return to;
        }
        let mut map = self.map.borrow_mut();
        let v = map.entry(id).or_insert((start, 0.0, 0));
        if v.2 != self.frame.get() {
            v.2 = self.frame.get();
            v.0 += (to - v.0) * (1.0 - (-self.dt.get() * rate).exp());
        }
        if (v.0 - to).abs() < eps {
            v.0 = to;
        } else {
            self.moving.set(true);
        }
        v.0
    }
    /// Como `ease`, mas com inércia: passa do ponto e volta.
    fn bounce(&self, id: u64, to: f32, w: f32, z: f32) -> f32 {
        let mut map = self.map.borrow_mut();
        let v = map.entry(id).or_insert((to, 0.0, 0));
        if v.2 != self.frame.get() {
            v.2 = self.frame.get();
            if spring(&mut v.0, &mut v.1, to, w, z, self.dt.get(), 0.01) {
                self.moving.set(true);
            }
        }
        v.0
    }
    /// Puxa uma mola que já está na tela: ela recua, dispara e assenta.
    pub fn kick(&self, id: u64, speed: f32) {
        // já quicando: outro clique não soma força
        if let Some(v) = self.map.borrow_mut().get_mut(&id).filter(|v| v.1.abs() < 1.0) {
            v.1 = speed;
        }
    }
}

/// Uma mola: `w` é a rapidez e `z` o amortecimento (1 não passa do ponto). Verdadeiro
/// enquanto se mexe; no fim, `x` é exatamente `to`.
pub fn spring(x: &mut f32, v: &mut f32, to: f32, w: f32, z: f32, dt: f32, eps: f32) -> bool {
    if !to.is_finite() || (*x == to && *v == 0.0) {
        return false;
    }
    // passos curtos: firme mesmo se um quadro atrasar
    let n = (dt / 0.004).ceil().clamp(1.0, 25.0);
    let h = dt / n;
    for _ in 0..n as usize {
        *v += (w * w * (to - *x) - 2.0 * z * w * *v) * h;
        *x += *v * h;
    }
    if !x.is_finite() || ((*x - to).abs() < eps && v.abs() < eps * w) {
        (*x, *v) = (to, 0.0);
    }
    true
}

/// Quanto o texto anda para a esquerda para o cursor caber no campo.
fn pan(g: &Gfx, s: &str, e: &Edit, rc: R, st: Sty) -> (f32, f32) {
    let (w, x) = (g.width(s, st), g.width(&s[..e.caret(s)], st));
    (x, if w + 4.0 > rc.w { (x - rc.w * 0.7).clamp(0.0, w + 4.0 - rc.w) } else { 0.0 })
}

/// A posição do texto mais perto de `x`.
pub fn text_at(g: &Gfx, s: &str, e: &Edit, rc: R, st: Sty, x: f32) -> usize {
    let x = x - rc.x + pan(g, s, e, rc, st).1;
    let cuts: Vec<usize> = s.char_indices().map(|c| c.0).chain([s.len()]).collect();
    // a largura só cresce: procura pela metade
    let i = cuts.partition_point(|c| g.width(&s[..*c], st) < x);
    let near = |i: usize| (g.width(&s[..cuts[i]], st) - x).abs();
    match i {
        0 => 0,
        i if i >= cuts.len() => s.len(),
        i => cuts[if near(i - 1) <= near(i) { i - 1 } else { i }],
    }
}

/// O maior retângulo com a proporção de `size` que cabe em `t`, sem ampliar.
pub fn fitted(t: R, size: (f32, f32)) -> R {
    let (w, h) = (size.0.max(1.0), size.1.max(1.0));
    let k = (t.w / w).min(t.h / h).min(1.0);
    let (w, h) = (w * k, h * k);
    r(t.x + (t.w - w) / 2.0, t.y + (t.h - h) / 2.0, w, h)
}

/// Identidade de uma transição.
pub fn id(k: impl Hash) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}

pub struct Ui<'a> {
    /// Vazio ao medir e ao desenhar para PNG: tudo já aparece no lugar final.
    pub tw: Option<&'a Tweens>,
    /// O botão do mouse está apertado.
    pub down: bool,
    /// Quem chama já desenhou o fundo do painel.
    pub bare: bool,
    /// Quanto uma película ainda cobre as miniaturas do Alt+Tab.
    pub veil: f32,
    pub g: &'a Gfx,
    pub p: Palette,
    pub hits: Vec<Hit>,
    /// Onde as miniaturas das janelas devem aparecer.
    pub thumbs: Vec<(isize, R)>,
    /// Falso quando desenha para PNG, sem DWM para preencher as miniaturas.
    pub live: bool,
    pub mouse: Option<(f32, f32)>,
    pub focus: Option<usize>,
    pub skin: Skin,
    blur: Option<&'a Img>,
    /// Onde esta superfície está na tela e o tamanho da tela: o vidro mostra o papel certo.
    pub at: (f32, f32),
    pub screen: (f32, f32),
    dy: f32,
    /// A faixa em que o que for desenhado agora aparece.
    pub see: (f32, f32),
}

pub const ALL_SEEN: (f32, f32) = (f32::NEG_INFINITY, f32::INFINITY);
const WHITE: Col = Col { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
const BLACK: Col = Col { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
fn a(c: Col, a: f32) -> Col {
    Col { a, ..c }
}
fn hex(s: &str) -> Col {
    Col::hex(s).unwrap_or(BLACK)
}

impl<'a> Ui<'a> {
    /// `bar`: usa as cores da barra em vez das dos painéis.
    pub fn new(g: &'a Gfx, m: &'a Model, bar: bool) -> Ui<'a> {
        Ui::themed(g, m, m.skin, bar)
    }

    pub fn themed(g: &'a Gfx, m: &'a Model, skin: Skin, bar: bool) -> Ui<'a> {
        g.set_look(skin.look);
        Ui {
            tw: None,
            down: false,
            bare: false,
            veil: 0.0,
            g,
            p: if bar { skin.bar } else { skin.panel },
            hits: vec![],
            thumbs: vec![],
            live: false,
            mouse: None,
            focus: None,
            skin,
            blur: m.blur.as_deref(),
            at: (0.0, 0.0),
            screen: (1920.0, 1080.0),
            dy: 0.0,
            see: ALL_SEEN,
        }
    }

    /// O fundo de um painel inteiro.
    pub fn card(&self, rc: R, rad: f32) {
        if !self.bare {
            self.surface(rc, rad);
        }
    }

    /// O material do tema. Plaquetas penduradas passam `rc.y` negativo e só mostram a parte de baixo.
    pub fn surface(&self, rc: R, rad: f32) {
        let (g, p) = (self.g, self.p);
        let hang = rc.y < 0.0;
        let top = rc.y.max(0.0);
        let h = rc.bottom() - top;
        // o brilho cobre uma plaqueta até a metade, mas num painel alto fica só no topo
        let shine = (h * 0.5).min(46.0) / h.max(1.0);
        match self.skin.look {
            Look::Aero => {
                self.pane(rc, rad);
                let stops = [
                    (0.0, a(WHITE, 0.26)),
                    (shine, a(WHITE, 0.08)),
                    (shine + 0.001, a(WHITE, 0.0)),
                    (1.0, a(WHITE, 0.07)),
                ];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                g.stroke(rc, rad, a(BLACK, 0.55), 1.0);
                g.stroke(rc.inset(1.0), rad - 1.0, a(WHITE, 0.34), 1.0);
            }
            Look::Frutiger => {
                let end = if hang { hex("B9E4F6") } else { hex("D3F0C0") };
                let stops = [(0.0, hex("F7FDFF")), (0.55, hex("D2EFFB")), (1.0, end)];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                if !hang && h > 120.0 {
                    // bolhas no pé do painel, atrás do conteúdo
                    g.clip(rc.inset(1.0), || {
                        for (x, y, s) in [(0.90, 26.0, 46.0), (0.72, 4.0, 22.0), (0.98, 92.0, 18.0), (0.12, 2.0, 30.0)]
                        {
                            let (cx, cy) = (rc.x + rc.w * x, rc.bottom() - y);
                            g.dot(cx, cy, s, a(WHITE, 0.30));
                            g.dot(cx - s * 0.25, cy - s * 0.3, s * 0.45, a(WHITE, 0.30));
                        }
                    });
                }
                let gloss = [
                    (0.0, a(WHITE, 0.95)),
                    (shine, a(WHITE, 0.30)),
                    (shine + 0.001, a(WHITE, 0.0)),
                    (1.0, a(WHITE, 0.0)),
                ];
                g.grad(rc, rad, top, rc.bottom(), &gloss);
                g.stroke(rc, rad, a(hex("2A86B8"), 0.75), 1.0);
                g.stroke(rc.inset(1.0), rad - 1.0, a(WHITE, 0.85), 1.0);
            }
            Look::Luna if hang => {
                let stops = [(0.0, hex("2152BC")), (0.12, hex("2050B8")), (0.85, hex("1C49AB")), (1.0, hex("143C94"))];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                g.stroke(rc, rad, hex("0F2F78"), 1.0);
            }
            Look::Luna => {
                g.rect(rc, rad, p.bg);
                g.clip(r(rc.x, rc.y, rc.w, 7.0), || {
                    g.grad(rc, rad, rc.y, rc.y + 7.0, &[(0.0, hex("3F82F2")), (1.0, hex("1D4FBE"))])
                });
                g.stroke(rc, rad, hex("1D4FBE"), 1.5);
            }
            Look::Sombra => {
                self.pane(rc, rad);
                // só um fio de luz em cima: o vidro escuro quase não brilha
                let stops = [(0.0, a(WHITE, 0.09)), (shine, a(WHITE, 0.02)), (1.0, a(BLACK, 0.18))];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                g.stroke(rc, rad, a(BLACK, 0.80), 1.0);
                g.stroke(rc.inset(1.0), rad - 1.0, a(WHITE, 0.13), 1.0);
            }
            Look::Liquido => {
                // a beirada é uma lente: o papel entorta nela e chega ao miolo já como é, sem degrau
                match self.blur {
                    Some(b) => {
                        let (cx, cy) = (rc.x + rc.w / 2.0, rc.y + rc.h / 2.0);
                        let (x, y) = (-self.at.0 - cx, -self.at.1 - cy);
                        let (n, deep) = (6, (h * 0.22).min(13.0));
                        for i in 0..=n {
                            let t = i as f32 / n as f32;
                            let k = 1.0 - 34.0 * (1.0 - t).powi(2) / (rc.w.max(rc.h) / 2.0).max(68.0);
                            let whole = r(cx + x * k, cy + y * k, self.screen.0 * k, self.screen.1 * k);
                            let round = (rad - deep * t / Look::Liquido.round()).max(0.0);
                            g.window(b, whole, rc.inset(deep * t), round);
                        }
                        // uma tinta só por cima de tudo: é ela que faz a lente não virar moldura
                        g.rect(rc, rad, a(p.bg, self.skin.glass));
                    }
                    None => g.rect(rc, rad, p.bg),
                }
                let stops = [(0.0, a(WHITE, 0.20)), (shine * 0.6, a(WHITE, 0.05)), (1.0, a(WHITE, 0.08))];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                g.stroke(rc, rad, a(BLACK, 0.07), 1.0);
                // o fio de luz acende em dois cantos opostos e quase some entre eles
                let lit =
                    [(0.0, a(WHITE, 0.90)), (0.28, a(WHITE, 0.24)), (0.72, a(WHITE, 0.16)), (1.0, a(WHITE, 0.70))];
                g.sheen(rc.inset(0.5), rad, 1.0, &lit);
            }
            Look::Classico => {
                g.rect(rc, 0.0, p.bg);
                self.bevel(rc, true);
                if !hang && h > 120.0 {
                    let bar = r(rc.x + 3.0, rc.y + 3.0, rc.w - 6.0, 5.0);
                    g.rect(bar, 0.0, p.accent);
                }
            }
            Look::Neon => {
                let stops = [(0.0, hex("23104A")), (1.0, p.bg)];
                g.grad(rc, rad, top, rc.bottom(), &stops);
                g.stroke(rc.inset(1.0), rad, a(hex("FF4FB8"), 0.22), 3.0);
                g.stroke(rc, rad, hex("D64BC0"), 1.0);
            }
            Look::Papel => {
                g.rect(rc, rad, p.bg);
                g.stroke(rc, rad, p.text.mix(p.bg, 0.25), 1.0);
                if !hang {
                    g.stroke(rc.inset(3.0), rad, p.line, 1.0);
                }
            }
            Look::Claro | Look::Sakura => {
                g.rect(rc, rad, p.bg);
                g.stroke(rc, rad, p.line, 1.0);
            }
            Look::Terminal => {
                g.rect(rc, rad, p.bg);
                g.stroke(rc, rad, p.line, 1.0);
            }
            Look::Escuro | Look::Instrumento | Look::Preto | Look::Nordico | Look::Cafe => {
                g.rect(rc, rad, p.bg);
                if !hang {
                    g.stroke(rc, rad, p.line, 1.0);
                }
            }
        }
    }

    /// O papel de parede desfocado com a tinta do tema por cima.
    fn pane(&self, rc: R, rad: f32) {
        match self.blur {
            Some(b) => {
                let whole = r(-self.at.0, -self.at.1, self.screen.0, self.screen.1);
                self.g.window(b, whole, rc, rad);
                self.g.rect(rc, rad, a(self.p.bg, self.skin.glass));
            }
            None => self.g.rect(rc, rad, self.p.bg),
        }
    }

    /// Relevo de dois tons: luz em cima e à esquerda, sombra embaixo e à direita.
    fn bevel(&self, rc: R, out: bool) {
        let (hi, lo) = if out { (WHITE, hex("6A6A6A")) } else { (hex("6A6A6A"), WHITE) };
        let g = self.g;
        g.rect(R { h: 1.0, ..rc }, 0.0, hi);
        g.rect(R { w: 1.0, ..rc }, 0.0, hi);
        g.rect(r(rc.x, rc.bottom() - 1.0, rc.w, 1.0), 0.0, lo);
        g.rect(r(rc.right() - 1.0, rc.y, 1.0, rc.h), 0.0, lo);
    }

    /// Botão com o acabamento do tema.
    pub fn knob(&self, rc: R, rad: f32, c: Col) {
        let g = self.g;
        match self.skin.look {
            Look::Classico => {
                g.rect(rc, 0.0, c);
                return self.bevel(rc, true);
            }
            Look::Liquido => {
                g.rect(rc, rad, c);
                g.grad(rc, rad, rc.y, rc.bottom(), &[(0.0, a(WHITE, 0.30)), (0.5, a(WHITE, 0.0))]);
                return g.stroke(rc, rad, a(WHITE, 0.28), 1.0);
            }
            _ => {}
        }
        g.rect(rc, rad, c);
        if self.skin.look.glossy() {
            let stops = [(0.0, a(WHITE, 0.42)), (0.49, a(WHITE, 0.12)), (0.5, a(WHITE, 0.0)), (1.0, a(WHITE, 0.16))];
            g.grad(rc, rad, rc.y, rc.bottom(), &stops);
            let edge = if self.skin.look == Look::Aero { a(WHITE, 0.35) } else { a(hex("0A5F96"), 0.45) };
            g.stroke(rc, rad, edge, 1.0);
        }
    }

    /// Barra lisa, para os temas que não usam régua.
    fn track(&self, rc: R, frac: f32, c: Col) {
        let (g, p) = (self.g, self.p);
        let look = self.skin.look;
        let flat = !look.glossy() && look != Look::Classico;
        let h = if flat { 4.0 } else { rc.h.clamp(6.0, 9.0) };
        let t = r(rc.x, rc.y + (rc.h - h) / 2.0, rc.w, h);
        let w = rc.w * frac.clamp(0.0, 1.0);
        let fill = R { w: w.max(if frac > 0.0 { h } else { 0.0 }), ..t };
        let rad = h / 2.0;
        match look {
            Look::Classico => {
                g.rect(t, 0.0, WHITE);
                let mut x = t.x + 2.0;
                while x + 5.0 <= t.x + w {
                    g.rect(r(x, t.y + 2.0, 5.0, h - 4.0), 0.0, c);
                    x += 7.0;
                }
                self.bevel(t, false);
            }
            _ if flat => {
                g.rect(t, rad, p.line);
                g.rect(fill, rad, c);
            }
            Look::Luna => {
                g.rect(t, 2.0, WHITE);
                let mut x = t.x + 1.5;
                while x + 3.5 <= t.x + w {
                    let b = r(x, t.y + 1.0, 3.5, h - 2.0);
                    g.grad(
                        b,
                        0.0,
                        b.y,
                        b.bottom(),
                        &[(0.0, hex("8FE07A")), (0.5, hex("35B52A")), (1.0, hex("6FD25A"))],
                    );
                    x += 5.0;
                }
                g.stroke(t, 2.0, hex("6D86B8"), 1.0);
            }
            _ => {
                let glass = look == Look::Aero;
                g.rect(t, rad, if glass { a(BLACK, 0.42) } else { a(hex("0A5F96"), 0.20) });
                if fill.w > 0.0 {
                    let alert = c == p.alert;
                    let (hi, lo) = match (alert, glass) {
                        (true, _) => (c, c),
                        (_, true) => (c, c.mix(BLACK, 0.25)),
                        _ => (hex("54C7F0"), hex("3FA62E")),
                    };
                    g.grad(fill, rad, t.y, t.bottom(), &[(0.0, hi), (1.0, lo)]);
                    g.grad(
                        fill,
                        rad,
                        t.y,
                        t.bottom(),
                        &[(0.0, a(WHITE, 0.65)), (0.5, a(WHITE, 0.12)), (0.51, a(WHITE, 0.0)), (1.0, a(WHITE, 0.0))],
                    );
                }
                g.stroke(t, rad, if glass { a(WHITE, 0.30) } else { a(hex("0A5F96"), 0.45) }, 1.0);
            }
        }
    }

    /// Registra uma área clicável. Devolve se o mouse está nela.
    pub fn hit(&mut self, rc: R, act: Act, name: impl Into<String>) -> bool {
        let r = R { y: rc.y + self.dy, ..rc };
        let hit = Hit { r, act, name: name.into(), see: self.see };
        let hot = self.mouse.is_some_and(|m| hit.has(m));
        self.hits.push(hit);
        hot
    }

    /// Fração que caminha até `to`; na primeira vez parte de `start`.
    pub fn ease(&self, id: u64, start: f32, to: f32, rate: f32) -> f32 {
        self.tw.map_or(to, |t| t.ease(id, start, to, rate, 0.004))
    }

    /// Posição que desliza até `to`; na primeira vez já nasce lá.
    pub fn glide(&self, id: u64, to: f32) -> f32 {
        self.tw.map_or(to, |t| t.ease(id, to, to, 24.0, 0.3))
    }

    /// Como `ease`, mas passa um pouco do ponto e volta.
    pub fn bounce(&self, id: u64, to: f32) -> f32 {
        self.tw.map_or(to, |t| t.bounce(id, to, 26.0, 0.42))
    }

    /// O botão afunda sob o dedo e salta quando solto.
    pub fn squash(&self, rc: R, hot: bool) -> R {
        let to = f32::from(u8::from(hot && self.down));
        rc.inset(2.0 * self.bounce(id((3, rc.x as i32, rc.y as i32)), to))
    }

    /// Um retângulo de seleção que desliza de item em item.
    pub fn glide_rect(&self, key: u64, to: R) -> R {
        R { x: self.glide(id((key, 0)), to.x), y: self.glide(id((key, 1)), to.y), ..to }
    }

    /// Quanto o mouse já "esquentou" este lugar, de 0 a 1.
    pub fn heat(&self, rc: R, hot: bool) -> f32 {
        self.ease(id((1, (rc.x * 4.0) as i32, (rc.y * 4.0) as i32)), 0.0, f32::from(u8::from(hot)), 18.0)
    }

    /// Como `glide_rect`, mais ligeiro e com um elástico de leve no fim.
    pub fn hop_rect(&self, key: u64, to: R) -> R {
        let go = |n: u64, v: f32| self.tw.map_or(v, |t| t.bounce(id((key, n)), v, 46.0, 0.78));
        R { x: go(0, to.x), y: go(1, to.y), ..to }
    }

    pub fn scrolled(&mut self, dy: f32, f: impl FnOnce(&mut Self)) {
        let (g, old) = (self.g, self.dy);
        self.dy = old - dy;
        g.shift(0.0, -dy, || f(self));
        self.dy = old;
    }

    pub fn focus_ring(&self) {
        if let Some(h) = self.focus.and_then(|i| self.hits.get(i)) {
            self.g.stroke(h.r.inset(-1.0), 7.0, self.p.accent, 2.0);
        }
    }

    /// A assinatura: uma régua. `n` traços, preenchida até `frac`.
    pub fn ruler(&self, rc: R, frac: f32, n: usize, c: Col) {
        let f = self.ease(id((2, rc.x as i32, rc.y as i32)), 0.0, frac.clamp(0.0, 1.0), 9.0);
        self.marks(rc, f, n, c);
    }

    fn marks(&self, rc: R, frac: f32, n: usize, c: Col) {
        match self.skin.look {
            Look::Instrumento => {}
            Look::Terminal => {
                // blocos cheios, como num medidor em modo texto
                let n = ((rc.w / 6.0) as usize).max(4);
                let step = rc.w / n as f32;
                for i in 0..n {
                    let on = (i as f32 + 0.5) / n as f32 <= frac;
                    self.g.rect(
                        r(rc.x + i as f32 * step, rc.y, step - 2.0, rc.h),
                        0.0,
                        if on { c } else { self.p.line },
                    );
                }
                return;
            }
            _ => return self.track(rc, frac, c),
        }
        let step = (rc.w - 1.5) / (n.max(2) - 1) as f32;
        for i in 0..n {
            let major = i % 4 == 0;
            let h = if major { rc.h } else { rc.h * 0.6 };
            let on = (i as f32 + 0.5) / n as f32 <= frac;
            self.g.rect(r(rc.x + i as f32 * step, rc.bottom() - h, 1.5, h), 0.0, if on { c } else { self.p.line });
        }
    }

    /// Régua que se arrasta, com ponteiro.
    pub fn slider(&mut self, rc: R, frac: f32, n: usize, act: Act, name: &str) {
        let area = r(rc.x, rc.y - 9.0, rc.w, rc.h + 18.0);
        let hot = self.hit(area, act, name);
        let frac = self.ease(id((2, rc.x as i32, rc.y as i32)), 0.0, frac.clamp(0.0, 1.0), 34.0);
        let heat = self.heat(area, hot);
        self.marks(rc, frac, n, self.p.accent);
        if !matches!(self.skin.look, Look::Instrumento | Look::Terminal) {
            let (x, y) = (rc.x + rc.w * frac.clamp(0.0, 1.0), rc.y + rc.h / 2.0);
            let s = 7.5 + 1.5 * heat;
            let k = r(x - s, y - s, s * 2.0, s * 2.0);
            let face = if self.skin.look.glossy() { hex("EAF6FF") } else { self.p.accent };
            // raio já dividido pelo fator do tema: o puxador é sempre redondo
            self.g.rect(k, s / self.skin.look.round(), face);
            self.g.stroke(k, s / self.skin.look.round(), a(hex("0B3550"), 0.55), 1.0);
            return;
        }
        let x = rc.x + (rc.w - 3.0) * frac.clamp(0.0, 1.0);
        let up = 3.0 + 3.0 * heat;
        self.g.rect(r(x, rc.y - up, 3.0, rc.h + up), 1.5, self.p.text);
    }

    pub fn row(&mut self, rc: R, act: Act, name: impl Into<String>) -> bool {
        let hot = self.hit(rc, act, name);
        let h = self.heat(rc, hot);
        if h > 0.0 {
            self.g.fade(h, || self.g.rect(rc, 6.0, self.p.up));
        }
        hot
    }

    pub fn ibtn(&mut self, rc: R, glyph: char, size: f32, act: Act, name: &str) {
        let hot = self.row(rc, act, name);
        let k = self.squash(rc, hot);
        self.g.icon(glyph, k, size * k.w / rc.w.max(1.0), self.p.muted.mix(self.p.text, self.heat(rc, hot)));
    }

    pub fn button(&mut self, rc: R, label: &str, act: Act, main: bool) {
        let hot = self.hit(rc, act, label);
        let h = self.heat(rc, hot);
        let (bg, fg) = if main {
            (self.p.accent.mix(self.p.text, 0.35 * h), self.p.on_accent)
        } else {
            (self.p.up.mix(self.p.line, h), self.p.text)
        };
        let rc = self.squash(rc, hot);
        self.knob(rc, 6.0, bg);
        self.g.text(label, rc, txt(13.0).bold(), fg, Al::C);
    }

    /// Um campo com o teclado: texto, seleção e cursor.
    pub fn editing(&mut self, s: &str, e: &Edit, rc: R, st: Sty) {
        self.hit(rc, Act::Text, tr("Texto"));
        let (g, p) = (self.g, self.p);
        let (x, pan) = pan(g, s, e, rc, st);
        let (tall, mid) = (st.s * 1.25, rc.y + rc.h / 2.0);
        g.clip(R { w: rc.w + 2.0, ..rc }, || {
            let (a, b) = e.span(s);
            if a != b {
                let (l, q) = (g.width(&s[..a], st), g.width(&s[..b], st));
                g.fade(0.38, || g.rect(r(rc.x - pan + l, mid - tall / 2.0, q - l, tall), 3.0, p.accent));
            }
            g.text(s, r(rc.x - pan, rc.y, g.width(s, st) + 4.0, rc.h), st, p.text, Al::L);
            let x = self.ease(id("cursor"), x, x, 40.0);
            g.rect(r(rc.x - pan + x, mid - tall / 2.0, 1.5, tall), 0.0, p.accent);
        });
    }

    /// O lugar de uma janela numa grade: a miniatura ao vivo, inteira, sobre um fundo cheio.
    pub fn thumb(&mut self, m: &Model, win: &Win, t: R) {
        let (g, p) = (self.g, self.p);
        g.rect(t, 5.0, p.up);
        if win.min && !m.sizes.contains_key(&win.hwnd) {
            self.app_icon(m, &win.key, &win.app, r(t.x + t.w / 2.0 - 20.0, t.y + t.h / 2.0 - 28.0, 40.0, 40.0));
            g.text(tr("Minimizada"), r(t.x, t.bottom() - 34.0, t.w, 20.0), txt(12.0), p.muted, Al::C);
            return;
        }
        let Some(size) = m.sizes.get(&win.hwnd) else { return };
        let f = fitted(t, *size);
        self.thumbs.push((win.hwnd, f));
    }

    /// Abre os vãos por onde as miniaturas do Windows aparecem. Chamado depois de tudo desenhado.
    pub fn windows(&self) {
        if self.live && !self.thumbs.is_empty() {
            self.g.holes(self.thumbs.iter().map(|t| t.1), 4.0, a(self.p.up, self.veil));
        }
    }

    pub fn app_icon(&self, m: &Model, key: &str, name: &str, rc: R) {
        match m.icons.get(key) {
            Some(i) => self.g.image(i, rc, 0.0),
            None => {
                // sem ícone (ainda): a inicial numa plaqueta
                self.g.rect(rc, 5.0, self.p.line);
                let c = name.chars().next().unwrap_or('?').to_uppercase().to_string();
                self.g.text(&c, rc, dial(rc.h * 0.6).bold(), self.p.text, Al::C);
            }
        }
    }

    pub fn tray_icon(&self, t: &Tray, rc: R) {
        match &t.img {
            Some(i) => self.g.image(i, rc, 0.0),
            None => {
                self.g.rect(rc, 4.0, self.p.line);
                let c = t.name().chars().next().unwrap_or('?').to_uppercase().to_string();
                self.g.text(&c, rc, dial(rc.h * 0.6).bold(), self.p.text, Al::C);
            }
        }
    }

    pub fn weather_icon(&self, code: i32, rc: R) {
        let (g, p) = (self.g, self.p);
        let (cx, cy, u) = (rc.x + rc.w / 2.0, rc.y + rc.h / 2.0, rc.w / 20.0);
        let sun = |x: f32, y: f32, k: f32| {
            g.dot(x, y, 3.8 * k, p.accent);
            for i in 0..8 {
                let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                g.line((x + c * 5.6 * k, y + s * 5.6 * k), (x + c * 7.8 * k, y + s * 7.8 * k), p.accent, 1.4 * k);
            }
        };
        let cloud = |y: f32| {
            let c = p.text;
            g.dot(cx - 3.6 * u, y, 3.0 * u, c);
            g.dot(cx + 0.6 * u, y - 2.2 * u, 4.2 * u, c);
            g.dot(cx + 4.6 * u, y + 0.2 * u, 2.8 * u, c);
            g.rect(r(cx - 3.6 * u, y - 0.2 * u, 8.2 * u, 3.2 * u), 0.0, c);
        };
        let drops = |c: Col, len: f32| {
            for i in 0..3 {
                let x = cx + (i as f32 - 1.0) * 3.6 * u;
                g.line((x + 0.8 * u, cy + 4.6 * u), (x + (0.8 - len * 0.4) * u, cy + (4.6 + len) * u), c, 1.5 * u);
            }
        };
        match code {
            0 | 1 => sun(cx, cy, u),
            2 => {
                sun(cx + 3.4 * u, cy - 3.0 * u, u * 0.8);
                cloud(cy + 2.6 * u);
            }
            45 | 48 => {
                for i in 0..4 {
                    let w = [12.0, 15.0, 13.0, 9.0][i] * u;
                    g.rect(r(cx - w / 2.0, cy + (i as f32 * 3.4 - 6.0) * u, w, 1.6 * u), 0.8 * u, p.text);
                }
            }
            51..=67 | 80..=82 => {
                cloud(cy - 1.6 * u);
                drops(p.accent, 3.4);
            }
            71..=77 | 85 | 86 => {
                cloud(cy - 1.6 * u);
                drops(p.text, 0.8);
            }
            95..=99 => {
                cloud(cy - 1.6 * u);
                g.line((cx + 1.0 * u, cy + 1.6 * u), (cx - 1.4 * u, cy + 5.2 * u), p.accent, 1.8 * u);
                g.line((cx - 1.4 * u, cy + 5.2 * u), (cx + 1.4 * u, cy + 5.0 * u), p.accent, 1.6 * u);
                g.line((cx + 1.4 * u, cy + 5.0 * u), (cx - 0.8 * u, cy + 8.6 * u), p.accent, 1.8 * u);
            }
            _ => cloud(cy + 0.6 * u),
        }
    }
}

// ---------------------------------------------------------------- textos

const DAYS: [&str; 7] = ["segunda", "terça", "quarta", "quinta", "sexta", "sábado", "domingo"];
const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

pub fn weekday(d: NaiveDate) -> &'static str {
    tr(DAYS[d.weekday().num_days_from_monday() as usize])
}
pub fn month(d: NaiveDate) -> &'static str {
    tr(MONTHS[d.month0() as usize])
}
pub fn first(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
/// Hora de um lembrete, curta: "14:30", "amanhã 9:00", "26/12 9:00".
pub fn when(t: chrono::NaiveDateTime, now: chrono::NaiveDateTime) -> String {
    match (t.date() - now.date()).num_days() {
        0 => t.format("%H:%M").to_string(),
        1 => tf!("amanhã {}", t.format("%H:%M")),
        _ => t.format(if crate::idioma::ingles() { "%m/%d %H:%M" } else { "%d/%m %H:%M" }).to_string(),
    }
}
pub fn day_name(d: NaiveDate) -> String {
    tf!("{}, {} de {}", weekday(d), d.day(), month(d))
}

pub fn weather_text(code: i32) -> &'static str {
    match code {
        0 => tr("Céu limpo"),
        1 => tr("Quase limpo"),
        2 => tr("Parcialmente nublado"),
        3 => tr("Nublado"),
        45 | 48 => tr("Neblina"),
        51..=57 => tr("Garoa"),
        61..=67 => tr("Chuva"),
        71..=77 | 85 | 86 => tr("Neve"),
        80..=82 => tr("Pancadas de chuva"),
        95..=99 => tr("Tempestade"),
        _ => tr("Sem descrição"),
    }
}

/// Segundos em texto: "45 s", "10 min", "1 h 20 min".
pub fn span(s: u64) -> String {
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, s) => format!("{s}\u{A0}s"),
        (0, m, 0) => format!("{m}\u{A0}min"),
        (0, m, s) => format!("{m}\u{A0}min {s}\u{A0}s"),
        (h, 0, _) => format!("{h}\u{A0}h"),
        (h, m, _) => format!("{h}\u{A0}h {m}\u{A0}min"),
    }
}

/// Relógio de contagem: "4:05", "1:02:03".
pub fn count(s: u64) -> String {
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub fn bytes(b: u64) -> String {
    let (mut v, mut i) = (b as f64, 0);
    while v >= 1000.0 && i < 4 {
        v /= 1024.0;
        i += 1;
    }
    let n = if i == 0 || v >= 100.0 { format!("{v:.0}") } else { format!("{v:.1}") };
    format!("{}\u{A0}{}", n.replace('.', crate::idioma::ponto()), ["B", "KB", "MB", "GB", "TB"][i])
}

pub fn money(v: f64) -> String {
    let cents = if v >= 1000.0 {
        0
    } else if v >= 1.0 {
        2
    } else {
        4
    };
    let k = 10f64.powi(cents);
    let s = crate::parse::fmt_num((v * k).round() / k);
    format!("R$\u{A0}{s}")
}

pub fn pct(v: f32) -> String {
    format!("{:.0}%", v * 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transicao_chega_e_para() {
        let t = Tweens::default();
        let step = |to: f32| {
            t.begin();
            t.dt.set(0.016);
            let v = t.ease(1, 0.0, to, 18.0, 0.004);
            (v, t.end())
        };
        let (a, moving) = step(1.0);
        assert!(a > 0.0 && a < 1.0 && moving);
        let (b, _) = step(1.0);
        assert!(b > a, "nunca volta");
        assert!((0..100).any(|_| step(1.0) == (1.0, false)), "termina exatamente no destino e libera o processador");
        assert!(step(f32::NAN).0.is_nan() && step(0.5).0.is_finite());
        t.begin();
        t.end();
        assert!(t.map.borrow().is_empty(), "o que saiu da tela é esquecido");

        // estilingue: puxada para um lado, passa para o outro e para exatamente onde estava
        let hop = || {
            t.begin();
            t.dt.set(0.016);
            let v = t.bounce(2, 0.0, 26.0, 0.42);
            (v, t.end())
        };
        assert_eq!(hop(), (0.0, false));
        t.kick(2, 190.0);
        let path: Vec<_> = (0..120).map(|_| hop()).collect();
        assert!(path.iter().any(|p| p.0 > 3.0) && path.iter().any(|p| p.0 < -0.5));
        assert_eq!(path[119], (0.0, false));
        // um quadro muito atrasado não faz a mola explodir
        let (mut x, mut v) = (0.0, 0.0);
        spring(&mut x, &mut v, 100.0, 30.0, 0.7, 5.0, 0.4);
        assert!(x.is_finite() && x.abs() < 1000.0);
    }

    #[test]
    fn textos() {
        assert_eq!(span(4800), "1\u{A0}h 20\u{A0}min");
        assert_eq!(count(3723), "1:02:03");
        assert_eq!(bytes(1023), "1,0\u{A0}KB");
        assert_eq!(bytes(16 * 1024 * 1024 * 1024), "16,0\u{A0}GB");
        assert_eq!(bytes(u64::MAX).split('\u{A0}').next_back(), Some("TB"));
    }
}
