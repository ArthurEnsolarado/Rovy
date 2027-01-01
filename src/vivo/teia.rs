//! O que toca numa página: YouTube, vídeo por link, sites, HTML e WebP.
//!
//! Usa o WebView2, que já vem no Windows 11 e se atualiza com ele. A página é estranha: não baixa
//! nada, não abre janela, não pede permissão e não conversa com o programa. Só a nossa
//! (`tocar.html`) manda recados, e mesmo eles são só texto para mostrar.

use super::palco::Tela;
use super::{Encaixe, Fonte, Vivo, pasta};
use crate::gfx;
use crate::idioma::tr;
use crate::model::home;
use crate::parse::clean;
use serde_json::json;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Result;
use windows::core::*;

const PALCO: &str = "https://palco.rovy.example/tocar.html";
const ARQUIVO: &str = "https://arquivo.rovy.example/";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Nivel {
    Toca,
    /// Parado, mas ainda à vista.
    Quieto,
    /// Parado e coberto: a página dorme.
    Dorme,
}

pub enum Recado {
    /// Já há o que mostrar: a capa do vídeo.
    Cartaz,
    Pronto,
    /// A página do post recarregou: por um instante não há nada para ver.
    Saiu,
    /// Voltou a andar depois de parado.
    Andando,
    /// O vídeo não toca fora do site dele.
    Proibido,
    Erro(String),
    Nome(String),
}

struct Dentro {
    ctl: ICoreWebView2Controller,
    comp: ICoreWebView2CompositionController,
    web: ICoreWebView2,
    /// A página abriu e já ouve ajustes.
    abriu: bool,
}

struct Estado {
    dentro: RefCell<Option<Dentro>>,
    recados: RefCell<Vec<Recado>>,
    cfg: RefCell<(Vivo, Nivel)>,
    fonte: Fonte,
    tam: (u32, u32),
    /// Num post: quantas vezes procuramos o vídeo; depois de achar, nada.
    busca: std::cell::Cell<Option<u32>>,
    /// O site tem um vídeo que manda na página: mostra só ele, como num post.
    isolado: std::cell::Cell<bool>,
    /// Quantas vezes o endereço já falhou.
    falhas: std::cell::Cell<u32>,
    foto: RefCell<Option<Arc<gfx::Img>>>,
    /// Em que segundo o vídeo estava, e quando ele disse isso.
    hora: std::cell::Cell<Option<(f64, std::time::Instant)>>,
}

pub struct Teia(Rc<Estado>);

pub fn text(p: PWSTR) -> String {
    let s = unsafe { p.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(p.0.cast())) };
    s
}

/// O que cada número de erro do YouTube quer dizer para quem colou o link.
pub fn motivo(code: &str) -> &'static str {
    match code {
        "2" => tr("Esse link do YouTube não parece certo"),
        "100" => tr("Esse vídeo foi apagado ou é particular"),
        "101" | "150" => tr("O dono desse vídeo não deixa tocar fora do YouTube"),
        "rede" => tr("Sem conexão com o YouTube"),
        "video" => tr("Não deu para tocar esse vídeo. O arquivo pode estar estragado"),
        "imagem" => tr("Não deu para abrir essa imagem"),
        _ => tr("O YouTube não quis tocar esse vídeo"),
    }
}

/// Nome de arquivo dentro de um endereço.
fn escape(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

impl Estado {
    fn diz(&self, r: Recado) {
        self.recados.borrow_mut().push(r);
    }

    /// O arquivo do PC que a página pode ler, se há um.
    fn arquivo(&self) -> Option<&Path> {
        if let Fonte::Pagina(p) | Fonte::FilmeReserva(p) = &self.fonte { Some(p) } else { None }
    }

    /// É a nossa página que toca?
    fn nossa(&self) -> bool {
        let html = |p: &Path| p.extension().is_some_and(|e| e.to_string_lossy().to_lowercase().starts_with("htm"));
        !matches!(self.fonte, Fonte::Site(_) | Fonte::Post(_)) && !self.arquivo().is_some_and(html)
    }

    /// Um site em que ainda não se sabe se há um vídeo principal.
    fn procura(&self) -> bool {
        matches!(&self.fonte, Fonte::Site(u) if super::link::fundo(u))
            && self.busca.get().is_some()
            && !self.isolado.get()
    }

    fn tocar(&self) -> serde_json::Value {
        let e = self.cfg.borrow().0.encaixe;
        match &self.fonte {
            Fonte::YouTube { id, lista, inicio } => {
                json!({"tipo": "youtube", "id": id, "lista": lista, "inicio": inicio, "encaixe": e})
            }
            Fonte::FilmeWeb(u) => json!({"tipo": "video", "url": u, "encaixe": e}),
            Fonte::FilmeReserva(_) => json!({"tipo": "video", "url": self.inicio(), "encaixe": e}),
            _ => json!({"tipo": "imagem", "url": self.inicio(), "encaixe": e}),
        }
    }

    /// O endereço do que vai ser mostrado.
    fn inicio(&self) -> String {
        match (&self.fonte, self.arquivo().and_then(Path::file_name)) {
            (Fonte::Site(u) | Fonte::Post(u), _) => u.clone(),
            (_, Some(n)) => format!("{ARQUIVO}{}", escape(&n.to_string_lossy())),
            _ => PALCO.into(),
        }
    }

    fn ajustar(&self) {
        let d = self.dentro.borrow();
        let Some(d) = d.as_ref() else { return };
        let (c, n) = &*self.cfg.borrow();
        let (vol, vel) = (f64::from(c.volume) / 100.0, f64::from(c.velocidade) / 100.0);
        let q = f64::from(c.qualidade) / 100.0;
        let px = |v: u32| ((f64::from(v) * q).round() as i32).max(64);
        unsafe {
            if let Ok(w3) = d.web.cast::<ICoreWebView2_3>() {
                if *n != Nivel::Dorme {
                    let _ = w3.Resume();
                    if let Ok(w) = d.web.cast::<ICoreWebView2_19>() {
                        let _ = w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                    }
                    let _ = d.ctl.SetIsVisible(true);
                }
            }
            if let Ok(c3) = d.ctl.cast::<ICoreWebView2Controller3>() {
                // menos pontos, mas a página continua achando que a tela tem o tamanho dela
                let _ = c3.SetShouldDetectMonitorScaleChanges(false);
                let _ = c3.SetRasterizationScale(q);
            }
            let _ = d.ctl.SetBounds(RECT { left: 0, top: 0, right: px(self.tam.0), bottom: px(self.tam.1) });
            if let Ok(w8) = d.web.cast::<ICoreWebView2_8>() {
                let _ = w8.SetIsMuted(c.volume == 0 || *n != Nivel::Toca);
            }
            if d.abriu && self.nossa() {
                let j = json!({"acao": "ajusta", "volume": vol, "velocidade": vel, "parado": *n != Nivel::Toca,
                    "encaixe": c.encaixe});
                let _ = d.web.PostWebMessageAsJson(&HSTRING::from(j.to_string()));
            } else if d.abriu {
                let stop = *n != Nivel::Toca;
                let js = format!(
                    "(()=>{{window.__rovyParado={stop};const f=()=>document.querySelectorAll('video,audio').forEach(e=>{{e.volume={vol};\
                     e.playbackRate={vel};{}}});clearInterval(window.__rovy);f();\
                     {}}})()",
                    if stop { "if(!e.paused){e.pause();e.__rovy=1}" } else { "if(e.__rovy){e.__rovy=0;e.play()}" },
                    if stop { "" } else { "window.__rovy=setInterval(f,1500)" },
                );
                let _ = d.web.ExecuteScript(&HSTRING::from(js), None);
            }
            if *n == Nivel::Dorme {
                let _ = d.ctl.SetIsVisible(false);
                if let Ok(w3) = d.web.cast::<ICoreWebView2_3>() {
                    let done = TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                    let _ = w3.TrySuspend(&done);
                }
                if let Ok(w) = d.web.cast::<ICoreWebView2_19>() {
                    let _ = w.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                }
            }
        }
    }

    fn montar(self: &Rc<Self>, comp: ICoreWebView2CompositionController, visual: &IUnknown) -> Result<()> {
        unsafe {
            comp.SetRootVisualTarget(visual)?;
            let ctl: ICoreWebView2Controller = comp.cast()?;
            let web = ctl.CoreWebView2()?;
            // até a página pintar, o que aparece é o papel parado
            let _ =
                ctl.cast::<ICoreWebView2Controller2>().and_then(|c| c.SetDefaultBackgroundColor(Default::default()));
            let s = web.Settings()?;
            s.SetAreDevToolsEnabled(false)?;
            s.SetAreDefaultContextMenusEnabled(false)?;
            s.SetAreDefaultScriptDialogsEnabled(false)?;
            s.SetAreHostObjectsAllowed(false)?;
            s.SetIsStatusBarEnabled(false)?;
            s.SetIsZoomControlEnabled(false)?;
            s.SetIsBuiltInErrorPageEnabled(false)?;
            s.SetIsWebMessageEnabled(self.nossa())?;
            if let Ok(s4) = s.cast::<ICoreWebView2Settings4>() {
                s4.SetIsPasswordAutosaveEnabled(false)?;
                s4.SetIsGeneralAutofillEnabled(false)?;
            }
            let mut tok = 0;
            web.add_PermissionRequested(
                &PermissionRequestedEventHandler::create(Box::new(|_, a| {
                    a.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
                })),
                &mut tok,
            )?;
            web.add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetHandled(true)))),
                &mut tok,
            )?;
            web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
                &DownloadStartingEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetCancel(true)))),
                &mut tok,
            )?;
            let me = Rc::downgrade(self);
            web.add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_, a| {
                    let Some(a) = a else { return Ok(()) };
                    let mut u = PWSTR::null();
                    a.Uri(&mut u)?;
                    let u = text(u);
                    if let Some(me) = me.upgrade()
                        && matches!(me.fonte, Fonte::Post(_) | Fonte::Site(_))
                        && me.dentro.borrow().as_ref().is_some_and(|d| d.abriu)
                    {
                        // aberta a página, só anúncio levaria o papel para outro site
                        let mut now = PWSTR::null();
                        let here =
                            me.dentro.borrow().as_ref().and_then(|d| d.web.Source(&mut now).ok()).map(|_| text(now));
                        if here.is_some_and(|h| h.starts_with("http") && super::link::casa(&h) != super::link::casa(&u))
                        {
                            return a.SetCancel(true);
                        }
                    }
                    if let Some(me) = me.upgrade()
                        && (matches!(me.fonte, Fonte::Post(_)) || me.isolado.get())
                        && me.busca.get().is_none()
                    {
                        me.busca.set(Some(0)); // o vídeo achado foi embora com a página
                        me.diz(Recado::Saiu);
                    }
                    a.SetCancel(!(u.starts_with("https://") || u.starts_with("http://")))
                })),
                &mut tok,
            )?;
            let me = Rc::downgrade(self);
            web.add_ProcessFailed(
                &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                    if let Some(me) = me.upgrade() {
                        me.diz(Recado::Erro(tr("A página do papel animado travou").into()));
                    }
                    Ok(())
                })),
                &mut tok,
            )?;
            let me = Rc::downgrade(self);
            web.add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |web, a| {
                    let (Some(me), Some(a)) = (me.upgrade(), a) else { return Ok(()) };
                    let mut ok = BOOL(0);
                    a.IsSuccess(&mut ok)?;
                    let mut st = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                    a.WebErrorStatus(&mut st)?;
                    if me.nossa() {
                        return Ok(()); // a nossa avisa por conta própria
                    }
                    if st == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
                        return Ok(()); // a própria página mudou de endereço no meio; a próxima avisa
                    }
                    if !ok.as_bool() {
                        if super::palco::longe() {
                            eprintln!("pagina falhou: {}", st.0);
                        }
                        // conexão que caiu no meio costuma abrir na segunda
                        me.falhas.set(me.falhas.get() + 1);
                        if let Some(w) = web.filter(|_| me.falhas.get() < 3) {
                            return w.Navigate(&HSTRING::from(me.inicio()));
                        }
                        me.diz(Recado::Erro(tr("Não deu para abrir esse endereço").into()));
                        return Ok(());
                    }
                    if let Some(d) = me.dentro.borrow_mut().as_mut() {
                        d.abriu = true;
                    }
                    me.ajustar();
                    if !matches!(me.fonte, Fonte::Post(_)) && !me.procura() {
                        me.diz(Recado::Pronto); // num post, só quando o vídeo aparecer
                    }
                    Ok(())
                })),
                &mut tok,
            )?;
            let me = Rc::downgrade(self);
            web.add_WebMessageReceived(
                &WebMessageReceivedEventHandler::create(Box::new(move |_, a| {
                    let (Some(me), Some(a)) = (me.upgrade(), a) else { return Ok(()) };
                    let mut j = PWSTR::null();
                    a.WebMessageAsJson(&mut j)?;
                    let Ok((k, v)) = serde_json::from_str::<(String, String)>(&text(j)) else { return Ok(()) };
                    match k.as_str() {
                        "hora" => me.hora.set(v.parse().ok().map(|t| (t, std::time::Instant::now()))),
                        "abriu" => {
                            if let Some(d) = me.dentro.borrow_mut().as_mut() {
                                d.abriu = true;
                                let _ = d.web.PostWebMessageAsJson(&HSTRING::from(me.tocar().to_string()));
                            }
                            me.ajustar();
                        }
                        "cartaz" => me.diz(Recado::Cartaz),
                        "pronto" => me.diz(Recado::Pronto),
                        "andando" => me.diz(Recado::Andando),
                        "erro" if matches!(&*v, "101" | "150" | "152" | "153" | "5") => me.diz(Recado::Proibido),
                        "nome" => me.diz(Recado::Nome(clean(&v, 120))),
                        "erro" => me.diz(Recado::Erro(motivo(&v).into())),
                        _ => {}
                    }
                    Ok(())
                })),
                &mut tok,
            )?;
            let w3 = web.cast::<ICoreWebView2_3>()?;
            let deny = COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS;
            let mut go = self.inicio();
            if self.nossa() {
                go = PALCO.into();
                let dir = pasta().join("palco");
                std::fs::create_dir_all(&dir)
                    .and_then(|_| std::fs::write(dir.join("tocar.html"), include_str!("tocar.html")))?;
                w3.SetVirtualHostNameToFolderMapping(w!("palco.rovy.example"), &HSTRING::from(&*dir), deny)?;
            }
            if let Some(dir) = self.arquivo().and_then(Path::parent) {
                w3.SetVirtualHostNameToFolderMapping(w!("arquivo.rovy.example"), &HSTRING::from(dir), deny)?;
            }
            if matches!(self.fonte, Fonte::Post(_) | Fonte::Site(_)) {
                web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(include_str!("desde_ja.js")), None)?;
            }
            if matches!(self.fonte, Fonte::YouTube { .. }) {
                web.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(include_str!("so_player.js")), None)?;
            }
            *self.dentro.borrow_mut() = Some(Dentro { ctl, comp, web: web.clone(), abriu: false });
            self.ajustar();
            web.Navigate(&HSTRING::from(go))
        }
    }
}

impl Teia {
    pub fn new(tela: &Tela, fonte: &Fonte, cfg: &Vivo) -> Result<Teia> {
        let s = Rc::new(Estado {
            dentro: RefCell::new(None),
            recados: RefCell::default(),
            cfg: RefCell::new((cfg.clone(), Nivel::Toca)),
            fonte: fonte.clone(),
            tam: tela.tamanho(),
            busca: std::cell::Cell::new(Some(0)),
            isolado: Default::default(),
            foto: RefCell::default(),
            hora: Default::default(),
            falhas: Default::default(),
        });
        let opt = CoreWebView2EnvironmentOptions::default();
        // vídeo de fundo não é "o que está tocando": não aparece no player nem atende às teclas de
        // mídia. E começa sem um clique, porque ninguém clica num papel de parede.
        let args = "--autoplay-policy=no-user-gesture-required \
                    --disable-features=HardwareMediaKeyHandling,MediaSessionService,GlobalMediaControls";
        unsafe { opt.set_additional_browser_arguments(args.into()) };
        let opt: ICoreWebView2EnvironmentOptions = opt.into();
        let (me, hwnd) = (s.clone(), tela.hwnd);
        let visual: IUnknown = tela.dentro.cast()?;
        let fail = |me: &Estado| me.diz(Recado::Erro(tr("O navegador embutido do Windows não abriu").into()));
        let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, env| {
            let next = me.clone();
            let ready = CreateCoreWebView2CompositionControllerCompletedHandler::create(Box::new(move |r, c| {
                if Rc::strong_count(&next) < 2 {
                    // trocaram de papel antes de ele nascer
                    return c
                        .and_then(|c| c.cast::<ICoreWebView2Controller>().ok())
                        .map_or(Ok(()), |c| unsafe { c.Close() });
                }
                if r.and_then(|_| next.montar(c.ok_or(E_FAIL)?, &visual)).is_err() {
                    fail(&next);
                }
                Ok(())
            }));
            let go = r.and_then(|_| unsafe {
                let env: ICoreWebView2Environment3 = env.ok_or(E_FAIL)?.cast()?;
                env.CreateCoreWebView2CompositionController(hwnd, &ready)
            });
            if go.is_err() {
                fail(&me);
            }
            Ok(())
        }));
        let data = HSTRING::from(home().join("navegador").as_os_str());
        unsafe { CreateCoreWebView2EnvironmentWithOptions(None, &data, &opt, &made)? };
        Ok(Teia(s))
    }

    pub fn ajustar(&self, cfg: &Vivo, n: Nivel) {
        let new = (cfg.clone(), n);
        if *self.0.cfg.borrow() != new {
            *self.0.cfg.borrow_mut() = new;
            self.0.ajustar();
        }
    }

    /// Uma vez por meio segundo. Num post, isola o vídeo e o mantém isolado: essas páginas se
    /// redesenham sozinhas.
    ///
    /// `alvo` é o segundo em que está o player que manda; quem o recebe vai atrás.
    pub fn vigiar(&self, alvo: Option<f64>) {
        let s = &self.0;
        if s.cfg.borrow().1 == Nivel::Dorme {
            return;
        }
        let d = s.dentro.borrow();
        let Some(d) = d.as_ref().filter(|d| d.abriu) else { return };
        if !matches!(s.fonte, Fonte::Post(_)) && !s.isolado.get() && !s.procura() {
            if let Some(t) = alvo.filter(|_| s.nossa()) {
                let j = json!({"acao": "segue", "t": t}).to_string();
                let _ = unsafe { d.web.PostWebMessageAsJson(&HSTRING::from(j)) };
            }
            return;
        }
        let fit = match s.cfg.borrow().0.encaixe {
            Encaixe::Encher => "cover",
            Encaixe::Inteiro => "contain",
            Encaixe::Esticar => "fill",
        };
        let js = include_str!("so_video.js").replace("@ENCAIXE@", fit);
        let js = js.replace("@ALVO@", &alvo.map_or("null".into(), |t| format!("{t:.3}")));
        let js = js.replace("@SITE@", if s.procura() { "true" } else { "false" });
        let js = js.replace("@VEL@", &format!("{}", f64::from(s.cfg.borrow().0.velocidade) / 100.0));
        let me = Rc::downgrade(s);
        let h = ExecuteScriptCompletedHandler::create(Box::new(move |_, say| {
            let Some(me) = me.upgrade() else { return Ok(()) };
            let say = say.trim_matches('"');
            let (say, t) = say.split_once('|').unwrap_or((say, ""));
            me.hora.set(t.parse().ok().map(|t| (t, std::time::Instant::now())));
            if say != "procurando" && me.procura() {
                me.isolado.set(true);
            }
            match me.busca.get() {
                Some(_) if say == "tocando" => {
                    me.busca.set(None);
                    me.ajustar();
                    me.diz(Recado::Pronto);
                }
                Some(_) if say == "negado" => {
                    me.busca.set(None);
                    me.diz(Recado::Erro(tr("O YouTube só mostra esse vídeo com login ou idade confirmada").into()));
                }
                // nenhum vídeo grande: o papel é a página mesmo
                Some(8) if say == "procurando" && me.procura() => {
                    me.busca.set(None);
                    me.diz(Recado::Pronto);
                }
                Some(_) if say == "anuncio" => {}
                Some(50) => {
                    me.busca.set(None);
                    me.diz(Recado::Erro(
                        tr("Não achei vídeo nesse post. Ele pode ser só imagem ou pedir login").into(),
                    ));
                }
                Some(n) => me.busca.set(Some(n + 1)),
                None => {}
            }
            Ok(())
        }));
        let _ = unsafe { d.web.ExecuteScript(&HSTRING::from(js), &h) };
    }

    /// Guarda o que está na tela agora, para ficar no lugar da página enquanto ela dorme.
    pub fn congelar(&self) {
        self.0.foto.borrow_mut().take();
        let me = Rc::downgrade(&self.0);
        let _ = self.retrato(move |png| {
            if let (Some(me), Ok(i)) = (me.upgrade(), gfx::decode(gfx::Src::Bytes(png), 4096)) {
                *me.foto.borrow_mut() = Some(i);
            }
        });
    }

    pub fn foto(&self) -> Option<Arc<gfx::Img>> {
        self.0.foto.borrow().clone()
    }

    /// Em que segundo o vídeo está agora.
    pub fn hora(&self) -> Option<f64> {
        let (t, at) = self.0.hora.get()?;
        let gone = at.elapsed().as_secs_f64();
        let c = self.0.cfg.borrow();
        (gone < 2.0 && c.1 == Nivel::Toca).then(|| t + gone * f64::from(c.0.velocidade) / 100.0)
    }

    /// Dá para ouvir esta página agora?
    pub fn soa(&self) -> bool {
        let d = self.0.dentro.borrow();
        let w = d.as_ref().and_then(|d| d.web.cast::<ICoreWebView2_8>().ok());
        let (mut plays, mut mute) = (BOOL(0), BOOL(0));
        w.is_some_and(|w| unsafe { w.IsDocumentPlayingAudio(&mut plays).is_ok() && w.IsMuted(&mut mute).is_ok() })
            && plays.as_bool()
            && !mute.as_bool()
    }

    /// Há como saber quando ela volta a andar?
    pub fn avisa(&self) -> bool {
        matches!(self.0.fonte, Fonte::YouTube { .. } | Fonte::FilmeWeb(_) | Fonte::FilmeReserva(_))
    }

    pub fn recados(&self) -> Vec<Recado> {
        std::mem::take(&mut self.0.recados.borrow_mut())
    }

    /// Uma foto da página, em PNG, na memória: o navegador ainda segura o destino quando avisa.
    pub fn retrato(&self, done: impl FnOnce(&[u8]) + 'static) -> Result<()> {
        let d = self.0.dentro.borrow();
        let d = d.as_ref().ok_or(E_FAIL)?;
        unsafe {
            let s = SHCreateMemStream(None).ok_or(E_OUTOFMEMORY)?;
            let from = s.clone();
            let h = CapturePreviewCompletedHandler::create(Box::new(move |r| {
                r?;
                let mut st = STATSTG::default();
                from.Stat(&mut st, STATFLAG_NONAME)?;
                from.Seek(0, STREAM_SEEK_SET, None)?;
                let mut b = vec![0u8; st.cbSize.min(64 << 20) as usize];
                let mut n = 0;
                from.Read(b.as_mut_ptr().cast(), b.len() as u32, Some(&mut n)).ok()?;
                done(&b[..n as usize]);
                Ok(())
            }));
            d.web.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &s, &h)
        }
    }
}

impl Drop for Teia {
    fn drop(&mut self) {
        let gone = self.0.dentro.borrow_mut().take();
        if let Some(d) = gone {
            unsafe {
                let _ = d.comp.SetRootVisualTarget(None);
                let _ = d.ctl.Close();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_de_arquivo_vira_endereco() {
        assert_eq!(escape("mar azul#1%.webp"), "mar%20azul%231%25.webp");
        assert_eq!(escape("céu.html"), "c%C3%A9u.html");
    }
}
