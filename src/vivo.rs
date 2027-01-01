//! Papel de parede animado: vídeo, GIF, YouTube e sites atrás dos ícones.
//!
//! Quem toca é outro processo (`rovy --vivo`), com prioridade baixa. Um vídeo estragado ou uma
//! página que trava derruba só ele, e a memória volta inteira quando o papel é desligado. A
//! conversa é uma linha de JSON por vez; quando este lado some, o cano fecha e ele sai sozinho.

pub mod filme;
pub mod link;
pub mod motor;
pub mod palco;
pub mod teia;
pub mod x;

use crate::idioma::tr;
use crate::model::home;
use crate::services::{Msg, Out};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encaixe {
    /// Cobre a tela, cortando o que sobra.
    #[default]
    Encher,
    /// Aparece inteiro, com faixas pretas.
    Inteiro,
    Esticar,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pausa {
    /// Quando não dá para ver, ou com um jogo em tela cheia.
    #[default]
    Coberto,
    /// Com qualquer janela aberta no monitor.
    Janela,
    Nunca,
}

pub const VELOCIDADES: [u32; 6] = [25, 50, 75, 100, 150, 200];
/// 0 segue o vídeo.
pub const QUADROS: [u32; 5] = [0, 15, 24, 30, 60];
pub const QUALIDADES: [u32; 4] = [100, 75, 50, 25];

/// Um papel animado e como ele toca.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Vivo {
    /// Caminho no PC ou endereço.
    pub fonte: String,
    /// Esquerda, topo, direita e base do monitor; vazio vale para todos.
    pub monitor: Vec<i32>,
    /// Um só atravessando todos os monitores.
    pub estender: bool,
    /// 0 a 100. Começa mudo: papel de parede não assusta ninguém.
    pub volume: u32,
    /// Em %.
    pub velocidade: u32,
    pub quadros: u32,
    /// Em % do tamanho da tela.
    pub qualidade: u32,
    pub encaixe: Encaixe,
    pub pausa: Pausa,
}

impl Default for Vivo {
    fn default() -> Self {
        Vivo {
            fonte: String::new(),
            monitor: vec![],
            estender: false,
            volume: 0,
            velocidade: 100,
            quadros: 0,
            qualidade: 100,
            encaixe: Encaixe::Encher,
            pausa: Pausa::Coberto,
        }
    }
}

impl Vivo {
    /// Traz para os limites o que veio de um arquivo editado à mão.
    pub fn checked(mut self) -> Option<Vivo> {
        ler(&self.fonte).ok()?;
        self.volume = self.volume.min(100);
        self.velocidade = self.velocidade.clamp(25, 200);
        self.quadros = if self.quadros == 0 { 0 } else { self.quadros.clamp(5, 240) };
        self.qualidade = self.qualidade.clamp(20, 100);
        if self.monitor.len() != 4 {
            self.monitor.clear();
        }
        Some(self)
    }
    #[cfg(test)]
    pub fn vale(&self, tela: &[i32; 4]) -> bool {
        self.monitor.is_empty() || self.monitor == tela
    }
}

/// O que já foi usado, para voltar com um clique.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Salvo {
    pub fonte: String,
    pub nome: String,
}

/// Um canal do YouTube que a pessoa adicionou, com os vídeos mais recentes.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Canal {
    /// `UC…`: o nome com @ pode mudar, este não.
    pub id: String,
    pub nome: String,
    pub videos: Vec<Salvo>,
}

impl Canal {
    pub fn checked(mut self) -> Option<Canal> {
        self.videos.retain(|v| matches!(ler(&v.fonte), Ok(Fonte::YouTube { .. })));
        self.videos.truncate(50);
        (id_de_canal(&self.id)).then_some(self)
    }
}

pub fn id_de_canal(s: &str) -> bool {
    s.len() == 24 && s.starts_with("UC") && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
}

/// O link é de um canal? Devolve o pedaço do endereço que o identifica.
pub fn canal(s: &str) -> Option<String> {
    let s = s.trim();
    let rest = s.split_once("://").map_or(s, |x| x.1);
    let (host, path) = rest.split_once('/')?;
    let host = host.to_lowercase();
    if !matches!(host.trim_start_matches("www.").trim_start_matches("m."), "youtube.com") {
        return None;
    }
    let mut parts = path.split(['/', '?', '#']);
    let first = parts.next()?;
    let good = |x: &&str| !x.is_empty() && x.len() < 200 && !x.contains(|c: char| c.is_control() || c.is_whitespace());
    match first {
        "channel" => parts.next().filter(|x| id_de_canal(x)).map(Into::into),
        "c" | "user" => parts.next().filter(good).map(|x| format!("{first}/{}", crate::services::esc(x))),
        _ if first.len() > 1 && first.starts_with('@') => {
            // já vem codificado do navegador, ou digitado à mão com acento
            let name = &first[1..];
            let name = if name.contains('%') { name.to_string() } else { crate::services::esc(name) };
            let ok = name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.%~".contains(&b));
            (ok && name.len() < 300).then(|| format!("@{name}"))
        }
        _ => None,
    }
}

/// A lista pública de vídeos recentes que o YouTube publica para cada canal.
pub fn ler_canal(id: &str, xml: &str) -> Option<Canal> {
    let between = |s: &str, a: &str, b: &str| {
        let from = s.find(a)? + a.len();
        Some(s[from..].split_once(b)?.0.to_string())
    };
    let plain = |s: String| {
        let s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'");
        s.replace("&amp;", "&").chars().filter(|c| !c.is_control()).take(120).collect::<String>()
    };
    let (head, rest) = xml.split_once("<entry>").unwrap_or((xml, ""));
    let nome = plain(between(head, "<title>", "</title>")?);
    let videos = rest.split("<entry>").filter_map(|e| {
        let v = between(e, "<yt:videoId>", "</yt:videoId>")?;
        let nome = plain(between(e, "<title>", "</title>").unwrap_or_default());
        Some(Salvo { fonte: format!("https://www.youtube.com/watch?v={v}"), nome })
    });
    Canal { id: id.into(), nome, videos: videos.collect() }.checked()
}

#[derive(Clone, PartialEq, Debug)]
pub enum Fonte {
    Filme(PathBuf),
    Gif(PathBuf),
    /// Página, WebP ou SVG do PC: abre no navegador embutido.
    Pagina(PathBuf),
    YouTube {
        id: String,
        lista: String,
        inicio: u32,
    },
    /// Endereço que termina num arquivo de vídeo.
    FilmeWeb(String),
    /// Vídeo do PC que o Windows não soube tocar: vai pelo navegador, que traz os formatos dele.
    FilmeReserva(PathBuf),
    /// Post de uma rede: abre a página e mostra só o vídeo dela.
    Post(String),
    Site(String),
}

pub const FILMES: [&str; 10] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "mpg", "mpeg", "ts"];
pub const PAGINAS: [&str; 5] = ["html", "htm", "webp", "svg", "apng"];

/// Redes em que o que interessa é o vídeo do post, e não a página em volta.
const REDES: [&str; 13] = [
    "reddit.com",
    "redd.it",
    "tiktok.com",
    "instagram.com",
    "facebook.com",
    "fb.watch",
    "vimeo.com",
    "twitch.tv",
    "streamable.com",
    "dailymotion.com",
    "kick.com",
    "bsky.app",
    "threads.net",
];

/// Entende o que foi colado ou escolhido.
pub fn ler(s: &str) -> Result<Fonte, &'static str> {
    let s = s.trim().trim_matches('"');
    if s.len() > 2000 || s.chars().any(char::is_control) {
        return Err(tr("Esse endereço não parece certo"));
    }
    let b = s.as_bytes();
    if b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
        let p = PathBuf::from(s);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        return match ext.as_str() {
            "gif" => Ok(Fonte::Gif(p)),
            e if PAGINAS.contains(&e) => Ok(Fonte::Pagina(p)),
            "pkg" => Err(tr("As cenas .pkg só abrem no Wallpaper Engine. Os de vídeo e de página funcionam aqui")),
            "exe" | "dll" | "lnk" | "bat" | "cmd" | "ps1" | "msi" | "zip" | "rar" | "7z" | "txt" => {
                Err(tr("Esse tipo de arquivo não vira papel animado"))
            }
            // o nome é só um palpite: quem abre lê o arquivo e descobre o que ele é
            _ => Ok(Fonte::Filme(p)),
        };
    }
    // um caminho de rede (\\servidor) entregaria a senha do Windows a quem mandasse a configuração
    if s.starts_with("\\\\") || s.starts_with("//") {
        return Err(tr("Copie o arquivo para o PC primeiro"));
    }
    let url = match s.split_once("://") {
        Some(("https" | "http", _)) => s.to_string(),
        Some(_) => return Err(tr("O endereço precisa começar com https://")),
        None if s.contains('.') && !s.contains(' ') => format!("https://{s}"),
        None => return Err(tr("Cole um link ou escolha um arquivo")),
    };
    let rest = url.split_once("://").map_or("", |u| u.1);
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.to_lowercase();
    if host.is_empty() || host.contains('@') || !url.is_ascii() || url.contains([' ', '"', '<', '>', '\\']) {
        return Err(tr("Esse endereço não parece certo"));
    }
    let bare = ["www.", "m.", "music."].iter().find_map(|p| host.strip_prefix(p)).unwrap_or(&host);
    if matches!(bare, "youtube.com" | "youtu.be" | "youtube-nocookie.com") {
        return youtube(bare == "youtu.be", path).ok_or(tr("Não achei o vídeo nesse link do YouTube"));
    }
    let file = path.split(['?', '#']).next().unwrap_or("").to_lowercase();
    if ["mp4", "webm", "m4v", "mov"].iter().any(|e| file.ends_with(&format!(".{e}"))) {
        return Ok(Fonte::FilmeWeb(url));
    }
    let of = |d: &str| bare == d || bare.ends_with(&format!(".{d}"));
    let deep = path.trim_end_matches('/').contains(|c: char| c.is_ascii_alphanumeric());
    if deep && REDES.iter().chain(&x::HOSTS).any(|d| of(d)) {
        return Ok(Fonte::Post(url));
    }
    Ok(Fonte::Site(url))
}

fn youtube(short: bool, path: &str) -> Option<Fonte> {
    let path = path.split('#').next()?;
    let (way, query) = path.split_once('?').unwrap_or((path, ""));
    let get = |k: &str| query.split('&').find_map(|p| p.split_once('=').filter(|p| p.0 == k)).map(|p| p.1);
    let safe = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    let mut parts = way.split('/');
    let id = if short {
        parts.next()
    } else {
        match parts.next() {
            Some("watch") => get("v"),
            Some("shorts" | "live" | "embed" | "v") => parts.next(),
            _ => None,
        }
    };
    let id = id.filter(|i| i.len() == 11 && safe(i)).unwrap_or("").to_string();
    // vídeo aberto de dentro de uma lista: quem colou quer o vídeo
    let lista = get("list").filter(|l| id.is_empty() && l.len() < 80 && safe(l)).unwrap_or("").to_string();
    let inicio = get("t").or(get("start")).map(seconds).unwrap_or(0);
    (!id.is_empty() || !lista.is_empty()).then_some(Fonte::YouTube { id, lista, inicio })
}

/// "90", "90s" ou "1h2m3s".
fn seconds(s: &str) -> u32 {
    let (mut all, mut n) = (0u32, 0u32);
    for c in s.chars() {
        match (c.to_digit(10), c) {
            (Some(d), _) => n = n.saturating_mul(10).saturating_add(d),
            (_, 'h') => (all, n) = (all.saturating_add(n.saturating_mul(3600)), 0),
            (_, 'm') => (all, n) = (all.saturating_add(n.saturating_mul(60)), 0),
            _ => (all, n) = (all.saturating_add(n), 0),
        }
    }
    all.saturating_add(n)
}

impl Fonte {
    /// Os ajustes que esta fonte respeita: (quadros por segundo, volume exato, velocidade).
    pub fn aceita(&self) -> (bool, bool, bool) {
        match self {
            Fonte::Filme(_) => (true, true, true),
            // o arquivo já está no PC: quem toca somos nós
            f if link::vale(f).is_some_and(|u| x::post(u).is_some() || link::guardado(u).is_some()) => {
                (true, true, true)
            }
            Fonte::Gif(_) => (true, false, true),
            Fonte::YouTube { .. } | Fonte::FilmeWeb(_) | Fonte::FilmeReserva(_) | Fonte::Post(_) => (false, true, true),
            Fonte::Pagina(_) | Fonte::Site(_) => (false, true, true),
        }
    }
}

/// O que um arquivo é de verdade, pelo começo dele. O nome não conta: um GIF chamado `.mp4` é GIF.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tipo {
    Filme,
    Gif,
    /// Imagem que se mexe e que o navegador sabe tocar.
    Imagem,
    Parada,
    Pagina,
    Cena,
    Outro,
}

pub fn tipo(b: &[u8]) -> Tipo {
    let has = |w: &[u8]| b.windows(w.len()).any(|x| x == w);
    let at = |i: usize, w: &[u8]| b.get(i..i + w.len()) == Some(w);
    // MPEG-TS repete o mesmo byte a cada pacote
    let packets = |from: usize, step: usize| (0..4).all(|i| b.get(from + i * step) == Some(&0x47));
    let still = |moves: bool| if moves { Tipo::Imagem } else { Tipo::Parada };
    if at(0, b"GIF8") {
        return Tipo::Gif;
    }
    if at(0, b"\x89PNG") {
        return still(has(b"acTL"));
    }
    if at(0, b"RIFF") {
        return match b.get(8..12) {
            Some(b"AVI ") => Tipo::Filme,
            Some(b"WEBP") => still(at(12, b"VP8X") && b.get(20).is_some_and(|f| f & 2 != 0)),
            _ => Tipo::Outro,
        };
    }
    if at(4, b"ftyp") {
        return match b.get(8..12) {
            Some(b"avis") => Tipo::Imagem,
            Some(b"avif" | b"heic" | b"heix" | b"mif1") => Tipo::Parada,
            _ => Tipo::Filme,
        };
    }
    if at(0, &[0xFF, 0xD8, 0xFF]) || at(0, b"BM") {
        return Tipo::Parada;
    }
    if at(4, b"PKGV") {
        return Tipo::Cena;
    }
    let film: [&[u8]; 6] = [
        &[0x1A, 0x45, 0xDF, 0xA3], // MKV e WebM
        &[0x30, 0x26, 0xB2, 0x75], // WMV
        &[0, 0, 1, 0xBA],
        &[0, 0, 1, 0xB3],
        b"OggS",
        b"FLV\x01",
    ];
    let mov = [&b"moov"[..], b"mdat", b"wide", b"free"].iter().any(|w| at(4, w));
    if film.iter().any(|w| at(0, w)) || mov || packets(0, 188) || packets(4, 192) {
        return Tipo::Filme;
    }
    let text = String::from_utf8_lossy(b).trim_start_matches('\u{FEFF}').trim_start().to_lowercase();
    match text.starts_with('<') {
        true if text.contains("<html") || text.starts_with("<!doctype html") => Tipo::Pagina,
        true if text.contains("<svg") => Tipo::Imagem,
        _ => Tipo::Outro,
    }
}

/// Abre o arquivo e decide quem toca, corrigindo o palpite que o nome deu.
pub fn abrir(f: Fonte) -> Result<Fonte, String> {
    use std::io::Read;
    let (Fonte::Filme(p) | Fonte::Gif(p) | Fonte::Pagina(p)) = &f else { return Ok(f) };
    let mut b = vec![];
    match std::fs::File::open(p).and_then(|h| h.take(4096).read_to_end(&mut b)) {
        Ok(0) => return Err(tr("Esse arquivo está vazio").into()),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(tr("Não achei esse arquivo. Ele mudou de lugar ou foi apagado?").into());
        }
        Err(_) => return Err(tr("O Windows não deixou abrir esse arquivo").into()),
    }
    let p = p.clone();
    let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    match tipo(&b) {
        Tipo::Filme => Ok(Fonte::Filme(p)),
        Tipo::Gif => Ok(Fonte::Gif(p)),
        Tipo::Imagem | Tipo::Pagina => Ok(Fonte::Pagina(p)),
        Tipo::Parada => Err(tr("Essa imagem é parada, não tem o que animar").into()),
        Tipo::Cena => Err(tr("As cenas do Wallpaper Engine só abrem nele. Vídeo e página funcionam aqui").into()),
        // formato raro com nome de vídeo ou página: tenta assim mesmo
        Tipo::Outro if FILMES.contains(&&*ext) || PAGINAS.contains(&&*ext) => Ok(f),
        Tipo::Outro => Err(tr("Não reconheci esse arquivo como vídeo, GIF ou página").into()),
    }
}

/// Um nome para mostrar enquanto o de verdade não chega.
pub fn nome(s: &str) -> String {
    let host = |u: &str| u.split_once("://").map_or(u, |x| x.1).trim_end_matches('/').chars().take(60).collect();
    match ler(s) {
        Ok(Fonte::Filme(p) | Fonte::FilmeReserva(p) | Fonte::Gif(p) | Fonte::Pagina(p)) => {
            p.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        }
        Ok(Fonte::YouTube { .. }) => tr("Vídeo do YouTube").into(),
        Ok(Fonte::Site(u) | Fonte::Post(u) | Fonte::FilmeWeb(u)) => host(&u),
        Err(_) => String::new(),
    }
}

pub fn pasta() -> PathBuf {
    home().join("vivos")
}

/// Onde fica a imagem de um papel animado, tirada dele mesmo.
pub fn retrato(fonte: &str) -> PathBuf {
    // FNV: o nome precisa ser o mesmo amanhã e em outra versão do programa
    let h = fonte.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    pasta().join(format!("{h:016x}.png"))
}

/// A imagem do animado que está no monitor principal, se há um.
pub static PRINCIPAL: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// O que o motor conta de volta.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Conta {
    Pronto(String),
    /// Fonte e o que houve.
    Erro(String, String),
    /// A imagem nova está em `retrato(fonte)`.
    Retrato(String),
    Nome(String, String),
    /// Quanto do vídeo já chegou, em %.
    Baixando(String, u32),
}

/// Quais entradas valem em `at` depois de pôr `novo` (ou nada) ali.
pub fn encaixar(old: &[Vivo], telas: &[[i32; 4]], at: Option<[i32; 4]>, novo: Option<Vivo>) -> Vec<Vivo> {
    let Some(q) = at else { return novo.into_iter().collect() };
    // o que valia para todos passa a valer só para os outros
    let mut v: Vec<Vivo> = telas
        .iter()
        .filter(|t| **t != q)
        .filter_map(|t| {
            let e = old.iter().find(|e| e.monitor == t[..]).or(old.iter().find(|e| e.monitor.is_empty()))?;
            Some(Vivo { monitor: t.to_vec(), estender: false, ..e.clone() })
        })
        .collect();
    // e os de monitores desligados continuam guardados
    v.extend(old.iter().filter(|e| !e.monitor.is_empty() && !telas.iter().any(|t| e.monitor == t[..])).cloned());
    v.extend(novo.map(|n| Vivo { monitor: q.to_vec(), estender: false, ..n }));
    v
}

fn exists(v: &Vivo) -> bool {
    match ler(&v.fonte) {
        Ok(Fonte::Filme(p) | Fonte::Gif(p) | Fonte::Pagina(p)) => Path::new(&p).is_file(),
        Ok(_) => true,
        Err(_) => false,
    }
}

fn programa() -> std::io::Result<PathBuf> {
    #[cfg(test)]
    if let Some(p) = std::env::var_os("ROVY_EXE") {
        return Ok(p.into());
    }
    std::env::current_exe()
}

fn ligar(out: &Out) -> Option<Child> {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(programa().ok()?)
        .arg("--vivo")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0 | BELOW_NORMAL_PRIORITY_CLASS.0)
        .spawn()
        .ok()?;
    let (says, out) = (c.stdout.take()?, out.clone());
    std::thread::spawn(move || {
        let mut r = BufReader::new(says);
        let mut l = String::new();
        // uma linha sem fim não enche a memória
        while (&mut r).take(64 << 10).read_line(&mut l).is_ok_and(|n| n > 0) {
            if let Ok(m) = serde_json::from_str(&l) {
                out.send(Msg::Vivo(m));
            }
            l.clear();
        }
    });
    Some(c)
}

/// Mantém o motor de acordo com a lista: liga, avisa, religa se ele cair e desliga.
pub fn dono(rx: Receiver<Vec<Vivo>>, out: Out) {
    let mut child: Option<Child> = None;
    let mut want: Vec<Vivo> = vec![];
    let mut falls: Vec<Instant> = vec![];
    loop {
        let fresh = match rx.recv_timeout(Duration::from_secs(if want.is_empty() { 3600 } else { 2 })) {
            Ok(v) => {
                let v = rx.try_iter().last().unwrap_or(v);
                for x in v.iter().filter(|x| !want.iter().any(|w| w.fonte == x.fonte) && !exists(x)) {
                    out.send(Msg::Vivo(Conta::Erro(x.fonte.clone(), tr("O arquivo não está mais lá").into())));
                }
                let v: Vec<Vivo> = v.into_iter().filter(exists).collect();
                let fresh = v != want;
                if fresh {
                    falls.clear();
                }
                want = v;
                fresh
            }
            Err(RecvTimeoutError::Timeout) => false,
            Err(_) => break,
        };
        let dead = child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
        if dead {
            child = None;
            falls.retain(|t| t.elapsed() < Duration::from_secs(60));
            falls.push(Instant::now());
            if falls.len() == 4 {
                let who = want.first().map(|w| w.fonte.clone()).unwrap_or_default();
                out.send(Msg::Vivo(Conta::Erro(
                    who,
                    tr("O papel animado fechou sozinho várias vezes e foi pausado").into(),
                )));
            }
        }
        if want.is_empty() {
            if let Some(c) = child.take() {
                fechar(c);
            }
            continue;
        }
        let born = child.is_none() && falls.len() < 4;
        if born {
            child = ligar(&out);
        }
        if (fresh || born)
            && let Some(p) = child.as_mut().and_then(|c| c.stdin.as_mut())
            && let Ok(l) = serde_json::to_string(&want)
        {
            let _ = writeln!(p, "{l}");
            let _ = p.flush();
        }
    }
    if let Some(c) = child {
        fechar(c);
    }
}

/// Fecha o cano: ele esmaece e sai. Se não sair, é encerrado.
fn fechar(mut c: Child) {
    drop(c.stdin.take());
    let end = Instant::now() + Duration::from_secs(3);
    while Instant::now() < end {
        if !matches!(c.try_wait(), Ok(None)) {
            return;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let _ = c.kill();
    let _ = c.wait();
}

/// `rovy --escolher`: a janela de abrir arquivo num processo à parte, porque ela carrega
/// extensões do Explorer que não são nossas. Escreve o caminho escolhido.
pub fn escolher() -> i32 {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    use windows::core::*;
    let pick = || -> Result<String> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            let all = |e: &[&str]| e.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
            let any = HSTRING::from(format!("{};*.gif;{}", all(&FILMES), all(&PAGINAS)));
            let what = HSTRING::from(tr("Vídeo, GIF ou página"));
            let kind = [COMDLG_FILTERSPEC { pszName: PCWSTR(what.as_ptr()), pszSpec: PCWSTR(any.as_ptr()) }];
            d.SetFileTypes(&kind)?;
            d.SetTitle(&HSTRING::from(tr("Escolher papel animado")))?;
            d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST)?;
            d.Show(None)?;
            let p = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0.cast()));
            Ok(s)
        }
    };
    match pick() {
        Ok(p) => {
            println!("{p}");
            0
        }
        Err(_) => 1,
    }
}

/// Abre a escolha e espera. Nada se a pessoa desistiu.
pub fn pedir() -> Option<String> {
    use std::os::windows::process::CommandExt;
    let c = Command::new(std::env::current_exe().ok()?)
        .arg("--escolher")
        .stdout(Stdio::piped())
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .ok()?;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(c.id());
    }
    let o = c.wait_with_output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com o programa de verdade: `ROVY_EXE`, `ROVY_VIDEO` e `ROVY_HOME`. Aparece na área de trabalho.
    #[test]
    #[ignore]
    fn motor_liga_religa_e_fecha() {
        let Ok(file) = std::env::var("ROVY_VIDEO").and_then(|v| std::env::var("ROVY_EXE").map(|_| v)) else { return };
        let (out, news) = std::sync::mpsc::channel();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || dono(rx, Out::new(out)));
        let v = Vivo { fonte: file, pausa: Pausa::Nunca, ..Default::default() };
        let ready = || loop {
            match news.recv_timeout(Duration::from_secs(15)).expect("o motor não respondeu") {
                Msg::Vivo(Conta::Pronto(_)) => return,
                Msg::Vivo(Conta::Erro(_, e)) => panic!("{e}"),
                _ => {}
            }
        };
        let ps = |what: &str| {
            let me = std::process::id();
            let q =
                format!("Get-CimInstance Win32_Process -Filter 'ParentProcessId={me} and Name=\"rovy.exe\"' | {what}");
            let o = Command::new("powershell").args(["-NoProfile", "-Command", &q]).output().unwrap();
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        tx.send(vec![v.clone()]).unwrap();
        ready();
        ps("% { Stop-Process -Id $_.ProcessId -Force }");
        ready(); // caiu e voltou sozinho
        tx.send(vec![]).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert_eq!(ps("% ProcessId"), "", "desligado não deixa processo para trás");
        tx.send(vec![v]).unwrap();
        ready();
        drop(tx);
        t.join().unwrap();
        assert_eq!(ps("% ProcessId"), "", "fechar o Rovy fecha o motor");
    }

    #[test]
    fn canal_do_youtube() {
        let id = "UCSMOQeBJ2RAnuFungnQOxLg";
        for (s, to) in [
            ("https://www.youtube.com/@Blender/videos", Some("@Blender")),
            ("youtube.com/@Blender?si=1", Some("@Blender")),
            ("https://youtube.com/@caf\u{e9}", Some("@caf%C3%A9")),
            ("https://www.youtube.com/channel/UCSMOQeBJ2RAnuFungnQOxLg", Some(id)),
            ("https://www.youtube.com/channel/../x", None),
            ("https://www.youtube.com/watch?v=dQw4w9WgXcQ", None),
            ("https://exemplo.com/@Blender", None),
            ("https://www.youtube.com/@", None),
        ] {
            assert_eq!(canal(s).as_deref(), to, "{s}");
        }
        let xml = "<feed><title>Eu &amp; voc\u{ea}</title><entry><yt:videoId>dQw4w9WgXcQ</yt:videoId><title>Um</title></entry>\
                   <entry><yt:videoId>\"/><script></yt:videoId><title>Ruim</title></entry></feed>";
        let c = ler_canal(id, xml).unwrap();
        assert_eq!((c.nome.as_str(), c.videos.len(), c.videos[0].nome.as_str()), ("Eu & voc\u{ea}", 1, "Um"));
        assert!(ler_canal("UC../../x", xml).is_none() && ler_canal(id, "nada").is_none());
    }

    #[test]
    fn o_conteudo_manda_mais_que_o_nome() {
        use Tipo::*;
        let mut ts = vec![0u8; 800];
        (0..4).for_each(|i| ts[i * 188] = 0x47);
        let cases: [(&[u8], Tipo); 14] = [
            (b"GIF89a....", Gif),
            (b"\0\0\0\x20ftypisom", Filme),
            (b"\0\0\0\x20ftypheic", Parada),
            (b"\x1A\x45\xDF\xA3...webm", Filme),
            (b"RIFF....AVI LIST", Filme),
            (b"RIFF....WEBPVP8X\x0A\0\0\0\x02", Imagem),
            (b"RIFF....WEBPVP8 abcdefgh", Parada),
            (b"\x89PNG\r\n....IHDR....acTL", Imagem),
            (b"\x89PNG\r\n....IHDR....IDAT", Parada),
            (b"\xEF\xBB\xBF <!DOCTYPE html><p>", Pagina),
            (b"<?xml?><svg/>", Imagem),
            (b"MZ\x90\0", Outro),
            (b"", Outro),
            (&ts, Filme),
        ];
        for (b, t) in cases {
            assert_eq!(tipo(b), t, "{}", String::from_utf8_lossy(&b[..b.len().min(20)]));
        }
        let f = std::env::temp_dir().join(format!("rovy-tipo-{}.mp4", std::process::id()));
        std::fs::write(&f, b"GIF89a....").unwrap();
        assert_eq!(abrir(Fonte::Filme(f.clone())), Ok(Fonte::Gif(f.clone())));
        std::fs::remove_file(&f).unwrap();
        assert!(abrir(Fonte::Filme(f)).is_err());
    }

    #[test]
    fn entende_links_e_arquivos() {
        let yt = |id: &str, lista: &str, inicio| Ok(Fonte::YouTube { id: id.into(), lista: lista.into(), inicio });
        for u in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=1m5s",
            "youtu.be/dQw4w9WgXcQ?t=65",
            "https://m.youtube.com/shorts/dQw4w9WgXcQ?start=65s",
            "https://music.youtube.com/watch?si=x&v=dQw4w9WgXcQ&t=65#a",
        ] {
            assert_eq!(ler(u), yt("dQw4w9WgXcQ", "", 65), "{u}");
        }
        assert_eq!(ler("https://www.youtube.com/playlist?list=PL_ab-1"), yt("", "PL_ab-1", 0));
        assert_eq!(ler("https://youtu.be/dQw4w9WgXcQ?list=PL_ab-1"), yt("dQw4w9WgXcQ", "", 0));
        assert!(ler("https://www.youtube.com/@canal").is_err());
        assert_eq!(ler("\"D:\\meus videos\\Mar.MP4\""), Ok(Fonte::Filme("D:\\meus videos\\Mar.MP4".into())));
        assert!(matches!(ler("C:/a/b.gif"), Ok(Fonte::Gif(_))));
        assert!(matches!(ler("https://x.com/a.mp4?k=1"), Ok(Fonte::FilmeWeb(_))));
        for u in [
            "https://x.com/a/status/12/video/1",
            "old.reddit.com/r/a/comments/b/",
            "https://v.redd.it/abc",
            "vimeo.com/123",
        ] {
            assert!(matches!(ler(u), Ok(Fonte::Post(_))), "{u}");
        }
        assert!(matches!(ler("https://naoex.com/x.com/a"), Ok(Fonte::Site(_))), "parecido não é o mesmo");
        assert!(matches!(ler("shadertoy.com/view/abc"), Ok(Fonte::Site(u)) if u.starts_with("https://")));
    }

    #[test]
    fn recusa_o_que_e_perigoso() {
        for s in [
            "",
            "totoro",
            "\\\\servidor\\a.mp4",
            "//servidor/a.mp4",
            "file:///c:/a.html",
            "javascript:alert(1)",
            "https://a@b.com/",
            "https://a.com/\"><script>",
            "C:\\a.exe",
            "https://youtube.com/watch?v=\"onload=1",
        ] {
            assert!(ler(s).is_err(), "{s}");
        }
        assert!(ler(&format!("https://a.com/{}", "x".repeat(3000))).is_err());
        let v =
            Vivo { fonte: "a.com".into(), volume: 900, velocidade: 0, quadros: 1, qualidade: 0, ..Default::default() };
        let v = Vivo { monitor: vec![1], ..v }.checked().unwrap();
        assert!(v.volume == 100 && v.velocidade > 0 && v.quadros >= 5 && v.qualidade > 0 && v.monitor.is_empty());
    }

    #[test]
    fn um_papel_por_monitor() {
        let (a, b) = ([0, 0, 1920, 1080], [-1920, 0, 0, 1080]);
        let new = |f: &str| Vivo { fonte: f.into(), ..Default::default() };
        let all = encaixar(&[], &[a, b], None, Some(new("x.com")));
        let two = encaixar(&all, &[a, b], Some(b), Some(new("y.com")));
        let on = |v: &[Vivo], t: &[i32; 4]| v.iter().find(|e| e.vale(t)).map(|e| e.fonte.clone());
        assert_eq!((on(&two, &a), on(&two, &b)), (Some("x.com".into()), Some("y.com".into())));
        // desligar em um não mexe no outro, e o de um monitor desligado espera por ele
        let one = encaixar(&two, &[a, b], Some(a), None);
        assert_eq!((on(&one, &a), on(&one, &b)), (None, Some("y.com".into())));
        let away = encaixar(&two, &[a], Some(a), None);
        assert_eq!(on(&away, &b), Some("y.com".into()));
        assert!(encaixar(&two, &[a, b], None, None).is_empty());
    }
}
