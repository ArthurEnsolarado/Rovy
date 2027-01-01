//! `rovy --vivo`: o processo que toca. Lê a lista desejada pela entrada, uma por linha.
//!
//! Gastar pouco é a regra da casa: nada é desenhado sem quadro novo, um vídeo em dois monitores é
//! decodificado uma vez só, e o que ninguém vê fica parado.

use super::filme::{Filme, Gif};
use super::palco::{Placa, Tela, longe, recorte};
use super::teia::{Nivel, Recado, Teia};
use super::{Conta, Encaixe, Fonte, Pausa, Vivo, ler, link, retrato, x};
use crate::idioma::tr;
use crate::tf;
use crate::{gfx, wins};
use std::collections::HashSet;
use std::io::{BufRead, Read};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

type Tr = [i32; 4];

enum Toca {
    /// Ainda abrindo ou falhou: não há nada para mostrar.
    Nada,
    Filme(Filme),
    Gif(Box<Gif>),
    /// Descobrindo e baixando o vídeo de um link.
    Busca(Receiver<x::Aviso>),
    /// Uma página por monitor: uma mesma não aparece em dois lugares.
    Teia(Vec<Teia>),
}

/// Um papel animado, nos monitores dele.
struct Cena {
    cfg: Vivo,
    telas: Vec<Tela>,
    toca: Toca,
    nivel: Nivel,
    prox: Instant,
    nasceu: Instant,
    /// Desde quando toca sem parar.
    desde: Instant,
    /// Quando o primeiro quadro apareceu.
    visto: Option<Instant>,
    /// É desta cena o som? Só uma toca por vez, e só depois de aparecer.
    voz: bool,
    /// Quais das telas estão cobertas.
    tapadas: Vec<bool>,
    /// Já há algo para ver, nem que seja a capa.
    mostra: bool,
    /// Opacidade da imagem parada por cima, e se ela está de saída.
    capa: f32,
    abre: Option<Instant>,
    /// Esperando a foto do último quadro para a página dormir.
    congela: Option<Instant>,
    escuro: bool,
    foto: bool,
    luz: f32,
    saindo: bool,
    morta: bool,
    /// Por que não tocou.
    erro: Option<String>,
    /// Precisa virar uma cena por monitor.
    dividir: bool,
}

fn conta(c: &Conta) {
    if let Ok(l) = serde_json::to_string(c) {
        use std::io::Write;
        let mut o = std::io::stdout().lock();
        let _ = writeln!(o, "{l}");
        let _ = o.flush();
    }
}

const FADE: f32 = 0.45;

fn arquivo(p: &Placa, a: &std::path::Path) -> Result<Toca> {
    let s = a.to_string_lossy();
    if a.extension().is_some_and(|e| e == "gif") {
        return Ok(Toca::Gif(Box::new(Gif::new(&s)?)));
    }
    Ok(Toca::Filme(Filme::new(p, &s)?))
}

impl Cena {
    fn new(p: &Placa, cfg: Vivo, rcs: &[Tr]) -> Result<Cena> {
        let telas = rcs.iter().map(|r| Tela::new(p, *r)).collect::<Result<Vec<_>>>()?;
        let now = Instant::now();
        let mut c = Cena {
            telas,
            toca: Toca::Nada,
            nivel: Nivel::Toca,
            prox: now,
            nasceu: now,
            desde: now,
            visto: None,
            voz: false,
            tapadas: vec![],
            mostra: false,
            capa: 0.0,
            abre: None,
            congela: None,
            escuro: false,
            foto: false,
            luz: 0.0,
            saindo: false,
            morta: false,
            erro: None,
            dividir: false,
            cfg,
        };
        match c.abrir(p) {
            Ok(t) => {
                c.toca = t;
                // já tocou antes? a última foto dele entra na hora, e o vídeo assume quando chegar
                if matches!(c.toca, Toca::Teia(_) | Toca::Busca(_))
                    && let Ok(i) = gfx::decode(gfx::Src::Path(&retrato(&c.cfg.fonte).to_string_lossy()), 1920)
                {
                    c.cobrir(p, |_| Some(i.clone()));
                    c.mostra = true;
                }
            }
            Err(e) if e.code() == E_INVALIDARG && !e.message().is_empty() => c.falhou(e.message()),
            Err(e) => c.falhou(match ler(&c.cfg.fonte) {
                Ok(Fonte::Gif(_)) => tr("Esse GIF não abriu. Ele pode estar estragado ou ser grande demais").into(),
                _ => tf!("Não deu para tocar: {}", e.message()),
            }),
        }
        Ok(c)
    }

    fn abrir(&self, p: &Placa) -> Result<Toca> {
        let bad = |e: &str| Error::new(E_INVALIDARG, e);
        let f = ler(&self.cfg.fonte).map_err(bad).and_then(|f| super::abrir(f).map_err(|e| bad(&e)))?;
        Ok(match &f {
            Fonte::Filme(x) => Toca::Filme(Filme::new(p, &x.to_string_lossy())?),
            Fonte::Gif(x) => Toca::Gif(Box::new(Gif::new(&x.to_string_lossy())?)),
            f => match link::vale(f) {
                Some(u) => match link::guardado(u).and_then(|a| arquivo(p, &a).ok()) {
                    Some(t) => t,
                    None => Toca::Busca(link::buscar(u)),
                },
                None => self.teia(f)?,
            },
        })
    }

    fn teia(&self, f: &Fonte) -> Result<Toca> {
        // vídeo que não deu para baixar abre como numa aba: o servidor recusa pedido de outra página
        let aba = if let Fonte::FilmeWeb(u) = f { Some(Fonte::Post(u.clone())) } else { None };
        let f = aba.as_ref().filter(|_| self.cfg.fonte.starts_with("https://")).unwrap_or(f);
        // nascem mudas: cada monitor tem a sua, e o som de todas junto vira eco
        let mudo = Vivo { volume: 0, ..self.cfg.clone() };
        Ok(Toca::Teia(self.telas.iter().map(|t| Teia::new(t, f, &mudo)).collect::<Result<Vec<_>>>()?))
    }

    /// Imagem parada em cada tela. Falso se alguma ficou sem.
    fn cobrir(&mut self, p: &Placa, of: impl Fn(usize) -> Option<std::sync::Arc<gfx::Img>>) -> bool {
        let mut all = true;
        for (i, t) in self.telas.iter().enumerate() {
            all &= of(i).is_some_and(|i| t.cobrir(p, &i).is_ok());
        }
        self.capa = 1.0;
        self.abre = None;
        all
    }

    /// Em que segundo está a página desta cena.
    fn hora(&self) -> Option<f64> {
        if let Toca::Teia(v) = &self.toca { v.first()?.hora().filter(|_| !self.saindo) } else { None }
    }

    fn pagina_do_post(&self) -> Result<Toca> {
        self.teia(&ler(&self.cfg.fonte).map_err(|e| Error::new(E_INVALIDARG, e))?)
    }

    /// Põe a última foto dele por cima. É o que evita o papel parado aparecer no meio.
    fn segurar(&mut self, p: &Placa) -> bool {
        let pic = gfx::decode(gfx::Src::Path(&retrato(&self.cfg.fonte).to_string_lossy()), 1920);
        pic.is_ok_and(|i| self.cobrir(p, |_| Some(i.clone())))
    }

    fn falhou(&mut self, why: String) {
        if !self.morta {
            self.morta = true;
            self.saindo = true;
            self.erro = Some(why);
        }
    }

    /// A mesma cena com outros ajustes: aplica sem recomeçar.
    fn ajustar(&mut self, cfg: Vivo) {
        let redo = (cfg.encaixe, cfg.qualidade) != (self.cfg.encaixe, self.cfg.qualidade);
        self.cfg = cfg;
        self.passar();
        if redo {
            self.prox = Instant::now();
            if let Toca::Filme(f) = &self.toca
                && self.nivel != Nivel::Toca
            {
                f.tocar(true); // parado não manda quadro novo; anda um e a vigia para de novo
                self.nivel = Nivel::Toca;
            }
        }
    }

    fn passar(&mut self) {
        match &mut self.toca {
            Toca::Filme(f) => f.ajustar(if self.voz { self.cfg.volume } else { 0 }, self.cfg.velocidade),
            Toca::Teia(v) => {
                for (i, t) in v.iter().enumerate() {
                    // dois monitores não tocam o mesmo som fora de compasso
                    let volume = if i == 0 && self.voz { self.cfg.volume } else { 0 };
                    let n = match (self.congela, self.nivel) {
                        (Some(_), _) => Nivel::Toca, // ainda posando para a foto
                        // sem foto, sumir deixaria um buraco: fica parada, mas à vista
                        (None, Nivel::Dorme) if t.foto().is_none() && !self.escuro => Nivel::Quieto,
                        (None, n) => n,
                    };
                    t.ajustar(&Vivo { volume, ..self.cfg.clone() }, n);
                }
            }
            _ => {}
        }
    }

    fn mudar(&mut self, n: Nivel) {
        if self.nivel == n {
            return;
        }
        self.nivel = n;
        if let Toca::Filme(f) = &self.toca {
            f.tocar(n == Nivel::Toca);
        }
        let now = Instant::now();
        if n == Nivel::Toca {
            (self.prox, self.desde) = (now, now);
        }
        if let Toca::Teia(v) = &self.toca {
            if n == Nivel::Toca {
                self.congela = None;
                if self.capa > 0.0 {
                    // quem avisa que voltou a andar descobre antes; este é o teto
                    let wait = if v.iter().all(Teia::avisa) { 5000 } else { 700 };
                    self.abre = Some(now + Duration::from_millis(wait));
                }
            } else if self.capa < 1.0 || self.abre.is_some() {
                v.iter().for_each(Teia::congelar);
                self.congela = Some(now);
            }
        }
        self.passar();
    }

    fn tamanho(&self, t: &Tela) -> (u32, u32) {
        let (w, h) = t.tamanho();
        let q = |v: u32| (v * self.cfg.qualidade / 100).max(16);
        (q(w), q(h))
    }

    /// Desenha se houver quadro novo. Erro aqui é placa perdida.
    fn passo(&mut self, p: &Placa, now: Instant) -> Result<()> {
        if self.morta {
            return Ok(());
        }
        if let Toca::Busca(rx) = &self.toca {
            self.nasceu = now;
            let a = match (rx.try_iter().last(), rx.try_recv()) {
                (_, Ok(a)) | (Some(a), _) => a,
                (None, Err(TryRecvError::Empty)) => return Ok(()),
                (None, Err(TryRecvError::Disconnected)) => x::Aviso::Fim(None),
            };
            match a {
                x::Aviso::Vai(f) => conta(&Conta::Baixando(self.cfg.fonte.clone(), (f * 100.0) as u32)),
                x::Aviso::Fim(got) => {
                    let film = got.and_then(|f| arquivo(p, &f).ok());
                    self.toca = Toca::Nada;
                    if film.is_none() {
                        link::sem_nada(&self.cfg.fonte);
                        if self.telas.len() > 1 {
                            self.dividir = true; // página é uma por monitor: monta de novo assim
                            return Ok(());
                        }
                    }
                    match film.map_or_else(|| self.pagina_do_post(), Ok) {
                        Ok(t) => self.toca = t,
                        Err(e) => self.falhou(e.message()),
                    }
                }
            }
            return Ok(());
        }
        if self.visto.is_none() && now - self.nasceu > Duration::from_secs(40) {
            self.falhou(tr("Demorou demais para abrir. Confira o link e a internet").into());
            return Ok(());
        }
        if let Toca::Teia(v) = &self.toca {
            let said: Vec<Recado> = v.iter().flat_map(Teia::recados).collect();
            let yt = matches!(ler(&self.cfg.fonte), Ok(Fonte::YouTube { .. })) && v.iter().all(Teia::avisa);
            if let Some(t) = self.congela {
                let pics: Vec<_> = v.iter().map(Teia::foto).collect();
                if pics.iter().all(Option::is_some) || now - t > Duration::from_millis(1500) {
                    self.congela = None;
                    if pics.iter().any(Option::is_some) {
                        self.cobrir(p, |i| pics[i].clone());
                    }
                    self.passar();
                }
            }
            for mut r in said {
                if cfg!(debug_assertions) && yt && std::env::var_os("ROVY_PROIBE").is_some() {
                    r = Recado::Proibido; // só para testes: finge que o dono bloqueou
                }
                match r {
                    Recado::Cartaz => self.mostra = true,
                    Recado::Saiu => _ = self.segurar(p),
                    Recado::Pronto => {
                        self.estreia(p, now);
                        self.abre = Some(now + Duration::from_millis(300));
                    }
                    Recado::Andando if self.nivel == Nivel::Toca => self.abre = Some(now),
                    Recado::Andando => {}
                    // o dono só deixa tocar no site: abre a página do vídeo e mostra só ele
                    Recado::Proibido => match ler(&self.cfg.fonte) {
                        Ok(Fonte::YouTube { id, inicio, .. }) if !id.is_empty() => {
                            self.toca = Toca::Nada;
                            self.nasceu = now;
                            let u = format!("https://www.youtube.com/watch?v={id}&t={inicio}s");
                            match self.teia(&Fonte::Post(u)) {
                                Ok(t) => self.toca = t,
                                Err(e) => self.falhou(e.message()),
                            }
                            return Ok(());
                        }
                        _ => self.falhou(super::teia::motivo("150").into()),
                    },
                    Recado::Nome(n) if !n.is_empty() => conta(&Conta::Nome(self.cfg.fonte.clone(), n)),
                    Recado::Nome(_) => {}
                    Recado::Erro(e) => self.falhou(e),
                }
            }
            return Ok(());
        }
        if self.nivel != Nivel::Toca || now < self.prox {
            return Ok(());
        }
        let cap = |d: Duration| match self.cfg.quadros {
            0 => d,
            n => d.max(Duration::from_secs(1) / n),
        };
        let video = match &mut self.toca {
            Toca::Filme(f) => {
                if let Some(e) = f.erro() {
                    let f_cego = f.cego();
                    // o Windows não tem esse formato? o navegador traz os dele
                    if let (false, Ok(Fonte::Filme(x))) = (f_cego, ler(&self.cfg.fonte)) {
                        self.toca = Toca::Nada;
                        if let Ok(t) = self.teia(&Fonte::FilmeReserva(x)) {
                            self.toca = t;
                            return Ok(());
                        }
                    }
                    // o vídeo guardado de um post não serviu: fora com ele, e tenta pela página
                    let f = ler(&self.cfg.fonte);
                    if let Some(u) = f.as_ref().ok().and_then(link::vale) {
                        self.toca = Toca::Nada;
                        // formato que só o navegador toca: o arquivo serve, quem muda é o tocador
                        let file = link::guardado(u).filter(|_| !f_cego);
                        if let Some(t) = file.and_then(|a| self.teia(&Fonte::FilmeReserva(a)).ok()) {
                            self.nasceu = now;
                            self.toca = t;
                            return Ok(());
                        }
                        link::sem_nada(u);
                        link::esquecer(u);
                        self.nasceu = now;
                        if let Ok(t) = self.pagina_do_post() {
                            self.toca = t;
                            return Ok(());
                        }
                    }
                    self.falhou(e);
                    return Ok(());
                }
                f.ajustar(if self.voz { self.cfg.volume } else { 0 }, self.cfg.velocidade);
                let new = f.novo();
                let Some(size) = f.tamanho().filter(|_| new) else {
                    // o próximo chega a qualquer momento; perguntar custa quase nada
                    self.prox = now + Duration::from_millis(if self.visto.is_some() { 4 } else { 15 });
                    return Ok(());
                };
                // contado do quadro anterior, para o atraso de um não empurrar os outros
                let step = cap(Duration::from_millis(4));
                self.prox = (self.prox + step).max(now + Duration::from_millis(2));
                size
            }
            Toca::Gif(g) => {
                let d = match g.proximo() {
                    Ok(d) => d,
                    Err(_) => {
                        self.falhou(tr("Esse GIF está estragado no meio").into());
                        return Ok(());
                    }
                };
                let d = cap(d * 100 / self.cfg.velocidade.max(1));
                self.prox = (self.prox + d).max(now);
                (g.w as f32, g.h as f32)
            }
            _ => return Ok(()),
        };
        let area = self.area();
        let mut drawn = false;
        for i in 0..self.telas.len() {
            if self.foto && self.tapadas.get(i) == Some(&true) {
                continue;
            }
            let size = self.tamanho(&self.telas[i]);
            let t = &mut self.telas[i];
            let rc = t.rc.map(|v| v as f32);
            let (src, dst) = recorte(video, rc, area.unwrap_or(rc), self.cfg.encaixe);
            let toca = &mut self.toca;
            drawn |= t.quadro(p, size, |to| match toca {
                Toca::Filme(f) => f.pintar(p, to, size, src, dst),
                Toca::Gif(g) => g.pintar(p, to, size, src, dst).map(|_| true),
                _ => Ok(false),
            })?;
        }
        if !drawn {
            return Ok(());
        }
        self.estreia(p, now);
        Ok(())
    }

    /// A área que um só vídeo atravessa, quando estendido.
    fn area(&self) -> Option<[f32; 4]> {
        let e = |i: usize| self.telas.iter().map(move |t| t.rc[i]);
        self.cfg.estender.then(|| [e(0).min(), e(1).min(), e(2).max(), e(3).max()].map(|v| v.unwrap_or(0) as f32))
    }

    fn estreia(&mut self, p: &Placa, now: Instant) {
        if self.visto.is_none() {
            self.visto = Some(now);
            self.mostra = true;
            self.abre = Some(now);
            conta(&Conta::Pronto(self.cfg.fonte.clone()));
        }
        // um instante depois do começo: muito vídeo abre em preto
        if !self.foto && self.visto.is_some_and(|t| now - t > Duration::from_millis(1500)) {
            self.foto = true;
            self.fotografar(p);
        }
    }

    fn fotografar(&mut self, p: &Placa) {
        let fonte = self.cfg.fonte.clone();
        let to = retrato(&fonte);
        let _ = std::fs::create_dir_all(super::pasta());
        let size = (960u32, 540u32);
        let full = [0.0, 0.0, 1.0, 1.0];
        let save = |t: &windows::Win32::Graphics::Direct3D11::ID3D11Texture2D| -> Result<()> {
            let (w, h, px) = p.ler(t)?;
            guardar(&to, w, h, &px)
        };
        let tela = [0.0, 0.0, size.0 as f32, size.1 as f32];
        let done = match &mut self.toca {
            Toca::Filme(f) => f.tamanho().ok_or(Error::from(E_FAIL)).and_then(|v| {
                let t = p.tela_solta(size.0, size.1)?;
                if !f.pintar(p, &t, size, recorte(v, tela, tela, Encaixe::Encher).0, full)? {
                    self.foto = false; // tenta no próximo quadro
                    return Err(Error::from_hresult(E_FAIL));
                }
                save(&t)
            }),
            Toca::Gif(g) => p.tela_solta(size.0, size.1).and_then(|t| {
                let v = (g.w as f32, g.h as f32);
                g.pintar(p, &t, size, recorte(v, tela, tela, Encaixe::Encher).0, full)?;
                save(&t)
            }),
            Toca::Teia(v) => {
                if let Some(t) = v.first() {
                    let _ = t.retrato(move |png| {
                        let img = gfx::decode_cover(gfx::Src::Bytes(png), 960, 540);
                        if img.is_ok_and(|i| guardar(&to, i.w, i.h, &i.px).is_ok()) {
                            conta(&Conta::Retrato(fonte));
                        }
                    });
                }
                return;
            }
            Toca::Nada | Toca::Busca(_) => return,
        };
        if done.is_ok() {
            conta(&Conta::Retrato(fonte));
        }
    }
}

/// Grava ao lado e troca: quem lê nunca vê meio arquivo.
fn guardar(to: &std::path::Path, w: u32, h: u32, px: &[u8]) -> Result<()> {
    let tmp = to.with_extension("novo");
    gfx::save_png(&tmp.to_string_lossy(), w, h, px)?;
    Ok(std::fs::rename(&tmp, to)?)
}

// ---------------------------------------------------------------- o que dá para ver

/// Só para testes: finge que tudo está coberto (1) ou só o primeiro monitor (2).
static FINGE: AtomicU8 = AtomicU8::new(0);
static APAGADA: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn energia(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if m == WM_POWERBROADCAST && w.0 as u32 == PBT_POWERSETTINGCHANGE && l.0 != 0 {
            let s = &*(l.0 as *const POWERBROADCAST_SETTING);
            if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                APAGADA.store(s.Data[0] == 0, Relaxed);
            }
        }
        DefWindowProcW(h, m, w, l)
    }
}

/// Uma janela que ninguém vê, para o Windows avisar quando a tela apaga.
fn ouvir_energia() -> Result<HWND> {
    unsafe {
        let c = WNDCLASSW { lpfnWndProc: Some(energia), lpszClassName: w!("RovyVivoEnergia"), ..Default::default() };
        RegisterClassW(&c);
        let h =
            CreateWindowExW(Default::default(), c.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
        let _ = RegisterPowerSettingNotification(HANDLE(h.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        Ok(h)
    }
}

/// Tela bloqueada: a área de trabalho que recebe o teclado não é a nossa.
fn trancado() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(_) => true,
        }
    }
}

/// Os monitores: retângulo inteiro e a parte que sobra das barras.
fn monitores() -> Vec<(Tr, Tr)> {
    if longe() {
        return [0, 1].map(|i| [i * 960, 20_000, i * 960 + 960, 20_540]).map(|t| (t, t)).to_vec();
    }
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut i).as_bool() {
                let t = |r: RECT| [r.left, r.top, r.right, r.bottom];
                (*(l.0 as *mut Vec<(Tr, Tr)>)).push((t(i.rcMonitor), t(i.rcWork)));
            }
        }
        true.into()
    }
    let mut v: Vec<(Tr, Tr)> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&raw mut v as isize));
    }
    v
}

/// As janelas abertas que tapam o que há atrás.
fn janelas() -> Vec<Tr> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            let mut r = RECT::default();
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
            let solid = !ex.contains(WS_EX_TRANSPARENT);
            if solid && !IsIconic(h).as_bool() && wins::wanted(h) && GetWindowRect(h, &mut r).is_ok() {
                (*(l.0 as *mut Vec<Tr>)).push([r.left, r.top, r.right, r.bottom]);
            }
        }
        true.into()
    }
    let mut v: Vec<Tr> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut v as isize));
    }
    v
}

/// (tudo tapado, há alguma janela por cima). Olha uma grade de pontos: duas janelas lado a lado
/// também tapam a tela.
fn tapado(area: &Tr, wins: &[Tr]) -> (bool, bool) {
    let has = |w: &Tr, x: i32, y: i32| x >= w[0] && x < w[2] && y >= w[1] && y < w[3];
    let (w, h) = (area[2] - area[0], area[3] - area[1]);
    let (mut all, mut any) = (true, false);
    for j in 0..9 {
        for i in 0..16 {
            // meio ponto para dentro: bordas arredondadas e a sombra das janelas não contam
            let (x, y) = (area[0] + (w * (2 * i + 1)) / 32, area[1] + (h * (2 * j + 1)) / 18);
            let on = wins.iter().any(|r| has(r, x, y));
            (all, any) = (all && on, any || on);
        }
    }
    (all, any)
}

fn nivel(p: Pausa, telas: &[(bool, bool)], jogo: bool, escuro: bool) -> Nivel {
    let hid = telas.iter().all(|t| t.0);
    if escuro {
        return Nivel::Dorme;
    }
    match p {
        Pausa::Nunca => Nivel::Toca,
        _ if hid => Nivel::Dorme,
        _ if jogo => Nivel::Quieto,
        Pausa::Janela if telas.iter().all(|t| t.1) => Nivel::Quieto,
        _ => Nivel::Toca,
    }
}

// ---------------------------------------------------------------- o laço

/// O que cada entrada toca e em quais monitores. A de um monitor vale mais que a de todos.
fn partilha(want: &[Vivo], mons: &[Tr]) -> Vec<(Vivo, Vec<Tr>)> {
    want.iter()
        .map(|v| {
            let own = |m: &&Tr| {
                let named = want.iter().any(|o| o.monitor == m[..]);
                if v.monitor.is_empty() { !named } else { v.monitor == m[..] }
            };
            (v.clone(), mons.iter().filter(own).copied().collect::<Vec<_>>())
        })
        .flat_map(|(v, m)| {
            // páginas são uma por monitor de qualquer jeito: separadas, a de um monitor coberto para
            // enquanto a do outro toca. Vídeo e GIF são lidos uma vez só para todos
            let page = !matches!(ler(&v.fonte), Ok(Fonte::Filme(_) | Fonte::Gif(_)))
                && !ler(&v.fonte).is_ok_and(|f| link::vale(&f).is_some());
            let each = if page { 1 } else { m.len().max(1) };
            m.chunks(each).map(|m| (v.clone(), m.to_vec())).collect::<Vec<_>>()
        })
        .collect()
}

fn ouvir() -> Receiver<Vec<Vivo>> {
    let (tx, rx) = channel();
    let main = unsafe { GetCurrentThreadId() };
    std::thread::spawn(move || {
        let mut r = std::io::stdin().lock();
        let mut l = String::new();
        while (&mut r).take(1 << 20).read_line(&mut l).is_ok_and(|n| n > 0) {
            if cfg!(debug_assertions) && l.starts_with("\"finge") {
                FINGE.store(if l.contains("sim") { 1 } else { u8::from(l.contains("um")) * 2 }, Relaxed);
            }
            if let Ok(v) = serde_json::from_str::<Vec<Vivo>>(&l) {
                let _ = tx.send(v.into_iter().filter_map(Vivo::checked).collect());
            }
            l.clear();
            unsafe {
                let _ = PostThreadMessageW(main, WM_NULL, WPARAM(0), LPARAM(0));
            }
        }
        // o cano fechou: o canal fecha junto, e o laço termina
        drop(tx);
        unsafe {
            let _ = PostThreadMessageW(main, WM_NULL, WPARAM(0), LPARAM(0));
        }
    });
    rx
}

pub fn run() -> i32 {
    let Ok(p) = Placa::new() else { return 2 };
    let _energia = ouvir_energia();
    let clock = unsafe {
        CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)
            .or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0))
    };
    let Ok(clock) = clock else { return 2 };
    let rx = ouvir();
    let mut want: Vec<Vivo> = vec![];
    let mut cenas: Vec<Cena> = vec![];
    let mut mons = monitores();
    let (mut look, mut last) = (Instant::now(), Instant::now());
    let mut end = false;
    // página que não abriu (o PC ligou antes da internet) é tentada de novo, cada vez mais devagar
    let (mut again, mut pause) = (None::<Instant>, Duration::from_secs(15));
    loop {
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        let mut fresh = false;
        loop {
            match rx.try_recv() {
                Ok(v) => {
                    (want, fresh) = (v, true);
                    (again, pause) = (None, Duration::from_secs(15));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !end {
                        (want, fresh, end) = (vec![], true, true);
                    }
                    break;
                }
            }
        }
        let now = Instant::now();
        let watch = now >= look;
        if cenas.iter().any(|c| c.dividir) {
            fresh = true;
        }
        if again.is_some_and(|t| now >= t) {
            (again, fresh) = (None, true);
        }
        if watch {
            look = now + Duration::from_millis(500);
            let new = monitores();
            if new.iter().map(|m| m.0).ne(mons.iter().map(|m| m.0)) {
                fresh = true;
            }
            mons = new;
            if cenas.iter().any(|c| c.telas.iter().any(|t| !t.viva())) {
                // o Explorer reiniciou: monta tudo de novo na área de trabalho nova
                cenas.clear();
                fresh = true;
            }
        }
        if fresh {
            let rcs: Vec<Tr> = mons.iter().map(|m| m.0).collect();
            let plan = partilha(&want, &rcs);
            let mut kept = HashSet::new();
            for (v, at) in plan {
                let same = cenas.iter().position(|c| {
                    !c.saindo
                        && !c.morta
                        && !c.dividir
                        && c.cfg.fonte == v.fonte
                        && c.cfg.estender == v.estender
                        && c.telas.iter().map(|t| t.rc).eq(at.iter().copied())
                });
                match same {
                    Some(i) => {
                        cenas[i].ajustar(v);
                        kept.insert(i);
                    }
                    None => match Cena::new(&p, v.clone(), &at) {
                        Ok(c) => {
                            kept.insert(cenas.len());
                            cenas.push(c);
                        }
                        // sem área de trabalho ainda (Windows ligando): tenta de novo
                        Err(_) => return if end { 0 } else { 3 },
                    },
                }
            }
            for (i, c) in cenas.iter_mut().enumerate() {
                c.saindo |= !kept.contains(&i);
                c.dividir = false;
            }
            look = now;
        }
        if watch {
            let wins = janelas();
            let seen: Vec<(Tr, (bool, bool))> = mons.iter().map(|m| (m.0, tapado(&m.1, &wins))).collect();
            let rect = |t: &Tr| RECT { left: t[0], top: t[1], right: t[2], bottom: t[3] };
            let jogo = mons.iter().any(|m| wins::fullscreen(rect(&m.0)));
            let escuro = APAGADA.load(Relaxed) || trancado();
            // dois monitores com a mesma página: a que toca há mais tempo dá a hora, e a que volta a alcança
            let horas: Vec<_> = cenas.iter().map(|c| (c.cfg.fonte.clone(), c.hora(), c.desde)).collect();
            for (at, c) in cenas.iter_mut().enumerate().filter(|c| !c.1.saindo) {
                let same = horas.iter().enumerate().filter(|(_, h)| h.0 == c.cfg.fonte && h.1.is_some());
                let lead = same.min_by_key(|(_, h)| h.2).map(|(i, _)| i).filter(|i| *i != at);
                let hora = lead.and_then(|i| horas[i].1);
                let mine: Vec<(bool, bool)> = seen
                    .iter()
                    .filter(|s| c.telas.iter().any(|t| t.rc == s.0))
                    .map(|s| match FINGE.load(Relaxed) {
                        1 => (true, true),
                        2 if s.0 == mons[0].0 => (true, true),
                        _ => s.1,
                    })
                    .collect();
                c.escuro = escuro;
                // o monitor que ninguém vê não precisa de quadro novo
                c.tapadas = mine.iter().map(|m| m.0 && c.cfg.pausa != Pausa::Nunca).collect();
                // antes de aparecer ele precisa andar, senão nunca aparece
                if c.visto.is_some() && c.foto || escuro {
                    c.mudar(nivel(c.cfg.pausa, &mine, jogo, escuro));
                }
                c.telas.iter().for_each(Tela::na_frente);
                if let Toca::Teia(v) = &c.toca {
                    let first = v.first().and_then(Teia::hora);
                    v.iter().enumerate().for_each(|(i, t)| t.vigiar(if i > 0 { first } else { hora }));
                    // só para testes: quem está soltando som agora, e em que ponto
                    for (i, t) in v.iter().enumerate().map(|(i, t)| (i.max(at), t)).filter(|_| longe()) {
                        eprintln!(
                            "som {} {i} {}/{:?} luz {:.2} capa {:.2} hora {:.2}",
                            c.cfg.fonte,
                            t.soa(),
                            c.nivel,
                            c.luz,
                            c.capa,
                            t.hora().unwrap_or(-1.0)
                        );
                    }
                }
                if c.visto.is_some() && !c.foto && matches!(c.toca, Toca::Teia(_)) {
                    c.estreia(&p, now);
                }
            }
        }
        for c in cenas.iter_mut() {
            if c.passo(&p, now).is_err() {
                return 3; // placa perdida: quem nos abriu abre outro
            }
            if let Some(e) = c.erro.take() {
                if pause == Duration::from_secs(15) || !matches!(c.toca, Toca::Teia(_)) {
                    conta(&Conta::Erro(c.cfg.fonte.clone(), e));
                }
                if matches!(c.toca, Toca::Teia(_)) {
                    // já tocava: fica no último quadro até a próxima tentativa
                    c.saindo = !(c.visto.is_some() && c.segurar(&p));
                    again = Some(now + pause);
                    link::de_novo(&c.cfg.fonte);
                    pause = (pause * 2).min(Duration::from_secs(600));
                }
            }
        }
        // entrada e saída esmaecidas; o Windows mistura, aqui só se muda um número
        let dt = (now - std::mem::replace(&mut last, now)).as_secs_f32().min(0.05);
        let mut moving = false;
        // o novo só começa a cobrir quando existe; o velho espera por ele
        let ready = cenas.iter().filter(|c| !c.saindo).all(|c| c.luz >= 1.0 || c.morta);
        // na troca, o som passa de uma vez do velho para o novo; o mesmo vídeo não toca em dobro
        for i in 0..cenas.len() {
            let c = &cenas[i];
            let same = |o: &&Cena| !o.saindo && o.cfg.fonte == c.cfg.fonte;
            let twin = cenas.iter().enumerate().any(|(j, o)| j != i && same(&o) && o.voz && o.nivel == Nivel::Toca);
            let on = !c.morta && c.visto.is_some() && if c.saindo { !ready } else { c.luz >= 1.0 && !twin };
            if c.voz != on {
                cenas[i].voz = on;
                cenas[i].passar();
            }
        }
        for c in cenas.iter_mut() {
            let to = if c.saindo { if ready { 0.0 } else { c.luz } } else { f32::from(u8::from(c.mostra)) };
            if c.luz != to {
                moving = true;
                let k = dt / FADE;
                c.luz = if to > c.luz { (c.luz + k).min(to) } else { (c.luz - k).max(to) };
                let smooth = c.luz * c.luz * (3.0 - 2.0 * c.luz);
                c.telas.iter().for_each(|t| t.brilho(&p, smooth));
            }
        }
        for c in cenas.iter_mut().filter(|c| c.capa > 0.0 && c.abre.is_some_and(|t| now >= t)) {
            moving = true;
            c.capa = (c.capa - dt / 0.35).max(0.0);
            c.telas.iter().for_each(|t| t.luz_da_capa(&p, c.capa));
            if c.capa <= 0.0 {
                c.abre = None;
            }
        }
        cenas.retain(|c| !(c.saindo && c.luz <= 0.0));
        if end && cenas.is_empty() {
            return 0;
        }
        // dorme até o próximo quadro, a próxima vigia ou uma mensagem
        let busy = |c: &&Cena| c.nivel == Nivel::Toca && !c.morta && matches!(c.toca, Toca::Filme(_) | Toca::Gif(_));
        let next = cenas.iter().filter(busy).map(|c| c.prox).fold(look, Instant::min);
        // a hora de descobrir e a espera pela foto também acordam o laço
        let next = cenas.iter().filter_map(|c| c.abre.filter(|_| c.capa > 0.0)).fold(next, Instant::min);
        let next = if cenas.iter().any(|c| c.congela.is_some() || matches!(c.toca, Toca::Busca(_))) {
            next.min(now + Duration::from_millis(50))
        } else {
            next
        };
        let next = if moving { next.min(now + Duration::from_millis(8)) } else { next };
        let nap = next.saturating_duration_since(Instant::now()).max(Duration::from_millis(1));
        let due = -(nap.as_nanos() as i64 / 100);
        unsafe {
            let _ = SetWaitableTimer(clock, &due, 0, None, None, false);
            MsgWaitForMultipleObjectsEx(Some(&[clock]), 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duas_janelas_lado_a_lado_tapam() {
        let area = [0, 40, 1920, 1080];
        assert_eq!(tapado(&area, &[]), (false, false));
        assert_eq!(tapado(&area, &[[100, 100, 900, 800]]), (false, true));
        assert_eq!(tapado(&area, &[[-8, 32, 960, 1088], [960, 40, 1928, 1088]]), (true, true));
        assert_eq!(tapado(&area, &[[-1920, 0, 0, 1080]]), (false, false), "a do outro monitor não conta");
    }

    #[test]
    fn para_so_quando_deve() {
        let (livre, meia, cheia) = ((false, false), (false, true), (true, true));
        use Pausa::*;
        for (p, telas, jogo, escuro, to) in [
            (Coberto, vec![livre], false, false, Nivel::Toca),
            (Coberto, vec![meia], false, false, Nivel::Toca),
            (Coberto, vec![cheia], false, false, Nivel::Dorme),
            (Coberto, vec![cheia, livre], false, false, Nivel::Toca),
            (Coberto, vec![livre], true, false, Nivel::Quieto),
            (Janela, vec![meia], false, false, Nivel::Quieto),
            (Janela, vec![meia, livre], false, false, Nivel::Toca),
            (Nunca, vec![cheia], true, false, Nivel::Toca),
            (Nunca, vec![livre], false, true, Nivel::Dorme),
        ] {
            assert_eq!(nivel(p, &telas, jogo, escuro), to, "{p:?} {telas:?} {jogo} {escuro}");
        }
    }

    #[test]
    fn cada_monitor_toca_um_so() {
        let (a, b) = ([0, 0, 10, 10], [10, 0, 20, 10]);
        let v = |f: &str, m: &[i32]| Vivo { fonte: f.into(), monitor: m.to_vec(), ..Default::default() };
        let got = partilha(&[v("todos", &[]), v("b", &b)], &[a, b]);
        let got: Vec<_> = got.iter().map(|(v, m)| (v.fonte.as_str(), m.clone())).collect();
        assert_eq!(got, [("todos", vec![a]), ("b", vec![b])]);
        // página: cada monitor pausa por conta própria. Vídeo do PC: um só para os dois
        assert_eq!(partilha(&[v("https://youtu.be/aqz-KE-bpKQ", &[])], &[a, b]).len(), 2);
        assert_eq!(partilha(&[v("C:/a.mp4", &[])], &[a, b]).len(), 1);
        assert!(partilha(&[v("longe", &[9, 9, 99, 99])], &[a, b]).is_empty());
    }
}
