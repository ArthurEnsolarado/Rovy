//! Papéis de parede: procurar, baixar em qualidade original e trocar com uma onda.
//!
//! Tudo que vem da internet é tratado como hostil: só saem pedidos HTTPS para os servidores
//! de `HOSTS`, sem seguir redirecionamento, com teto de tamanho; o nome do arquivo é montado
//! aqui e o tipo sai dos primeiros bytes, nunca do que o servidor disse.

use crate::acervos;
use crate::gfx::{self, Gfx, Img, R, Src, r};
use crate::idioma::tr;
use crate::model::{Antigo, home};
use crate::parse::clean;
use crate::services::{Http, Msg, Out, esc};
use crate::tf;
use crate::theme::Look;
use crate::vivo::{Canal, Salvo};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const HOSTS: [&str; 5] = ["i.ytimg.com", "wallhaven.cc", "w.wallhaven.cc", "th.wallhaven.cc", "www.bing.com"];
const MAX_FILE: u64 = 80 << 20;
const MAX_THUMB: u64 = 3 << 20;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cat {
    Tema,
    /// Vídeo, GIF, YouTube e sites: toca em `vivo`, não aqui.
    Vivos,
    Anime,
    Natureza,
    Espaco,
    Cidade,
    Jogos,
    Carros,
    Minimalista,
    Arte,
    Pinturas,
    Dia,
    Baixados,
}

impl Cat {
    pub const ALL: [Cat; 13] = [
        Cat::Tema,
        Cat::Anime,
        Cat::Natureza,
        Cat::Espaco,
        Cat::Cidade,
        Cat::Jogos,
        Cat::Carros,
        Cat::Minimalista,
        Cat::Arte,
        Cat::Pinturas,
        Cat::Dia,
        Cat::Baixados,
        Cat::Vivos,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Cat::Tema => "Do tema",
            Cat::Vivos => "Animados",
            Cat::Anime => "Anime",
            Cat::Natureza => "Natureza",
            Cat::Espaco => "Espaço",
            Cat::Cidade => "Cidade",
            Cat::Jogos => "Jogos",
            Cat::Carros => "Carros",
            Cat::Minimalista => "Minimalista",
            Cat::Arte => "Arte digital",
            Cat::Pinturas => "Pinturas",
            Cat::Dia => "Foto do dia",
            Cat::Baixados => "Baixados",
        }
    }
    /// Só o acervo do Wallhaven aceita filtro de cor.
    pub fn tints(self) -> bool {
        !matches!(self, Cat::Tema | Cat::Vivos | Cat::Dia | Cat::Baixados)
    }
}

/// (busca, categorias do Wallhaven: geral/anime/pessoas, cor)
type Query = (&'static str, &'static str, &'static str);

fn for_look(l: Look) -> [Query; 4] {
    match l {
        Look::Aero => [
            ("aurora", "110", ""),
            ("blue abstract", "100", ""),
            ("sky", "010", "0099cc"),
            ("windows vista", "110", ""),
        ],
        Look::Frutiger => [
            ("frutiger aero", "110", ""),
            ("grass sky", "100", ""),
            ("bubbles", "110", ""),
            ("landscape", "010", "77cc33"),
        ],
        Look::Escuro => [
            ("black minimalism", "100", ""),
            ("dark", "010", "000000"),
            ("night city", "110", ""),
            ("minimalism", "010", "000000"),
        ],
        Look::Claro => [
            ("minimalism", "100", "ffffff"),
            ("white background", "010", ""),
            ("clouds", "100", "ffffff"),
            ("architecture", "100", "ffffff"),
        ],
        Look::Luna => {
            [("windows xp", "110", ""), ("meadow", "110", ""), ("field", "010", ""), ("hills", "100", "77cc33")]
        }
        Look::Terminal => {
            [("matrix", "110", ""), ("hacking", "110", ""), ("green", "100", "336600"), ("cyberpunk", "010", "")]
        }
        Look::Instrumento => {
            [("sunset", "100", ""), ("sunset", "010", ""), ("firewatch", "110", ""), ("mountains sunset", "100", "")]
        }
        Look::Liquido => [
            ("colorful abstract", "100", ""),
            ("gradient", "110", ""),
            ("macos", "110", ""),
            ("waves colorful", "100", ""),
        ],
        Look::Sombra => {
            [("dark abstract", "100", ""), ("smoke", "100", ""), ("dark nature", "100", ""), ("night rain", "110", "")]
        }
        Look::Preto => {
            [("amoled", "110", ""), ("eclipse", "110", ""), ("black background", "010", ""), ("black", "100", "000000")]
        }
        Look::Classico => {
            [("windows 95", "110", ""), ("pixel art", "110", ""), ("retro computer", "110", ""), ("8 bit", "110", "")]
        }
        Look::Neon => {
            [("synthwave", "110", ""), ("vaporwave", "110", ""), ("neon city", "110", ""), ("outrun", "110", "")]
        }
        Look::Nordico => {
            [("aurora borealis", "100", ""), ("fjord", "100", ""), ("foggy mountains", "100", ""), ("nord", "110", "")]
        }
        Look::Sakura => {
            [("cherry blossom", "110", ""), ("sakura", "010", ""), ("japan spring", "100", ""), ("pink sky", "010", "")]
        }
        Look::Cafe => {
            [("coffee", "110", ""), ("cozy", "110", ""), ("autumn forest", "100", ""), ("library", "110", "")]
        }
        Look::Papel => {
            [("ukiyo-e", "110", ""), ("ink painting", "110", ""), ("engraving", "100", ""), ("map", "100", "")]
        }
    }
}

/// Cor do tema, dentro da paleta fixa que o Wallhaven aceita.
fn tint(l: Look) -> &'static str {
    match l {
        Look::Aero => "0099cc",
        Look::Frutiger => "66cccc",
        Look::Escuro => "000000",
        Look::Claro => "ffffff",
        Look::Luna => "0066cc",
        Look::Terminal => "336600",
        Look::Instrumento => "ff9900",
        Look::Liquido => "66cccc",
        Look::Sombra | Look::Preto => "000000",
        Look::Classico => "0099cc",
        Look::Neon => "993399",
        Look::Nordico => "424153",
        Look::Sakura => "ea4c88",
        Look::Cafe => "663300",
        Look::Papel => "ffffcc",
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum From {
    Net { thumb: String, full: String },
    File(PathBuf),
}

impl Default for From {
    fn default() -> Self {
        From::File(PathBuf::new())
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wall {
    /// Só letras minúsculas, números, `-` e `_`: vira nome de arquivo.
    pub id: String,
    pub from: From,
    pub size: (u32, u32),
    pub about: String,
}

#[derive(Clone)]
pub struct Find {
    pub cat: Cat,
    pub look: Look,
    pub q: String,
    pub tint: bool,
    pub page: u32,
    pub gen_: u64,
    /// Os animados já usados, para a aba deles.
    pub vivos: Vec<Salvo>,
    /// Em vez deles, os vídeos deste canal do YouTube.
    pub canal: Option<String>,
    /// Dos baixados, só estes.
    pub so: Option<HashSet<String>>,
}

/// Em que tela o papel entra.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Onde {
    /// O papel inteiro em cada monitor.
    #[default]
    Todos,
    /// Só no monitor com este retângulo (esquerda, topo, direita, base).
    Um([i32; 4]),
    /// Uma imagem só atravessando todos.
    Estender,
}

pub enum PaperCmd {
    Use(Wall, Onde, bool),
    Back(Vec<Antigo>, bool),
}

/// A busca mais nova. As antigas param assim que notam.
pub static LATEST: AtomicU64 = AtomicU64::new(0);

pub fn folder() -> PathBuf {
    home().join("papeis")
}

/// O endereço é HTTPS e de um servidor conhecido?
pub fn allowed(url: &str) -> bool {
    url.len() < 600
        && url.bytes().all(|b| b.is_ascii_graphic() && b != b'\\')
        && url
            .strip_prefix("https://")
            .and_then(|u| u.split_once('/'))
            .is_some_and(|(host, _)| HOSTS.contains(&host) || acervos::HOSTS.contains(&host))
}

fn safe_id(s: &str) -> bool {
    (1..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

/// Tipo do arquivo pelos primeiros bytes.
pub fn sniff(b: &[u8]) -> Option<&'static str> {
    if b.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("jpg")
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else {
        None
    }
}

fn parse_wallhaven(v: &Value) -> Option<(Vec<Wall>, bool)> {
    let list = v["data"].as_array()?;
    let out = list
        .iter()
        .take(64)
        .filter_map(|d| {
            let id = d["id"].as_str()?.to_ascii_lowercase();
            let (full, thumb) = (d["path"].as_str()?, d["thumbs"]["large"].as_str()?);
            // o filtro já vai no pedido; aqui confere de novo
            if d["purity"].as_str()? != "sfw" || !safe_id(&id) || !allowed(full) || !allowed(thumb) {
                return None;
            }
            let side = |k: &str| d[k].as_u64().filter(|n| (1..=40_000).contains(n)).map(|n| n as u32);
            Some(Wall {
                id: format!("wallhaven-{id}"),
                from: From::Net { thumb: thumb.into(), full: full.into() },
                size: (side("dimension_x")?, side("dimension_y")?),
                about: String::new(),
            })
        })
        .collect();
    let (page, last) = (v["meta"]["current_page"].as_u64()?, v["meta"]["last_page"].as_u64()?);
    Some((out, page < last))
}

fn parse_bing(v: &Value) -> Vec<Wall> {
    let list = v["images"].as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .take(16)
        .filter_map(|d| {
            let base = d["urlbase"].as_str()?;
            let name = base.strip_prefix("/th?id=OHR.")?;
            let id = format!("bing-{}", name.to_ascii_lowercase());
            let full = format!("https://www.bing.com{base}_UHD.jpg");
            (safe_id(&id) && allowed(&full)).then(|| Wall {
                id,
                from: From::Net { thumb: format!("{full}&w=400&h=225&c=4&rs=1"), full },
                size: (3840, 2160),
                about: clean(d["copyright"].as_str().unwrap_or(""), 160),
            })
        })
        .collect()
}

fn wallhaven(
    h: &Http,
    q: &str,
    cats: &str,
    color: &str,
    sort: &str,
    page: u32,
) -> std::result::Result<(Vec<Wall>, bool), String> {
    let mut u = format!(
        "https://wallhaven.cc/api/v1/search?q={}&categories={cats}&purity=100&atleast=1920x1080&ratios=landscape&sorting={sort}&page={page}",
        esc(q)
    );
    if !color.is_empty() {
        u.push_str("&colors=");
        u.push_str(color);
    }
    let t = h.text(&u).map_err(|e| {
        if e.ends_with("429") {
            tr("Muitas buscas seguidas. Espere um minuto.").into()
        } else {
            format!("Wallhaven: {e}")
        }
    })?;
    serde_json::from_str(&t)
        .ok()
        .and_then(|v| parse_wallhaven(&v))
        .ok_or_else(|| tr("O Wallhaven mandou uma resposta estranha").into())
}

pub fn megas(b: u64) -> String {
    let m = b as f64 / f64::from(1 << 20);
    if m < 10.0 { format!("{m:.1} MB").replace('.', crate::idioma::ponto()) } else { format!("{m:.0} MB") }
}

/// O mesmo papel tem um nome na busca e outro no disco: isto tira a diferença.
pub fn chave(id: &str) -> &str {
    let s = id.strip_prefix("local:").unwrap_or(id);
    s.strip_suffix(".jpg").or(s.strip_suffix(".jpeg")).or(s.strip_suffix(".png")).unwrap_or(s)
}

/// Assunto dos papéis achados por palavra.
pub const BUSCAS: &str = "Buscas";
const OUTROS: &str = "Outros";

/// O assunto como aparece na tela: por dentro ele é sempre o nome em português.
pub fn rotulo(s: &str) -> &str {
    // o que não é dos nossos fica como está
    let mut all = Cat::ALL.iter().map(|c| c.name()).chain([BUSCAS, OUTROS]);
    match all.find(|n| *n == s) {
        Some(n) => tr(n),
        None => s,
    }
}

/// Em que assunto fica um papel baixado: o de quando foi escolhido ou, antes disso, o do acervo.
pub fn assunto<'a>(known: &'a BTreeMap<String, (String, String)>, key: &str) -> &'a str {
    if let Some(k) = known.get(key) {
        return &k.0;
    }
    match key.split('-').next().unwrap_or("") {
        "bing" => Cat::Dia.name(),
        "nasa" => Cat::Espaco.name(),
        "danbooru" => Cat::Anime.name(),
        "museu" => Cat::Pinturas.name(),
        _ => OUTROS,
    }
}

/// O que está em cada monitor e o que já foi baixado.
pub struct Agora {
    /// Retângulo, papel parado (vazio se não é dos nossos) e a miniatura.
    pub telas: Vec<([i32; 4], String, Option<Arc<Img>>)>,
    pub baixados: HashSet<String>,
    pub bytes: u64,
}

/// `vivos`: os animados ligados, que cobrem o papel parado.
pub fn agora(vivos: Vec<crate::vivo::Vivo>, out: Out) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let files = || std::fs::read_dir(folder()).into_iter().flatten().flatten();
        let bytes = files().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum();
        let baixados = local().iter().map(|w| chave(&w.id).to_string()).collect();
        let d = unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) };
        let ours = folder().to_string_lossy().to_lowercase();
        let telas = d.map(|d| monitors(&d)).unwrap_or_default().into_iter().map(|m| {
            let rc = [m.rc.left, m.rc.top, m.rc.right, m.rc.bottom];
            let on = vivos.iter().find(|v| v.monitor == rc).or(vivos.iter().find(|v| v.monitor.is_empty()));
            let file = on.map_or(m.papel.clone(), |v| crate::vivo::retrato(&v.fonte).to_string_lossy().into_owned());
            let name = m.papel.rsplit('\\').next().unwrap_or("");
            let id = if m.papel.to_lowercase().starts_with(&ours) { chave(name).to_string() } else { String::new() };
            (rc, id, local_file(&file).then(|| gfx::decode_cover(Src::Path(&file), 320, 180).ok()).flatten())
        });
        out.send(Msg::WallNow(Agora { telas: telas.collect(), baixados, bytes }));
    });
}

/// Manda um papel baixado para a Lixeira. Só sai arquivo da nossa pasta.
pub fn apagar(w: &Wall) -> bool {
    let From::File(p) = &w.from else { return false };
    if p.parent() != Some(&folder()) {
        return false;
    }
    let from: Vec<u16> = p.to_string_lossy().encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    unsafe { SHFileOperationW(&mut op) == 0 && !op.fAnyOperationsAborted.as_bool() }
}

fn local() -> Vec<Wall> {
    let mut v: Vec<_> = std::fs::read_dir(folder())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            if !matches!(ext.as_str(), "jpg" | "jpeg" | "png") || !e.file_type().ok()?.is_file() {
                return None;
            }
            let at = e.metadata().and_then(|m| m.modified()).ok()?;
            let id = format!("local:{}", p.file_name()?.to_string_lossy());
            let about = megas(e.metadata().map_or(0, |m| m.len()));
            Some((at, Wall { id, from: From::File(p), size: (0, 0), about }))
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter().map(|x| x.1).take(600).collect()
}

pub fn vivo(s: &Salvo) -> Wall {
    let name = if s.nome.is_empty() { crate::vivo::nome(&s.fonte) } else { s.nome.clone() };
    let from = From::File(crate::vivo::retrato(&s.fonte));
    Wall { id: s.fonte.clone(), from, size: (0, 0), about: name }
}

fn canal(h: &Http, what: &str) -> std::result::Result<Canal, String> {
    let id = if crate::vivo::id_de_canal(what) {
        what.to_string()
    } else {
        let t = h.text(&format!("https://www.youtube.com/{what}")).map_err(|e| match e.ends_with("404") {
            true => tr("Não achei esse canal no YouTube").into(),
            false => format!("YouTube: {e}"),
        })?;
        let id = ["\"externalId\":\"", "youtube.com/channel/"].iter().find_map(|k| t.split_once(k)?.1.get(..24));
        id.filter(|i| crate::vivo::id_de_canal(i)).ok_or(tr("Não achei esse canal no YouTube"))?.to_string()
    };
    let t = h.text(&format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}"));
    let t = t.map_err(|e| tf!("Lista do canal: {}", e))?;
    crate::vivo::ler_canal(&id, &t).ok_or_else(|| tr("O YouTube mandou uma resposta estranha").into())
}

/// Os vídeos de um canal, com a miniatura do próprio YouTube.
pub fn do_canal(c: &Canal) -> Vec<Wall> {
    let of = |s: &Salvo| {
        let id = s.fonte.rsplit('=').next().unwrap_or("");
        let from = From::Net { thumb: format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg"), full: String::new() };
        Wall { id: s.fonte.clone(), from, size: (0, 0), about: s.nome.clone() }
    };
    c.videos.iter().map(of).collect()
}

/// Uma página de resultados: (papéis, tem mais).
pub fn find(h: &Http, f: &Find) -> std::result::Result<(Vec<Wall>, bool), String> {
    let color = if f.tint && f.cat.tints() { tint(f.look) } else { "" };
    if !f.q.is_empty() {
        return by_word(h, &f.q, f.page);
    }
    let (q, cats) = match f.cat {
        Cat::Baixados => {
            let mut all = local();
            all.retain(|w| f.so.as_ref().is_none_or(|s| s.contains(chave(&w.id))));
            return Ok((all, false));
        }
        Cat::Vivos => return Ok((f.vivos.iter().map(vivo).collect(), false)),
        Cat::Dia => {
            let get = |i| {
                h.json(&format!(
                    "https://www.bing.com/HPImageArchive.aspx?format=js&idx={i}&n=8&mkt={}",
                    crate::idioma::regiao()
                ))
                .map(|v| parse_bing(&v))
            };
            let mut v = get(0).ok_or(tr("Não deu para falar com o Bing"))?;
            for w in get(7).unwrap_or_default() {
                if !v.contains(&w) {
                    v.push(w);
                }
            }
            return Ok((v, false));
        }
        Cat::Tema => {
            // quatro buscas ao mesmo tempo, intercaladas para a primeira tela já ter variedade
            let got: Vec<_> = std::thread::scope(|s| {
                let t: Vec<_> = for_look(f.look)
                    .into_iter()
                    .map(|(q, cats, color)| s.spawn(move || wallhaven(h, q, cats, color, "favorites", f.page)))
                    .collect();
                t.into_iter().map(|t| t.join().unwrap_or_else(|_| Err(tr("A busca falhou").into()))).collect()
            });
            if let Some(Err(e)) = got.iter().find(|_| got.iter().all(|g| g.is_err())) {
                return Err(e.clone());
            }
            let lists: Vec<_> = got.into_iter().flatten().collect();
            let more = lists.iter().any(|l| l.1);
            let mut out: Vec<Wall> = Vec::new();
            for i in 0..64 {
                for w in lists.iter().filter_map(|l| l.0.get(i)) {
                    if !out.iter().any(|o| o.id == w.id) {
                        out.push(w.clone());
                    }
                }
            }
            return Ok((out, more));
        }
        Cat::Anime => ("anime", "010"),
        Cat::Natureza => ("nature", "100"),
        Cat::Espaco => ("space", "110"),
        Cat::Cidade => ("city", "110"),
        Cat::Jogos => ("video games", "110"),
        Cat::Carros => ("car", "110"),
        Cat::Minimalista => ("minimalism", "110"),
        Cat::Arte => ("digital art", "110"),
        Cat::Pinturas => ("painting", "100"),
    };
    // só o Wallhaven filtra por cor; sem filtro, os outros acervos entram na roda
    let (first, more) = std::thread::scope(|s| {
        let more = s.spawn(|| if color.is_empty() { acervos::by_cat(h, f.cat, f.page) } else { vec![] });
        (wallhaven(h, q, cats, color, "favorites", f.page), more.join().unwrap_or_default())
    });
    let first = match first {
        Err(_) if !more.is_empty() => (more, true),
        Err(e) => return Err(e),
        Ok((v, next)) => (acervos::weave(vec![v, more]), next),
    };
    if first.0.is_empty() && f.page == 1 && !color.is_empty() {
        return wallhaven(h, q, cats, "", "favorites", 1);
    }
    Ok(first)
}

/// A busca em todos os acervos. A palavra sai em inglês, que é como eles etiquetam.
fn by_word(h: &Http, q: &str, page: u32) -> std::result::Result<(Vec<Wall>, bool), String> {
    let q = &acervos::english(q);
    let (a, b) = std::thread::scope(|s| {
        let b = s.spawn(|| acervos::by_word(h, q, page));
        (wallhaven(h, q, "110", "", "relevance", page), b.join().unwrap_or_default())
    });
    match a {
        Err(_) if !b.is_empty() => Ok((b, true)),
        Err(e) => Err(e),
        Ok((v, more)) => Ok((acervos::weave(vec![v, b]), more)),
    }
}

/// Resultado demais para ser erro de digitação.
const BASTA: usize = 6;

fn thumb(h: &Http, w: &Wall) -> Option<Arc<Img>> {
    match &w.from {
        From::File(p) => gfx::decode(Src::Path(&p.to_string_lossy()), 320).ok(),
        From::Net { thumb, .. } => {
            let b = h.bytes(thumb, MAX_THUMB, 20, |_| {}).ok()?;
            sniff(&b)?;
            gfx::decode(Src::Bytes(&b), 320).ok()
        }
    }
}

/// Claridade média, de 0 a 255.
fn claro(i: &Img) -> u32 {
    let (s, n) =
        i.px.chunks_exact(4)
            .step_by(7)
            .fold((0u32, 0u32), |(s, n), p| (s + (u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2])) / 4, n + 1));
    s / n.max(1)
}

/// O desenho da imagem em 64 bits: onde clareia da esquerda para a direita. A mesma arte em outra
/// cor dá quase o mesmo número. Nada para imagem lisa demais, em que tudo pareceria igual.
fn desenho(i: &Img) -> Option<u64> {
    let cell = |cx: u32, cy: u32| {
        let (x0, x1, y0, y1) = (cx * i.w / 9, (cx + 1) * i.w / 9, cy * i.h / 8, (cy + 1) * i.h / 8);
        let (mut s, mut n) = (0u32, 0u32);
        for y in (y0..y1).step_by(2) {
            for x in (x0..x1).step_by(2) {
                let p = &i.px[((y * i.w + x) * 4) as usize..][..3];
                (s, n) = (s + u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2]), n + 4);
            }
        }
        s / n.max(1)
    };
    let mut bits = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            bits = bits << 1 | u64::from(cell(x + 1, y) > cell(x, y) + 3);
        }
    }
    (bits.count_ones() >= 10).then_some(bits)
}

/// Serve para esta aba? Sai o repetido e, em "Do tema", o claro no tema escuro e o contrário.
fn serve(f: &Find, i: &Img, seen: &mut Vec<u64>) -> bool {
    let l = claro(i);
    let wrong = match f.look {
        Look::Escuro | Look::Terminal | Look::Sombra | Look::Preto | Look::Cafe => l > 120,
        Look::Claro | Look::Sakura | Look::Papel => l < 110,
        _ => false,
    };
    if f.cat == Cat::Tema && f.q.is_empty() && wrong {
        return false;
    }
    let Some(d) = desenho(i) else { return true };
    let twin = seen.iter().any(|s| (s ^ d).count_ones() <= 6);
    seen.push(d);
    !twin
}

/// Procura e vai mandando as miniaturas conforme chegam.
pub fn finder(rx: Receiver<Find>, out: Out) {
    let h = Http::new();
    let mut seen: Vec<u64> = vec![];
    while let Ok(f) = rx.recv() {
        let f = rx.try_iter().last().unwrap_or(f);
        let stale = || LATEST.load(Relaxed) != f.gen_;
        if stale() {
            continue;
        }
        let got = match &f.canal {
            Some(c) => canal(&h, c).map(|c| {
                let v = do_canal(&c);
                out.send(Msg::Canal(f.gen_, c));
                (v, false)
            }),
            None => {
                let got = find(&h, &f);
                // quase nada: pode ter sido o dedo. Tenta a palavra conhecida mais próxima
                let few = matches!(&got, Ok((v, _)) if v.len() < BASTA) && f.page == 1;
                match acervos::fix(&f.q).filter(|_| few && !stale()) {
                    Some(q) => match by_word(&h, &q, 1) {
                        Ok(v) if v.0.len() >= BASTA => {
                            out.send(Msg::Corrigido(f.gen_, q));
                            Ok(v)
                        }
                        _ => got,
                    },
                    None => got,
                }
            }
        };
        // da internet, cada punhado só aparece depois de conferido: nada some nem pula na tela
        let net = f.canal.is_none() && (!f.q.is_empty() || !matches!(f.cat, Cat::Vivos | Cat::Baixados));
        if let (true, Ok((v, more))) = (net, &got) {
            if f.page == 1 {
                seen.clear();
            }
            for part in v.chunks(16) {
                let imgs: Vec<_> = std::thread::scope(|s| {
                    let t: Vec<_> = part
                        .iter()
                        .map(|w| {
                            s.spawn(|| {
                                unsafe {
                                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                                }
                                if stale() { None } else { thumb(&h, w) }
                            })
                        })
                        .collect();
                    t.into_iter().map(|t| t.join().unwrap_or(None)).collect()
                });
                if stale() {
                    break;
                }
                let both = part.iter().cloned().zip(imgs);
                let good = both.filter(|(_, i)| i.as_ref().is_none_or(|i| serve(&f, i, &mut seen)));
                out.send(Msg::WallBit(f.gen_, good.collect()));
            }
            out.send(Msg::Walls(f.gen_, Ok((vec![], *more && !v.is_empty()))));
            continue;
        }
        let list = match got {
            Ok((v, more)) => {
                out.send(Msg::Walls(f.gen_, Ok((v.clone(), more))));
                v
            }
            Err(e) => {
                out.send(Msg::Walls(f.gen_, Err(e)));
                continue;
            }
        };
        let next = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    }
                    while let Some(w) = list.get(next.fetch_add(1, Relaxed)) {
                        if stale() {
                            break;
                        }
                        out.send(Msg::Thumb(f.gen_, w.id.clone(), thumb(&h, w)));
                    }
                });
            }
        });
    }
}

/// Etiquetas do Wallhaven para imagem gerada: "AI art", "Midjourney" e "Stable Diffusion".
const IA: [u64; 3] = [133_451, 137_348, 137_548];

/// O papel está etiquetado como feito por IA? A busca do Wallhaven já os esconde; isto confere de
/// novo antes de baixar. O Danbooru é conferido na própria busca.
fn de_ia(h: &Http, id: &str) -> bool {
    let Some(id) = id.strip_prefix("wallhaven-") else { return false };
    let Some(v) = h.json(&format!("https://wallhaven.cc/api/v1/w/{id}")) else { return false };
    let tags = v["data"]["tags"].as_array().map(Vec::as_slice).unwrap_or_default();
    tags.iter().filter_map(|t| t["id"].as_u64()).any(|t| IA.contains(&t))
}

/// Arquivo do papel no disco, baixando se preciso. O nome nunca vem do servidor.
fn fetch(h: &Http, w: &Wall, mut tell: impl FnMut(f32)) -> std::result::Result<PathBuf, String> {
    let dir = folder();
    std::fs::create_dir_all(&dir).map_err(|_| tr("Não deu para criar a pasta de papéis"))?;
    match &w.from {
        From::File(p) => Ok(p.clone()),
        From::Net { full, .. } => {
            if !safe_id(&w.id) {
                return Err(tr("Nome de papel inválido").into());
            }
            if let Some(p) = ["jpg", "png"].iter().map(|e| dir.join(format!("{}.{e}", w.id))).find(|p| p.is_file()) {
                return Ok(p);
            }
            if de_ia(h, &w.id) {
                return Err(tr("Esse está marcado como feito por IA. Escolha outro").into());
            }
            tell(0.0); // só daqui em diante é download
            let b = h.bytes(full, MAX_FILE, 240, tell)?;
            let ext = sniff(&b).ok_or(tr("O servidor não mandou uma imagem"))?;
            // Só vira arquivo o que o Windows consegue abrir de verdade.
            gfx::decode(Src::Bytes(&b), 64).map_err(|_| tr("A imagem veio estragada"))?;
            let (tmp, p) = (dir.join(format!("{}.baixando", w.id)), dir.join(format!("{}.{ext}", w.id)));
            std::fs::write(&tmp, &b).and_then(|_| std::fs::rename(&tmp, &p)).map_err(|_| {
                let _ = std::fs::remove_file(&tmp);
                tr("Não deu para gravar o papel (disco cheio?)")
            })?;
            Ok(p)
        }
    }
}

pub fn changer(rx: Receiver<PaperCmd>, out: Out) {
    let h = Http::new();
    while let Ok(c) = rx.recv() {
        // cliques seguidos: só o último interessa
        let done = match rx.try_iter().last().unwrap_or(c) {
            PaperCmd::Use(w, at, motion) => {
                let mut last = -1.0;
                fetch(&h, &w, |f| {
                    if f - last >= 0.02 {
                        last = f;
                        out.send(Msg::WallBusy(w.id.clone(), f));
                    }
                })
                .and_then(|p| {
                    let p = p.to_string_lossy();
                    let new = plan(&p, at)?;
                    let r = change(&new, at == Onde::Estender, motion, &out);
                    sweep();
                    r
                })
                .map(|_| w.id)
            }
            PaperCmd::Back(old, motion) => change(&collapse(&old), false, motion, &out).map(|_| String::new()),
        };
        out.send(Msg::WallDone(done));
    }
}

// ---------------------------------------------------------------- a troca

unsafe fn take(p: PWSTR) -> String {
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        s
    }
}

struct Mon {
    id: String,
    rc: RECT,
    papel: String,
}

fn monitors(d: &IDesktopWallpaper) -> Vec<Mon> {
    unsafe {
        (0..d.GetMonitorDevicePathCount().unwrap_or(0))
            .filter_map(|i| {
                let id = take(d.GetMonitorDevicePathAt(i).ok()?);
                let k = HSTRING::from(id.as_str());
                let rc = d.GetMonitorRECT(&k).ok().filter(|r| r.right > r.left && r.bottom > r.top)?;
                let papel = d.GetWallpaper(&k).map(|p| take(p)).unwrap_or_default();
                Some(Mon { id, rc, papel })
            })
            .collect()
    }
}

/// O papel do monitor principal, onde fica a barra.
pub fn on_main_monitor() -> Option<String> {
    let d: IDesktopWallpaper = unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.ok()?;
    monitors(&d).into_iter().find(|m| (m.rc.left, m.rc.top) == (0, 0)).map(|m| m.papel).filter(|p| local_file(p))
}

/// O papel antigo, igual em todos os monitores, vira uma troca só: vale até com monitores trocados.
/// Só para a lista inteira: numa troca de um monitor, isto a espalharia para os outros.
fn collapse(v: &[Antigo]) -> Vec<Antigo> {
    match v {
        [a, rest @ ..] if rest.iter().all(|b| b.papel == a.papel) => {
            vec![Antigo { monitor: String::new(), papel: a.papel.clone() }]
        }
        _ => v.to_vec(),
    }
}

/// Caminho local e existente. Um endereço de rede (`\\servidor\...`) entregaria a senha do
/// Windows a quem mandasse uma configuração pronta, então não passa.
fn local_file(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && std::path::Path::new(p).is_file()
}

/// Quem fica com qual arquivo. Imagem bem mais larga que a tela o Windows espalha por todos os
/// monitores por conta própria, mesmo em "Preencher": recortada antes, cada um mostra a sua.
fn plan(p: &str, at: Onde) -> std::result::Result<Vec<Antigo>, String> {
    let all = || vec![Antigo { monitor: String::new(), papel: p.into() }];
    let mons = unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) }
        .map(|d| monitors(&d))
        .map_err(|_| tr("O Windows não deixou trocar o papel de parede"))?;
    if at == Onde::Estender || mons.len() < 2 {
        return Ok(all());
    }
    let cut = |i: usize, p: &str| trim(p, &mons[i].rc, i);
    let mine = |i: usize, p: &str| Antigo { monitor: mons[i].id.clone(), papel: cut(i, p).unwrap_or(p.into()) };
    if let Onde::Um(q) = at {
        let hit = mons.iter().position(|m| [m.rc.left, m.rc.top, m.rc.right, m.rc.bottom] == q);
        let hit = hit.ok_or(tr("Esse monitor não está mais ligado"))?;
        // os outros ficam como estão, a menos que mostrassem um pedaço de uma imagem larga
        return Ok((0..mons.len())
            .filter_map(|i| {
                if i == hit { Some(mine(i, p)) } else { cut(i, &mons[i].papel).map(|_| mine(i, &mons[i].papel)) }
            })
            .collect());
    }
    if (0..mons.len()).any(|i| cut(i, p).is_some()) {
        return Ok((0..mons.len()).map(|i| mine(i, p)).collect());
    }
    Ok(all())
}

/// Uma cópia no formato do monitor, se a imagem for larga demais para ele.
fn trim(p: &str, rc: &RECT, i: usize) -> Option<String> {
    let (w, h) = ((rc.right - rc.left) as u32, (rc.bottom - rc.top) as u32);
    let stem = std::path::Path::new(p).file_stem()?.to_string_lossy().into_owned();
    if !local_file(p) || stem.starts_with("recorte-") {
        return None;
    }
    let img = gfx::decode_cover(Src::Path(p), w, h).ok()?;
    if img.w as f32 / img.h as f32 <= w as f32 / h as f32 * 1.2 {
        return None;
    }
    let to = home().join(format!("recorte-{i}-{w}x{h}-{stem}.png"));
    if !to.is_file() {
        let part = window(&img, (w, h), (0, 0, w, h));
        gfx::save_png(&to.to_string_lossy(), part.w, part.h, &part.px).ok()?;
    }
    Some(to.to_string_lossy().into())
}

/// O pedaço de `img` que cai em `at` (x, y, largura, altura) quando ela cobre uma área `all`.
fn window(img: &Img, all: (u32, u32), at: (u32, u32, u32, u32)) -> Arc<Img> {
    let k = (img.w as f32 / all.0 as f32).min(img.h as f32 / all.1 as f32);
    let (x0, y0) = ((img.w as f32 - all.0 as f32 * k) / 2.0, (img.h as f32 - all.1 as f32 * k) / 2.0);
    let (w, h) = (((at.2 as f32 * k) as u32).clamp(1, img.w), ((at.3 as f32 * k) as u32).clamp(1, img.h));
    let x = ((x0 + at.0 as f32 * k) as u32).min(img.w - w) as usize;
    let y = ((y0 + at.1 as f32 * k) as u32).min(img.h - h) as usize;
    let (row, w4) = (img.w as usize * 4, w as usize * 4);
    let mut px = Vec::with_capacity(w4 * h as usize);
    for j in y..y + h as usize {
        px.extend_from_slice(&img.px[j * row + x * 4..][..w4]);
    }
    Img::new(w, h, px)
}

/// Apaga os recortes que nenhum monitor usa mais.
fn sweep() {
    let Ok(d) = (unsafe { CoCreateInstance::<_, IDesktopWallpaper>(&DesktopWallpaper, None, CLSCTX_ALL) }) else {
        return;
    };
    let used: Vec<String> = monitors(&d).into_iter().map(|m| m.papel.to_lowercase()).collect();
    for f in std::fs::read_dir(home()).into_iter().flatten().flatten() {
        let ours = f.file_name().to_string_lossy().starts_with("recorte-");
        if ours && !used.contains(&f.path().to_string_lossy().to_lowercase()) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

fn change(new: &[Antigo], span: bool, motion: bool, out: &Out) -> std::result::Result<(), String> {
    let no = |_| tr("O Windows não deixou trocar o papel de parede").to_string();
    unsafe {
        let d: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).map_err(no)?;
        let mons = monitors(&d);
        let before: Vec<Antigo> =
            mons.iter().map(|m| Antigo { monitor: m.id.clone(), papel: m.papel.clone() }).collect();
        if !new.iter().any(|n| local_file(&n.papel)) {
            return Err(tr("O papel de parede antigo não está mais lá").into());
        }
        out.send(Msg::WallBefore(before));
        let pick = |m: &Mon| {
            new.iter().find(|n| n.monitor == m.id).or(new.iter().find(|n| n.monitor.is_empty())).map(|n| &n.papel)
        };
        let set = || -> Result<()> {
            let _ = d.SetPosition(if span { DWPOS_SPAN } else { DWPOS_FILL });
            for n in new.iter().filter(|n| local_file(&n.papel)) {
                let (id, path) = (HSTRING::from(n.monitor.as_str()), HSTRING::from(n.papel.as_str()));
                if n.monitor.is_empty() {
                    d.SetWallpaper(PCWSTR::null(), &path)?;
                } else {
                    let _ = d.SetWallpaper(&id, &path); // um monitor desligado não impede os outros
                }
            }
            Ok(())
        };
        let mut set_done = None;
        if motion {
            let edge = |f: fn(&RECT) -> i32| mons.iter().map(move |m| f(&m.rc));
            let (x0, y0) = (edge(|r| r.left).min().unwrap_or(0), edge(|r| r.top).min().unwrap_or(0));
            let (x1, y1) = (edge(|r| r.right).max().unwrap_or(0), edge(|r| r.bottom).max().unwrap_or(0));
            let all = ((x1 - x0) as u32, (y1 - y0) as u32);
            let was = d.GetPosition().is_ok_and(|p| p == DWPOS_SPAN);
            let load = |p: &str, m: &Mon, span: bool| {
                let (w, h) = ((m.rc.right - m.rc.left) as u32, (m.rc.bottom - m.rc.top) as u32);
                let img = local_file(p).then(|| {
                    if !span {
                        return gfx::decode_cover(Src::Path(p), w, h).ok();
                    }
                    let whole = gfx::decode_cover(Src::Path(p), all.0, all.1).ok()?;
                    Some(window(&whole, all, ((m.rc.left - x0) as u32, (m.rc.top - y0) as u32, w, h)))
                });
                let img = img.flatten();
                img.unwrap_or_else(|| {
                    let c = d.GetBackgroundColor().unwrap_or_default().0;
                    Img::new(1, 1, vec![(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])
                })
            };
            let scene: Vec<_> = mons
                .iter()
                .map(|m| {
                    let new = pick(m).map(String::as_str).unwrap_or(&m.papel);
                    (m.rc, load(&m.papel, m, was), load(new, m, span))
                })
                .collect();
            // Sem a onda a troca acontece do mesmo jeito, só que seca.
            let _ = wave(&scene, || set_done = Some(set()));
        }
        set_done.unwrap_or_else(set).map_err(no)
    }
}

const WAVE: f32 = 0.70;
/// O Windows esmaece a troca dele por baixo: a nossa janela espera isso acabar.
const HOLD: f32 = 1.5;

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Quem hospeda a onda: (janela-mãe, irmã que fica acima). Assim ela passa atrás dos ícones.
pub fn host() -> Option<(HWND, Option<HWND>)> {
    unsafe {
        let pm = FindWindowW(w!("Progman"), None).ok()?;
        let _ = SendMessageTimeoutW(pm, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_ABORTIFHUNG, 500, None);
        if let Ok(icons) = FindWindowExW(Some(pm), None, w!("SHELLDLL_DefView"), None) {
            return Some((pm, Some(icons)));
        }
        let mut top = None;
        while let Ok(w) = FindWindowExW(None, top, w!("WorkerW"), None) {
            if FindWindowExW(Some(w), None, w!("SHELLDLL_DefView"), None).is_ok() {
                return FindWindowExW(None, Some(w), w!("WorkerW"), None).ok().map(|b| (b, None));
            }
            top = Some(w);
        }
        None
    }
}

/// Toca a onda sobre a área de trabalho. `begin` roda com o papel antigo já cobrindo tudo.
fn wave(scene: &[(RECT, Arc<Img>, Arc<Img>)], begin: impl FnOnce()) -> Result<()> {
    unsafe {
        let (parent, above) = host().ok_or(E_FAIL)?;
        let x0 = scene.iter().map(|s| s.0.left).min().ok_or(E_FAIL)?;
        let y0 = scene.iter().map(|s| s.0.top).min().ok_or(E_FAIL)?;
        let (x1, y1) = (scene.iter().map(|s| s.0.right).max(), scene.iter().map(|s| s.0.bottom).max());
        let (w, h) = (x1.unwrap_or(x0) - x0, y1.unwrap_or(y0) - y0);
        let inst = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(plain),
            hInstance: inst.into(),
            lpszClassName: w!("RovyOnda"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT;
        let win =
            CreateWindowExW(ex, w!("RovyOnda"), None, WS_POPUP, x0, y0, w, h, None, None, Some(inst.into()), None)?;
        let done = (|| -> Result<()> {
            let g = Gfx::new()?;
            let mut t = g.target(win, w as u32, h as u32)?;
            SetWindowLongPtrW(win, GWL_STYLE, WS_CHILD.0 as isize);
            SetParent(win, Some(parent))?;
            let mut at = POINT { x: x0, y: y0 };
            let _ = ScreenToClient(parent, &mut at);
            SetWindowPos(win, Some(above.unwrap_or(HWND_TOP)), at.x, at.y, w, h, SWP_NOACTIVATE)?;
            let parts: Vec<(R, &Img, &Img)> = scene
                .iter()
                .map(|(rc, a, b)| {
                    let q = r(
                        (rc.left - x0) as f32,
                        (rc.top - y0) as f32,
                        (rc.right - rc.left) as f32,
                        (rc.bottom - rc.top) as f32,
                    );
                    (q, &**a, &**b)
                })
                .collect();
            let mut frame = |t01: f32| g.paint(&mut t, w as u32, h as u32, 1.0, || wave_frame(&g, &parts, t01));
            frame(0.0)?;
            let _ = ShowWindow(win, SW_SHOWNOACTIVATE);
            let _ = DwmFlush();
            begin();
            let start = Instant::now();
            loop {
                let s = start.elapsed().as_secs_f32();
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                if s < WAVE + 0.05 {
                    frame(s / WAVE)?;
                    let _ = DwmFlush();
                } else if s < HOLD {
                    std::thread::sleep(Duration::from_millis(15));
                } else {
                    return Ok(());
                }
            }
        })();
        let _ = DestroyWindow(win);
        done
    }
}

/// Um quadro da onda, `t` de 0 (papel antigo) a 1 (papel novo).
pub fn wave_frame(g: &Gfx, parts: &[(R, &Img, &Img)], t: f32) {
    let (w, h) = parts.iter().fold((1f32, 1f32), |a, p| (a.0.max(p.0.right()), a.1.max(p.0.bottom())));
    let t = t.clamp(0.0, 1.0);
    let ease = if t < 0.5 { 2.0 * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(2) / 2.0 };
    // sobe da esquerda de baixo para a direita de cima
    let (dx, dy) = (0.88f32, -0.475f32);
    let (nx, ny) = (-dy, dx);
    let amp = h * 0.045;
    let along = |x: f32, y: f32| x * dx + y * dy;
    let ends = [along(0.0, 0.0), along(w, 0.0), along(0.0, h), along(w, h)];
    let lo = ends.iter().copied().fold(f32::MAX, f32::min) - amp * 5.0;
    let hi = ends.iter().copied().fold(f32::MIN, f32::max) + amp * 5.0;
    let front = lo + (hi - lo) * ease;
    let far = w + h;
    // tudo que já ficou para trás de uma crista em `at`
    let swept = |at: f32, phase: f32| -> Vec<(f32, f32)> {
        let n = (far * 2.0 / 14.0) as i32;
        let mut v: Vec<(f32, f32)> = (0..=n)
            .map(|i| {
                let s = i as f32 * 14.0 - far;
                let k = std::f32::consts::TAU / (h * 0.42);
                let d = at + amp * (s * k + phase).sin() + amp * 0.35 * (s * k * 2.3 - phase * 1.4).sin();
                (dx * d + nx * s, dy * d + ny * s)
            })
            .collect();
        for s in [far, -far] {
            let d = lo - far;
            v.push((dx * d + nx * s, dy * d + ny * s));
        }
        v
    };
    let phase = t * 5.0;
    let layers = [
        (swept(front + amp * 3.0, phase + 1.9), 0.30),
        (swept(front + amp * 1.5, phase + 0.8), 0.55),
        (swept(front, phase), 1.0),
    ];
    for (rc, old, new) in parts {
        g.clip(*rc, || {
            if t < 1.0 {
                g.image(old, *rc, 0.0);
                if t > 0.0 {
                    for (path, a) in &layers {
                        g.fade(*a, || g.poly(path, new, *rc));
                    }
                }
            } else {
                g.image(new, *rc, 0.0);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mexe no papel de parede de verdade por um instante e devolve.
    #[test]
    #[ignore = "troca o papel do segundo monitor e desfaz"]
    fn seletor_muda_um_monitor_so() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let Ok(to) = std::env::var("ROVY_PAPEL") else { return };
        let d: IDesktopWallpaper = unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.unwrap();
        let old = monitors(&d);
        assert!(old.len() > 1 && local_file(&to) && old.iter().all(|m| m.papel != to));
        let (tx, _rx) = std::sync::mpsc::channel();
        let out = Out::new(tx);
        let rc = old[1].rc;
        let at = Onde::Um([rc.left, rc.top, rc.right, rc.bottom]);
        let done = plan(&to, at).and_then(|n| change(&n, false, false, &out));
        std::thread::sleep(Duration::from_millis(700));
        let new = monitors(&d);
        for m in &old {
            unsafe { d.SetWallpaper(&HSTRING::from(m.id.as_str()), &HSTRING::from(m.papel.as_str())) }.unwrap();
        }
        let back = monitors(&d);
        println!(
            "trocou {done:?}; primeiro igual: {}; segundo novo: {}",
            new[0].papel == old[0].papel,
            new[1].papel != old[1].papel
        );
        assert!(done.is_ok() && new[0].papel == old[0].papel && new[1].papel != old[1].papel);
        assert!(old.iter().zip(&back).all(|(a, b)| a.papel == b.papel));
    }

    #[test]
    fn imagem_larga_ganha_um_recorte_e_a_normal_nao() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let dir = std::env::temp_dir().join(format!("rovy-teste-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |n: &str, w: u32, h: u32| {
            let p = dir.join(n).to_string_lossy().into_owned();
            gfx::save_png(&p, w, h, &vec![255; (w * h * 4) as usize]).unwrap();
            p
        };
        let (wide, plain) = (file("larga.png", 640, 180), file("comum.png", 320, 180));
        let rc = RECT { left: 0, top: 0, right: 64, bottom: 36 };
        let cut = trim(&wide, &rc, 99).expect("recorte");
        let img = gfx::decode_cover(Src::Path(&cut), 64, 36).unwrap();
        assert!((img.w as f32 / img.h as f32 - 64.0 / 36.0).abs() < 0.1, "{}x{}", img.w, img.h);
        assert_eq!(trim(&plain, &rc, 99), None);
        assert_eq!(trim(&cut, &rc, 99), None); // recorte não vira recorte de novo
        std::fs::remove_file(cut).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn imagem_estendida_continua_de_um_monitor_no_outro() {
        // 8x2: cada coluna tem a sua cor
        let px: Vec<u8> = (0..16u32).flat_map(|i| [(i % 8) as u8, 0, 0, 255]).collect();
        let img = Img::new(8, 2, px);
        let part = |x| window(&img, (4, 1), (x, 0, 2, 1));
        let first = |i: &Img| (i.w, i.h, i.px[0]);
        assert_eq!((first(&part(0)), first(&part(2))), ((4, 2, 0), (4, 2, 4)));
        // larga demais para uma tela 2x1: fica o meio
        assert_eq!(first(&window(&img, (2, 1), (0, 0, 2, 1))), (4, 2, 2));
        // medidas absurdas não leem fora da imagem
        window(&img, (1, 9000), (4000, 4000, 1, 9000));
    }

    #[test]
    fn so_sai_para_servidor_conhecido() {
        assert!(allowed("https://w.wallhaven.cc/full/28/wallhaven-281d5y.png"));
        for u in [
            "http://w.wallhaven.cc/a.png",
            "https://w.wallhaven.cc@mau.com/a.png",
            "https://w.wallhaven.cc.mau.com/a.png",
            "https://w.wallhaven.cc:8080/a.png",
            "https://mau.com/w.wallhaven.cc/a.png",
            "https://mau.com\\@w.wallhaven.cc/a.png",
            "https://w.wallhaven.cc/a.png\r\nHost: x",
            "file:///C:/Windows/win.ini",
            "\\\\mau.com\\a.png",
            "https://127.0.0.1/a.png",
            "",
        ] {
            assert!(!allowed(u), "{u}");
        }
    }

    fn item(id: &str, path: &str, purity: &str) -> Value {
        serde_json::json!({"id": id, "path": path, "purity": purity, "dimension_x": 1920, "dimension_y": 1080,
            "thumbs": {"large": "https://th.wallhaven.cc/lg/28/281d5y.jpg"}})
    }

    #[test]
    fn resposta_hostil_do_acervo_e_descartada() {
        let good = "https://w.wallhaven.cc/full/a.png";
        let v = serde_json::json!({"data": [
            item("281d5y", good, "sfw"),
            item("..\\..\\Startup\\x", good, "sfw"),
            item("../../x", good, "sfw"),
            item("con:x", good, "sfw"),
            item("", good, "sfw"),
            item(&"a".repeat(5000), good, "sfw"),
            item("abc", "https://mau.com/a.exe", "sfw"),
            item("abc", good, "nsfw"),
            {"id": 7}, null, []
        ], "meta": {"current_page": 1, "last_page": 9}});
        let (w, more) = parse_wallhaven(&v).unwrap();
        assert_eq!(w.iter().map(|w| w.id.as_str()).collect::<Vec<_>>(), ["wallhaven-281d5y"]);
        assert!(more);
        for v in [Value::Null, serde_json::json!({"data": 3}), serde_json::json!([])] {
            assert!(parse_wallhaven(&v).is_none());
            assert!(parse_bing(&v).is_empty());
        }
        let b = serde_json::json!({"images": [
            {"urlbase": "/th?id=OHR.Pokljuka_PT-BR2740772995", "copyright": "Foto"},
            {"urlbase": "@mau.com/th?id=OHR.x"}, {"urlbase": "/th?id=OHR./../../x"}]});
        assert_eq!(parse_bing(&b).len(), 1);
    }

    #[test]
    #[ignore = "usa a internet"]
    fn descobrir_de_verdade() {
        let h = Http::new();
        for (cat, look) in [(Cat::Tema, Look::Escuro), (Cat::Tema, Look::Claro), (Cat::Anime, Look::Escuro)] {
            let f = Find {
                cat,
                look,
                q: String::new(),
                tint: false,
                page: 1,
                gen_: 1,
                vivos: vec![],
                canal: None,
                so: None,
            };
            let t0 = std::time::Instant::now();
            let v = find(&h, &f).unwrap().0;
            let next = AtomicUsize::new(0);
            let imgs = std::sync::Mutex::new(vec![]);
            std::thread::scope(|s| {
                for _ in 0..8 {
                    s.spawn(|| {
                        unsafe {
                            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                        }
                        while let Some(w) = v.get(next.fetch_add(1, Relaxed)) {
                            imgs.lock().unwrap().extend(thumb(&h, w));
                        }
                    });
                }
            });
            let imgs = imgs.into_inner().unwrap();
            let mut seen = vec![];
            let kept = imgs.iter().filter(|i| serve(&f, i, &mut seen)).count();
            let near: Vec<u32> = (0..seen.len())
                .flat_map(|a| (0..a).map(move |b| (a, b)))
                .map(|(a, b)| (seen[a] ^ seen[b]).count_ones())
                .filter(|d| *d < 14)
                .collect();
            println!(
                "{cat:?} {look:?}: {kept} de {} (miniaturas {}), perto {near:?}, {:?}",
                v.len(),
                imgs.len(),
                t0.elapsed()
            );
            assert!(kept * 2 > imgs.len(), "o filtro não pode esvaziar a aba");
        }
    }

    #[test]
    #[ignore = "usa a Lixeira; precisa de ROVY_HOME numa pasta de teste"]
    fn apagar_manda_para_a_lixeira() {
        assert!(std::env::var_os("ROVY_HOME").is_some());
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        std::fs::create_dir_all(folder()).unwrap();
        let p = folder().join("rovy-teste-lixeira.png");
        gfx::save_png(&p.to_string_lossy(), 32, 18, &[90; 32 * 18 * 4]).unwrap();
        let v = local();
        assert_eq!((v.len(), chave(&v[0].id)), (1, "rovy-teste-lixeira"));
        assert!(apagar(&v[0]) && !p.exists() && local().is_empty());
    }

    #[test]
    fn repetido_e_tom_errado_saem() {
        let img = |f: &dyn Fn(u32, u32) -> u8| {
            let px = (0..320 * 180).flat_map(|i| [f(i % 320, i / 320), f(i % 320, i / 320), f(i % 320, i / 320), 255]);
            Img::new(320, 180, px.collect())
        };
        let find = |cat| Find {
            cat,
            look: Look::Escuro,
            q: String::new(),
            tint: false,
            page: 1,
            gen_: 1,
            vivos: vec![],
            canal: None,
            so: None,
        };
        let (a, dim) = (
            img(&|x, y| ((x / 20 * 37 + y / 30 * 91) % 200) as u8),
            img(&|x, y| ((x / 20 * 37 + y / 30 * 91) % 200 / 2) as u8),
        );
        let (white, black) = (img(&|_, _| 250), img(&|_, _| 5));
        let mut seen = vec![];
        let f = find(Cat::Anime);
        assert!(serve(&f, &a, &mut seen) && !serve(&f, &dim, &mut seen), "a mesma arte mais escura é repetida");
        assert!(serve(&f, &black, &mut seen) && serve(&f, &black, &mut seen), "lisa não dá para comparar");
        assert!(serve(&f, &white, &mut seen) && !serve(&find(Cat::Tema), &white, &mut seen));
        let night = img(&|x, y| ((x / 25 * 53 + y / 18 * 29) % 90) as u8);
        assert!(serve(&find(Cat::Tema), &night, &mut seen));
        assert_eq!((chave("local:wallhaven-a1.jpg"), chave("wallhaven-a1")), ("wallhaven-a1", "wallhaven-a1"));
        let away = Wall { from: From::File("C:/Windows/win.ini".into()), ..Wall::default() };
        assert!(!apagar(&away), "só apaga da nossa pasta");
    }

    #[test]
    fn papel_igual_em_todos_vira_um() {
        let a = |m: &str, p: &str| Antigo { monitor: m.into(), papel: p.into() };
        assert_eq!(collapse(&[a("1", "x"), a("2", "x")]), [a("", "x")]);
        assert_eq!(collapse(&[a("1", "x"), a("2", "y")]).len(), 2);
        assert!(collapse(&[]).is_empty());
    }

    #[test]
    fn tipo_vem_dos_bytes() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nxx"), Some("png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("jpg"));
        for b in [&b"MZ\x90"[..], b"<html>", b"", b"<svg", b"GIF89a", b"PK\x03\x04"] {
            assert_eq!(sniff(b), None);
        }
        assert!(!local_file("\\\\mau.com\\c\\a.png") && !local_file("a.png") && !local_file(""));
    }

    /// Usa a internet: `cargo test -- --ignored`
    #[test]
    #[ignore = "internet"]
    fn canal_de_verdade() {
        let h = Http::new();
        let c = canal(&h, "@BlenderOfficial").unwrap();
        let v = do_canal(&c);
        assert!(!c.nome.is_empty() && v.len() > 3, "{c:?}");
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        assert!(thumb(&h, &v[0]).is_some());
        assert!(canal(&h, "@essecanalnaoexiste-rovy-000").is_err());
    }

    #[test]
    #[ignore]
    fn acervo_de_verdade() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let h = Http::new();
        let ask = |cat, look| {
            find(
                &h,
                &Find {
                    cat,
                    look,
                    q: String::new(),
                    tint: true,
                    page: 1,
                    gen_: 0,
                    vivos: vec![],
                    canal: None,
                    so: None,
                },
            )
            .expect(cat_name(cat))
            .0
        };
        fn cat_name(c: Cat) -> &'static str {
            c.name()
        }
        for l in Look::ALL {
            let v = ask(Cat::Tema, l);
            assert!(v.len() > 40, "{l:?}: só {}", v.len());
            std::thread::sleep(Duration::from_millis(400));
        }
        let day = ask(Cat::Dia, Look::Aero);
        assert!(day.len() > 8);
        let v = ask(Cat::Anime, Look::Aero);
        assert!(v.iter().all(|w| w.size.0 >= 1920));
        assert!(thumb(&h, &v[0]).is_some() && thumb(&h, &day[0]).is_some());
        let From::Net { full, .. } = &v[0].from else { panic!() };
        let mut seen = 0.0;
        let b = h.bytes(full, MAX_FILE, 60, |f| seen = f).expect("arquivo original");
        assert!(sniff(&b).is_some() && b.len() > 200_000 && seen > 0.9);
        assert!(h.bytes(full, 1000, 60, |_| {}).is_err(), "teto de tamanho");
        assert!(h.bytes("https://example.com/", 1000, 20, |_| {}).is_err(), "fora da lista");
    }
}
