//! Endurecimento do processo e das coisas que ele lê.

use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::SystemServices::*;
use windows::Win32::System::Threading::*;

/// Fecha portas de injeção logo no começo. Cada uma é independente: se o Windows recusar
/// alguma, as outras continuam valendo.
pub fn harden() {
    unsafe {
        // Uma DLL plantada na pasta do .exe não é carregada no lugar da do Windows.
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        // Nada de DLL vinda da rede ou gravada por um processo de baixa confiança (navegador).
        // bits: NoRemoteImages | NoLowMandatoryLabelImages | PreferSystem32Images
        let img =
            PROCESS_MITIGATION_IMAGE_LOAD_POLICY { Anonymous: PROCESS_MITIGATION_IMAGE_LOAD_POLICY_0 { Flags: 0b111 } };
        let _ = SetProcessMitigationPolicy(ProcessImageLoadPolicy, (&raw const img).cast(), size_of_val(&img));
        // AppInit_DLLs, IMEs antigos e ganchos globais de janela não entram neste processo.
        let ext = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY {
            Anonymous: PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0 { Flags: 1 },
        };
        let _ =
            SetProcessMitigationPolicy(ProcessExtensionPointDisablePolicy, (&raw const ext).cast(), size_of_val(&ext));
    }
}

/// Caminho completo de um programa do Windows. Só o nome procuraria primeiro na nossa pasta.
pub fn system(exe: &str) -> std::path::PathBuf {
    let mut b = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut b)) } as usize;
    std::path::PathBuf::from(String::from_utf16_lossy(&b[..n.min(260)])).join(exe)
}

/// Roda `f` e segura um pânico. Devolve `false` se houve um.
pub fn hold(f: impl FnOnce()) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_ok()
}
