//! Onde o Rovy mora: uma pasta fixa do usuário. O arquivo baixado só leva a versão dele para lá,
//! e por isso o início com o Windows e o atalho nunca perdem o programa de vista.

use std::fs;
use std::io::Result;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    DETACHED_PROCESS, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Shell::{FOLDERID_UserProgramFiles, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_ENDSESSION,
};
use windows::core::w;

const MINE: &str = env!("CARGO_PKG_VERSION");
/// Diz ao Rovy recém-aberto que ele já está no lugar certo.
pub const AQUI: &str = "--aqui";

/// `…\AppData\Local\Programs\Rovy\rovy.exe`
fn casa() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_UserProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        Some(PathBuf::from(s?).join("Rovy").join("rovy.exe"))
    }
}

/// Quem compila usa o que acabou de compilar; `ROVY_SOLTO` roda de onde estiver.
fn solto() -> bool {
    cfg!(debug_assertions)
        || ["ROVY_SOLTO", "ROVY_HOME"].iter().any(|v| std::env::var_os(v).is_some())
        || std::env::args().any(|a| a == AQUI)
}

/// Guarda esta versão na pasta fixa e devolve o programa de lá, se ele é que deve rodar.
pub fn mudar() -> Option<PathBuf> {
    let (exe, at) = (std::env::current_exe().ok()?, casa()?);
    if solto() || at.as_os_str().eq_ignore_ascii_case(exe.as_os_str()) {
        return None;
    }
    guardar(&exe, &at).ok().map(|_| at)
}

pub fn abrir(at: &Path) -> bool {
    std::process::Command::new(at).arg(AQUI).creation_flags(DETACHED_PROCESS.0).spawn().is_ok()
}

/// Abriram uma versão mais nova com a antiga rodando: a antiga salva tudo e sai. Nenhuma mensagem
/// fecha o Rovy, para ninguém forjar uma: quem encerra é este processo, e só o Rovy instalado.
pub fn render_se() -> bool {
    let Some(at) = casa() else { return false };
    let old = fs::read_to_string(at.with_file_name("versao.txt"));
    if solto() || !old.is_ok_and(|v| nova(MINE, &v)) {
        return false;
    }
    unsafe {
        let Ok(h) = FindWindowW(w!("Rovy"), None) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if !crate::wins::process(pid).1.eq_ignore_ascii_case(&at.to_string_lossy()) {
            return false;
        }
        let Ok(p) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) else { return false };
        // como no fim da sessão: grava o que falta e devolve a barra do Windows
        SendMessageTimeoutW(h, WM_ENDSESSION, WPARAM(1), LPARAM(0), SMTO_ABORTIFHUNG, 4000, None);
        let ok = TerminateProcess(p, 0).is_ok();
        WaitForSingleObject(p, 3000);
        let _ = CloseHandle(p);
        ok
    }
}

fn nova(a: &str, b: &str) -> bool {
    let parts = |v: &str| v.trim().split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parts(a) > parts(b)
}

fn guardar(exe: &Path, at: &Path) -> Result<()> {
    let (new, old) = (at.with_file_name("rovy.novo"), at.with_file_name("rovy.velho"));
    let size = fs::metadata(exe)?.len();
    fs::create_dir_all(at.with_file_name(""))?;
    let same = fs::metadata(at).is_ok_and(|m| m.len() == size) && fs::read(at)? == fs::read(exe)?;
    if !same {
        // a cópia só toma o lugar depois de inteira; em uso, a antiga sai da frente pelo nome
        if fs::copy(exe, &new)? != size {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let _ = fs::remove_file(&old);
        if at.exists() {
            fs::rename(at, &old)?;
        }
        if let Err(e) = fs::rename(&new, at) {
            let _ = fs::rename(&old, at);
            return Err(e);
        }
        let _ = fs::remove_file(&old);
    }
    let _ = fs::write(at.with_file_name("versao.txt"), MINE);
    for name in ["LICENSE.txt", "LICENCAS-DE-TERCEIROS.txt"] {
        let _ = fs::copy(exe.with_file_name(name), at.with_file_name(name));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muda_de_casa_e_troca_a_versao_mesmo_em_uso() {
        let dir = std::env::temp_dir().join(format!("rovy-morada-{}", std::process::id()));
        let (from, at) = (dir.join("baixado").join("rovy.exe"), dir.join("fixa").join("rovy.exe"));
        fs::create_dir_all(dir.join("baixado")).unwrap();
        // um programa de verdade, para poder estar rodando na hora da troca
        let tool = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("ping.exe");
        fs::copy(tool, &from).unwrap();
        guardar(&from, &at).unwrap();
        let mut on = std::process::Command::new(&at)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        fs::write(&from, "versão nova").unwrap();
        let done = guardar(&from, &at);
        let _ = on.kill();
        let _ = on.wait();
        let now = fs::read(&at).unwrap();
        // apagar o que foi baixado não mexe no que ficou guardado
        fs::remove_dir_all(dir.join("baixado")).unwrap();
        let kept = at.exists();
        fs::remove_dir_all(&dir).unwrap();
        done.unwrap();
        assert!(now == "versão nova".as_bytes() && kept);
    }

    #[test]
    fn versao_mais_nova() {
        assert!(
            nova("0.2.10", "0.2.9\n") && nova("1.0.0", "0.9.9") && !nova("0.2.6", "0.2.6") && !nova("0.2.6", "0.3.0")
        );
    }
}
