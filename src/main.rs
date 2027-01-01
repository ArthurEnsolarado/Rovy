//! Rovy: barra, busca e Alt+Tab novos para o Windows 11.
//!
//! rovy                    abre
//! rovy --restore          devolve a barra do Windows, se algo a deixou escondida
//! rovy --render <pasta>   desenha as telas em PNG, sem abrir janela
//! rovy --selftest         testa a interface numa área de trabalho invisível
//! rovy --ataque           ataca a própria interface, também sem aparecer
#![windows_subsystem = "windows"]

mod acervos;
mod acha;
mod alvo;
mod app;
mod caixa;
mod cidades;
mod demo;
mod edit;
mod gfx;
mod guarda;
mod idioma;
mod input;
mod model;
mod morada;
mod papel;
mod parse;
mod ritmo;
mod search;
mod services;
mod sonda;
mod spotify;
mod taskbar;
mod theme;
mod tray;
mod ui;
mod vivo;
mod wins;

use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

fn main() {
    guarda::harden();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    idioma::usar(&match arg(0) {
        // testes e desenhos saem iguais em qualquer PC
        "--selftest" | "--ataque" | "--medir" | "--render" => std::env::var("ROVY_IDIOMA").unwrap_or("pt".into()),
        _ => model::Config::load().idioma,
    });
    let code = match arg(0) {
        "--guard" => {
            taskbar::guard(arg(1).parse().unwrap_or(0));
            0
        }
        "--restore" => {
            taskbar::restore();
            0
        }
        "--vivo" => {
            ole();
            vivo::motor::run()
        }
        "--spotify" => {
            ole();
            spotify::run()
        }
        "--escolher" => vivo::escolher(),
        "--render" => {
            ole();
            match demo::render(if arg(1).is_empty() { "render" } else { arg(1) }) {
                Ok(()) => 0,
                Err(e) => {
                    println!("erro ao desenhar: {e}");
                    1
                }
            }
        }
        "--icone" => {
            ole();
            let made = gfx::Gfx::new().and_then(|g| ui::mascote::icon(&g));
            made.ok().and_then(|b| std::fs::write(arg(1), b).ok()).map_or(1, |_| 0)
        }
        "--selftest" => selftest(false),
        "--ataque" => selftest(true),
        "--medir" => {
            let dir = std::env::temp_dir().join(format!("rovy-medir-{}", std::process::id()));
            unsafe { std::env::set_var("ROVY_HOME", &dir) };
            app::medir::AWAY.store(true, std::sync::atomic::Ordering::Relaxed);
            ole();
            unsafe {
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
            }
            let ok = app::App::new(false).map(|mut a| {
                app::medir::run(&mut a);
                a.shutdown();
            });
            let _ = std::fs::remove_dir_all(dir);
            i32::from(ok.is_err())
        }
        _ => run(),
    };
    std::process::exit(code);
}

fn ole() {
    unsafe {
        let _ = OleInitialize(None);
    }
}

fn run() -> i32 {
    unsafe {
        // `false`: já havia outro aberto
        let first = || {
            let one = CreateMutexW(None, true, w!("Rovy.unico"));
            let taken = GetLastError() == ERROR_ALREADY_EXISTS;
            if let (true, Ok(h)) = (taken, &one) {
                let _ = CloseHandle(*h);
            }
            (!taken).then_some(one)
        };
        let mut one = first();
        if one.is_none() && morada::render_se() {
            // a versão antiga está saindo para esta entrar
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(100));
                one = first();
                if one.is_some() {
                    break;
                }
            }
        }
        if one.is_none() {
            // Já está aberto: mostra a busca dele, para o clique não parecer ignorado.
            match FindWindowW(w!("Rovy"), None) {
                Ok(h) => {
                    let _ = AllowSetForegroundWindow(ASFW_ANY); // este clique foi do usuário: o foco é dele
                    drop(PostMessageW(Some(h), input::WM_LAUNCHER, WPARAM(0), LPARAM(0)));
                }
                Err(_) => {
                    let t =
                        idioma::tr("Outro programa está segurando o lugar do Rovy. Reinicie a sessão e tente de novo.");
                    MessageBoxW(None, &HSTRING::from(t), w!("Rovy"), MB_ICONWARNING);
                }
            }
            return 0;
        }
        if let Some(at) = morada::mudar() {
            if let Some(Ok(h)) = one {
                let _ = CloseHandle(h); // o de lá é que ocupa o lugar
            }
            if morada::abrir(&at) {
                return 0;
            }
            let _ = first();
        }
    }
    ole();
    // com o PC ocupado, a barra e o Alt+Tab continuam lisos; parada, esta thread só dorme
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
    // Se a última vez terminou mal, começa do zero antes de esconder de novo.
    taskbar::restore();
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        let _ = std::fs::write(model::home().join("falha.txt"), i.to_string());
        hook(i);
    }));
    services::settle();
    taskbar::spawn_guard();
    match app::App::new(true) {
        Ok(mut a) => {
            let mut falls: Vec<std::time::Instant> = Vec::new();
            while !a.quit {
                if !guarda::hold(|| a.turn(Duration::from_secs(1))) {
                    // Um defeito não derruba a barra; dez no mesmo minuto, sim, e a do Windows volta.
                    falls.retain(|t| t.elapsed() < Duration::from_secs(60));
                    falls.push(std::time::Instant::now());
                    a.recover();
                    a.quit |= falls.len() >= 10;
                }
            }
            a.shutdown();
            0
        }
        Err(e) => {
            taskbar::restore();
            unsafe {
                MessageBoxW(None, &HSTRING::from(tf!("O Rovy não conseguiu abrir. {}", e)), w!("Rovy"), MB_ICONERROR);
            }
            1
        }
    }
}

fn selftest(attack: bool) -> i32 {
    // Uma por processo: dois testes ao mesmo tempo disputariam a mesma bandeja.
    let name = format!("RovyTeste{}", std::process::id());
    // Tudo daqui em diante nasce numa área de trabalho que o usuário não vê.
    unsafe {
        let ok =
            CreateDesktopW(&HSTRING::from(name), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None)
                .and_then(|d| SetThreadDesktop(d));
        if let Err(e) = ok {
            println!("sem área de trabalho de teste: {e}");
            return 2;
        }
    }
    // Nunca lê nem grava a configuração de verdade.
    let dir = std::env::temp_dir().join(format!("rovy-teste-{}", std::process::id()));
    unsafe { std::env::set_var("ROVY_HOME", &dir) };
    ole();
    if attack {
        app::ataque::plant(&dir);
    }
    let bad = match app::App::new(false) {
        Ok(mut a) => {
            let b = if attack { app::ataque::run(&mut a) } else { app::selftest(&mut a) };
            a.shutdown();
            b
        }
        Err(e) => vec![format!("não abriu: {e}")],
    };
    let _ = std::fs::remove_dir_all(&dir);
    println!(
        "{}",
        if bad.is_empty() { "tudo certo".into() } else { format!("{} falha(s): {}", bad.len(), bad.join("; ")) }
    );
    bad.len().min(1) as i32
}
