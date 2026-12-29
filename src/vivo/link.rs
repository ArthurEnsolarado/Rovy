//! De qualquer link para o arquivo de vídeo que há nele, no maior tamanho que o site oferece.
//!
//! Lê a página como texto, sem rodar nada dela, junta os endereços de vídeo que ela mesma declara,
//! pergunta o tamanho de cada um e guarda o maior. O que só aparece com a página rodando fica para
//! o navegador embutido.

use super::x::{self, Aviso};
use super::{Fonte, Tipo, pasta, tipo};
use crate::services::Http;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};

const MAX: u64 = 400 << 20;
const TIPOS: [&str; 3] = ["mp4", "webm", "gif"];

/// Links em que não havia arquivo: vão direto para o navegador até o motor fechar.
static NADA: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn sem_nada(url: &str) {
    if let Ok(mut n) = NADA.lock() {
        n.get_or_insert_default().insert(url.into());
    }
}

/// Pode ter sido só a internet: a próxima tentativa procura outra vez.
pub fn de_novo(url: &str) {
    if let Ok(mut n) = NADA.lock() {
        n.get_or_insert_default().remove(url);
    }
}

/// O endereço, se vale procurar um arquivo nele. A capa de um site é o próprio site.
pub fn vale(f: &Fonte) -> Option<&str> {
    let u = match f {
        Fonte::Post(u) | Fonte::FilmeWeb(u) => u,
        Fonte::Site(u) if fundo(u) => u,
        _ => return None,
    };
    let known = NADA.lock().is_ok_and(|n| n.as_ref().is_some_and(|n| n.contains(u)));
    (!known && u.starts_with("https://")).then_some(u)
}

/// Aponta para algo dentro do site?
pub fn fundo(u: &str) -> bool {
    let path = u.split_once("://").and_then(|x| x.1.split_once('/')).map_or("", |x| x.1);
    path.split('#').next().unwrap_or("").contains(|c: char| c.is_ascii_alphanumeric())
}

fn base(url: &str) -> PathBuf {
    let h = url.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    pasta().join("x").join(format!("link-{h:016x}"))
}

pub fn guardado(url: &str) -> Option<PathBuf> {
    if let Some((id, n)) = x::post(url) {
        return Some(x::arquivo(&id, n)).filter(|p| p.is_file());
    }
    TIPOS.iter().map(|e| base(url).with_extension(e)).find(|p| p.is_file())
}

pub fn esquecer(url: &str) {
    x::esquecer(url);
    for e in TIPOS {
        let _ = std::fs::remove_file(base(url).with_extension(e));
    }
}

pub fn buscar(url: &str) -> Receiver<Aviso> {
    if let Some((id, n)) = x::post(url) {
        return x::buscar(id, n);
    }
    let (tx, rx) = channel();
    let url = url.to_string();
    std::thread::spawn(move || {
        let got = pegar(&Http::new(), &url, |f| tx.send(Aviso::Vai(f)).is_ok());
        let _ = tx.send(Aviso::Fim(got));
    });
    rx
}

fn pegar(h: &Http, url: &str, mut tell: impl FnMut(f32) -> bool) -> Option<PathBuf> {
    // há páginas com nome de vídeo: se o arquivo não for um, ela é lida como página
    let named = matches!(super::ler(url), Ok(Fonte::FilmeWeb(_)));
    named.then(|| tentar(h, url, true, &mut tell)).flatten().or_else(|| tentar(h, url, false, &mut tell))
}

fn tentar(h: &Http, url: &str, direct: bool, tell: &mut impl FnMut(f32) -> bool) -> Option<PathBuf> {
    // o servidor de vídeos de muitos sites só atende quem vem do próprio site
    let from = if direct { casa(url) } else { url.to_string() };
    let all = if direct { vec![url.to_string()] } else { achar(&h.pagina(url, 4 << 20).ok()?, url) };
    // um só não tem com quem comparar. Dois por vez: servidor apressado recusa mais que isso
    let mut sizes = vec![None; all.len()];
    for (us, to) in all.chunks(2).zip(sizes.chunks_mut(2)).filter(|_| all.len() > 1) {
        std::thread::scope(|s| {
            for (u, n) in us.iter().zip(to) {
                s.spawn(|| *n = insistir(|| h.tamanho(u, &from)));
            }
        });
    }
    let known = sizes.iter().all(Option::is_some);
    let mut order: Vec<_> = all.into_iter().zip(sizes).filter(|(_, n)| n.is_none_or(|n| n <= MAX)).collect();
    // vídeo antes de GIF; entre iguais, o maior arquivo é o de melhor qualidade
    order.sort_by_key(|(u, n)| {
        let (n, p) = (n.unwrap_or(0), if u.contains("original") { 9999 } else { u64::from(altura(u)) });
        (gif(u), std::cmp::Reverse(if known { (n, p) } else { (p, n) }))
    });
    for (u, _) in order.into_iter().take(3) {
        let tmp = base(url).with_extension("novo");
        if insistir(|| h.arquivo_de(&u, &from, &tmp, MAX, &mut *tell).ok()).is_none() {
            continue;
        }
        let mut b = vec![];
        let read = std::fs::File::open(&tmp)
            .and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 4096), &mut b));
        let ext = match read.map(|_| tipo(&b)) {
            Ok(Tipo::Filme) if b.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) => "webm",
            Ok(Tipo::Filme) => "mp4",
            Ok(Tipo::Gif) => "gif",
            _ => {
                let _ = std::fs::remove_file(&tmp); // página de aviso no lugar do vídeo
                continue;
            }
        };
        let to = base(url).with_extension(ext);
        if std::fs::rename(&tmp, &to).is_ok() {
            x::faxina(&to);
            return Some(to);
        }
    }
    None
}

/// Tenta até três vezes, com uma folga cada vez maior.
fn insistir<T>(mut f: impl FnMut() -> Option<T>) -> Option<T> {
    (0..3).find_map(|i| {
        std::thread::sleep(std::time::Duration::from_millis(500 * i));
        f()
    })
}

/// `https://videos.site.com/a.mp4` vem de `https://site.com/`.
pub fn casa(url: &str) -> String {
    let host = url.split_once("://").map_or("", |x| x.1).split('/').next().unwrap_or("");
    let parts: Vec<&str> = host.split('.').collect();
    // "site.com.br" tem três pedaços
    let n = if parts.len() > 2 && parts[parts.len() - 2].len() <= 3 { 3 } else { 2 };
    format!("https://{}/", parts[parts.len().saturating_sub(n)..].join("."))
}

fn sem_busca(u: &str) -> String {
    u.split(['?', '#']).next().unwrap_or("").to_lowercase()
}
fn gif(u: &str) -> bool {
    sem_busca(u).ends_with(".gif")
}
fn filme(u: &str) -> bool {
    let u = sem_busca(u);
    ["mp4", "webm", "m4v", "mov"].iter().any(|e| u.trim_end_matches('/').ends_with(&format!(".{e}")))
}

/// "…/1080p/…" ou "…_720p.mp4".
fn altura(u: &str) -> u32 {
    let b = u.as_bytes();
    let at = |i: usize| {
        let from = (0..i).rev().take_while(|j| b[*j].is_ascii_digit()).last()?;
        u[from..i].parse().ok().filter(|n| (100..5000).contains(n))
    };
    (0..b.len()).filter(|i| b[*i] == b'p').filter_map(at).max().unwrap_or(0)
}

/// Endereço completo, só HTTPS e só de um servidor com nome público.
fn juntar(page: &str, u: &str) -> Option<String> {
    let u = u.trim().replace("\\u0026", "&").replace("\\/", "/").replace("&amp;", "&");
    let (host, path) = page.split_once("://")?.1.split_once('/')?;
    let path = path.split(['?', '#']).next()?;
    let full = if let Some(r) = u.strip_prefix("http://").or(u.strip_prefix("https://")).or(u.strip_prefix("//")) {
        format!("https://{r}")
    } else if u.contains(':') && !u.starts_with(['/', '.']) {
        return None; // blob:, data: e afins
    } else if u.starts_with('/') {
        format!("https://{host}{u}")
    } else {
        format!("https://{host}/{}{u}", path.rfind('/').map_or("", |i| &path[..=i]))
    };
    let full = full.replace(' ', "%20");
    let to = full[8..].split(['/', '?', '#']).next()?.to_lowercase();
    let public = to.contains('.')
        && to.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
        && to.rsplit('.').next()?.starts_with(|c: char| c.is_ascii_alphabetic())
        && ![".local", ".internal", ".lan", ".localhost"].iter().any(|d| to.ends_with(d));
    let clean = full.len() < 1500 && full.bytes().all(|b| b.is_ascii_graphic() && !b"\"<>\\".contains(&b));
    (public && clean).then_some(full)
}

/// O valor de um atributo dentro de uma etiqueta.
fn valor<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let low = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = low[from..].find(name).map(|i| i + from) {
        from = i + name.len();
        let rest = tag[from..].trim_start();
        let starts = low[..i].ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'');
        let Some(v) = rest.strip_prefix('=').filter(|_| starts).map(str::trim_start) else { continue };
        return match v.chars().next()? {
            q @ ('"' | '\'') => v[1..].split(q).next(),
            _ => v.split(|c: char| c.is_whitespace() || c == '>').next(),
        };
    }
    None
}

/// Os endereços de vídeo desta página, sem repetir. Primeiro o que ela declara como o conteúdo dela;
/// os soltos no meio do código só valem quando não há mais nada.
fn achar(html: &str, page: &str) -> Vec<String> {
    let (mut sure, mut maybe): (Vec<String>, Vec<String>) = (vec![], vec![]);
    let (mut films, mut inside) = (0, false);
    for (i, _) in html.match_indices('<') {
        let rest = &html[i + 1..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = (&rest[..end], &rest[end + 1..]);
        let name = tag.split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_ascii_lowercase();
        // Danbooru e parentes dizem o original aqui
        if let Some(u) = valor(tag, "data-file-url").filter(|u| filme(u) || gif(u)) {
            // os outros posts da lista trazem o mesmo atributo
            if name != "article" {
                sure.extend(juntar(page, u));
            }
        }
        match &*name {
            "video" => {
                films += 1;
                inside = true;
                if films == 1 {
                    sure.extend(valor(tag, "src").and_then(|u| juntar(page, u)).filter(|u| !lista(u)));
                }
            }
            "source" if films == 1 && inside => {
                sure.extend(valor(tag, "src").and_then(|u| juntar(page, u)).filter(|u| !lista(u)));
            }
            "meta" => {
                let key = valor(tag, "property").or(valor(tag, "name")).unwrap_or("").to_ascii_lowercase();
                let u = valor(tag, "content").unwrap_or("");
                let film = key.starts_with("og:video") || key == "twitter:player:stream";
                if film && filme(u) || key == "og:image" && gif(u) {
                    sure.extend(juntar(page, u));
                }
            }
            "a" | "button" => {
                let Some(u) = valor(tag, "href").or(valor(tag, "data-src")).filter(|u| filme(u) || gif(u)) else {
                    continue;
                };
                let say: String = after.chars().take(80).collect::<String>().to_lowercase();
                let say = format!("{} {}", say.split("</a").next().unwrap_or(""), tag.to_lowercase());
                let cue = ["original", "download", "baixar", "1080p", "2160p", "1440p", "720p"];
                let to = if cue.iter().any(|c| say.contains(c)) { &mut sure } else { &mut maybe };
                to.extend(juntar(page, u));
            }
            _ => {}
        }
        inside &= !tag.to_ascii_lowercase().starts_with("/video");
    }
    for bit in html.split(['"', '\'']).filter(|b| b.len() < 1500 && filme(b)) {
        maybe.extend(juntar(page, bit));
    }
    if let Some((_, r)) = html.split_once("\"contentUrl\"") {
        sure.extend(r.split('"').nth(1).filter(|u| filme(u)).and_then(|u| juntar(page, u)));
    }
    // o do post tem o número dele no endereço, ou mora no mesmo site; o de fora sem nada disso é anúncio
    let number = page.split(|c: char| !c.is_ascii_digit()).filter(|n| n.len() >= 4).max_by_key(|n| n.len());
    let points =
        |u: &String| 2 * i32::from(casa(u) == casa(page)) + 4 * i32::from(number.is_some_and(|n| u.contains(n)));
    let bait = |u: &String| ["preview", "thumb", "trailer", "/ads", "advert", "banner"].iter().any(|w| u.contains(w));
    let once = |v: Vec<String>| {
        let mut seen = HashSet::new();
        v.into_iter().filter(|u| u != page && seen.insert(u.clone())).collect::<Vec<_>>()
    };
    let mut v =
        once(sure.into_iter().filter(|u| !["/ads", "advert", "banner"].iter().any(|w| u.contains(w))).collect());
    let top = v.iter().map(points).max().unwrap_or(0);
    v.retain(|u| points(u) == top);
    if v.is_empty() {
        v = once(maybe.into_iter().filter(|u| !bait(u)).collect());
        // muitos soltos são os vídeos dos outros: melhor não adivinhar
        if v.len() > 6 {
            v.clear();
        }
    }
    v.truncate(8);
    v
}

/// Vídeo servido em pedaços: quem junta é o player do site.
fn lista(u: &str) -> bool {
    let u = sem_busca(u);
    u.ends_with(".m3u8") || u.ends_with(".mpd")
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "https://site.com/posts/index.php?id=7";

    #[test]
    fn acha_o_original_do_post() {
        // família Gelbooru: amostra no player, original no link ao lado, e os vizinhos na lista
        let h = r#"<div id="ads"><iframe src="//mau.com/a.mp4"></iframe></div><meta property="og:video" content="//mau.com/pop.mp4">
            <video id="v" poster="//t.site.com/p.jpg"><source src="//v.site.com//samples/1/a.mp4?7" type="video/mp4"/></video>
            <a href="//v.site.com//images/1/a.mp4?7" style="x">Original image</a>
            <a href="/outro.mp4">vizinho</a><video src="/anuncio.mp4"></video>"#;
        assert_eq!(achar(h, P), ["https://v.site.com//samples/1/a.mp4?7", "https://v.site.com//images/1/a.mp4?7"]);
        // família Danbooru
        let h = r#"<article data-file-url="/vizinho.mp4"></article>
            <section class="image-container" data-file-url="https://cdn.site.com/original/b.webm"></section>"#;
        assert_eq!(achar(h, P), ["https://cdn.site.com/original/b.webm"]);
    }

    #[test]
    fn le_o_que_a_pagina_declara() {
        let h = r#"<meta property="og:video" content="http://c.site.com/v.mp4?a=1&amp;b=2">
            <script>{"contentUrl":"https:\/\/c.site.com\/hd.mp4"}</script>"#;
        assert_eq!(achar(h, P), ["https://c.site.com/v.mp4?a=1&b=2", "https://c.site.com/hd.mp4"]);
        assert_eq!(achar("<script>var u='solto.mp4'</script>", P), ["https://site.com/posts/solto.mp4"]);
        assert!(achar("<canvas></canvas><video src='blob:https://x'></video><video", P).is_empty());
        let many: String = (0..20).map(|i| format!("<a href='/{i}.mp4'>v</a>")).collect();
        assert!(achar(&many, P).is_empty(), "uma lista de vídeos não é um vídeo");
    }

    #[test]
    fn nao_vai_para_a_rede_de_casa() {
        for u in [
            "http://192.168.0.1/a.mp4",
            "//localhost/a.mp4",
            "https://a@b.com/a.mp4",
            "//nas.local/a.mp4",
            "//[::1]/a.mp4",
        ] {
            assert_eq!(juntar(P, u), None, "{u}");
        }
    }

    #[test]
    fn qual_link_merece_busca() {
        let v = |u: &str| vale(&super::super::ler(u).unwrap()).is_some();
        assert!(v("https://site.com/index.php?page=post&id=1") && v("https://v.site.com//images/a.mp4?1"));
        assert!(!v("https://site.com") && !v("https://site.com/#a") && !v("http://site.com/a"));
        assert!(!v("https://youtu.be/aqz-KE-bpKQ"));
        assert_eq!((casa("https://v1.site.com//a.mp4"), casa("https://v.site.com.br/a")).0, "https://site.com/");
        assert_eq!((altura("/x/1080p/a.mp4"), altura("/map/a.mp4")), (1080, 0));
        let far = "https://fim.site.com/x/1";
        sem_nada(far);
        assert!(!v(far));
    }

    #[test]
    #[ignore = "usa a internet; precisa de ROVY_HOME numa pasta de teste"]
    fn link_de_verdade() {
        assert!(std::env::var_os("ROVY_HOME").is_some());
        for u in std::env::var("ROVY_LINKS").unwrap().split_whitespace() {
            let t = std::time::Instant::now();
            let h = Http::new();
            let page = h.pagina(u, 4 << 20);
            let all = page.as_ref().map(|p| achar(p, u)).map_err(Clone::clone);
            let got = pegar(&h, u, |_| true);
            println!(
                "{u}\n  {all:?}\n  {:?} {:?}",
                got.map(|p| (p.extension().map(|e| e.to_owned()), p.metadata().unwrap().len())),
                t.elapsed()
            );
        }
    }
}
