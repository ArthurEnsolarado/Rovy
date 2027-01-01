//! `rovy --spotify`: o aparelho "Rovy" do Spotify, num processo à parte. É a página oficial de
//! tocar (Web Playback SDK) numa janela que nunca aparece. Recebe pela entrada uma linha JSON por
//! vez, com a chave de acesso ou o volume, e conta pela saída o que houve. Fecha com a entrada.

use crate::model::home;
use crate::vivo::teia::text;
use std::io::{BufRead, Write};
use std::sync::mpsc::{TryRecvError, channel};
use std::time::Duration;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::*;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;
use windows::core::*;

const PAGINA: &str = "https://spotify.rovy.example/aparelho.html";

fn diz(linha: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{linha}").and_then(|_| o.flush());
}

unsafe extern "system" fn janela(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn montar(ctl: ICoreWebView2Controller) -> Result<(ICoreWebView2Controller, ICoreWebView2)> {
    unsafe {
        let web = ctl.CoreWebView2()?;
        let s = web.Settings()?;
        s.SetAreDevToolsEnabled(false)?;
        s.SetAreDefaultContextMenusEnabled(false)?;
        s.SetAreDefaultScriptDialogsEnabled(false)?;
        s.SetAreHostObjectsAllowed(false)?;
        let mut tok = 0;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetHandled(true)))),
            &mut tok,
        )?;
        web.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, a| {
                a.map_or(Ok(()), |a| a.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY))
            })),
            &mut tok,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, a| a.map_or(Ok(()), |a| a.SetCancel(true)))),
            &mut tok,
        )?;
        // esta janela só mostra a nossa página, e só ela recebe a chave
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(|_, a| {
                let Some(a) = a else { return Ok(()) };
                let mut u = PWSTR::null();
                a.Uri(&mut u)?;
                a.SetCancel(text(u) != PAGINA)
            })),
            &mut tok,
        )?;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(|_, a| {
                let Some(a) = a else { return Ok(()) };
                let (mut from, mut j) = (PWSTR::null(), PWSTR::null());
                a.Source(&mut from)?;
                a.WebMessageAsJson(&mut j)?;
                let j = text(j);
                if text(from) == PAGINA {
                    diz(&j);
                }
                Ok(())
            })),
            &mut tok,
        )?;
        let dir = home().join("spotify");
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("aparelho.html"), include_str!("aparelho.html")))?;
        web.cast::<ICoreWebView2_3>()?.SetVirtualHostNameToFolderMapping(
            w!("spotify.rovy.example"),
            &HSTRING::from(&*dir),
            COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY,
        )?;
        web.Navigate(&HSTRING::from(PAGINA))?;
        Ok((ctl, web))
    }
}

fn abrir(hwnd: HWND, done: impl Fn((ICoreWebView2Controller, ICoreWebView2)) + Clone + 'static) -> Result<()> {
    let opt = CoreWebView2EnvironmentOptions::default();
    // a música começa por um clique no Rovy, que a página não vê
    unsafe { opt.set_additional_browser_arguments("--autoplay-policy=no-user-gesture-required".into()) };
    let opt: ICoreWebView2EnvironmentOptions = opt.into();
    let made = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |r, env| {
        r?;
        let done = done.clone();
        let ready = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |r, c| {
            match r.and_then(|_| montar(c.ok_or(E_FAIL)?)) {
                Ok(x) => done(x),
                Err(_) => diz(r#"["navegador",""]"#),
            }
            Ok(())
        }));
        unsafe { env.ok_or(E_FAIL)?.CreateCoreWebView2Controller(hwnd, &ready) }
    }));
    let data = HSTRING::from(home().join("spotify").join("navegador").as_os_str());
    unsafe { CreateCoreWebView2EnvironmentWithOptions(None, &data, &opt, &made) }
}

pub fn run() -> i32 {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines().map_while(std::result::Result::ok) {
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let web = std::rc::Rc::new(std::cell::RefCell::new(None::<(ICoreWebView2Controller, ICoreWebView2)>));
    unsafe {
        let c = WNDCLASSW { lpfnWndProc: Some(janela), lpszClassName: w!("RovySpotify"), ..Default::default() };
        RegisterClassW(&c);
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let Ok(h) = CreateWindowExW(ex, c.lpszClassName, None, WS_POPUP, 0, 0, 8, 8, None, None, None, None) else {
            return 2;
        };
        let put = web.clone();
        if abrir(h, move |x| *put.borrow_mut() = Some(x)).is_err() {
            diz(r#"["navegador",""]"#);
            return 2;
        }
        loop {
            MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            let w = web.borrow();
            loop {
                match rx.try_recv() {
                    Ok(l) => {
                        if let Some((_, w)) = &*w {
                            let _ = w.PostWebMessageAsJson(&HSTRING::from(l));
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        if let Some((c, _)) = &*w {
                            let _ = c.Close();
                        }
                        std::thread::sleep(Duration::from_millis(50));
                        return 0;
                    }
                }
            }
        }
    }
}
