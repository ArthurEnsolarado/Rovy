//! Índice da busca: apps do menu Iniciar, arquivos das pastas do usuário e telas de Configurações.

use crate::acha::{self, Files, Hit, So, Tipo};
use crate::gfx::Img;
use crate::idioma::tr;
use crate::model::{Do, Found, Ico, Model, Pin};
use crate::parse::{self, Command, fold, rate, score};
use crate::tf;
use crate::wins;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::*;

#[derive(Default)]
pub struct Index {
    pub apps: Vec<(String, Pin)>,
    /// As pastas do usuário, e o resto dos discos.
    pub near: Files,
    pub far: Files,
    /// O que está fixado na barra do Windows.
    pub pinned: Vec<Pin>,
}

/// O Explorador, como o menu Iniciar o chama. Lá ele vem sem dizer qual é o programa.
pub const FILES: &str = "Microsoft.Windows.Explorer";

unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

/// "{GUID}\sub\app.exe" -> caminho real
fn known(id: &str) -> Option<String> {
    let (g, rest) = id.strip_prefix('{')?.split_once("}\\")?;
    let guid = GUID::try_from(g).ok()?;
    unsafe {
        let base = take(SHGetKnownFolderPath(&guid, KF_FLAG_DEFAULT, None).ok()?);
        Some(format!("{base}\\{rest}"))
    }
}

fn apps() -> Result<Vec<(String, Pin)>> {
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let it: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let mut out = Vec::new();
        loop {
            let mut one = [None];
            let mut n = 0;
            if it.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                break;
            }
            let Some(item) = one[0].take() else { break };
            let (Ok(name), Ok(id)) =
                (item.GetDisplayName(SIGDN_NORMALDISPLAY), item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let (name, id) = (take(name), take(id));
            let target = item
                .cast::<IShellItem2>()
                .and_then(|i| i.GetString(&PKEY_Link_TargetParsingPath))
                .map(|p| take(p))
                .unwrap_or_default();
            let low = fold(&name);
            if low.contains("uninstall") || low.contains("desinstalar") || id.starts_with("http") {
                continue;
            }
            let exe = known(&id).or_else(|| known(&target)).unwrap_or(target);
            let exe = if id == FILES { wins::explorer() } else { exe };
            out.push((low, Pin { name, id, exe }));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }
}

/// Os atalhos que o Windows guarda dos fixados, casados com o menu Iniciar.
fn pinned(apps: &[(String, Pin)]) -> Vec<Pin> {
    let Some(base) = std::env::var_os("APPDATA") else { return vec![] };
    let dir = Path::new(&base).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let links = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let links = links.filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")));
    let mut v: Vec<Pin> = links.take(30).filter_map(|p| shortcut(&p, apps)).collect();
    v.sort_by_key(|p| p.id != FILES); // o Explorador na frente, como no Windows
    v.dedup_by(|a, b| a.id == b.id);
    v
}

/// O programa para onde um atalho aponta.
pub fn target(path: &str) -> Option<String> {
    let mut b = [0u16; 1024];
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path), STGM_READ).ok()?;
        l.GetPath(&mut b, std::ptr::null_mut(), 0).ok()?;
    }
    let end = b.iter().position(|c| *c == 0).filter(|n| *n > 0)?;
    Some(String::from_utf16_lossy(&b[..end]))
}

fn shortcut(path: &Path, apps: &[(String, Pin)]) -> Option<Pin> {
    let name = path.file_stem()?.to_string_lossy().into_owned();
    let (id, exe) = unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        l.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let store = l.cast::<PropertiesSystem::IPropertyStore>().ok()?;
        let id = store.GetValue(&windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID);
        let mut b = [0u16; 1024];
        let _ = l.GetPath(&mut b, std::ptr::null_mut(), 0);
        let end = b.iter().position(|c| *c == 0).unwrap_or(0);
        (id.map(|v| v.to_string()).unwrap_or_default(), String::from_utf16_lossy(&b[..end]))
    };
    let find = |f: &dyn Fn(&Pin) -> bool| apps.iter().map(|a| &a.1).find(|p| f(p)).cloned();
    if exe.is_empty() && id.is_empty() {
        // o do Explorador não aponta para programa nenhum
        return (name == "File Explorer").then(|| find(&|p| p.id == FILES)).flatten();
    }
    let by_id = find(&|p| !id.is_empty() && p.id.eq_ignore_ascii_case(&id));
    let by_exe = || find(&|p| !exe.is_empty() && p.exe.eq_ignore_ascii_case(&exe));
    let own = || (!exe.is_empty()).then(|| Pin { name, id: exe.clone(), exe: exe.clone() });
    by_id.or_else(by_exe).or_else(own)
}

/// O número do jogo em "steam://rungameid/123". Só isto: nenhum outro endereço vira app.
fn steam_id(id: &str) -> Option<u64> {
    id.strip_prefix("steam://rungameid/")?.parse().ok()
}

/// Um valor de `"chave"  "valor"` dos arquivos da Steam.
fn vdf<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut p = line.trim().split('"').skip(1).step_by(2);
    (p.next()?.eq_ignore_ascii_case(key)).then(|| p.next()).flatten()
}

fn by_link(p: &Pin) -> bool {
    p.id.contains("://") && steam_id(&p.id).is_none()
}

/// Os atalhos do menu Iniciar e da Área de Trabalho, pelo nome.
fn links() -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let places = [&FOLDERID_Programs, &FOLDERID_CommonPrograms, &FOLDERID_Desktop, &FOLDERID_PublicDesktop];
    let root =
        |f: &GUID| unsafe { SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None).ok().map(|p| PathBuf::from(take(p))) };
    let mut line: Vec<(PathBuf, u8)> = places.into_iter().filter_map(root).map(|p| (p, 0)).collect();
    while let Some((dir, deep)) = line.pop() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten().take(2000) {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().into_owned());
            if e.file_type().is_ok_and(|t| t.is_dir()) && deep < 3 {
                line.push((path, deep + 1));
            } else if let Some(n) = name.strip_suffix(".lnk").or_else(|| name.strip_suffix(".url")) {
                out.entry(fold(n)).or_insert_with(|| path.to_string_lossy().into_owned());
            }
        }
    }
    out
}

/// Os jogos instalados, de todas as bibliotecas. A Steam nem sempre os põe no menu Iniciar.
fn steam() -> Vec<Pin> {
    let mut out: Vec<Pin> = Vec::new();
    for (id, name, _) in steam_games() {
        let tool = ["Steamworks", "Steam Linux", "Proton ", "Redistributable"].iter().any(|x| name.contains(x));
        let id = format!("steam://rungameid/{id}");
        if !tool && !out.iter().any(|p| p.id == id) {
            out.push(Pin { name: parse::clean(&name, 100), id, exe: String::new() });
        }
    }
    out
}

/// Onde a Steam está instalada.
fn steam_root() -> Option<PathBuf> {
    let mut b = [0u16; 512];
    let mut n = size_of_val(&b) as u32;
    let to = Some(b.as_mut_ptr().cast());
    let (key, what) = (w!("Software\\Valve\\Steam"), w!("SteamPath"));
    if unsafe { RegGetValueW(HKEY_CURRENT_USER, key, what, RRF_RT_REG_SZ, None, to, Some(&mut n)) }.is_err() {
        return None;
    }
    let root = String::from_utf16_lossy(&b[..(n as usize / 2).min(b.len())]);
    Some(PathBuf::from(root.trim_end_matches('\0').replace('/', "\\"))).filter(|p| !remote(&p.to_string_lossy()))
}

/// (número, nome, pasta) de cada jogo instalado.
fn steam_games() -> Vec<(u64, String, PathBuf)> {
    let Some(root) = steam_root().map(|r| r.join("steamapps")) else { return vec![] };
    let text = std::fs::read_to_string(root.join("libraryfolders.vdf")).unwrap_or_default();
    let libs = text.lines().filter_map(|l| vdf(l, "path")).map(|p| p.replace("\\\\", "\\"));
    let mut dirs: Vec<PathBuf> = libs.filter(|p| !remote(p)).map(|p| Path::new(&p).join("steamapps")).collect();
    dirs.push(root);
    let mut out = Vec::new();
    for e in dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten() {
        let file = e.file_name().to_string_lossy().to_lowercase();
        if !file.starts_with("appmanifest_") || !file.ends_with(".acf") {
            continue;
        }
        let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
        let get = |k: &str| t.lines().find_map(|l| vdf(l, k));
        let (Some(id), Some(name)) = (get("appid").and_then(|i| i.parse::<u64>().ok()), get("name")) else { continue };
        let dir = get("installdir").filter(|d| !d.contains(['\\', '/', ':']) && *d != "..").unwrap_or_default();
        let dir = e.path().parent().map(|p| p.join("common").join(dir)).unwrap_or_default();
        out.push((id, name.to_string(), dir));
    }
    out
}

/// O desenho de um jogo da Steam. Ela guarda o certo, mas com 32 pixels; o do programa costuma ser
/// o mesmo em tamanho grande, e só entra se for mesmo.
fn steam_icon(n: u64) -> Option<Arc<Img>> {
    let small = steam_root().and_then(|r| {
        let dir = r.join("appcache\\librarycache").join(n.to_string());
        let hex = |s: &str| s.len() == 44 && s.ends_with(".jpg") && s[..40].bytes().all(|c| c.is_ascii_hexdigit());
        let all = std::fs::read_dir(dir).ok()?.flatten();
        let file = all.map(|e| e.path()).find(|p| p.file_name().is_some_and(|f| hex(&f.to_string_lossy())))?;
        crate::gfx::decode(crate::gfx::Src::Path(&file.to_string_lossy()), 64).ok()
    });
    let Some((_, name, dir)) = steam_games().into_iter().find(|g| g.0 == n) else { return small };
    let low = parse::squeeze(&fold(&name));
    let mut exes: Vec<(i32, u64, PathBuf)> = Vec::new();
    let mut line = vec![(dir.clone(), 0)];
    while let Some((d, deep)) = line.pop() {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten().take(400) {
            let (path, file) = (e.path(), fold(&e.file_name().to_string_lossy()));
            let Ok(md) = e.metadata() else { continue };
            if md.is_dir() && !md.is_symlink() {
                if deep < 4 && !["redist", "_commonredist", "engine", "support"].contains(&file.as_str()) {
                    line.push((path, deep + 1));
                }
            } else if let Some(stem) = file.strip_suffix(".exe") {
                let junk = ["crash", "unins", "setup", "redist", "report", "helper", "install", "handler", "server"];
                if !junk.iter().any(|j| stem.contains(j)) {
                    let stem = parse::squeeze(stem);
                    let like = !stem.is_empty() && (low.contains(&stem) || stem.contains(&low));
                    exes.push((i32::from(like) * 10 - deep, md.len(), path));
                }
            }
        }
    }
    exes.sort_by_key(|x| std::cmp::Reverse((x.0, x.1)));
    let drawn = |p: &PathBuf| {
        let has = unsafe { ExtractIconExW(&HSTRING::from(p.as_path()), -1, None, None, 0) } > 0;
        has.then(|| icon(&format!("|{}", p.display()))).flatten()
    };
    let big: Vec<_> = exes.iter().take(5).filter_map(|x| drawn(&x.2)).collect();
    match small {
        Some(s) => big.into_iter().find(|b| alike(&s, b)).or(Some(s)),
        None => big.into_iter().next(),
    }
}

/// O mesmo desenho, mesmo que um tenha fundo preto e o outro seja transparente.
fn alike(small: &Img, big: &Img) -> bool {
    let b = crate::gfx::shrink(big, small.w, small.h);
    let solid: Vec<u8> = b.px.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    apart(small, &Img { id: 0, w: b.w, h: b.h, px: solid }) < 30.0
}

fn known_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("USERPROFILE").map(PathBuf::from).into_iter().collect();
    for f in [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Videos,
        &FOLDERID_Music,
    ] {
        if let Ok(p) = unsafe { SHGetKnownFolderPath(f, KF_FLAG_DEFAULT, None) } {
            v.push(PathBuf::from(unsafe { take(p) }));
        }
    }
    v.retain(|p| !remote(&p.to_string_lossy()));
    v
}

impl Index {
    /// Apps e as pastas do usuário: segundos.
    pub fn build() -> Index {
        let mut apps = apps().unwrap_or_default();
        let pinned = pinned(&apps);
        for p in steam() {
            let low = fold(&p.name);
            if !apps.iter().any(|a| a.0 == low) {
                apps.push((low, p));
            }
        }
        // jogo que abre por um endereço (Google Play Games, Epic): o desenho está no atalho
        if apps.iter().any(|a| by_link(&a.1)) {
            let links = links();
            for (low, p) in apps.iter_mut().filter(|a| by_link(&a.1)) {
                if let Some(l) = links.get(low.as_str()) {
                    p.exe = l.clone();
                }
            }
        }
        apps.sort_by(|a, b| a.0.cmp(&b.0));
        Index { pinned, apps, near: Files::walk(&known_dirs(), &[]), far: Files::default() }
    }

    /// O resto dos discos: minutos, com prioridade de segundo plano.
    pub fn disks() -> Files {
        Files::walk(&acha::drives(), &known_dirs())
    }

    fn files(&self, q: &str, so: So, n: usize, used: impl Fn(&str) -> i32) -> Vec<Hit> {
        let mut v = self.near.find(q, so, n, &used);
        v.extend(self.far.find(q, so, n, &used));
        v.sort_by_key(|h| std::cmp::Reverse(h.score));
        v.truncate(n);
        v
    }

    fn recent(&self, n: usize) -> Vec<Hit> {
        let mut v = self.near.recent(n);
        v.extend(self.far.recent(n));
        v.sort_by_key(|h| std::cmp::Reverse(h.when));
        v.truncate(n);
        v
    }
}

const SETTINGS: [(&str, &str, &str); 44] = [
    ("Tela", "display", "monitor resolucao escala hz brilho"),
    ("Luz noturna", "nightlight", "azul"),
    ("Som", "sound", "audio volume microfone caixa fone"),
    ("Notificações", "notifications", "avisos nao perturbe"),
    ("Energia e bateria", "powersleep", "suspender"),
    ("Armazenamento", "storagesense", "disco espaco"),
    ("Multitarefa", "multitasking", "snap janelas"),
    ("Área de transferência", "clipboard", "copiar colar"),
    ("Área de trabalho remota", "remotedesktop", ""),
    ("Sobre o PC", "about", "especificacoes versao nome"),
    ("Bluetooth e dispositivos", "bluetooth", "parear fone"),
    ("Impressoras", "printers", "scanner"),
    ("Mouse", "mousetouchpad", "ponteiro velocidade"),
    ("Tamanho e cor do ponteiro", "easeofaccess-mousepointer", "mouse cursor seta estilo"),
    ("Monitores: gráficos por aplicativo", "display-advancedgraphics", "placa de video gpu desempenho"),
    ("Hz do monitor", "display-advanced", "taxa de atualizacao tela avancada"),
    ("Volume por aplicativo", "apps-volume", "misturador som audio"),
    ("Teclado", "typing", "digitacao corretor"),
    ("Barra de tarefas", "taskbar", ""),
    ("Limpar arquivos temporários", "storagerecommendations", "disco espaco limpeza lixo"),
    ("Recuperação", "recovery", "restaurar formatar resetar"),
    ("Ativação do Windows", "activation", "licenca chave"),
    ("Uso de dados", "datausage", "internet consumo"),
    ("Touchpad", "devices-touchpad", "gestos"),
    ("Rede e internet", "network-status", ""),
    ("Wi-Fi", "network-wifi", "internet"),
    ("VPN", "network-vpn", ""),
    ("Proxy", "network-proxy", ""),
    ("Papel de parede", "personalization-background", "fundo plano"),
    ("Cores", "colors", "tema escuro claro"),
    ("Tela de bloqueio", "lockscreen", ""),
    ("Temas", "themes", ""),
    ("Fontes", "fonts", ""),
    ("Aplicativos instalados", "appsfeatures", "desinstalar programas remover"),
    ("Aplicativos padrão", "defaultapps", "navegador abrir com"),
    ("Aplicativos de inicialização", "startupapps", "iniciar boot"),
    ("Contas", "yourinfo", "usuario perfil"),
    ("Opções de entrada", "signinoptions", "senha pin digital"),
    ("Data e hora", "dateandtime", "fuso relogio"),
    ("Idioma e região", "regionlanguage", "teclado"),
    ("Modo de jogo", "gaming-gamemode", "xbox"),
    ("Acessibilidade", "easeofaccess", "lupa contraste narrador"),
    ("Privacidade", "privacy", "camera microfone permissao"),
    ("Windows Update", "windowsupdate", "atualizar atualizacao"),
];

/// Os nomes das tabelas, para conferir as traduções.
#[cfg(test)]
pub fn nomes() -> impl Iterator<Item = &'static str> {
    SETTINGS.iter().map(|s| s.0).chain(TOOLS.iter().map(|t| t.0))
}

pub fn command_text(c: &Command) -> (String, char) {
    match c {
        Command::Timer { secs, focus } => {
            let time = crate::ui::span(*secs);
            (if *focus { tf!("Focar por {}", time) } else { tf!("Timer de {}", time) }, '\u{E916}')
        }
        Command::Todo(t) => (tf!("Anotar “{}” nas tarefas", t), '\u{E73E}'),
        Command::Event(e) => {
            let hour = if e.all_day { String::new() } else { e.start.format(", %H:%M").to_string() };
            (tf!("Marcar “{}” para {}{}", e.title, crate::ui::day_name(e.start.date()), hour), '\u{E787}')
        }
        Command::Lock => (tr("Bloquear o PC").into(), '\u{E72E}'),
        Command::Sleep => (tr("Suspender o PC").into(), '\u{E708}'),
        Command::Restart => (tr("Reiniciar o PC").into(), '\u{E72C}'),
        Command::Shutdown => (tr("Desligar o PC").into(), '\u{E7E8}'),
        Command::SignOut => (tr("Sair da conta").into(), '\u{F3B1}'),
    }
}

/// Ferramentas do Windows: nome, programa, outras palavras e o desenho.
pub const TOOLS: [(&str, &str, &str, char); 16] = [
    ("Gerenciador de Tarefas", "taskmgr.exe", "task manager taskmgr processos administrador de tareas", '\u{E9D9}'),
    ("Painel de Controle", "control.exe", "control panel", '\u{E713}'),
    ("Gerenciador de Dispositivos", "devmgmt.msc", "device manager drivers administrador de dispositivos", '\u{E772}'),
    ("Gerenciamento de Disco", "diskmgmt.msc", "disk management particao administracion de discos", '\u{EDA2}'),
    ("Prompt de Comando", "cmd.exe", "command prompt cmd terminal console simbolo del sistema", '\u{E756}'),
    ("PowerShell", "WindowsPowerShell\\v1.0\\powershell.exe", "terminal shell console", '\u{E756}'),
    ("Serviços", "services.msc", "services servicios", '\u{E90F}'),
    ("Editor do Registro", "regedt32.exe", "regedit registry editor registro", '\u{E943}'),
    ("Monitor de Recursos", "resmon.exe", "resource monitor desempenho recursos", '\u{E9D9}'),
    ("Visualizador de Eventos", "eventvwr.msc", "event viewer logs erros visor de eventos", '\u{E8A5}'),
    ("Informações do Sistema", "msinfo32.exe", "system information especificacoes informacion del sistema", '\u{E7F4}'),
    ("Limpeza de Disco", "cleanmgr.exe", "disk cleanup lixo temporarios liberador de espacio", '\u{E74D}'),
    ("Conexões de Rede", "ncpa.cpl", "network connections adaptador ethernet conexiones de red", '\u{E839}'),
    ("Programas e Recursos", "appwiz.cpl", "programs and features desinstalar uninstall", '\u{E71D}'),
    ("Som (painel antigo)", "mmsys.cpl", "sound gravacao reproducao microfone sonido", '\u{E995}'),
    ("Diagnóstico do DirectX", "dxdiag.exe", "directx placa de video", '\u{E7F4}'),
];

/// O caminho inteiro de uma ferramenta: nada no meio do caminho pode entrar no lugar dela.
pub fn tool(file: &str) -> String {
    format!("{}\\System32\\{file}", std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()))
}

/// Manual, site ou leia-me que um programa pôs no menu Iniciar. Não é um app.
fn paper(p: &Pin) -> bool {
    let low = p.exe.to_lowercase();
    let end = low.rsplit('.').next().unwrap_or_default();
    ["txt", "html", "htm", "chm", "pdf", "url", "rtf", "md", "doc", "docx", "log", "ini"].contains(&end)
}

/// Como lembrar do que foi escolhido na busca.
pub fn ident(d: &Do) -> Option<String> {
    match d {
        Do::Launch(p) => Some(p.id.clone()),
        Do::Open(u) if place(d).is_some() || u.starts_with("ms-settings:") => Some(u.clone()),
        _ => None,
    }
}

fn file(h: &Hit) -> Found {
    let p = Path::new(&h.path);
    let dir = p.parent().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    let dir = parse::clean(&dir, 300);
    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
    // o atalho não precisa mostrar que é um atalho
    let name = name.strip_suffix(".lnk").unwrap_or(&name);
    Found {
        title: parse::clean(name, 200),
        sub: if h.tipo == Tipo::Projeto { tf!("Projeto em {}", dir) } else { dir },
        icon: match h.tipo {
            Tipo::Programa => Ico::App(wins::key("", &h.path)),
            Tipo::Projeto => Ico::Glyph('\u{E943}'),
            Tipo::Pasta => Ico::Glyph('\u{E8B7}'),
            Tipo::Imagem => Ico::Glyph('\u{EB9F}'),
            Tipo::Video => Ico::Glyph('\u{E714}'),
            Tipo::Musica => Ico::Glyph('\u{E8D6}'),
            _ => Ico::Glyph('\u{E8A5}'),
        },
        act: Do::Open(h.path.clone()),
    }
}

/// O arquivo ou pasta de um resultado, para mostrar onde está.
pub fn place(d: &Do) -> Option<String> {
    let p = match d {
        Do::Open(p) => p,
        Do::Launch(p) => &p.exe,
        _ => return None,
    };
    (p.as_bytes().get(1) == Some(&b':') && !remote(p)).then(|| p.clone())
}

/// Quanto um app fica acima de um arquivo com o mesmo nome.
const APP: i32 = 600;

/// O menu Iniciar já tem este atalho?
fn has_app(path: &str, apps: &[(String, Pin)]) -> bool {
    let name = fold(&wins::stem(path));
    apps.iter().any(|a| a.0 == name || a.1.exe.eq_ignore_ascii_case(path))
}

/// Lista de resultados para o que está digitado, já em ordem.
pub fn find(m: &Model, ix: &Index) -> Vec<Found> {
    let raw = m.search.q.trim();
    let q = fold(raw);
    let app = |p: &Pin| Found {
        title: p.name.clone(),
        sub: String::new(),
        icon: Ico::App(wins::key(&p.id, &p.exe)),
        act: Do::Launch(p.clone()),
    };
    let only = m.search.only;
    let opens = |p: &str| m.st.launches.get(p).copied().unwrap_or(0).min(20) as i32 * 25;
    if q.is_empty() && !m.search.grid() {
        // projetos não precisam de nome: os últimos em que se mexeu já respondem
        let v = if only == So::Projetos { ix.recent(8) } else { vec![] };
        return v.iter().map(file).collect();
    }
    if q.is_empty() {
        // Sem busca: fixados e depois os mais abertos.
        let mut v: Vec<Pin> = m.cfg.fixados.clone();
        let mut used: Vec<_> = ix.apps.iter().filter(|a| m.st.launches.contains_key(&a.1.id)).collect();
        used.sort_by_key(|a| std::cmp::Reverse(m.st.launches[&a.1.id]));
        for (_, p) in used.into_iter().chain(&ix.apps).filter(|a| !paper(&a.1)) {
            if v.len() >= 12 {
                break;
            }
            if !v.iter().any(|x| x.id == p.id || (!p.exe.is_empty() && x.exe.eq_ignore_ascii_case(&p.exe))) {
                v.push(p.clone());
            }
        }
        return v.iter().take(12).map(app).collect();
    }
    let mut out: Vec<(i32, Found)> = Vec::new();
    if only != So::Tudo {
        if only == So::Apps {
            out.extend(ix.apps.iter().map(|(low, p)| (rate(&q, low), app(p))).filter(|x| x.0 > 0));
        }
        out.extend(ix.files(&q, only, 8, opens).iter().map(|h| (h.score, file(h))));
        out.sort_by_key(|x| std::cmp::Reverse(x.0));
        out.truncate(8);
        return out.into_iter().map(|x| x.1).collect();
    }
    // "projeto roblox", "foto praia": a primeira palavra diz o que se procura
    let (first, rest) = q.split_once(' ').unwrap_or((&q, ""));
    let kind = match first {
        "projeto" | "projetos" | "project" | "projects" | "proyecto" | "proyectos" => Some(So::Projetos),
        "pasta" | "pastas" | "folder" | "folders" | "carpeta" | "carpetas" => Some(So::Pastas),
        "arquivo" | "arquivos" | "file" | "files" | "archivo" | "archivos" => Some(So::Arquivos),
        "foto" | "fotos" | "photo" | "photos" | "imagem" | "imagens" | "imagen" | "imagenes" | "image" | "images"
        | "video" | "videos" => Some(So::Midia),
        _ => None,
    };
    if let Some(so) = kind {
        let v = match (so, rest) {
            (So::Projetos, "") => ix.recent(5),
            _ => ix.files(rest, so, 5, opens),
        };
        out.extend(v.iter().enumerate().map(|(i, h)| (1300 - i as i32, file(h))));
    }
    if let Some(v) = parse::calc(raw) {
        let s = parse::fmt_num(v);
        out.push((
            5000,
            Found {
                title: s.clone(),
                sub: tr("Enter copia o resultado").into(),
                icon: Ico::Glyph('\u{E8EF}'),
                act: Do::Copy(s),
            },
        ));
    }
    if let Some(c) = parse::command(raw, m.now.naive_local()) {
        let (title, g) = command_text(&c);
        out.push((4000, Found { title, sub: String::new(), icon: Ico::Glyph(g), act: Do::Run(c) }));
    }
    for word in [
        "papel de parede",
        "papeis de parede",
        "papel",
        "papeis",
        "wallpaper",
        "wallpapers",
        "fondo de pantalla",
        "fondos de pantalla",
        "fondo",
        "fondos",
    ] {
        let Some(rest) = q.strip_prefix(word).filter(|r| r.is_empty() || r.starts_with(' ')) else { continue };
        let rest = rest.trim();
        let title =
            if rest.is_empty() { tr("Papéis de parede").into() } else { tf!("Papéis de parede com “{}”", rest) };
        out.push((
            3000,
            Found { title, sub: String::new(), icon: Ico::Glyph('\u{EB9F}'), act: Do::Walls(rest.into()) },
        ));
        break;
    }
    let live = |title: String, to| Found {
        title,
        sub: tr("Papel animado").into(),
        icon: Ico::Glyph('\u{E768}'),
        act: Do::Vivo(to),
    };
    let off = [
        "desligar papel",
        "parar papel",
        "tirar papel",
        "papel animado",
        "desligar animado",
        "desligar wallpaper",
        "turn off wallpaper",
        "stop wallpaper",
        "apagar fondo",
        "quitar fondo",
    ];
    if !m.cfg.vivos.is_empty() && q.len() > 3 && off.iter().any(|w| w.starts_with(&q) || q.starts_with(w)) {
        let icon = Ico::Glyph('\u{E71A}');
        out.push((3500, Found { icon, ..live(tr("Desligar o papel animado").into(), None) }));
    }
    for v in m.st.vivos.iter().filter(|_| q.len() > 2) {
        let s = score(&q, &fold(&v.nome));
        if s > 0 {
            out.push((s, live(v.nome.clone(), Some(v.fonte.clone()))));
        }
    }
    let theme = q.strip_prefix("tema").or_else(|| q.strip_prefix("theme")).map(|t| t.trim_start_matches('s').trim());
    for look in crate::theme::Look::ALL {
        let name = fold(look.name());
        let s = match theme {
            Some(t) if score(t, &name) > 0 => 900 + score(t, &name),
            None if q.len() > 2 => score(&q, &name) / 2,
            _ => 0,
        };
        if s > 0 {
            out.push((
                s,
                Found {
                    title: tf!("Tema {}", look.name()),
                    sub: String::new(),
                    icon: Ico::Glyph('\u{E790}'),
                    act: Do::Theme(look),
                },
            ));
        }
    }
    for (low, p) in &ix.apps {
        let s = rate(&q, low);
        if s > 0 {
            let used = m.st.launches.get(&p.id).copied().unwrap_or(0).min(60) as i32;
            // um app é quase sempre o que se quer: fica acima de pastas e arquivos de mesmo nome
            out.push((if paper(p) { s - 250 } else { s + APP + used * 3 }, app(p)));
        }
    }
    for (name, file, words, _) in TOOLS {
        let name = tr(name);
        let s = rate(&q, &fold(name)).max(if q.len() > 2 { rate(&q, words) - 30 } else { 0 });
        if s > 0 {
            let path = tool(file);
            let (icon, sub) = (Ico::App(wins::key("", &path)), tr("Ferramenta do Windows").into());
            out.push((s + APP - 20 + opens(&path), Found { title: name.into(), sub, icon, act: Do::Open(path) }));
        }
    }
    for w in &m.wins {
        let s = rate(&q, &fold(&w.title)).max(rate(&q, &fold(&w.app)) - 60);
        if s > 0 {
            out.push((
                s + 420,
                Found {
                    title: w.title.clone(),
                    sub: tr("Janela aberta").into(),
                    icon: Ico::App(w.key.clone()),
                    act: Do::Focus(w.hwnd),
                },
            ));
        }
    }
    for (name, uri, extra) in SETTINGS {
        let name = tr(name);
        let s = rate(&q, &fold(name)).max(if q.len() > 2 { score(&q, extra).max(score(&q, uri)) / 2 } else { 0 });
        if s > 0 {
            out.push((
                s + 250,
                Found {
                    title: name.into(),
                    sub: tr("Configurações").into(),
                    icon: Ico::Glyph('\u{E713}'),
                    act: Do::Open(format!("ms-settings:{uri}")),
                },
            ));
        }
    }
    if q.chars().count() >= 2 {
        // com um app que responde, arquivos e pastas só completam a lista
        let sure = out.iter().any(|x| x.0 >= APP + 300 && matches!(x.1.act, Do::Launch(_)));
        let mine = |h: &&Hit| h.tipo != Tipo::Programa || !has_app(&h.path, &ix.apps);
        let hits = ix.files(&q, So::Tudo, 6, opens);
        let hits = hits.iter().filter(mine).take(if sure { 3 } else { 6 });
        out.extend(hits.map(|h| (h.score - if h.tipo == Tipo::Projeto { 40 } else { 160 }, file(h))));
    }
    // o que se abriu da última vez com estas letras
    if let Some(was) = m.st.escolhas.range(q.clone()..).next().filter(|x| x.0.starts_with(&q)).map(|x| x.1) {
        for x in out.iter_mut().filter(|x| x.0 < 3000 && ident(&x.1.act).as_ref() == Some(was)) {
            x.0 += 700;
        }
    }
    out.sort_by_key(|x| std::cmp::Reverse(x.0));
    let (had, files) = (&mut Vec::new(), &mut Vec::new());
    out.retain(|x| {
        let exe = place(&x.1.act).map(|p| p.to_lowercase()).filter(|p| p.contains("\\system32\\"));
        let new = !had.contains(&x.1.act) && !exe.as_ref().is_some_and(|e| files.contains(e));
        had.push(x.1.act.clone());
        files.extend(exe);
        new
    });
    out.truncate(8);
    let mut enc = String::new();
    for b in raw.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => enc.push(b as char),
            _ => enc.push_str(&format!("%{b:02X}")),
        }
    }
    out.push((
        0,
        Found {
            title: tf!("Buscar “{}” na web", parse::clean(raw, 80)),
            sub: String::new(),
            icon: Ico::Glyph('\u{E774}'),
            act: Do::Open(format!("{}{enc}", m.cfg.busca_na_web)),
        },
    ));
    out.into_iter().map(|x| x.1).collect()
}

fn open_now(target: &str) -> bool {
    let file = HSTRING::from(target);
    let mut i = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        // a thread acaba logo depois: o Windows termina o serviço antes de devolver a vez
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut i) }.is_ok()
}

/// Abre o primeiro da lista que der certo, numa thread só dele: o Windows leva segundos para abrir
/// algumas coisas, e a interface parava junto. `fail` roda se nenhum abrir.
pub fn open(targets: Vec<String>, fail: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        crate::guarda::hold(|| {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
            if !targets.iter().any(|t| open_now(t)) {
                fail();
            }
            unsafe { CoUninitialize() };
        })
    });
}

/// Abre a pasta com o arquivo já selecionado.
pub fn reveal(path: String) {
    std::thread::spawn(move || {
        crate::guarda::hold(|| unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let id = ILCreateFromPathW(&HSTRING::from(&path));
            if !id.is_null() {
                let _ = SHOpenFolderAndSelectItems(id, None, 0);
                ILFree(Some(id));
            }
            CoUninitialize();
        })
    });
}

/// Os jeitos de abrir um app, do melhor para o último recurso.
pub fn ways(p: &Pin) -> Vec<String> {
    if steam_id(&p.id).is_some() {
        return vec![p.id.clone()];
    }
    let all = [format!("shell:AppsFolder\\{}", p.id), p.id.clone(), p.exe.clone()];
    all.into_iter().filter(|t| !t.is_empty()).collect()
}

fn remote(p: &str) -> bool {
    let p = p.trim_start().replace('/', "\\");
    p.starts_with("\\\\") || p.contains("\\\\")
}

/// O desenho pequeno quando o programa fez um só para ele (com menos detalhe, legível); senão o
/// grande, porque aí o pequeno é uma redução serrilhada dele feita pelo Windows. Quem não tem
/// ícone grande recebe um quadro com o pequeno no meio, que também difere muito.
fn pick(small: Arc<Img>, big: Option<Arc<Img>>) -> Option<Arc<Img>> {
    match big {
        Some(b) if apart(&small, &b) < 20.0 => Some(crate::gfx::shrink(&b, 96, 96)),
        _ => Some(small),
    }
}

/// Quanto os dois desenhos diferem, em média, onde há desenho (0 a 255).
fn apart(small: &Img, big: &Img) -> f32 {
    let b = crate::gfx::shrink(big, small.w, small.h);
    if b.px.len() != small.px.len() {
        return f32::MAX;
    }
    let (mut sum, mut n) = (0u32, 0u32);
    for (x, y) in small.px.chunks_exact(4).zip(b.px.chunks_exact(4)).filter(|(x, y)| x[3].max(y[3]) > 8) {
        sum += x.iter().zip(y).map(|(p, q)| u32::from(p.abs_diff(*q))).sum::<u32>();
        n += 4;
    }
    sum as f32 / n.max(1) as f32
}

/// Ícone para uma chave "aumid|exe", grande o bastante para telas em 200%.
pub fn icon(key: &str) -> Option<Arc<Img>> {
    let (id, exe) = key.split_once('|')?;
    if let Some(n) = steam_id(id) {
        let path = HSTRING::from(format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Steam App {n}"));
        let mut b = [0u16; 512];
        let mut len = size_of_val(&b) as u32;
        let (to, what) = (Some(b.as_mut_ptr().cast()), w!("DisplayIcon"));
        let how = RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY;
        if unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &path, what, how, None, to, Some(&mut len)) }.is_err() {
            return steam_icon(n);
        }
        let file = String::from_utf16_lossy(&b[..(len as usize / 2).min(b.len())]);
        let file = file.trim_end_matches('\0');
        return if file.is_empty() { None } else { icon(&format!("|{file}")) }.or_else(|| steam_icon(n));
    }
    // Olhar um ícone em \\servidor manda a credencial do Windows para lá, sem clique nenhum.
    let mut tries = Vec::new();
    if !id.is_empty() && !id.starts_with('#') && !remote(id) {
        tries.push(format!("shell:AppsFolder\\{id}"));
    }
    if !exe.is_empty() && !remote(exe) {
        tries.push(exe.to_string());
    }
    tries.iter().find_map(|t| unsafe {
        let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(t.as_str()), None).ok()?;
        let get = |n: i32| {
            let bmp = f.GetImage(SIZE { cx: n, cy: n }, SIIGBF_ICONONLY).ok()?;
            let img = from_hbitmap(bmp);
            let _ = DeleteObject(bmp.into());
            img
        };
        pick(get(48)?, get(256))
    })
}

unsafe fn from_hbitmap(b: HBITMAP) -> Option<Arc<Img>> {
    unsafe {
        let mut info = BITMAP::default();
        if GetObjectW(b.into(), size_of::<BITMAP>() as i32, Some((&raw mut info).cast())) == 0 {
            return None;
        }
        let (w, h) = (info.bmWidth, info.bmHeight.abs());
        let mut bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(None);
        let n = GetDIBits(dc, b, 0, h as u32, Some(px.as_mut_ptr().cast()), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        if n == 0 {
            return None;
        }
        if px.chunks_exact(4).all(|p| p[3] == 0) {
            px.chunks_exact_mut(4).for_each(|p| p[3] = 255); // ícone antigo, sem canal alfa
        }
        Some(Img::new(w as u32, h as u32, px))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Config, State};

    #[test]
    fn icone_grande_so_quando_e_o_mesmo_desenho() {
        let plain = |n: u32, v: u8| Img::new(n, n, vec![v; (n * n * 4) as usize]);
        assert_eq!(pick(plain(48, 200), Some(plain(256, 203))).unwrap().w, 96);
        assert_eq!(pick(plain(48, 200), Some(plain(256, 90))).unwrap().w, 48);
        assert_eq!(pick(plain(48, 200), None).unwrap().w, 48);
    }

    #[test]
    #[ignore = "lista os programas instalados que ficam sem ícone"]
    fn sem_icone() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let ix = Index::build();
        println!("{} apps", ix.apps.len());
        let mut names = std::collections::HashMap::<String, u32>::new();
        for (low, p) in &ix.apps {
            *names.entry(low.clone()).or_default() += 1;
            if icon(&wins::key(&p.id, &p.exe)).is_none() {
                println!("SEM {} | {} | {}", p.name, p.id, p.exe);
            }
        }
        // e uma folha com os que vêm de lojas de jogos
        if let Ok(to) = std::env::var("ROVY_FOLHA") {
            let g = crate::gfx::Gfx::new().unwrap();
            let games: Vec<_> = ix.apps.iter().filter(|a| a.1.id.contains("://")).collect();
            let all: Vec<_> = games.iter().filter_map(|a| icon(&wins::key(&a.1.id, &a.1.exe))).collect();
            let (w, h) = (900, 60 * (all.len() as u32).div_ceil(15));
            let px = g.offscreen(w, h, 1.0, || {
                for (i, x) in all.iter().enumerate() {
                    let (x0, y0) = ((i % 15) as f32 * 60.0, (i / 15) as f32 * 60.0);
                    g.image(x, crate::gfx::R { x: x0 + 8.0, y: y0 + 8.0, w: 44.0, h: 44.0 }, 0.0);
                }
            });
            crate::gfx::save_png(&to, w, h, &px.unwrap()).unwrap();
        }
        println!("repetidos {:?}", names.iter().filter(|n| *n.1 > 1).collect::<Vec<_>>());
    }

    #[test]
    #[ignore = "compara os ícones dos programas instalados"]
    fn folha_de_icones() {
        let Ok(to) = std::env::var("ROVY_FOLHA") else { return };
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let g = crate::gfx::Gfx::new().unwrap();
        let mut keys: Vec<String> = wins::list().into_iter().map(|w| w.key).collect();
        keys.extend(
            ["cmd.exe", "notepad.exe", "mspaint.exe", "regedit.exe"].map(|e| format!("|C:\\Windows\\System32\\{e}")),
        );
        keys.push("|C:\\Windows\\regedit.exe".into());
        keys.extend(
            std::env::var("ROVY_CHAVES")
                .unwrap_or_default()
                .split(';')
                .filter(|k| !k.is_empty())
                .map(|k| format!("|{k}")),
        );
        keys.sort();
        keys.dedup();
        let mut rows = vec![];
        for k in keys {
            let (id, exe) = k.split_once('|').unwrap();
            let t = if id.is_empty() { exe.to_string() } else { format!("shell:AppsFolder\\{id}") };
            let get = |n: i32| unsafe {
                let f: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(t.as_str()), None).ok()?;
                let b = f.GetImage(SIZE { cx: n, cy: n }, SIIGBF_ICONONLY).ok()?;
                let i = from_hbitmap(b);
                let _ = DeleteObject(b.into());
                i
            };
            if let (Some(a), Some(b)) = (get(48), get(256)) {
                println!("{:6.1} {}", apart(&a, &b), wins::stem(&t));
                rows.push((a.clone(), pick(a, Some(b)).unwrap()));
            }
        }
        let (w, h) = (rows.len() as u32 * 44 + 8, 180);
        let px = g
            .offscreen(w, h, 1.0, || {
                let at = |x: f32, y: f32, n: f32| crate::gfx::R { x, y, w: n, h: n };
                g.rect(
                    crate::gfx::R { x: 0.0, y: 0.0, w: w as f32, h: h as f32 },
                    0.0,
                    crate::theme::Col { r: 0.09, g: 0.09, b: 0.1, a: 1.0 },
                );
                for (i, (a, b)) in rows.iter().enumerate() {
                    let x = 6.0 + i as f32 * 44.0;
                    for (j, img) in [a, b].into_iter().enumerate() {
                        g.image(img, at(x, 6.0 + j as f32 * 90.0, 36.0), 0.0);
                        g.image(img, at(x, 50.0 + j as f32 * 90.0, 20.0), 0.0);
                    }
                }
            })
            .unwrap();
        crate::gfx::save_png(&to, w, h, &px).unwrap();
    }

    #[test]
    #[ignore = "mostra o que está fixado na barra deste Windows"]
    fn fixados_do_windows() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let apps = apps().unwrap();
        println!("{:?}", apps.iter().find(|a| a.1.id == FILES));
        pinned(&apps).iter().for_each(|p| println!("fixado: {p:?}"));
    }

    #[test]
    fn abrir_nao_segura_quem_pediu() {
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::time::Instant::now();
        open(vec![r"C:\nao-existe\rovy-teste.exe".into()], move || _ = tx.send(()));
        assert!(t.elapsed().as_millis() < 100);
        assert!(rx.recv_timeout(std::time::Duration::from_secs(20)).is_ok(), "e avisa quando nada abriu");
    }

    #[test]
    fn ordem_dos_resultados() {
        let pin = |n: &str| (fold(n), Pin { name: n.into(), id: n.into(), exe: String::new() });
        let ix = Index {
            pinned: vec![],
            apps: vec![pin("Bloco de Notas"), pin("Notion"), pin("Som Fácil")],
            near: Files::sample(&[("C:\\x\\notas.txt", Tipo::Documento)]),
            far: Files::sample(&[("D:\\Projetos\\Jardim", Tipo::Projeto), ("D:\\Fotos\\jardim.png", Tipo::Imagem)]),
        };
        let mut m = Model::new(Config::default(), State::default());
        let mut go = |q: &str| {
            m.search.q = q.into();
            find(&m, &ix)
        };
        assert_eq!(go("not")[0].title, "Notion");
        // um app vem antes de pasta, projeto e arquivo com o mesmo começo
        assert_eq!(go("som")[0].title, "Som Fácil");
        assert_eq!(go("task man")[0].title, "Gerenciador de Tarefas");
        assert_eq!(go("gerenciadro de tarefas")[0].title, "Gerenciador de Tarefas");
        assert_eq!(go("blocodenotas")[0].title, "Bloco de Notas", "sem os espaços também acha");
        assert!(go("not").iter().any(|f| f.title == "notas.txt"));
        m.st.escolhas.insert("nota".into(), "Bloco de Notas".into());
        let mut go = |q: &str| {
            m.search.q = q.into();
            find(&m, &ix)
        };
        assert_eq!(go("not")[0].title, "Bloco de Notas", "o que se abriu com essas letras vem na frente");
        assert_eq!(go("jardim")[0].sub, "Projeto em D:\\Projetos");
        assert_eq!(go("projetos")[0].title, "Jardim");
        assert_eq!(go("foto jardim")[0].title, "jardim.png");
        assert_eq!(go("notoin")[0].title, "Notion", "um erro de digitação não atrapalha");
        assert!(!go("zebra").iter().any(|f| f.title == "Notion"));
        assert_eq!(go("18% de 240")[0].title, "43,2");
        assert!(matches!(go("timer 10 min")[0].act, Do::Run(Command::Timer { secs: 600, .. })));
        assert!(matches!(go("tema frut")[0].act, Do::Theme(crate::theme::Look::Frutiger)));
        assert!(matches!(&go("papel de parede totoro")[0].act, Do::Walls(q) if q == "totoro"));
        assert!(remote("\\\\mau\\a.exe") && remote("//mau/a.exe") && !remote("C:\\a\\b.exe") && !remote("Chrome"));
        assert_eq!(steam_id("steam://rungameid/440"), Some(440));
        assert!(steam_id("steam://rungameid/440/../x").is_none() && steam_id("http://a").is_none());
        assert_eq!(vdf("\t\"path\"\t\t\"D:\\\\Jogos\"", "path"), Some("D:\\\\Jogos"));
        assert!(go("resolução").iter().any(|f| f.title == "Tela"));
        let last = go("a&b=c d").pop().unwrap();
        assert!(matches!(last.act, Do::Open(u) if u.ends_with("a%26b%3Dc%20d")));
    }
}
