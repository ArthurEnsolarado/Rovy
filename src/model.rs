//! Estado do app. As telas só leem isto; quem muda é `app.rs`.

use crate::edit::Edit;
use crate::gfx::Img;
use crate::idioma::tr;
use crate::papel::{Cat, Onde, Wall};
use crate::parse::{Event, clean};
use crate::tf;
use crate::theme::{Look, Palette, Skin};
use crate::vivo::{Canal, Salvo, Vivo};
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub fn home() -> PathBuf {
    if let Some(p) = std::env::var_os("ROVY_HOME") {
        return p.into();
    }
    let all = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default());
    // quem usava com o nome antigo continua com os mesmos ajustes e papéis
    let old = all.join("OctaShell");
    if old.is_dir() { old } else { all.join("Rovy") }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Pin {
    pub name: String,
    /// ID do menu Iniciar ou caminho do .exe.
    pub id: String,
    #[serde(default)]
    pub exe: String,
}

/// Widget do usuário: roda um comando e mostra a primeira linha que ele escrever.
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Custom {
    pub nome: String,
    pub comando: String,
    #[serde(default = "um_minuto")]
    pub segundos: u64,
}
/// Papel de parede que um monitor tinha antes. Monitor vazio vale para todos.
#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
pub struct Antigo {
    pub monitor: String,
    pub papel: String,
}

fn um_minuto() -> u64 {
    60
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    pub tema: Look,
    /// "pt", "en", "es"; vazio segue o Windows.
    #[serde(default)]
    pub idioma: String,
    /// Qual das cores de vidro; nada segue o papel de parede.
    #[serde(default)]
    pub cor_do_vidro: Option<usize>,
    /// Configurações antigas (sem este número) ganham o que é novo uma vez só.
    #[serde(default)]
    pub versao: u32,
    pub esconder_barra_do_windows: bool,
    /// Falso deixa a barra só no monitor principal.
    pub barra_em_todos_os_monitores: bool,
    pub tecla_win: bool,
    /// O nome do que está sob o mouse aparece no mostrador, em vez de embaixo do item.
    pub nomes_no_centro: bool,
    pub musica_na_barra: bool,
    /// O player mora na pílula da hora; falso o põe ao lado dos apps.
    pub musica_no_centro: bool,
    /// Vídeos e músicas de abas do navegador também entram no player.
    pub navegador_no_player: bool,
    pub alt_tab: bool,
    pub letras_de_musica: bool,
    pub ler_notificacoes: bool,
    pub cidade: String,
    pub github: String,
    /// O Client ID que a pessoa criou no Spotify. Não é segredo; as chaves ficam cifradas à parte.
    #[serde(default)]
    pub spotify: String,
    /// O convite no player já foi dispensado.
    #[serde(default)]
    pub sem_convite_do_spotify: bool,
    pub moedas: Vec<String>,
    pub relogios: Vec<String>,
    pub busca_na_web: String,
    /// "#rrggbb" para fixar a cor de destaque; vazio segue o papel de parede.
    pub destaque: String,
    /// Na galeria, só mostra papéis que combinam com o tema.
    pub papel_nas_cores_do_tema: bool,
    pub widgets: Vec<String>,
    /// Endereços ICS (Google Agenda e Outlook oferecem um "endereço secreto" cada).
    pub calendarios: Vec<String>,
    pub fixados: Vec<Pin>,
    pub personalizados: Vec<Custom>,
    /// Papéis animados ligados, um por monitor ou um para todos.
    pub vivos: Vec<Vivo>,
    /// De quantos em quantos minutos o animado troca sozinho. Zero: nunca.
    pub trocar_animado: u32,
    /// Na aba dos animados, só os nomes, e só com o mouse em cima.
    pub esconder_miniaturas: bool,
    /// O que cada monitor mostrava antes de você usar a galeria.
    pub papel_original: Vec<Antigo>,
}

impl Default for Config {
    fn default() -> Self {
        let v = |s: &[&str]| s.iter().map(|s| s.to_string()).collect();
        Config {
            tema: Look::default(),
            idioma: String::new(),
            cor_do_vidro: None,
            versao: 1,
            papel_nas_cores_do_tema: true,
            esconder_barra_do_windows: true,
            barra_em_todos_os_monitores: true,
            tecla_win: true,
            nomes_no_centro: false,
            musica_na_barra: true,
            musica_no_centro: true,
            navegador_no_player: false,
            alt_tab: true,
            letras_de_musica: false,
            ler_notificacoes: false,
            cidade: String::new(),
            github: String::new(),
            spotify: String::new(),
            sem_convite_do_spotify: false,
            moedas: v(&["bitcoin", "ethereum"]),
            relogios: v(&["America/New_York", "Europe/London", "Asia/Tokyo"]),
            busca_na_web: "https://duckduckgo.com/?q=".into(),
            destaque: String::new(),
            widgets: v(&["papeis", "cpu", "memoria", "clima", "tarefas"]),
            calendarios: vec![],
            fixados: vec![],
            personalizados: vec![],
            vivos: vec![],
            trocar_animado: 0,
            esconder_miniaturas: false,
            papel_original: vec![],
        }
    }
}

pub const WIDGETS: [(&str, &str); 13] = [
    ("papeis", "Papel de parede"),
    ("cpu", "Processador"),
    ("memoria", "Memória"),
    ("rede", "Rede"),
    ("disco", "Disco"),
    ("clima", "Clima"),
    ("agenda", "Agenda"),
    ("tarefas", "Tarefas"),
    ("foco", "Timer e foco"),
    ("tela", "Tempo de tela"),
    ("relogios", "Relógios do mundo"),
    ("moedas", "Moedas"),
    ("github", "GitHub"),
];

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Todo {
    pub text: String,
    pub done: bool,
    /// Quando lembrar.
    #[serde(default)]
    pub at: Option<NaiveDateTime>,
    /// Já avisou.
    #[serde(default)]
    pub told: bool,
}

impl Todo {
    pub fn new(text: String, now: NaiveDateTime) -> Todo {
        let (text, at) = crate::parse::remind(&text, now);
        Todo { text, at, ..Default::default() }
    }
    /// Passou da hora e ninguém marcou como feita.
    pub fn late(&self, now: NaiveDateTime) -> bool {
        !self.done && self.at.is_some_and(|t| t <= now)
    }
}

/// O que sobrevive a um reinício, além da configuração.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub todos: Vec<Todo>,
    pub events: Vec<Event>,
    pub stash: Vec<String>,
    pub launches: HashMap<String, u32>,
    /// O que foi aberto para cada texto digitado: da próxima vez, vem na frente.
    pub escolhas: BTreeMap<String, String>,
    /// Papéis baixados: assunto em que foram achados e o título.
    pub papeis: BTreeMap<String, (String, String)>,
    /// Papéis animados já usados, do mais recente ao mais antigo.
    pub vivos: Vec<Salvo>,
    /// Canais do YouTube adicionados.
    pub canais: Vec<Canal>,
    /// Comandos de widget que o usuário leu e permitiu.
    pub comandos_permitidos: Vec<String>,
    /// dia -> app -> segundos em primeiro plano
    pub screen: BTreeMap<NaiveDate, HashMap<String, u32>>,
}

fn load<T: Default>(file: &str, parse: impl Fn(&str) -> Option<T>) -> T {
    flush();
    let path = home().join(file);
    // Nossos arquivos têm poucos KB; um de 1 GB no lugar deles não vai para a memória.
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 16 << 20) {
        let _ = std::fs::rename(&path, path.with_extension("grande-demais"));
        return T::default();
    }
    let Ok(bytes) = std::fs::read(&path) else { return T::default() };
    let text = String::from_utf8_lossy(&bytes);
    parse(&text).unwrap_or_else(|| {
        // Não sobrescreve um arquivo que o usuário editou errado: guarda uma cópia.
        let _ = std::fs::copy(&path, path.with_extension("com-erro"));
        T::default()
    })
}

/// Grava e só então troca de nome, já com tudo no disco: se a luz cair no meio, fica o arquivo antigo.
fn write(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, path)
}

enum Job {
    Write(PathBuf, String),
    Tell(Sender<()>),
}

/// Quem grava é uma thread só dela, na ordem dos pedidos: disco lento não segura a interface.
fn disk(j: Job) {
    static LINE: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    let line = LINE.get_or_init(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for j in rx {
                match j {
                    Job::Write(p, t) => _ = write(&p, &t),
                    Job::Tell(tx) => _ = tx.send(()),
                }
            }
        });
        Mutex::new(tx)
    });
    if let Ok(tx) = line.lock() {
        let _ = tx.send(j);
    }
}

/// Espera o que falta gravar, mas não para sempre.
pub fn flush() {
    let (tx, rx) = channel();
    disk(Job::Tell(tx));
    let _ = rx.recv_timeout(Duration::from_secs(5));
}

fn save(file: &str, text: String) {
    disk(Job::Write(home().join(file), text));
}

fn json<T: DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_str(s).ok()
}

impl Config {
    /// A cor escolhida para o vidro; nada segue o papel de parede.
    pub fn vidro(&self) -> Option<crate::theme::Col> {
        crate::theme::Col::hex(crate::theme::VIDROS.get(self.cor_do_vidro?)?.1)
    }

    pub fn load() -> Config {
        load("config.toml", |s| toml::from_str::<Config>(s).ok()).checked()
    }
    /// Traz para dentro dos limites o que uma edição à mão (ou de má-fé) tirou deles.
    pub fn checked(mut self) -> Config {
        if !self.busca_na_web.starts_with("https://") || self.busca_na_web.len() > 500 {
            self.busca_na_web = Config::default().busca_na_web;
        }
        self.cidade = clean(&self.cidade, 80);
        if self.versao == 0 {
            self.versao = 1;
            if !self.widgets.iter().any(|w| w == "papeis") {
                self.widgets.insert(0, "papeis".into());
            }
        }
        self.github.retain(|c| c.is_ascii_alphanumeric() || c == '-');
        self.github.truncate(39);
        if !crate::spotify::id_certo(&self.spotify) {
            self.spotify.clear();
        }
        self.moedas.retain(|m| m.len() < 80 && m.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
        self.moedas.truncate(30);
        self.calendarios.retain(|u| u.starts_with("https://") || u.starts_with("webcal://"));
        self.calendarios.truncate(20);
        self.relogios.truncate(24);
        self.widgets.truncate(40);
        self.fixados.truncate(60);
        self.personalizados.truncate(20);
        self.vivos.truncate(12);
        self.trocar_animado = self.trocar_animado.min(24 * 60);
        self.vivos = std::mem::take(&mut self.vivos).into_iter().filter_map(Vivo::checked).collect();
        for c in &mut self.personalizados {
            c.nome = clean(&c.nome, 40);
            c.segundos = c.segundos.clamp(2, 86_400);
        }
        for p in &mut self.fixados {
            p.name = clean(&p.name, 120);
        }
        self
    }
    /// Em que lugar da barra este app está fixado.
    pub fn pinned(&self, p: &Pin) -> Option<usize> {
        let exe = |x: &Pin| !p.exe.is_empty() && x.exe.eq_ignore_ascii_case(&p.exe);
        // sites instalados usam o mesmo programa do navegador, mas são outro app
        let site = |x: &Pin| x.id.contains("_crx_") || p.id.contains("_crx_");
        self.fixados.iter().position(|x| x.id.eq_ignore_ascii_case(&p.id) || !site(x) && exe(x))
    }
    pub fn save(&self) {
        if let Ok(t) = toml::to_string_pretty(self) {
            save("config.toml", t);
        }
    }
}

impl State {
    pub fn load() -> State {
        let mut s: State = load("estado.json", json);
        let old = Local::now().date_naive() - Days::days(60);
        s.screen.retain(|d, _| *d > old);
        let far = Local::now().date_naive() + Days::days(36_500);
        s.events.retain(|e| e.end.date() > old && e.end.date() < far && e.start.date() < far && e.start.year() > 1900);
        s.events.truncate(5_000);
        s.todos.truncate(2_000);
        s.stash.truncate(200);
        s.vivos.retain(|v| crate::vivo::ler(&v.fonte).is_ok());
        s.vivos.truncate(120);
        s.canais.truncate(12);
        s.canais = std::mem::take(&mut s.canais).into_iter().filter_map(Canal::checked).collect();
        s.canais.iter_mut().for_each(|c| c.nome = clean(&c.nome, 60));
        s.canais.iter_mut().flat_map(|c| &mut c.videos).for_each(|v| v.nome = clean(&v.nome, 120));
        s.vivos.iter_mut().for_each(|v| v.nome = clean(&v.nome, 120));
        s.todos.iter_mut().for_each(|t| t.text = clean(&t.text, 500));
        s.events.iter_mut().for_each(|e| e.title = clean(&e.title, 300));
        s
    }
    pub fn save(&self) {
        if let Ok(t) = serde_json::to_string(self) {
            save("estado.json", t);
        }
    }
}

// ---------------------------------------------------------------- dados ao vivo

#[derive(Clone, Default)]
pub struct Sys {
    pub cpu: f32,
    pub cpu_hist: VecDeque<f32>,
    /// Fração da memória em uso e bytes baixados por segundo, no mesmo passo.
    pub mem_hist: VecDeque<f32>,
    pub net_hist: VecDeque<f32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    pub down: u64,
    pub up: u64,
    /// (porcentagem, na tomada)
    pub battery: Option<(u8, bool)>,
    pub procs: Vec<Proc>,
    /// Tudo o que os programas pediram, na memória e no disco, e o máximo que cabe.
    pub commit: (u64, u64),
    /// Quantos processos existem.
    pub count: u32,
    pub hard: Arc<Hard>,
    /// Só com o painel aberto.
    pub live: Option<Live>,
}

/// As peças do PC.
#[derive(Clone, Default, Debug)]
pub struct Hard {
    pub cpu: String,
    pub cores: u32,
    pub threads: u32,
    pub mhz: u32,
    pub ram: String,
    pub gpu: String,
    pub vram: u64,
    pub disk: String,
}

/// O que elas estão fazendo agora.
#[derive(Clone, Default, Debug)]
pub struct Live {
    pub ghz: f32,
    pub read: u64,
    pub write: u64,
    /// Fração do tempo com o disco trabalhando.
    pub busy: Option<f32>,
    pub video: Option<Video>,
}

#[derive(Clone, Default, Debug)]
pub struct Video {
    pub load: f32,
    pub used: u64,
    pub temp: Option<f32>,
}

/// Por qual coluna ordenar os programas.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sort {
    #[default]
    Cpu,
    Mem,
    Gpu,
}

impl Sort {
    pub fn of(n: u8) -> Sort {
        [Sort::Cpu, Sort::Mem, Sort::Gpu][n.min(2) as usize]
    }
    pub fn cmp(self, a: &Proc, b: &Proc) -> std::cmp::Ordering {
        let cpu = b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem));
        match self {
            Sort::Cpu => cpu,
            Sort::Mem => b.mem.cmp(&a.mem).then(cpu),
            Sort::Gpu => b.gpu.total_cmp(&a.gpu).then(cpu),
        }
    }
}

/// Uma travada percebida pela caixa-preta.
#[derive(Clone, Debug)]
pub struct Hitch {
    pub at: chrono::DateTime<chrono::Local>,
    pub secs: f32,
    /// O PC inteiro, e não só o Rovy.
    pub whole: bool,
    /// O que o Rovy fazia, quando foi só ele.
    pub step: &'static str,
    /// O aviso e o clique que ele tratava, para achar o defeito.
    pub what: String,
    /// O programa mais pesado na hora.
    pub top: String,
}

impl Hitch {
    pub fn text(&self) -> String {
        let who = if self.whole { tr("o PC inteiro travou") } else { tr("o Rovy travou") };
        let mut t = tf!("{} por {:.1} s", who, self.secs).replace('.', crate::idioma::ponto());
        if !self.step.is_empty() {
            t += &format!(", {}", self.step);
        }
        if !self.top.is_empty() {
            t += &tf!(". Mais pesado na hora: {}", self.top);
        }
        t
    }
}

#[derive(Clone)]
pub struct Media {
    /// Veio de uma aba do navegador: o título pode ser de qualquer vídeo.
    pub web: bool,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub pos: f32,
    pub dur: f32,
    pub at: Instant,
    pub cover: Option<Arc<Img>>,
}

/// Um programa rodando, com os processos auxiliares somados.
#[derive(Clone, Default)]
pub struct Proc {
    pub name: String,
    /// Chave do ícone.
    pub key: String,
    /// O caminho do programa; vazio se ele não deixa ler.
    pub exe: String,
    pub cpu: f32,
    pub mem: u64,
    /// Fração da placa de vídeo.
    pub gpu: f32,
}

/// Adiantamento da letra, em segundos.
const LEAD: f32 = 0.12;

impl Media {
    pub fn now(&self) -> f32 {
        let p = self.pos + if self.playing { self.at.elapsed().as_secs_f32() } else { 0.0 };
        if self.dur > 0.0 { p.min(self.dur) } else { p }
    }
}

#[derive(Clone, Default)]
pub struct Weather {
    pub city: String,
    pub temp: f32,
    pub feels: f32,
    pub humidity: f32,
    pub wind: f32,
    pub code: i32,
    /// (hora, graus, chance de chuva %)
    pub hours: Vec<(NaiveDateTime, f32, f32)>,
    /// (dia, código, mínima, máxima)
    pub days: Vec<(NaiveDate, i32, f32, f32)>,
}

#[derive(Clone, PartialEq)]
pub struct Notif {
    pub id: u32,
    pub app: String,
    pub title: String,
    pub body: String,
}

#[derive(Clone, Default)]
pub struct Links {
    pub net: Option<String>,
    pub wifi: Option<bool>,
    pub bt: Option<bool>,
    /// (nome, bateria)
    pub devices: Vec<(String, Option<u8>)>,
}

#[derive(Clone)]
pub struct Timer {
    pub total: Duration,
    pub left: Duration,
    /// `None` enquanto pausado.
    pub since: Option<Instant>,
    pub focus: bool,
    /// A tarefa em que se está focando.
    pub what: String,
}

impl Timer {
    pub fn left(&self) -> Duration {
        self.left.saturating_sub(self.since.map(|s| s.elapsed()).unwrap_or_default())
    }
}

/// Avisos que tomam o mostrador por alguns segundos.
#[derive(Clone, PartialEq)]
pub enum Flash {
    Volume,
    Code(String),
    Copied,
    Message(Notif),
    TimerDone {
        focus: bool,
        what: String,
    },
    /// Hora de uma tarefa.
    Due(String),
    Device(String, Option<u8>),
    Stashed(usize),
    Info(String),
}

impl Flash {
    pub fn secs(&self) -> u64 {
        match self {
            Flash::Volume | Flash::Copied => 2,
            Flash::Code(_) => 45,
            Flash::TimerDone { .. } => 20,
            Flash::Due(_) => 60,
            Flash::Message(_) => 7,
            _ => 4,
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    pub app: String,
    /// Chave do ícone e do agrupamento.
    pub key: String,
    pub aumid: String,
    pub exe: String,
    pub min: bool,
}

#[derive(Clone, Default)]
pub struct BarApp {
    pub key: String,
    pub name: String,
    pub pin: Option<usize>,
    pub wins: Vec<isize>,
    pub active: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Input {
    Todo,
    Event,
    City,
    Github,
    Ics,
    Wall,
    /// Client ID do Spotify, e a busca nele.
    SpotifyId,
    SpotifyBusca,
    /// Link ou caminho de um papel animado.
    Vivo,
}

/// As páginas do painel do sistema: cada pílula da barra abre a sua.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Parte {
    #[default]
    Tudo,
    Cpu,
    Mem,
    Gpu,
    Disco,
    Rede,
}

/// As seções da janela de configurações.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Aba {
    #[default]
    Aparencia,
    Barra,
    Teclas,
    Musica,
    Clima,
    Geral,
}

impl Aba {
    pub const ALL: [Aba; 6] = [Aba::Aparencia, Aba::Barra, Aba::Teclas, Aba::Musica, Aba::Clima, Aba::Geral];
    pub fn name(self) -> &'static str {
        match self {
            Aba::Aparencia => "Aparência",
            Aba::Barra => "Barra",
            Aba::Teclas => "Teclado",
            Aba::Musica => "Música",
            Aba::Clima => "Clima e agenda",
            Aba::Geral => "Geral",
        }
    }
    pub fn icon(self) -> char {
        match self {
            Aba::Aparencia => '\u{E790}',
            Aba::Barra => '\u{E90E}',
            Aba::Teclas => '\u{E765}',
            Aba::Musica => '\u{E8D6}',
            Aba::Clima => '\u{E787}',
            Aba::Geral => '\u{E713}',
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub enum Panel {
    Agenda,
    Clima,
    Sistema(Parte),
    Tarefas,
    Foco,
    Tela,
    Relogios,
    Moedas,
    Github,
    Rapido,
    Config,
    Temas,
    Papeis,
    Bandeja,
    Spotify,
    /// As ferramentas do Windows, com o botão direito no Rovy.
    Atalhos,
    /// Os instrumentos que não couberam na barra.
    Mais,
    App(String),
    Custom(usize),
}

/// Um ícone que um programa deixou na bandeja.
#[derive(Clone, Default)]
pub struct Tray {
    pub hwnd: isize,
    pub id: u32,
    pub guid: u128,
    pub app: String,
    /// O nome do arquivo do programa, em minúsculas.
    pub exe: String,
    pub tip: String,
    pub img: Option<Arc<Img>>,
    /// A mensagem com que o dono quer ser avisado, e em que formato.
    pub call: u32,
    pub ver: u32,
    pub hidden: bool,
}

impl Tray {
    pub fn name(&self) -> &str {
        let tip = self.tip.trim();
        if tip.is_empty() { &self.app } else { tip }
    }

    /// O que o programa conta no ícone, além do próprio nome.
    pub fn says(&self) -> String {
        let tip = self.tip.split_whitespace().collect::<Vec<_>>().join(" ");
        let rest = match tip.get(..self.app.len()) {
            Some(a) if a.eq_ignore_ascii_case(&self.app) => &tip[self.app.len()..],
            _ => &tip,
        };
        rest.trim_start_matches([' ', '-', ':', '–', '—', '|', ',']).into()
    }

    /// Nome e recado, para quando o mouse para no ícone.
    pub fn full(&self) -> String {
        let says = self.says();
        if says.is_empty() || self.app.is_empty() { self.name().into() } else { format!("{}: {says}", self.app) }
    }
}

/// O que está sob o mouse na barra: só o nome, ou as janelas do app.
#[derive(Default, PartialEq)]
pub struct Peek {
    /// O player, no lugar do nome.
    pub music: bool,
    pub name: String,
    /// Chave do app; vazia nos outros itens.
    pub key: String,
    pub wins: Vec<Win>,
}

#[derive(Clone)]
pub struct Found {
    pub title: String,
    pub sub: String,
    pub icon: Ico,
    pub act: Do,
}

#[derive(Clone, PartialEq)]
pub enum Ico {
    Glyph(char),
    App(String),
}

/// O que um resultado da busca faz.
#[derive(Clone, PartialEq)]
pub enum Do {
    Launch(Pin),
    Open(String),
    Copy(String),
    Focus(isize),
    Run(crate::parse::Command),
    Theme(Look),
    /// Abre a galeria procurando por isto.
    Walls(String),
    /// Toca este papel animado, ou desliga todos.
    Vivo(Option<String>),
}

#[derive(Default)]
pub struct Search {
    pub q: String,
    pub only: crate::acha::So,
    pub sel: usize,
    pub found: Vec<Found>,
    /// Desligar e afins pedem um segundo Enter.
    pub confirm: bool,
    /// O Windows negou o teclado (na frente há um programa rodando como administrador).
    pub deaf: bool,
}

impl Search {
    /// Sem nada digitado, os apps vêm em grade.
    pub fn grid(&self) -> bool {
        use crate::acha::So;
        self.q.trim().is_empty() && matches!(self.only, So::Tudo | So::Apps)
    }
}

#[derive(Default)]
pub struct Switch {
    pub q: String,
    pub sel: usize,
    pub wins: Vec<Win>,
}

impl Switch {
    pub fn shown(&self) -> Vec<&Win> {
        let q = crate::parse::fold(&self.q);
        self.wins
            .iter()
            .filter(|w| crate::parse::score(&q, &crate::parse::fold(&format!("{} {}", w.app, w.title))) > 0)
            .collect()
    }
}

pub struct Walls {
    pub cat: Cat,
    pub q: String,
    pub items: Vec<Wall>,
    pub thumbs: HashMap<String, Arc<Img>>,
    pub page: u32,
    pub more: bool,
    /// A palavra que a busca usou no lugar da que foi digitada.
    pub corrigido: Option<String>,
    /// Nos baixados, só os deste assunto.
    pub pasta: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    /// (papel, fração baixada; negativa quando ele já está no PC)
    pub busy: Option<(String, f32)>,
    /// O papel escolhido em cada monitor, na ordem de `screens`.
    pub current: Vec<String>,
    /// Os monitores, do principal em diante (esquerda, topo, direita, base).
    pub screens: Vec<[i32; 4]>,
    pub at: Onde,
    /// O animado que está abrindo.
    pub opening: Option<String>,
    /// Quanto já baixou do que está abrindo, em %.
    pub baixando: u32,
    /// O canal aberto na aba dos animados.
    pub canal: Option<String>,
    /// O que tocava antes dele: volta se o novo não abrir.
    pub before: Option<Vec<Vivo>>,
    /// Onde vai entrar o que está sendo aplicado agora.
    pub sent: Onde,
    pub gen_: u64,
    /// A última categoria de "Descobrir", para voltar a ela.
    pub last: Cat,
    /// O que está em cada monitor, e o que já está no PC.
    pub faces: HashMap<[i32; 4], Arc<Img>>,
    pub mine: std::collections::HashSet<String>,
    pub bytes: u64,
}

impl Default for Walls {
    fn default() -> Self {
        Walls {
            cat: Cat::Tema,
            q: String::new(),
            items: vec![],
            thumbs: HashMap::new(),
            page: 0,
            more: false,
            corrigido: None,
            pasta: None,
            loading: false,
            error: None,
            busy: None,
            current: vec![],
            screens: vec![],
            at: Onde::Todos,
            opening: None,
            baixando: 0,
            canal: None,
            before: None,
            sent: Onde::Todos,
            gen_: 0,
            last: Cat::Tema,
            faces: HashMap::new(),
            mine: Default::default(),
            bytes: 0,
        }
    }
}

pub struct Model {
    pub walls: Walls,
    pub cfg: Config,
    pub st: State,
    /// Paleta e desfoque do papel de parede atual.
    pub photo: Palette,
    pub blur: Option<Arc<Img>>,
    pub skin: Skin,
    pub now: DateTime<Local>,
    pub sys: Sys,
    pub media: Option<Media>,
    pub spotify: crate::spotify::Tela,
    pub lyrics: Vec<(f32, String)>,
    pub lyrics_busy: bool,
    /// Força do som agora e nos dois instantes anteriores, de 0 a 1.
    pub beat: [f32; 3],
    pub vol: f32,
    /// Volume e mudo só do player.
    pub music_vol: Option<(f32, bool)>,
    pub mute: bool,
    pub bright: Option<f32>,
    pub links: Links,
    pub dark: bool,
    pub autostart: bool,
    pub weather: Option<Weather>,
    pub notifs: Vec<Notif>,
    pub notif_error: Option<String>,
    pub ics: Vec<Event>,
    pub ics_error: Option<String>,
    /// id -> (preço em reais, variação de 24h em %)
    pub coins: Vec<(String, f64, f64)>,
    /// Eventos públicos por dia, do mais antigo para hoje.
    pub github: Option<Vec<u32>>,
    pub custom: HashMap<usize, String>,
    pub flash: Option<(Flash, Instant)>,
    pub timer: Option<Timer>,
    pub apps: Vec<BarApp>,
    pub wins: Vec<Win>,
    pub icons: HashMap<String, Arc<Img>>,
    pub search: Search,
    pub switch: Switch,
    pub peek: Peek,
    pub tray: Vec<Tray>,
    /// Tamanho das janelas que têm miniatura, em unidades lógicas.
    pub sizes: HashMap<isize, (f32, f32)>,
    pub month: NaiveDate,
    pub day: NaiveDate,
    pub panel: Panel,
    pub input: Option<Input>,
    pub typed: String,
    /// Cursor e seleção do campo em uso, seja o da busca ou o do painel.
    pub edit: Edit,
    /// Tarefa com as opções de lembrete abertas.
    pub todo_open: Option<usize>,
    /// O programa com as opções abertas em Sistema, e se já pediram para encerrar.
    pub proc_sort: Sort,
    pub aba: Aba,
    pub hitch: Option<Hitch>,
    pub proc_open: Option<(String, bool)>,
    /// Procurando a cidade mais próxima.
    pub locating: bool,
    pub place_error: Option<String>,
}

impl Model {
    /// Os vídeos entre os quais o animado reveza: os do canal dele, ou os guardados.
    pub fn turma(&self, fonte: &str) -> &[Salvo] {
        let has = |v: &[Salvo]| v.iter().any(|s| s.fonte == fonte);
        self.st.canais.iter().map(|c| &c.videos[..]).find(|v| has(v)).unwrap_or(&self.st.vivos)
    }

    /// O papel animado que vale no monitor escolhido na galeria.
    pub fn vivo(&self) -> Option<&Vivo> {
        match self.walls.at {
            Onde::Um(q) => {
                self.cfg.vivos.iter().find(|v| v.monitor == q).or(self.cfg.vivos.iter().find(|v| v.monitor.is_empty()))
            }
            _ => self.cfg.vivos.first(),
        }
    }

    /// A janela mais recente de um programa da lista de Sistema.
    pub fn window_of(&self, q: &Proc) -> Option<isize> {
        self.wins.iter().find(|w| w.app == q.name || !q.key.is_empty() && w.key == q.key).map(|w| w.hwnd)
    }

    pub fn new(cfg: Config, st: State) -> Model {
        let now = Local::now();
        let skin = Skin::new(cfg.tema, Palette::default(), &[], cfg.vidro());
        Model {
            walls: Walls::default(),
            cfg,
            st,
            photo: Palette::default(),
            blur: None,
            skin,
            now,
            sys: Sys::default(),
            media: None,
            spotify: Default::default(),
            lyrics: vec![],
            lyrics_busy: false,
            beat: [0.0; 3],
            vol: 0.0,
            music_vol: None,
            mute: false,
            bright: None,
            links: Links::default(),
            dark: true,
            autostart: false,
            weather: None,
            notifs: vec![],
            notif_error: None,
            ics: vec![],
            ics_error: None,
            coins: vec![],
            github: None,
            custom: HashMap::new(),
            flash: None,
            timer: None,
            apps: vec![],
            wins: vec![],
            icons: HashMap::new(),
            search: Search::default(),
            switch: Switch::default(),
            peek: Peek::default(),
            tray: vec![],
            sizes: HashMap::new(),
            month: now.date_naive(),
            day: now.date_naive(),
            panel: Panel::Agenda,
            input: None,
            typed: String::new(),
            edit: Edit::default(),
            todo_open: None,
            proc_sort: Sort::Cpu,
            aba: Aba::default(),
            hitch: None,
            proc_open: None,
            locating: false,
            place_error: None,
        }
    }

    /// O usuário já leu e permitiu este comando? Uma configuração copiada da internet não
    /// roda nada sozinha.
    pub fn permitted(&self, c: &Custom) -> bool {
        self.st.comandos_permitidos.contains(&c.comando)
    }

    pub fn skin_for(&self, look: Look) -> Skin {
        // a conta passa por todos os pontos do papel: uma vez por tema basta, não uma por quadro
        type Made = (Option<Arc<Img>>, Palette, Option<crate::theme::Col>, Vec<(Look, Skin)>);
        thread_local!(static MADE: std::cell::RefCell<Option<Made>> = const { std::cell::RefCell::new(None) });
        let cor = self.cfg.vidro();
        let same = |b: &Option<Arc<Img>>| match (b, &self.blur) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        MADE.with_borrow_mut(|c| {
            if !c.as_ref().is_some_and(|c| same(&c.0) && c.1 == self.photo && c.2 == cor) {
                *c = Some((self.blur.clone(), self.photo, cor, vec![]));
            }
            let known = c.as_ref().and_then(|c| c.3.iter().find(|s| s.0 == look)).map(|s| s.1);
            known.unwrap_or_else(|| {
                let px = self.blur.as_ref().map(|b| b.px.as_slice()).unwrap_or(&[]);
                let s = Skin::new(look, self.photo, px, cor);
                c.iter_mut().for_each(|c| c.3.push((look, s)));
                s
            })
        })
    }

    /// Eventos de um dia; o `usize` é o índice em `st.events` quando dá para apagar.
    pub fn events_on(&self, d: NaiveDate) -> Vec<(&Event, Option<usize>)> {
        let (a, b) = (d.and_time(Default::default()), d.and_time(Default::default()) + Days::days(1));
        let on = |e: &Event| e.start < b && (e.end > a || e.start >= a);
        let mut v: Vec<_> = self.ics.iter().filter(|e| on(e)).map(|e| (e, None)).collect();
        v.extend(self.st.events.iter().enumerate().filter(|(_, e)| on(e)).map(|(i, e)| (e, Some(i))));
        v.sort_by_key(|(e, _)| (!e.all_day, e.start));
        v
    }

    /// Próximo compromisso com hora marcada dentro de `within`.
    pub fn next_event(&self, within: Days) -> Option<&Event> {
        let now = self.now.naive_local();
        self.ics
            .iter()
            .chain(&self.st.events)
            .filter(|e| !e.all_day && e.start > now && e.start <= now + within)
            .min_by_key(|e| e.start)
    }

    pub fn screen_today(&self) -> Vec<(&str, u32)> {
        let mut v: Vec<_> = self
            .st
            .screen
            .get(&self.now.date_naive())
            .map(|m| m.iter().map(|(k, s)| (k.as_str(), *s)).collect())
            .unwrap_or_default();
        v.sort_by_key(|x: &(&str, u32)| std::cmp::Reverse(x.1));
        v
    }

    pub fn lyric(&self) -> Option<&str> {
        self.lyrics.get(self.lyric_at()?).map(|l| l.1.as_str()).filter(|s| !s.is_empty())
    }

    /// O verso de agora. Entra um instante antes, para o olho chegar junto com a voz.
    pub fn lyric_at(&self) -> Option<usize> {
        let t = self.media.as_ref()?.now() + LEAD;
        self.lyrics.partition_point(|l| l.0 <= t).checked_sub(1)
    }

    /// Quanto falta para o próximo verso, com a música tocando.
    pub fn next_lyric(&self) -> Option<Duration> {
        let m = self.media.as_ref().filter(|m| m.playing)?;
        let t = m.now() + LEAD;
        let next = self.lyrics.get(self.lyrics.partition_point(|l| l.0 <= t))?.0;
        Some(Duration::from_secs_f32((next - t).clamp(0.0, 3600.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_incompleta_usa_o_padrao() {
        let c: Config = toml::from_str("cidade = \"Recife\"\n[[personalizados]]\nnome='x'\ncomando='ver'").unwrap();
        assert_eq!(c.cidade, "Recife");
        assert!(c.alt_tab && c.personalizados[0].segundos > 0);
        let again: Config = toml::from_str(&toml::to_string_pretty(&c).unwrap()).unwrap();
        assert!(again == c, "salvar e reabrir não perde nada");
    }

    #[test]
    fn config_hostil_volta_aos_limites() {
        let c: Config = toml::from_str(
            r#"busca_na_web = "calc.exe "
            github = "../../x?y=1"
            moedas = ["bitcoin", "x&vs_currencies=usd"]
            calendarios = ["file:///c:/x", "http://a", "https://ok/a.ics"]
            [[personalizados]]
            nome = "a"
            comando = "del x"
            segundos = 9223372036854775807"#,
        )
        .unwrap();
        let c = c.checked();
        assert!(c.busca_na_web.starts_with("https://"));
        assert_eq!((c.github.as_str(), c.moedas.len(), c.calendarios.len()), ("xy1", 1, 1));
        assert_eq!(c.personalizados[0].segundos, 86_400);
        let m = Model::new(c.clone(), State::default());
        assert!(!m.permitted(&c.personalizados[0]), "comando novo pede licença");
    }

    #[test]
    fn eventos_do_dia_incluem_os_que_atravessam() {
        let mut m = Model::new(Config::default(), State::default());
        let d = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        let ev = |a: u32, b: i64| Event {
            title: "x".into(),
            start: d.and_hms_opt(a, 0, 0).unwrap(),
            end: d.and_hms_opt(a, 0, 0).unwrap() + Days::hours(b),
            all_day: false,
        };
        m.st.events = vec![ev(22, 5), ev(9, 0)];
        assert_eq!(m.events_on(d).len(), 2);
        assert_eq!(m.events_on(d + Days::days(1)).len(), 1);
        assert_eq!(m.events_on(d - Days::days(1)).len(), 0);
    }
}
