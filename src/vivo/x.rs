//! Vídeo de um post do X, direto do servidor de vídeos dele.
//!
//! A página do post é pesada e às vezes pede login. Um serviço público diz o endereço do vídeo,
//! sabendo só o número do post, e o arquivo fica guardado: da segunda vez abre na hora e sem
//! internet, e um vídeo só serve a todos os monitores.

use super::pasta;
use crate::services::Http;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

pub const HOSTS: [&str; 6] = ["x.com", "twitter.com", "fxtwitter.com", "vxtwitter.com", "fixupx.com", "fixvx.com"];
const MAX: u64 = 400 << 20;
/// Teto de tudo o que fica guardado; os mais antigos saem primeiro.
const TUDO: u64 = 2 << 30;

pub enum Aviso {
    /// De 0 a 1.
    Vai(f32),
    /// Nada: não deu por aqui.
    Fim(Option<PathBuf>),
}

/// O número do post e qual dos vídeos dele.
pub fn post(url: &str) -> Option<(String, usize)> {
    let (host, path) = url.split_once("://")?.1.split_once('/')?;
    let host = host.to_lowercase();
    if !HOSTS.iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))) {
        return None;
    }
    let parts: Vec<&str> = path.split(['?', '#']).next()?.split('/').collect();
    let i = parts.iter().position(|p| matches!(*p, "status" | "statuses"))?;
    let id = parts.get(i + 1).filter(|p| (1..=20).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))?;
    let n = match parts.get(i + 2..i + 4) {
        Some(["video", n]) => n.parse().unwrap_or(1).clamp(1, 4),
        _ => 1,
    };
    Some((id.to_string(), n))
}

pub fn arquivo(id: &str, n: usize) -> PathBuf {
    pasta().join("x").join(format!("{id}-{n}-max.mp4"))
}

/// O tamanho da imagem, que vem no próprio endereço: `/1920x1080/`.
fn pontos(u: &str) -> u64 {
    let size = |p: &str| p.split_once('x').and_then(|(w, h)| w.parse::<u64>().ok()?.checked_mul(h.parse().ok()?));
    u.split('/').find_map(size).unwrap_or(0)
}

/// O maior tamanho do vídeo na resposta de um dos serviços: pontos, bits por segundo e endereço.
/// Só vale o servidor de vídeos do próprio X.
fn achar(j: &Value, n: usize) -> Option<(u64, u64, String)> {
    let one = |v: &Value| {
        let u = v["url"].as_str()?;
        let film = u.split('?').next()?.ends_with(".mp4") && u.len() < 600 && u.bytes().all(|b| b.is_ascii_graphic());
        let good = film && u.starts_with("https://video.twimg.com/");
        good.then(|| (pontos(u), v["bitrate"].as_u64().unwrap_or(0), u.to_string()))
    };
    let best = |v: &Value| {
        let more = ["variants", "formats"].iter().filter_map(|k| v[*k].as_array()).flatten();
        more.chain([v]).filter_map(one).max()
    };
    let (a, b) = (&j["media_extended"], &j["tweet"]["media"]["videos"]);
    let list = a.as_array().or(b.as_array())?;
    // fotos no mesmo post não contam: "video/2" é o segundo item, mas quase sempre só há um vídeo
    list.get(n - 1).and_then(best).or_else(|| list.iter().find_map(best))
}

pub fn buscar(id: String, n: usize) -> Receiver<Aviso> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let h = Http::new();
        let ask = [
            format!("https://api.vxtwitter.com/Twitter/status/{id}"),
            format!("https://api.fxtwitter.com/status/{id}"),
        ];
        // os dois ao mesmo tempo: às vezes só um deles sabe do tamanho maior
        let best = std::thread::scope(|s| {
            let all = ask.map(|u| s.spawn(|| achar(&Http::new().json(&{ u })?, n)));
            all.into_iter().filter_map(|t| t.join().ok()?).max()
        });
        let url = best.map(|b| b.2);
        let to = arquivo(&id, n);
        // quem pediu desistiu? para de baixar
        let got = url.and_then(|u| h.arquivo(&u, &to, MAX, |f| tx.send(Aviso::Vai(f)).is_ok()).ok());
        if got.is_some() {
            faxina(&to);
        }
        let _ = tx.send(Aviso::Fim(got.map(|_| to)));
    });
    rx
}

pub fn esquecer(url: &str) {
    if let Some((id, n)) = post(url) {
        let _ = std::fs::remove_file(arquivo(&id, n));
    }
}

pub fn faxina(keep: &Path) {
    let Some(Ok(dir)) = keep.parent().map(std::fs::read_dir) else { return };
    let mut all: Vec<_> = dir
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?, e.path())))
        .map(|(m, p)| (m.modified().ok(), m.len(), p))
        .collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    let mut sum = 0;
    for (_, len, p) in all {
        sum += len;
        if sum > TUDO && p != keep {
            let _ = std::fs::remove_file(p); // o que está tocando o Windows não deixa apagar
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn acha_o_post_em_qualquer_link() {
        for (u, to) in [
            ("https://x.com/a/status/123/video/2", Some(("123", 2))),
            ("https://twitter.com/a/status/123?s=20", Some(("123", 1))),
            ("https://mobile.twitter.com/i/web/status/123#x", Some(("123", 1))),
            ("https://fxtwitter.com/a/status/123", Some(("123", 1))),
            ("https://x.com/a", None),
            ("https://x.com/a/status/..%2f..", None),
            ("https://naoex.com/a/status/123", None),
        ] {
            assert_eq!(post(u), to.map(|(i, n)| (i.to_string(), n)), "{u}");
        }
    }

    #[test]
    fn pega_o_maior_tamanho() {
        let v = |s: &str| json!({"url": format!("https://video.twimg.com/v/{s}/a.mp4?tag=1"), "bitrate": 1});
        let film = json!({"url": v("640x360")["url"], "variants": [v("640x360"), v("1920x1080"), v("1280x720")]});
        let j = json!({"tweet": {"media": {"videos": [film]}}});
        assert!(achar(&j, 1).unwrap().2.contains("1920x1080"));
    }

    #[test]
    fn so_aceita_o_servidor_do_x() {
        let ok = "https://video.twimg.com/a/1.mp4?tag=1";
        let foto = json!({"url": "https://pbs.twimg.com/a.jpg"});
        let url = |j: Value, n| achar(&j, n).map(|b| b.2);
        assert_eq!(url(json!({"media_extended": [foto, {"url": ok}]}), 1).as_deref(), Some(ok));
        assert_eq!(url(json!({"tweet": {"media": {"videos": [{"url": ok}]}}}), 3).as_deref(), Some(ok));
        for bad in ["https://mau.com/1.mp4", "http://video.twimg.com/1.mp4", "https://video.twimg.com.mau.com/1.mp4"] {
            assert_eq!(achar(&json!({"media_extended": [{"url": bad}]}), 1), None, "{bad}");
        }
    }
}
