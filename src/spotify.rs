//! Spotify ligado à conta da pessoa, com o Client ID que ela mesma criou: busca, listas, curtir,
//! fila e um aparelho "Rovy" que toca sem o programa do Spotify aberto.
//!
//! O login é no site do Spotify (PKCE, sem segredo nenhum no Rovy) e volta por um endereço deste
//! PC. A chave de renovar fica cifrada pelo Windows para este usuário, a de acesso só na memória,
//! e as duas só vão para o próprio Spotify.

mod aparelho;
pub use aparelho::run;

use crate::idioma::tr;
use crate::model::home;
use crate::parse::clean;
use crate::services::{Http, Msg, Out, esc};
use crate::tf;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// O que se cola no site do Spotify. Na hora do login vale qualquer porta deste PC.
pub const VOLTA: &str = "http://127.0.0.1:8898/callback";
pub const PAINEL: &str = "https://developer.spotify.com/dashboard";
// os dois "user-read" são exigência do tocador deles; o Rovy não lê o perfil
const PODE: &str = "streaming user-read-email user-read-private user-read-playback-state \
                    user-modify-playback-state user-library-read user-library-modify playlist-read-private";
const API: &str = "https://api.spotify.com/v1";

#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    /// O Client ID guardado, ao abrir o Rovy.
    Conta(String),
    Ligar,
    Sair,
    /// O painel abriu ou fechou.
    Olhar(bool),
    Buscar(String),
    Listas,
    /// Toca o item da lista na tela.
    Item(usize),
    Fila(usize),
    /// Mostra no Spotify.
    Abrir(usize),
    Curtir,
    Misturar,
    Repetir,
    /// Passa a música para o Rovy.
    Aqui,
    Volume(f32),
}

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Fase {
    #[default]
    Fora,
    Entrando,
    Dentro,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Item {
    pub uri: String,
    pub nome: String,
    pub sub: String,
    pub lista: bool,
}

/// O que o painel mostra.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tela {
    pub fase: Fase,
    pub erro: Option<String>,
    pub ocupado: bool,
    /// A palavra buscada; vazia quando são as listas.
    pub busca: String,
    pub itens: Vec<Item>,
    pub faixa: Option<Item>,
    pub tocando: bool,
    pub curtida: bool,
    pub misturar: bool,
    pub repetir: bool,
    pub aparelho: String,
    /// O som sai pelo próprio Rovy.
    pub aqui: bool,
    /// O volume do próprio Spotify, o mesmo da régua dele. Nada se o aparelho não deixa mudar.
    pub volume: Option<f32>,
}

/// O volume que a API conta, de 0 a 1.
fn volume(v: &Value) -> Option<f32> {
    let d = &v["device"];
    (d["supports_volume"] != false).then(|| d["volume_percent"].as_f64())?.map(|x| (x as f32 / 100.0).clamp(0.0, 1.0))
}

pub fn id_certo(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// "spotify:track:…" e só isso: o que vem de fora não vira outro endereço.
fn uri_certa(s: &str) -> bool {
    let mut p = s.split(':');
    p.next() == Some("spotify")
        && p.next().is_some_and(|k| ["track", "playlist", "album", "artist", "episode"].contains(&k))
        && p.next().is_some_and(|i| (1..=64).contains(&i.len()) && i.bytes().all(|b| b.is_ascii_alphanumeric()))
        && p.next().is_none()
}

fn pagina(uri: &str) -> Option<String> {
    let (kind, id) = uri.strip_prefix("spotify:").filter(|_| uri_certa(uri))?.split_once(':')?;
    Some(format!("https://open.spotify.com/{kind}/{id}"))
}

fn item(v: &Value) -> Option<Item> {
    let uri = v["uri"].as_str().filter(|u| uri_certa(u))?.to_string();
    let lista = !uri.starts_with("spotify:track:") && !uri.starts_with("spotify:episode:");
    let nomes: Vec<&str> = v["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    let sub = if lista {
        v["owner"]["display_name"].as_str().unwrap_or("").to_string()
    } else if nomes.is_empty() {
        v["show"]["name"].as_str().unwrap_or("").to_string() // podcast
    } else {
        nomes.join(", ")
    };
    let nome = clean(v["name"].as_str()?, 120);
    (!nome.is_empty()).then(|| Item { uri, nome, sub: clean(&sub, 120), lista })
}

fn itens(v: &Value) -> Vec<Item> {
    v["items"].as_array().into_iter().flatten().filter_map(item).take(50).collect()
}

// ---------------------------------------------------------------- segredos

fn sorte() -> [u8; 32] {
    let mut b = [0u8; 32];
    let ok = unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.is_ok();
    assert!(ok, "sem números ao acaso não há login");
    b
}

fn b64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(c.get(1).copied().unwrap_or(0)) << 8
            | u32::from(c.get(2).copied().unwrap_or(0));
        (0..=c.len()).for_each(|i| out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char));
    }
    out
}

fn sha(s: &str) -> [u8; 32] {
    let mut h = [0u8; 32];
    let ok = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, s.as_bytes(), &mut h) }.is_ok();
    assert!(ok, "o Windows não fez o SHA-256");
    h
}

/// Cifra ou abre com a chave que o Windows guarda para este usuário.
fn cofre(b: &[u8], fechar: bool) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr().cast_mut() };
    let mut to = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if fechar {
            CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        } else {
            CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to).ok()?;
        }
        let v = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(to.pbData.cast())));
        Some(v)
    }
}

fn onde() -> std::path::PathBuf {
    home().join("spotify.chave")
}

fn guardar(conta: &str, renova: &str) {
    let j = json!([conta, renova]).to_string();
    if let Some(b) = cofre(j.as_bytes(), true) {
        let _ = std::fs::write(onde(), b);
    }
}

/// A chave guardada, se for deste Client ID.
fn guardada(conta: &str) -> Option<String> {
    let b = cofre(&std::fs::read(onde()).ok()?, false)?;
    let (c, r): (String, String) = serde_json::from_slice(&b).ok()?;
    (c == conta).then_some(r)
}

// ---------------------------------------------------------------- login

/// O pedido que o navegador fez: o código do login, ou a recusa. Nada se não é o nosso.
fn volta(linha: &str, estado: &str) -> Option<Result<String, String>> {
    let q = linha.strip_prefix("GET /callback?")?.split(' ').next()?;
    let get = |k: &str| q.split('&').filter_map(|p| p.split_once('=')).find(|p| p.0 == k).map(|p| p.1.to_string());
    if get("state")? != estado {
        return None;
    }
    let plain = |s: &String| s.len() < 2000 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~".contains(&b));
    Some(get("code").filter(plain).ok_or_else(|| tr("O Spotify não liberou o acesso").into()))
}

fn atender(mut s: TcpStream, estado: &str) -> Option<Result<String, String>> {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let mut l = String::new();
    let _ = BufReader::new((&mut s).take(8 << 10)).read_line(&mut l);
    let r = volta(&l, estado);
    let (code, say) = match &r {
        Some(Ok(_)) => ("200 OK", tr("Pronto! Pode fechar esta aba e voltar para o Rovy.")),
        Some(Err(_)) => ("200 OK", tr("O Spotify não liberou o acesso")),
        None => ("404 Not Found", ""),
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Rovy</title>\
         <body style=\"font:20px 'Segoe UI';display:grid;place-items:center;height:90vh\">{say}"
    );
    let _ = write!(
        s,
        "HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    r
}

/// Abre o login no navegador e espera a volta, por até 4 minutos.
/// O que chegar nesse meio tempo (o painel fechou, trocaram o Client ID) fica em `later`.
fn entrar(h: &Http, conta: &str, rx: &Receiver<Cmd>, later: &mut VecDeque<Cmd>) -> Result<Value, String> {
    let ears = TcpListener::bind("127.0.0.1:8898").or_else(|_| TcpListener::bind("127.0.0.1:0"));
    let ears = ears.map_err(|_| tr("Não deu para esperar o login neste PC"))?;
    let port = ears.local_addr().map_err(|e| e.to_string())?.port();
    let _ = ears.set_nonblocking(true);
    let (prova, estado) = (b64(&sorte()), b64(&sorte()));
    let back = format!("http://127.0.0.1:{port}/callback");
    let url = format!(
        "https://accounts.spotify.com/authorize?response_type=code&client_id={conta}&scope={}&redirect_uri={}\
         &state={estado}&code_challenge_method=S256&code_challenge={}",
        esc(PODE),
        esc(&back),
        b64(&sha(&prova))
    );
    crate::search::open(vec![url], || {});
    let end = Instant::now() + Duration::from_secs(240);
    let code = loop {
        if Instant::now() > end {
            return Err(tr("O login demorou demais. Tente de novo.").into());
        }
        for c in rx.try_iter() {
            if c == Cmd::Sair {
                return Err(String::new());
            }
            later.push_back(c);
        }
        match ears.accept() {
            Ok((s, _)) => {
                if let Some(r) = atender(s, &estado) {
                    break r?;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    drop(ears);
    let form = format!(
        "grant_type=authorization_code&client_id={conta}&code={code}&redirect_uri={}&code_verifier={prova}",
        esc(&back)
    );
    match h.spotify("POST", "https://accounts.spotify.com/api/token", None, Some(&form)) {
        Some((200, v)) => Ok(v),
        Some(_) => Err(tr("O Spotify recusou o login. Confira o Client ID e o endereço de volta.").into()),
        None => Err(tr("Sem conexão com o Spotify").into()),
    }
}

// ---------------------------------------------------------------- o aparelho

struct Aparelho {
    filho: Child,
    diz: Receiver<(String, String)>,
    id: Option<String>,
    toca: bool,
    parado: Instant,
}

impl Aparelho {
    fn ligar() -> Option<Aparelho> {
        use std::os::windows::process::CommandExt;
        let mut filho = Command::new(std::env::current_exe().ok()?)
            .arg("--spotify")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .ok()?;
        let (out, (tx, diz)) = (filho.stdout.take()?, channel());
        std::thread::spawn(move || {
            let (mut r, mut l) = (BufReader::new(out), String::new());
            while (&mut r).take(16 << 10).read_line(&mut l).is_ok_and(|n| n > 0) {
                if serde_json::from_str(&l).is_ok_and(|m| tx.send(m).is_err()) {
                    return;
                }
                l.clear();
            }
        });
        Some(Aparelho { filho, diz, id: None, toca: false, parado: Instant::now() })
    }

    fn manda(&mut self, v: Value) {
        if let Some(i) = &mut self.filho.stdin {
            let _ = writeln!(i, "{v}").and_then(|_| i.flush());
        }
    }
}

impl Drop for Aparelho {
    fn drop(&mut self) {
        drop(self.filho.stdin.take()); // é assim que ele sabe que acabou
        let end = Instant::now() + Duration::from_secs(2);
        while Instant::now() < end && matches!(self.filho.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(30));
        }
        let _ = self.filho.kill();
        let _ = self.filho.wait();
    }
}

// ---------------------------------------------------------------- o serviço

struct Conta {
    h: Http,
    out: Out,
    conta: String,
    renova: String,
    acesso: String,
    vale: Instant,
    espera: Instant,
    /// Falhas seguidas; a próxima consulta boa apaga o aviso.
    mal: u8,
    /// Vezes seguidas em que o Spotify negou mudar o volume: na segunda, vale só o do Windows.
    negado: u8,
    ap: Option<Aparelho>,
    t: Tela,
}

type Feito<T> = Result<T, String>;

const PAUSAS: [u64; 2] = [500, 1500];

/// Tropeço do lado deles (502, 503…) costuma passar em um instante: pergunta de novo após cada pausa.
fn insistir(pausas: &[u64], mut f: impl FnMut() -> Option<(u16, Value)>) -> Option<(u16, Value)> {
    for p in pausas {
        match f() {
            Some((500..=599, _)) => std::thread::sleep(Duration::from_millis(*p)),
            r => return r,
        }
    }
    f()
}

fn recusa(code: u16) -> String {
    match code {
        500..=599 => tf!("O Spotify está instável agora (erro {})", code),
        _ => tf!("O Spotify respondeu {}", code),
    }
}

impl Conta {
    fn mostra(&self) {
        self.out.send(Msg::Spotify(Box::new(self.t.clone())));
    }

    fn chaves(&mut self, v: &Value) -> Option<()> {
        self.acesso = v["access_token"].as_str()?.into();
        let secs = v["expires_in"].as_u64().unwrap_or(3600).clamp(120, 86_400);
        self.vale = Instant::now() + Duration::from_secs(secs - 60);
        // a nova só vem às vezes; quando vem, a velha deixa de valer
        if let Some(r) = v["refresh_token"].as_str().filter(|r| *r != self.renova) {
            self.renova = r.into();
            guardar(&self.conta, r);
        }
        Some(())
    }

    fn renovar(&mut self) -> Feito<()> {
        let form = format!("grant_type=refresh_token&client_id={}&refresh_token={}", self.conta, esc(&self.renova));
        let ask = || self.h.spotify("POST", "https://accounts.spotify.com/api/token", None, Some(&form));
        match insistir(&PAUSAS, ask) {
            Some((200, v)) => self.chaves(&v).ok_or_else(|| tr("O Spotify mandou uma resposta estranha").into()),
            Some((400, v)) if v["error"] == "invalid_grant" => {
                self.sair();
                Err(tr("O acesso ao Spotify venceu. Entre de novo.").into())
            }
            Some((c, _)) => Err(recusa(c)),
            None => Err(tr("Sem conexão com o Spotify").into()),
        }
    }

    /// Um pedido à API, renovando a chave quando precisa.
    fn pede(&mut self, how: &str, path: &str, body: Option<Value>) -> Feito<(u16, Value)> {
        if Instant::now() < self.espera {
            return Err(tr("Muitos pedidos ao Spotify. Espere um pouco.").into());
        }
        let body = body.map(|b| b.to_string());
        for again in [false, true] {
            if self.acesso.is_empty() || Instant::now() > self.vale || again {
                self.renovar()?;
            }
            // repetir um POST poria a música duas vezes na fila
            let pausas: &[u64] = if how == "POST" { &[] } else { &PAUSAS };
            let url = format!("{API}{path}");
            let ask = || self.h.spotify(how, &url, Some(&self.acesso), body.as_deref());
            let Some((code, v)) = insistir(pausas, ask) else {
                return Err(tr("Sem conexão com o Spotify").into());
            };
            match code {
                401 if !again => continue,
                200..=299 | 404 => return Ok((code, v)),
                429 => {
                    self.espera = Instant::now() + Duration::from_secs(30);
                    return Err(tr("Muitos pedidos ao Spotify. Espere um pouco.").into());
                }
                403 if v["error"]["reason"] == "PREMIUM_REQUIRED" => {
                    return Err(tr("Isso precisa do Spotify Premium").into());
                }
                403 => return Err(tr("O Spotify não deixou fazer isso agora").into()),
                c => return Err(recusa(c)),
            }
        }
        Err(tr("O acesso ao Spotify venceu. Entre de novo.").into())
    }

    /// Esquece a conta: chaves, sessão do tocador e o que estava na tela.
    fn sair(&mut self) {
        self.ap = None;
        (self.renova, self.acesso) = (String::new(), String::new());
        let _ = std::fs::remove_file(onde());
        // o navegador embutido demora a soltar os arquivos, e a sessão da conta não pode sobrar
        let dir = home().join("spotify");
        for _ in 0..20 {
            if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        self.t = Tela::default();
    }

    /// Lê os recados do aparelho, por até `d`. Verdadeiro se algo mudou.
    fn ouvir(&mut self, d: Duration) -> bool {
        let end = Instant::now() + d;
        let mut changed = false;
        loop {
            let Some(ap) = &mut self.ap else { return changed };
            let left = end.saturating_duration_since(Instant::now());
            let (k, v) = match ap.diz.recv_timeout(left) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return changed,
                Err(_) => {
                    self.ap = None;
                    self.t.aqui = false;
                    return true;
                }
            };
            match k.as_str() {
                "chave" => {
                    if self.acesso.is_empty() || Instant::now() > self.vale {
                        self.t.erro = self.renovar().err();
                    }
                    let key = json!({ "chave": self.acesso });
                    if let Some(ap) = self.ap.as_mut().filter(|_| !self.acesso.is_empty()) {
                        ap.manda(key);
                    }
                }
                "pronto" => {
                    ap.id = Some(v).filter(|v| v.len() < 100 && v.bytes().all(|b| b.is_ascii_alphanumeric()));
                    return true;
                }
                "toca" => {
                    (ap.toca, ap.parado) = (v == "1", Instant::now());
                    changed = true;
                }
                "caiu" => ap.id = None,
                "playback_error" => {
                    self.t.erro = Some(tr("O Spotify não conseguiu tocar essa").into());
                    changed = true;
                }
                _ => {
                    self.t.erro = Some(
                        match k.as_str() {
                            "account_error" => tr("Isso precisa do Spotify Premium"),
                            "rede" => tr("Sem conexão com o Spotify"),
                            "initialization_error" | "navegador" => tr("O navegador embutido do Windows não abriu"),
                            _ => tr("O Spotify não aceitou este PC. Saia da conta e entre de novo."),
                        }
                        .into(),
                    );
                    self.ap = None;
                    self.t.aqui = false;
                    return true;
                }
            }
        }
    }

    /// O número do nosso aparelho, ligando-o se preciso.
    fn aqui(&mut self) -> Feito<String> {
        if self.ap.is_none() {
            self.ap = Aparelho::ligar();
        }
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            match &self.ap {
                Some(Aparelho { id: Some(i), .. }) => return Ok(i.clone()),
                None => break,
                _ => _ = self.ouvir(Duration::from_secs(1)),
            }
        }
        Err(self.t.erro.take().unwrap_or_else(|| tr("O tocador do Spotify não abriu").into()))
    }

    fn tocar(&mut self, body: &Value) -> Feito<()> {
        // um aparelho já em uso continua valendo; sem nenhum, a música sai daqui
        let (code, _) = self.pede("PUT", "/me/player/play", Some(body.clone()))?;
        if code == 404 {
            let id = self.aqui()?;
            let path = format!("/me/player/play?device_id={id}");
            // o aparelho recém-nascido às vezes demora um instante para existir do lado deles
            for _ in 0..4 {
                if self.pede("PUT", &path, Some(body.clone()))?.0 != 404 {
                    return Ok(());
                }
                self.ouvir(Duration::from_millis(700));
            }
            return Err(tr("O tocador do Spotify não abriu").into());
        }
        Ok(())
    }

    /// O que está tocando, em que aparelho, e se está curtida.
    fn olhar(&mut self) -> Feito<()> {
        let (_, v) = self.pede("GET", "/me/player?additional_types=episode", None)?;
        let was = self.t.faixa.as_ref().map(|f| f.uri.clone());
        self.t.faixa = item(&v["item"]);
        self.t.tocando = v["is_playing"] == true;
        self.t.misturar = v["shuffle_state"] == true;
        self.t.repetir = v["repeat_state"].as_str().is_some_and(|r| r != "off");
        self.t.aparelho = clean(v["device"]["name"].as_str().unwrap_or(""), 60);
        self.t.volume = volume(&v).filter(|_| self.negado < 2);
        let here = self.ap.as_ref().and_then(|a| a.id.as_deref());
        self.t.aqui = here.is_some() && here == v["device"]["id"].as_str();
        let now = self.t.faixa.as_ref().map(|f| f.uri.clone());
        if let Some(u) = now.filter(|u| was.as_ref() != Some(u)) {
            // sem saber da curtida, o resto continua valendo
            let r = self.pede("GET", &format!("/me/library/contains?uris={}", esc(&u)), None);
            self.t.curtida = r.is_ok_and(|(_, v)| v[0] == true);
        }
        Ok(())
    }

    fn listas(&mut self) -> Feito<()> {
        let (_, v) = self.pede("GET", "/me/playlists?limit=50", None)?;
        (self.t.itens, self.t.busca) = (itens(&v), String::new());
        Ok(())
    }

    fn faz(&mut self, c: Cmd) -> Feito<()> {
        match c {
            Cmd::Buscar(q) if q.trim().is_empty() => self.listas()?,
            Cmd::Buscar(q) => {
                let (_, v) = self.pede("GET", &format!("/search?type=track,playlist&limit=10&q={}", esc(&q)), None)?;
                self.t.itens = itens(&v["tracks"]);
                self.t.itens.extend(itens(&v["playlists"]).into_iter().take(5));
                self.t.busca = q;
            }
            Cmd::Listas => self.listas()?,
            Cmd::Item(i) => {
                let Some(it) = self.t.itens.get(i).cloned() else { return Ok(()) };
                let body = if it.lista {
                    json!({ "context_uri": it.uri })
                } else {
                    // as outras da busca vêm em seguida
                    let all: Vec<&str> = self.t.itens.iter().filter(|x| !x.lista).map(|x| &*x.uri).collect();
                    json!({ "uris": all, "offset": { "uri": it.uri } })
                };
                self.tocar(&body)?;
                self.ouvir(Duration::from_millis(600));
                self.olhar()?;
            }
            Cmd::Fila(i) => {
                let Some(it) = self.t.itens.get(i).cloned() else { return Ok(()) };
                let (code, _) = self.pede("POST", &format!("/me/player/queue?uri={}", esc(&it.uri)), None)?;
                if code == 404 {
                    return Err(tr("Toque alguma música primeiro").into());
                }
                self.out.send(Msg::Info(tf!("{} entrou na fila", it.nome)));
            }
            Cmd::Abrir(i) => {
                if let Some(u) = self.t.itens.get(i).and_then(|i| pagina(&i.uri)) {
                    crate::search::open(vec![u], || {});
                }
            }
            Cmd::Curtir => {
                let Some(f) = self.t.faixa.clone() else { return Ok(()) };
                let how = if self.t.curtida { "DELETE" } else { "PUT" };
                self.pede(how, &format!("/me/library?uris={}", esc(&f.uri)), None)?;
                self.t.curtida = !self.t.curtida;
            }
            Cmd::Misturar => {
                self.pede("PUT", &format!("/me/player/shuffle?state={}", !self.t.misturar), None)?;
                self.t.misturar = !self.t.misturar;
            }
            Cmd::Repetir => {
                let to = if self.t.repetir { "off" } else { "context" };
                self.pede("PUT", &format!("/me/player/repeat?state={to}"), None)?;
                self.t.repetir = !self.t.repetir;
            }
            Cmd::Aqui => {
                let id = self.aqui()?;
                let go = self.t.tocando;
                self.pede("PUT", "/me/player", Some(json!({ "device_ids": [id], "play": go })))?;
                self.ouvir(Duration::from_millis(900));
                self.olhar()?;
            }
            Cmd::Volume(v) => {
                let v = v.clamp(0.0, 1.0);
                if let Some(a) = self.ap.as_mut().filter(|_| self.t.aqui) {
                    a.manda(json!({ "volume": v }));
                    return Ok(());
                }
                let n = (v * 100.0).round();
                let r = self.pede("PUT", &format!("/me/player/volume?volume_percent={n}"), None);
                let ok = matches!(r, Ok((200..=299, _)));
                self.negado = if ok { 0 } else { self.negado.saturating_add(1) };
                self.t.volume = ok.then_some(n / 100.0);
                r?;
            }
            Cmd::Olhar(true) => {
                if self.t.itens.is_empty() {
                    self.listas()?;
                }
                self.olhar()?;
            }
            Cmd::Conta(_) | Cmd::Ligar | Cmd::Sair | Cmd::Olhar(false) => {}
        }
        Ok(())
    }

    fn login(&mut self, rx: &Receiver<Cmd>, later: &mut VecDeque<Cmd>) {
        self.negado = 0;
        if !id_certo(&self.conta) {
            return;
        }
        self.t = Tela { fase: Fase::Entrando, ..Default::default() };
        self.mostra();
        let r = entrar(&self.h, &self.conta, rx, later).and_then(|v| {
            self.renova.clear();
            self.chaves(&v)
                .filter(|_| !self.renova.is_empty())
                .ok_or_else(|| tr("O Spotify mandou uma resposta estranha").into())
        });
        match r {
            Ok(()) => {
                self.t = Tela { fase: Fase::Dentro, ..Default::default() };
                self.t.erro = self.faz(Cmd::Olhar(true)).err();
                self.mal = if self.t.erro.is_some() { 2 } else { 0 };
            }
            Err(e) => self.t = Tela { erro: Some(e).filter(|e| !e.is_empty()), ..Default::default() },
        }
    }
}

pub fn dono(rx: Receiver<Cmd>, out: Out) {
    let now = Instant::now();
    let mut c = Conta {
        h: Http::new(),
        out,
        conta: String::new(),
        renova: String::new(),
        acesso: String::new(),
        vale: now,
        espera: now,
        mal: 0,
        negado: 0,
        ap: None,
        t: Tela::default(),
    };
    let (mut open, mut seen) = (false, now);
    let mut later = VecDeque::new();
    loop {
        // com o painel fechado e sem tocar aqui, este serviço dorme
        let nap = if c.ap.is_some() || open && c.t.fase == Fase::Dentro { 400 } else { 3_600_000 };
        let next = later.pop_front().map_or_else(|| rx.recv_timeout(Duration::from_millis(nap)), Ok);
        let mut cmd = match next {
            Ok(m) => Some(m),
            Err(RecvTimeoutError::Timeout) => None,
            Err(_) => return,
        };
        let was = c.t.clone();
        let vol = matches!(cmd, Some(Cmd::Volume(_)));
        if let Some(Cmd::Volume(v)) = &mut cmd
            && !c.t.aqui
        {
            // arrastar manda dezenas de volumes: junta os que chegam perto e pede só o último
            let end = Instant::now() + Duration::from_millis(200);
            while let Ok(m) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                match m {
                    Cmd::Volume(n) => *v = n,
                    m => {
                        later.push_back(m);
                        break;
                    }
                }
            }
        }
        match cmd {
            Some(Cmd::Conta(id)) => {
                if id != c.conta {
                    if !c.renova.is_empty() {
                        c.sair();
                    }
                    if let Some(r) = guardada(&id) {
                        (c.renova, c.t.fase) = (r, Fase::Dentro);
                    }
                    c.conta = id;
                }
            }
            Some(Cmd::Ligar) => c.login(&rx, &mut later),
            Some(Cmd::Sair) => {
                c.sair();
                c.mostra();
            }
            Some(m) => {
                if let Cmd::Olhar(x) = m {
                    (open, seen) = (x, Instant::now());
                }
                if c.t.fase == Fase::Dentro {
                    c.t.erro = None;
                    if matches!(m, Cmd::Buscar(_) | Cmd::Item(_) | Cmd::Listas | Cmd::Aqui) {
                        c.t.ocupado = true;
                        c.mostra();
                    }
                    let e = c.faz(m).err();
                    c.t.ocupado = false;
                    c.mal = 0;
                    if e.is_some() {
                        // tempo de ler antes de a próxima consulta apagar
                        (c.mal, seen) = (2, Instant::now() + Duration::from_secs(8));
                    }
                    c.t.erro = e.or(c.t.erro.take());
                }
            }
            None => {
                let news = c.ouvir(Duration::ZERO);
                let due = open && seen.elapsed() > Duration::from_secs(4);
                if c.t.fase == Fase::Dentro && (due || news) {
                    seen = Instant::now();
                    let sem_listas = c.mal > 0 && c.t.itens.is_empty() && c.t.busca.is_empty();
                    let r = if sem_listas { c.faz(Cmd::Olhar(true)) } else { c.olhar() };
                    match r {
                        Ok(()) if c.mal > 0 => (c.mal, c.t.erro) = (0, None),
                        Ok(()) => {}
                        Err(e) => {
                            // uma falha só não incomoda ninguém; perder o login, sim
                            c.mal = c.mal.saturating_add(1);
                            if c.mal > 1 || c.t.fase != Fase::Dentro {
                                c.t.erro = Some(e);
                            }
                            seen += Duration::from_secs(15); // sem martelar
                        }
                    }
                }
                // parado há um quarto de hora: devolve a memória
                if c.ap.as_ref().is_some_and(|a| !a.toca && a.parado.elapsed() > Duration::from_secs(900)) {
                    c.ap = None;
                    c.t.aqui = false;
                }
            }
        }
        // quem pediu um volume espera a resposta, mesmo igual
        if c.t != was || vol {
            c.mostra();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insiste_so_no_tropeco_deles() {
        let roda = |codes: &[u16]| {
            let mut n = 0;
            let r = insistir(&[0, 0], || {
                n += 1;
                Some((codes[n - 1], Value::Null))
            });
            (r.unwrap().0, n)
        };
        assert_eq!(roda(&[503, 200]), (200, 2));
        assert_eq!(roda(&[503, 502, 503]), (503, 3));
        assert_eq!(roda(&[429]), (429, 1));
        assert_eq!(roda(&[401]), (401, 1));
    }

    #[test]
    fn volume_so_de_quem_deixa() {
        assert_eq!(volume(&json!({ "device": { "volume_percent": 42, "supports_volume": true } })), Some(0.42));
        assert_eq!(volume(&json!({ "device": { "volume_percent": 42, "supports_volume": false } })), None);
        assert_eq!(volume(&json!({ "device": { "volume_percent": null } })), None);
        assert_eq!(volume(&Value::Null), None);
    }

    #[test]
    fn pkce_como_no_padrao() {
        // o exemplo da RFC 7636
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(b64(&sha(v)), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(b64(&sorte()).len(), 43);
        assert_ne!(sorte(), sorte());
    }

    #[test]
    fn so_aceita_a_volta_do_nosso_login() {
        let go = |l: &str| volta(l, "abc");
        assert_eq!(go("GET /callback?code=X-1_y&state=abc HTTP/1.1"), Some(Ok("X-1_y".into())));
        assert!(matches!(go("GET /callback?error=access_denied&state=abc HTTP/1.1"), Some(Err(_))));
        for l in [
            "GET /callback?code=X&state=outro HTTP/1.1",
            "GET /callback?code=X HTTP/1.1",
            "GET /favicon.ico HTTP/1.1",
            "POST /callback?code=X&state=abc HTTP/1.1",
            "",
        ] {
            assert_eq!(go(l), None, "{l}");
        }
        // um código torto não entra no pedido seguinte
        assert!(matches!(go("GET /callback?code=a%26b&state=abc HTTP/1.1"), Some(Err(_))));
    }

    #[test]
    fn a_chave_fica_cifrada() {
        let c = cofre(b"segredo de teste", true).unwrap();
        assert!(!c.windows(7).any(|w| w == b"segredo"));
        assert_eq!(cofre(&c, false).unwrap(), b"segredo de teste");
        assert!(cofre(b"lixo", false).is_none());
    }

    #[test]
    fn le_faixas_e_recusa_enderecos_tortos() {
        let v = json!({"items": [
            {"uri": "spotify:track:4uLU6hMCjMI75M1A2tKUQC", "name": "Uma", "artists": [{"name": "A"}, {"name": "B"}]},
            null,
            {"uri": "https://mal.example/", "name": "Torta"},
            {"uri": "spotify:track:a&b", "name": "Torta"},
            {"uri": "spotify:playlist:37i9dQZF1DX", "name": "Lista", "owner": {"display_name": "Eu"}},
        ]});
        let i = itens(&v);
        assert_eq!(i.len(), 2);
        assert_eq!((&*i[0].sub, i[0].lista, &*i[1].sub, i[1].lista), ("A, B", false, "Eu", true));
        assert_eq!(pagina(&i[0].uri).unwrap(), "https://open.spotify.com/track/4uLU6hMCjMI75M1A2tKUQC");
        assert!(id_certo("0123456789abcdef0123456789ABCDEF") && !id_certo("0123&x=1"));
    }
}
