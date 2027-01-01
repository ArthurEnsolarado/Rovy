//! Threads que buscam dados. Cada uma manda `Msg` para a thread da interface e nunca a trava.

use crate::gfx::{self, Img, Src};
use crate::guarda::{hold, system};
use crate::idioma::tr;
use crate::input::WM_SWITCH_KEY;
use crate::model::*;
use crate::papel::{self, Find, PaperCmd, Wall};
use crate::parse::{self, Event, fold};
use crate::search::{self, Index};
use crate::sonda;
use crate::tf;
use crate::theme::Palette;
use crate::wins::{self, hwnd, stem};
use chrono::{Duration as Days, Local, NaiveDate, NaiveDateTime};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};
use windows::Devices::Enumeration::*;
use windows::Devices::Radios::*;
use windows::Foundation::{IReference, TimeSpan};
use windows::Media::Control::*;
use windows::Networking::Connectivity::NetworkInformation;
use windows::Storage::Streams::DataReader;
use windows::UI::Notifications::Management::*;
use windows::UI::Notifications::*;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::Audio::Endpoints::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

pub const WM_SVC: u32 = WM_SWITCH_KEY + 1;

pub enum Msg {
    /// Um programa foi encerrado: nome, processos que caíram e que recusaram.
    Killed(String, usize, usize),
    Sys(Sys),
    Volume(f32, bool),
    Hitch(Hitch),
    /// Volume e mudo só do player; nada se não dá para saber quais sons são dele.
    MusicVol(Option<(f32, bool)>),
    Media(Option<Media>),
    /// De qual música, e os versos.
    Lyrics(String, Vec<(f32, String)>),
    Links(Links),
    Weather(Option<Weather>),
    Coins(Vec<(String, f64, f64)>),
    Github(Option<Vec<u32>>),
    Ics(Vec<Event>, Option<String>),
    Notifs(std::result::Result<Vec<Notif>, String>),
    Custom(usize, String),
    Icon(String, Option<Arc<Img>>),
    Index(Index),
    Disks(crate::acha::Files),
    Photo(Palette, Option<Arc<Img>>),
    Bright(f32),
    Info(String),
    Walls(u64, std::result::Result<(Vec<Wall>, bool), String>),
    Thumb(u64, String, Option<Arc<Img>>),
    /// Um punhado de papéis já conferidos, com as miniaturas.
    /// A busca de papéis trocou a palavra digitada por esta.
    Corrigido(u64, String),
    WallBit(u64, Vec<(Wall, Option<Arc<Img>>)>),
    WallNow(papel::Agora),
    WallBusy(String, f32),
    /// O que estava em cada monitor antes da troca.
    WallBefore(Vec<Antigo>),
    WallDone(std::result::Result<String, String>),
    Tray(Vec<Tray>),
    Place(std::result::Result<String, String>),
    Vivo(crate::vivo::Conta),
    Canal(u64, crate::vivo::Canal),
    /// O arquivo escolhido para o papel animado.
    VivoFile(String),
    Spotify(Box<crate::spotify::Tela>),
}

pub enum AudioCmd {
    Set(f32),
    Mute,
    /// Só o player, como no misturador do Windows: volume e mudo.
    Music(f32, bool),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MediaCmd {
    Toggle,
    Next,
    Prev,
    Seek(f32),
}
pub enum NetCmd {
    Cfg(Config),
    Lyrics(String, String, f32),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LinkCmd {
    Wifi,
    Bluetooth,
}
pub enum LoadCmd {
    Icon(String),
    Index,
    Disks,
    Wallpaper,
    /// A cidade mais próxima, perguntando a posição ao Windows.
    Place,
}

#[derive(Clone)]
pub struct Out {
    tx: Sender<Msg>,
    hwnd: isize,
}
impl Out {
    #[cfg(test)]
    pub fn new(tx: Sender<Msg>) -> Out {
        Out { tx, hwnd: 0 }
    }
    pub fn send(&self, m: Msg) {
        if self.tx.send(m).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(hwnd(self.hwnd)), WM_SVC, WPARAM(0), LPARAM(0));
            }
        }
    }
}

pub struct Services {
    pub out: Out,
    pub audio: Sender<AudioCmd>,
    pub media: Sender<MediaCmd>,
    pub net: Sender<NetCmd>,
    pub links: Sender<LinkCmd>,
    pub load: Sender<LoadCmd>,
    pub bright: Sender<f32>,
    pub notifs: Sender<bool>,
    pub custom: Sender<Vec<Custom>>,
    pub find: Sender<Find>,
    pub paper: Sender<PaperCmd>,
    pub vivo: Sender<Vec<crate::vivo::Vivo>>,
    pub spotify: Sender<crate::spotify::Cmd>,
}

fn worker<T: Send + 'static>(out: &Out, f: impl FnOnce(Receiver<T>, Out) + Send + 'static) -> Sender<T> {
    let (tx, rx) = channel();
    let out = out.clone();
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        // um pânico derruba só este serviço, nunca o app
        hold(|| f(rx, out));
    });
    tx
}

/// Espera um comando por até `d`. `Err` quando o app acabou.
fn wait<T>(rx: &Receiver<T>, d: Duration) -> std::result::Result<Option<T>, ()> {
    match rx.recv_timeout(d) {
        Ok(v) => Ok(Some(v)),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(_) => Err(()),
    }
}

pub fn start(main: HWND) -> (Services, Receiver<Msg>) {
    // Sem isto, quando a última thread COM termina o Windows descarrega DLLs que ainda
    // estão em cache, e o próximo uso lê memória que não existe mais.
    unsafe {
        let _ = CoIncrementMTAUsage();
    }
    let (tx, rx) = channel();
    let out = Out { tx, hwnd: main.0 as isize };
    let _ = worker::<()>(&out, |_, o| sys(o));
    let _ = worker::<()>(&out, |_, o| crate::caixa::watch(o));
    crate::tray::start(out.clone());
    let s = Services {
        out: out.clone(),
        audio: worker(&out, audio),
        media: worker(&out, media),
        net: worker(&out, net),
        links: worker(&out, links),
        load: worker(&out, loader),
        bright: worker(&out, bright),
        notifs: worker(&out, notifs),
        custom: worker(&out, custom),
        find: worker(&out, papel::finder),
        paper: worker(&out, papel::changer),
        vivo: worker(&out, crate::vivo::dono),
        spotify: worker(&out, crate::spotify::dono),
    };
    let _ = s.load.send(LoadCmd::Wallpaper);
    let _ = s.load.send(LoadCmd::Index);
    (s, rx)
}

impl Services {
    pub fn config(&self, m: &Model) {
        let c = &m.cfg;
        let _ = self.net.send(NetCmd::Cfg(c.clone()));
        let _ = self.notifs.send(c.ler_notificacoes);
        let _ = self.spotify.send(crate::spotify::Cmd::Conta(c.spotify.clone()));
        WEB.store(c.navegador_no_player, Relaxed);
        let mut run = c.personalizados.clone();
        for x in run.iter_mut().filter(|x| !m.permitted(x)) {
            x.comando.clear();
        }
        let _ = self.custom.send(run);
    }
}

// ---------------------------------------------------------------- sistema

fn ft(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}

fn sys(out: Out) {
    let mut s = Sys::default();
    let (mut last_cpu, mut last_net) = ((0u64, 0u64), None::<(u64, u64, Instant)>);
    let mut last_procs: HashMap<u32, u64> = HashMap::new();
    let mut last_total = 0u64;
    let mut turn = 0u32;
    let (hard, card) = sonda::hard();
    s.hard = Arc::new(hard);
    let mut hist = (0u64, 0u64, Instant::now() - Duration::from_secs(9));
    let mut probe = None;
    loop {
        let open = sonda::WATCH.load(Relaxed);
        if !open {
            (probe, s.live) = (None, None);
        } else if probe.is_none() {
            probe = sonda::Probe::new(card);
            thread::sleep(Duration::from_millis(250)); // as taxas precisam de duas leituras
        }
        unsafe {
            let (mut i, mut k, mut u) = Default::default();
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let (idle, total) = (ft(i), ft(k) + ft(u));
                let (di, dt) = (idle.wrapping_sub(last_cpu.0), total.wrapping_sub(last_cpu.1));
                if last_cpu.1 > 0 && dt > 0 {
                    s.cpu = (1.0 - di as f32 / dt as f32).clamp(0.0, 1.0);
                    // o gráfico anda de 2 em 2 segundos, por mais rápido que o painel atualize
                    if hist.2.elapsed() > Duration::from_millis(1900) {
                        let (di, dt) = (idle.wrapping_sub(hist.0), total.wrapping_sub(hist.1));
                        if hist.1 > 0 && dt > 0 {
                            s.cpu_hist.push_back((1.0 - di as f32 / dt as f32).clamp(0.0, 1.0));
                            s.mem_hist.push_back((s.mem_used as f64 / s.mem_total.max(1) as f64) as f32);
                            s.net_hist.push_back(s.down as f32);
                        }
                        for h in [&mut s.cpu_hist, &mut s.mem_hist, &mut s.net_hist] {
                            if h.len() > 60 {
                                h.pop_front();
                            }
                        }
                        hist = (idle, total, Instant::now());
                    }
                }
                last_cpu = (idle, total);
            }
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                s.mem_total = m.ullTotalPhys;
                s.mem_used = m.ullTotalPhys - m.ullAvailPhys;
                s.commit = (m.ullTotalPageFile.saturating_sub(m.ullAvailPageFile), m.ullTotalPageFile);
            }
            let _ = GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut s.disk_total), Some(&mut s.disk_free));
            let mut p = SYSTEM_POWER_STATUS::default();
            s.battery =
                (GetSystemPowerStatus(&mut p).is_ok() && p.BatteryFlag & 128 == 0 && p.BatteryLifePercent <= 100)
                    .then_some((p.BatteryLifePercent, p.ACLineStatus == 1));
            let mut t = std::ptr::null_mut();
            if GetIfTable2(&mut t).is_ok() && !t.is_null() {
                let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
                // só placas de verdade: os filtros virtuais contariam o mesmo byte várias vezes
                let (d, u) = rows
                    .iter()
                    .filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 == 1)
                    .fold((0u64, 0u64), |a, r| (a.0 + r.InOctets, a.1 + r.OutOctets));
                FreeMibTable(t.cast());
                if let Some((ld, lu, at)) = last_net {
                    let sec = at.elapsed().as_secs_f64().max(0.1);
                    s.down = (d.saturating_sub(ld) as f64 / sec) as u64;
                    s.up = (u.saturating_sub(lu) as f64 / sec) as u64;
                }
                last_net = Some((d, u, Instant::now()));
            }
        }
        let mut cards = HashMap::new();
        if let Some(p) = &probe {
            let (live, each) = p.read(&s.hard);
            (s.live, cards) = (Some(live), each);
        }
        if turn % 3 == 0 || open {
            let total = last_cpu.1;
            let sort = Sort::of(sonda::SORT.load(Relaxed));
            let (procs, seen) = procs(&last_procs, total.saturating_sub(last_total), &cards, sort);
            s.count = seen.len() as u32;
            if !last_procs.is_empty() {
                s.procs = procs;
            }
            (last_procs, last_total) = (seen, total);
        }
        turn += 1;
        out.send(Msg::Sys(s.clone()));
        sonda::rest(Duration::from_secs(if turn < 3 || open { 1 } else { 2 }));
    }
}

fn procs(
    last: &HashMap<u32, u64>,
    total: u64,
    cards: &HashMap<u32, f32>,
    sort: Sort,
) -> (Vec<Proc>, HashMap<u32, u64>) {
    let (mut by, mut seen) = (HashMap::<String, (Proc, u32)>::new(), HashMap::new());
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return Default::default() };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) {
                let (mut c, mut x, mut k, mut u) = Default::default();
                let mut mem = PROCESS_MEMORY_COUNTERS_EX2::default();
                if GetProcessTimes(p, &mut c, &mut x, &mut k, &mut u).is_ok() {
                    let t = ft(k) + ft(u);
                    let used = last.get(&e.th32ProcessID).map(|l| t.saturating_sub(*l)).unwrap_or(0);
                    seen.insert(e.th32ProcessID, t);
                    // o que é só dele, como no Gerenciador; Windows antigo não conta e dá o total
                    let size = size_of_val(&mem) as u32;
                    let to = (&raw mut mem).cast::<PROCESS_MEMORY_COUNTERS>();
                    let own = GetProcessMemoryInfo(p, to, size).is_ok();
                    if !own {
                        let _ = GetProcessMemoryInfo(p, to, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
                    }
                    let end = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
                    let a = by.entry(stem(&String::from_utf16_lossy(&e.szExeFile[..end]))).or_default();
                    a.0.cpu += if total > 0 { used as f32 / total as f32 } else { 0.0 };
                    a.0.mem += if own { mem.PrivateWorkingSetSize } else { mem.WorkingSetSize } as u64;
                    a.0.gpu += cards.get(&e.th32ProcessID).copied().unwrap_or(0.0);
                    a.1 = e.th32ProcessID;
                }
                let _ = CloseHandle(p);
            }
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    let mut all: Vec<_> = by.into_iter().collect();
    all.sort_by(|a, b| sort.cmp(&a.1.0, &b.1.0));
    // só os primeiros precisam de um nome bonito; auxiliares se somam ao app deles
    let mut v: Vec<Proc> = Vec::new();
    for (raw, (Proc { cpu, mem, gpu, .. }, pid)) in all.into_iter().take(14) {
        let exe = wins::exe_of_pid(pid);
        let name = wins::friendly(if exe.is_empty() { &raw } else { &exe });
        match v.iter_mut().find(|x| x.name == name) {
            Some(x) => (x.cpu, x.mem, x.gpu) = (x.cpu + cpu, x.mem + mem, (x.gpu + gpu).min(1.0)),
            None => v.push(Proc { name, key: wins::icon_key(&exe), exe, cpu, mem, gpu }),
        }
    }
    v.sort_by(|a, b| sort.cmp(a, b));
    v.truncate(6);
    (v, seen)
}

// ---------------------------------------------------------------- som e brilho

fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}

/// Quem está tocando, como o Windows o identifica.
pub static PLAYER: Mutex<String> = Mutex::new(String::new());

/// O player da vez é o aplicativo do Spotify?
pub fn is_spotify() -> bool {
    PLAYER.lock().unwrap_or_else(|e| e.into_inner()).to_lowercase().contains("spotify")
}

/// O programa dono desta sessão de som é o player `id`? O nome curto vem de programas comuns
/// ("Spotify.exe", "Chrome"); os da loja trazem o identificador completo.
fn plays(id: &str, aumid: &str, exe: &str) -> bool {
    let (id, exe) = (id.to_lowercase(), stem(exe.rsplit('\\').next().unwrap_or(exe)).to_lowercase());
    !id.is_empty() && (id == aumid.to_lowercase() || exe.len() > 2 && id.contains(&exe))
}

fn code(id: &str) -> bool {
    id.len() >= 12 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Os sons do player: o medidor de cada um e, quando são mesmo dele, o volume.
type Sound = (IAudioMeterInformation, Option<ISimpleAudioVolume>);

/// Só os sons do player: aviso do Windows ou jogo não mexem nas barrinhas dele, nem o volume dele
/// mexe nos outros.
fn sounds(id: &str) -> Result<Vec<Sound>> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let m: IAudioSessionManager2 = e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)?;
        let all = m.GetSessionEnumerator()?;
        let mine = (0..all.GetCount()?.min(200)).filter_map(|i| {
            let s = all.GetSession(i).ok()?;
            let pid = s.cast::<IAudioSessionControl2>().ok()?.GetProcessId().ok()?;
            let (aumid, exe) = wins::process(pid);
            plays(id, &aumid, &exe).then(|| Some((s.cast().ok()?, s.cast().ok())))?
        });
        let mine: Vec<_> = mine.collect();
        // Nem todo player diz quem é (o Firefox manda só um código): aí vale o som do PC. Os que
        // dizem podem sumir da lista por um instante, e então é silêncio.
        if mine.is_empty() && code(id) { Ok(vec![(meter()?, None)]) } else { Ok(mine) }
    }
}

/// Força do som do player (f32 em bits), lida só enquanto alguém a mostra. É o medidor do
/// próprio Windows: nenhum áudio é gravado.
pub static LEVEL: AtomicU32 = AtomicU32::new(0);
pub static LISTEN: AtomicBool = AtomicBool::new(false);

fn meter() -> Result<IAudioMeterInformation> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eMultimedia)?.Activate(CLSCTX_ALL, None)
    }
}

fn audio(rx: Receiver<AudioCmd>, out: Out) {
    let mut last = None;
    let mut ep = endpoint().ok();
    let mut age = Instant::now();
    let (mut ear, mut whose, mut heard) = (None, String::new(), false);
    let mut seen = Instant::now() - Duration::from_secs(1);
    let mut music = None;
    while let Ok(cmd) = wait(&rx, Duration::from_millis(if LISTEN.load(Relaxed) { 30 } else { 250 })) {
        let now = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
        if *now != whose {
            whose.clone_from(&now);
            ear = None;
        }
        drop(now);
        if ear.is_none() && !whose.is_empty() {
            ear = sounds(&whose).ok();
        }
        if LISTEN.load(Relaxed) {
            let peak = |e: &Sound| unsafe { e.0.GetPeakValue() }.unwrap_or(0.0);
            let v = ear.iter().flatten().map(peak).fold(0.0, f32::max);
            // sem programa para ouvir, só o último zero
            if ear.is_some() || heard {
                LEVEL.store(v.to_bits(), Relaxed);
            }
            heard = ear.is_some();
        }
        if cmd.is_none() && seen.elapsed() < Duration::from_millis(230) {
            continue;
        }
        seen = Instant::now();
        // o aparelho padrão pode mudar (fone conectado)
        if ep.is_none() || age.elapsed() > Duration::from_secs(3) {
            ep = endpoint().ok();
            // com a música parada os sons dele não mudam: procura de novo só se faltou achar
            if LISTEN.load(Relaxed) || cmd.is_some() || ear.as_ref().is_none_or(Vec::is_empty) {
                ear = if whose.is_empty() { None } else { sounds(&whose).ok() };
            }
            age = Instant::now();
        }
        let Some(e) = &ep else { continue };
        let own = || ear.iter().flatten().filter_map(|s: &Sound| s.1.as_ref());
        unsafe {
            for c in cmd.into_iter().chain(rx.try_iter()) {
                let _ = match c {
                    AudioCmd::Set(v) => {
                        let _ = e.SetMute(false, std::ptr::null());
                        e.SetMasterVolumeLevelScalar(v.clamp(0.0, 1.0), std::ptr::null())
                    }
                    AudioCmd::Music(v, mute) => {
                        for s in own() {
                            let _ = s.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
                            let _ = s.SetMute(mute, std::ptr::null());
                        }
                        Ok(())
                    }
                    AudioCmd::Mute => e.GetMute().and_then(|m| e.SetMute(!m.as_bool(), std::ptr::null())),
                };
            }
            if let (Ok(v), Ok(m)) = (e.GetMasterVolumeLevelScalar(), e.GetMute()) {
                let now = ((v * 100.0).round() / 100.0, m.as_bool());
                if last != Some(now) {
                    last = Some(now);
                    out.send(Msg::Volume(now.0, now.1));
                }
            }
            let now = own()
                .find_map(|s| Some(((s.GetMasterVolume().ok()? * 100.0).round() / 100.0, s.GetMute().ok()?.as_bool())));
            if music != now {
                music = now;
                out.send(Msg::MusicVol(now));
            }
        }
    }
}

/// Fala DDC/CI com o monitor principal. `set` em 0..1; devolve o valor atual.
fn ddc(set: Option<f32>) -> Option<f32> {
    unsafe {
        let mon = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut n = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &mut n).ok()?;
        let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
        GetPhysicalMonitorsFromHMONITOR(mon, &mut v).ok()?;
        let h = v.first()?.hPhysicalMonitor;
        let (mut lo, mut cur, mut hi) = (0, 0, 0);
        let mut got = None;
        if GetMonitorBrightness(h, &mut lo, &mut cur, &mut hi) != 0 && hi > lo {
            let mut f = (cur - lo) as f32 / (hi - lo) as f32;
            if let Some(s) = set {
                let want = lo + ((hi - lo) as f32 * s.clamp(0.0, 1.0)).round() as u32;
                if SetMonitorBrightness(h, want) != 0 {
                    f = s;
                }
            }
            got = Some(f);
        }
        let _ = DestroyPhysicalMonitors(&v);
        got
    }
}

fn bright(rx: Receiver<f32>, out: Out) {
    if let Some(v) = ddc(None) {
        out.send(Msg::Bright(v));
    }
    while let Ok(v) = rx.recv() {
        // o monitor é lento: só o último valor importa
        let v = rx.try_iter().last().unwrap_or(v);
        ddc(Some(v));
    }
}

// ---------------------------------------------------------------- música

type Session = GlobalSystemMediaTransportControlsSession;

fn cover(s: &Session) -> Result<Arc<Img>> {
    let st = s.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    let n = st.Size()?.min(20_000_000) as u32;
    let rd = DataReader::CreateDataReader(&st.GetInputStreamAt(0)?)?;
    let n = rd.LoadAsync(n)?.join()?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b)?;
    gfx::decode(Src::Bytes(&b), 256)
}

fn read_media(s: &Session, art: &mut (String, Option<Arc<Img>>, u8)) -> Result<Media> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (p.Title()?.to_string(), p.Artist()?.to_string());
    let id = format!("{title}\n{artist}");
    if art.0 != id {
        *art = (id, None, 0);
    }
    // A capa costuma chegar um instante depois do título.
    if art.1.is_none() && art.2 < 6 {
        art.1 = cover(s).ok();
        art.2 += 1;
    }
    let playing =
        s.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let sec = |t: TimeSpan| t.Duration as f32 / 1e7;
    let (mut pos, mut dur) = (0.0, 0.0);
    if let Ok(t) = s.GetTimelineProperties() {
        dur = t.EndTime().map(sec).unwrap_or(0.0);
        pos = t.Position().map(sec).unwrap_or(0.0);
        // A posição vale para a hora em que o app a publicou, não para agora.
        if playing && let Ok(at) = t.LastUpdatedTime() {
            let unix = at.UniversalTime as f64 / 1e7 - 11_644_473_600.0;
            let age = Local::now().timestamp_millis() as f64 / 1000.0 - unix;
            if (0.0..36_000.0).contains(&age) {
                pos += age as f32;
            }
        }
        if dur > 0.0 {
            pos = pos.min(dur);
        }
    }
    Ok(Media { web: false, title, artist, playing, pos, dur, at: Instant::now(), cover: art.1.clone() })
}

/// Abas do navegador entram no player?
static WEB: AtomicBool = AtomicBool::new(false);

/// Uma aba comum do navegador. Site instalado como app ("Chrome._crx_…") conta como app.
fn browser(id: &str) -> bool {
    let id = id.to_lowercase();
    // o Firefox se apresenta com um código
    let known = ["chrome", "msedge", "brave", "opera", "vivaldi", "firefox", "chromium", "thorium", "zen", "arc"];
    // e o navegador embutido num programa é o programa
    !id.contains("_crx_")
        && !id.contains("webview2")
        && (code(&id) || known.iter().any(|k| stem(&id).to_lowercase().starts_with(k)))
}

/// Qual dos players abertos seguir: (navegador?, tocando?) de cada um e qual o Windows aponta.
fn prefer(all: &[(bool, bool)], current: Option<usize>, web: bool) -> Option<usize> {
    let ok = |i: &usize| web || !all[*i].0;
    let playing = || (0..all.len()).filter(ok).find(|i| all[*i].1);
    current.filter(ok).filter(|i| web || all[*i].1).or_else(playing).or(current.filter(ok)).or((0..all.len()).find(ok))
}

type Player = windows::Media::Control::GlobalSystemMediaTransportControlsSession;

fn pick(mgr: &GlobalSystemMediaTransportControlsSessionManager) -> Option<Player> {
    let name = |s: &Player| s.SourceAppUserModelId().map(|i| i.to_string()).unwrap_or_default();
    let now = mgr.GetCurrentSession().ok();
    let web = WEB.load(Relaxed);
    if now.as_ref().is_some_and(|s| web || !browser(&name(s)) && playing(s)) {
        return now;
    }
    let all: Vec<Player> = mgr.GetSessions().ok()?.into_iter().collect();
    let current = now.as_ref().and_then(|n| all.iter().position(|s| name(s) == name(n)));
    let v: Vec<_> = all.iter().map(|s| (browser(&name(s)), playing(s))).collect();
    prefer(&v, current, web).map(|i| all[i].clone())
}

fn playing(s: &Player) -> bool {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|p| p == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
}

fn media(rx: Receiver<MediaCmd>, out: Out) {
    let Ok(mgr) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|a| a.join()) else {
        return;
    };
    let mut art = Default::default();
    let mut had = false;
    let (mut last, mut read_at) = (None, Instant::now() - Duration::from_secs(5));
    while let Ok(cmd) = wait(&rx, Duration::from_millis(200)) {
        let s = pick(&mgr);
        // Pausar no próprio player aparece logo; o resto (título, capa) pode esperar mais.
        let state = s.as_ref().and_then(|s| s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).ok());
        if cmd.is_none() && state == last && read_at.elapsed() < Duration::from_millis(800) {
            continue;
        }
        (last, read_at) = (state, Instant::now());
        if let (Some(c), Some(s)) = (cmd, &s) {
            let _ = match c {
                MediaCmd::Toggle => s.TryTogglePlayPauseAsync().and_then(|a| a.join()),
                MediaCmd::Next => s.TrySkipNextAsync().and_then(|a| a.join()),
                MediaCmd::Prev => s.TrySkipPreviousAsync().and_then(|a| a.join()),
                MediaCmd::Seek(t) => s.TryChangePlaybackPositionAsync((t as f64 * 1e7) as i64).and_then(|a| a.join()),
            };
            thread::sleep(Duration::from_millis(120));
        }
        let id = s.as_ref().and_then(|s| s.SourceAppUserModelId().ok()).map(|i| i.to_string()).unwrap_or_default();
        *PLAYER.lock().unwrap_or_else(|e| e.into_inner()) = id.clone();
        let mut m = s.and_then(|s| read_media(&s, &mut art).ok()).filter(|m| !m.title.is_empty());
        if let Some(m) = &mut m {
            m.web = browser(&id);
        }
        if m.is_some() || had {
            had = m.is_some();
            out.send(Msg::Media(m));
        }
    }
}

// ---------------------------------------------------------------- internet

pub struct Http(ureq::Agent);

impl Http {
    pub fn new() -> Http {
        use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
        // TLS do próprio Windows, com os certificados que ele confia
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let cfg = ureq::Agent::config_builder()
            .tls_config(tls)
            .user_agent(concat!("Rovy/", env!("CARGO_PKG_VERSION")))
            .https_only(true) // vale também para onde um servidor tentar redirecionar
            .max_redirects(5)
            .timeout_global(Some(Duration::from_secs(20)));
        Http(cfg.build().into())
    }
    /// Baixa um arquivo de um dos servidores conhecidos, com teto de tamanho.
    pub fn bytes(
        &self,
        url: &str,
        max: u64,
        secs: u64,
        mut tell: impl FnMut(f32),
    ) -> std::result::Result<Vec<u8>, String> {
        use std::io::Read;
        if !papel::allowed(url) {
            return Err(tr("Endereço fora da lista permitida").into());
        }
        let ask = self.0.get(url).config().max_redirects(0).timeout_global(Some(Duration::from_secs(secs))).build();
        let mut res = ask.call().map_err(|e| match e {
            ureq::Error::StatusCode(c) => tf!("O servidor respondeu {}", c),
            _ => tr("Sem conexão com o servidor").to_string(),
        })?;
        let total = res.body().content_length();
        if total.is_some_and(|n| n > max) {
            return Err(tr("Arquivo grande demais").into());
        }
        let mut out = Vec::new();
        let mut buf = vec![0u8; 64 << 10];
        let mut rd = res.body_mut().as_reader();
        loop {
            let n = rd.read(&mut buf).map_err(|_| tr("A conexão caiu no meio"))?;
            if n == 0 {
                return Ok(out);
            }
            if (out.len() + n) as u64 > max {
                return Err(tr("Arquivo grande demais").into());
            }
            out.extend_from_slice(&buf[..n]);
            if let Some(t) = total.filter(|t| *t > 0) {
                tell((out.len() as f32 / t as f32).min(1.0));
            }
        }
    }
    /// Baixa direto para o disco, por um nome provisório. `tell` devolve falso para desistir.
    /// Quem chama já conferiu o servidor.
    pub fn arquivo(
        &self,
        url: &str,
        to: &std::path::Path,
        max: u64,
        tell: impl FnMut(f32) -> bool,
    ) -> std::io::Result<()> {
        self.arquivo_de(url, "", to, max, tell)
    }
    /// O texto de uma página que a pessoa colou, até `max` bytes.
    pub fn pagina(&self, url: &str, max: u64) -> std::result::Result<String, String> {
        use std::io::Read;
        let ask = self.0.get(url).header("Accept", "text/html,*/*;q=0.5");
        let mut r = ask.call().map_err(|e| e.to_string())?;
        let mut b = vec![];
        r.body_mut().as_reader().take(max).read_to_end(&mut b).map_err(|e| e.to_string())?;
        Ok(String::from_utf8_lossy(&b).into_owned())
    }
    /// Quantos bytes tem o arquivo, sem baixá-lo.
    pub fn tamanho(&self, url: &str, from: &str) -> Option<u64> {
        let r = self.0.head(url).header("Referer", from).call().ok()?;
        r.headers().get("content-length")?.to_str().ok()?.parse().ok().filter(|n| *n > 0)
    }
    /// `from`: a página de onde ele vem, como o navegador diria. Com ela, segue redirecionamentos.
    pub fn arquivo_de(
        &self,
        url: &str,
        from: &str,
        to: &std::path::Path,
        max: u64,
        mut tell: impl FnMut(f32) -> bool,
    ) -> std::io::Result<()> {
        use std::io::{Error, Read, Write};
        let hops = if from.is_empty() { 0 } else { 5 };
        let ask = self.0.get(url).config().max_redirects(hops).timeout_global(Some(Duration::from_secs(600))).build();
        let ask = if from.is_empty() { ask } else { ask.header("Referer", from) };
        let mut res = ask.call().map_err(Error::other)?;
        let total = res.body().content_length().unwrap_or(0);
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = to.with_extension(format!("{:?}.parte", Instant::now()).replace(|c: char| !c.is_ascii_digit(), ""));
        let mut run = || {
            let mut f = std::fs::File::create(&tmp)?;
            let mut rd = res.body_mut().as_reader();
            let (mut buf, mut got, mut said) = (vec![0u8; 256 << 10], 0u64, 0.0);
            loop {
                let n = rd.read(&mut buf)?;
                got += n as u64;
                if got > max || total > max || n == 0 && got < total {
                    return Err(Error::other("tamanho"));
                }
                if n == 0 {
                    break;
                }
                f.write_all(&buf[..n])?;
                let now = if total > 0 { got as f32 / total as f32 } else { 0.0 };
                if now >= said + 0.02 {
                    said = now;
                    if !tell(now) {
                        return Err(Error::other("desistiu"));
                    }
                }
            }
            drop(f);
            std::fs::rename(&tmp, to)
        };
        run().inspect_err(|_| _ = std::fs::remove_file(&tmp))
    }
    /// Um pedido ao Spotify: a resposta e o que veio nela, também nos erros. Nada se não há rede.
    /// Com chave o corpo é JSON; sem ela, um formulário (o login).
    pub fn spotify(&self, how: &str, url: &str, key: Option<&str>, body: Option<&str>) -> Option<(u16, Value)> {
        if !["https://api.spotify.com/v1/", "https://accounts.spotify.com/api/token"].iter().any(|h| url.starts_with(h))
        {
            return None;
        }
        let kind = if key.is_some() { "application/json" } else { "application/x-www-form-urlencoded" };
        let mut ask = ureq::http::Request::builder().method(how).uri(url).header("Content-Type", kind);
        if let Some(k) = key {
            ask = ask.header("Authorization", format!("Bearer {k}"));
        }
        let ask = ask.body(body.unwrap_or("").to_string()).ok()?;
        let ask = self.0.configure_request(ask).http_status_as_error(false).max_redirects(0).build();
        let mut r = self.0.run(ask).ok()?;
        let v = r.body_mut().with_config().limit(4 << 20).read_to_string().unwrap_or_default();
        Some((r.status().as_u16(), serde_json::from_str(&v).unwrap_or(Value::Null)))
    }
    pub fn text(&self, url: &str) -> std::result::Result<String, String> {
        // Sem o endereço no erro: o de uma agenda é segredo.
        self.0.get(url).call().and_then(|mut r| r.body_mut().read_to_string()).map_err(|e| match e {
            ureq::Error::StatusCode(c) => tf!("o servidor respondeu {}", c),
            ureq::Error::Timeout(_) => tr("demorou demais").into(),
            _ => tr("sem conexão").into(),
        })
    }
    pub fn json(&self, url: &str) -> Option<Value> {
        serde_json::from_str(&self.text(url).ok()?).ok()
    }
}

pub fn esc(s: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    s.bytes().map(|b| if plain(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

/// O nome no player raramente é o do acervo ("… - Remastered 2011", "(feat. …)", dois artistas):
/// procura pelo nome limpo e fica com a gravação de duração mais parecida.
fn find_lyrics(h: &Http, title: &str, artist: &str, dur: f32) -> Option<Vec<(f32, String)>> {
    let (t, a) = parse::song(title, artist);
    let v = h.json(&format!("https://lrclib.net/api/search?track_name={}&artist_name={}", esc(&t), esc(&a)))?;
    let off = |x: &Value| (f(&x["duration"]) - dur).abs();
    let all = v.as_array()?.iter().filter(|x| x["syncedLyrics"].is_string() && off(x) <= 3.0);
    let best = all.min_by(|a, b| off(a).total_cmp(&off(b)))?;
    Some(parse::lrc(best["syncedLyrics"].as_str()?))
}

fn weather(h: &Http, city: &str) -> Option<Weather> {
    // cidade conhecida: nem precisa perguntar onde fica
    if let Some((lat, lon)) = crate::cidades::center(city) {
        return forecast(h, lat, lon, city);
    }
    let g = h.json(&format!(
        "https://geocoding-api.open-meteo.com/v1/search?count=1&language={}&name={}",
        crate::idioma::codigo(),
        esc(city)
    ))?;
    let g = &g["results"][0];
    let (lat, lon) = (g["latitude"].as_f64()?, g["longitude"].as_f64()?);
    forecast(h, lat, lon, g["name"].as_str().unwrap_or(city))
}

fn forecast(h: &Http, lat: f64, lon: f64, name: &str) -> Option<Weather> {
    let v = h.json(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&timezone=auto&forecast_days=7\
&current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,weather_code\
&hourly=temperature_2m,precipitation_probability&daily=weather_code,temperature_2m_max,temperature_2m_min"
    ))?;
    parse_weather(&v, name)
}

fn parse_weather(v: &Value, city: &str) -> Option<Weather> {
    let (c, h, d) = (&v["current"], &v["hourly"], &v["daily"]);
    let now = NaiveDateTime::parse_from_str(c["time"].as_str()?, "%Y-%m-%dT%H:%M").ok()?;
    let hours = h["time"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let t = NaiveDateTime::parse_from_str(t.as_str()?.get(..16)?, "%Y-%m-%dT%H:%M").ok()?;
            Some((t, f(&h["temperature_2m"][i]), f(&h["precipitation_probability"][i])))
        })
        .filter(|x| x.0 + Days::hours(1) > now)
        .take(24)
        .collect();
    let days = d["time"]
        .as_array()?
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            Some((
                NaiveDate::parse_from_str(t.as_str()?.get(..10)?, "%Y-%m-%d").ok()?,
                d["weather_code"][i].as_i64()? as i32,
                f(&d["temperature_2m_min"][i]),
                f(&d["temperature_2m_max"][i]),
            ))
        })
        .collect();
    Some(Weather {
        city: city.into(),
        temp: f(&c["temperature_2m"]),
        feels: f(&c["apparent_temperature"]),
        humidity: f(&c["relative_humidity_2m"]),
        wind: f(&c["wind_speed_10m"]),
        code: c["weather_code"].as_i64()? as i32,
        hours,
        days,
    })
}

fn coins(h: &Http, ids: &[String]) -> Option<Vec<(String, f64, f64)>> {
    let v = h.json(&format!(
        "https://api.coingecko.com/api/v3/simple/price?vs_currencies=brl&include_24hr_change=true&ids={}",
        esc(&ids.join(","))
    ))?;
    Some(
        ids.iter()
            .filter_map(|id| {
                Some((id.clone(), v[id]["brl"].as_f64()?, v[id]["brl_24h_change"].as_f64().unwrap_or(0.0)))
            })
            .collect(),
    )
}

fn github(h: &Http, user: &str) -> Option<Vec<u32>> {
    let v = h.json(&format!("https://api.github.com/users/{}/events/public?per_page=100", esc(user)))?;
    let today = Local::now().date_naive();
    let mut out = vec![0; 14];
    for e in v.as_array()? {
        let Some(t) = e["created_at"].as_str().and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()) else {
            continue;
        };
        let ago = (today - t.with_timezone(&Local).date_naive()).num_days();
        if (0..14).contains(&ago) {
            out[13 - ago as usize] += 1;
        }
    }
    Some(out)
}

fn calendars(h: &Http, urls: &[String]) -> (Vec<Event>, Option<String>) {
    let start = Local::now().date_naive().and_time(Default::default());
    let (mut all, mut err) = (Vec::new(), None);
    for (i, u) in urls.iter().enumerate() {
        // Nunca mostra o endereço no erro: ele é a senha da agenda.
        match h.text(&u.replacen("webcal://", "https://", 1)) {
            Ok(t) if t.contains("BEGIN:VCALENDAR") => {
                if !hold(|| all.extend(parse::ics(&t, start - Days::days(45), start + Days::days(120)))) {
                    err = Some(tf!("O calendário {} tem dados que não entendi.", i + 1));
                }
            }
            Ok(_) => err = Some(tf!("O calendário {} não devolveu um arquivo ICS.", i + 1)),
            Err(e) => err = Some(tf!("Não deu para baixar o calendário {}: {}", i + 1, e)),
        }
    }
    (all, err)
}

fn net(rx: Receiver<NetCmd>, out: Out) {
    let h = Http::new();
    let mut cfg = Config::default();
    let mut cfg_seen = false;
    // sem configuração não há o que buscar: dorme até ela chegar
    let mut next = Instant::now() + Duration::from_secs(3600);
    let mut turn = 0u32;
    loop {
        let Ok(cmd) = wait(&rx, next.saturating_duration_since(Instant::now())) else { return };
        let mut fresh = false;
        for c in cmd.into_iter().chain(rx.try_iter()).collect::<Vec<_>>() {
            match c {
                NetCmd::Cfg(c) => {
                    fresh |= !cfg_seen
                        || (&c.cidade, &c.github, &c.moedas, &c.calendarios, &c.widgets)
                            != (&cfg.cidade, &cfg.github, &cfg.moedas, &cfg.calendarios, &cfg.widgets);
                    (cfg, cfg_seen) = (c, true);
                }
                NetCmd::Lyrics(t, a, d) => {
                    let url = format!(
                        "https://lrclib.net/api/get?track_name={}&artist_name={}&duration={}",
                        esc(&t),
                        esc(&a),
                        d.round()
                    );
                    let l = h.json(&url).and_then(|v| Some(parse::lrc(v["syncedLyrics"].as_str()?)));
                    let l = l.filter(|l| !l.is_empty()).or_else(|| find_lyrics(&h, &t, &a, d));
                    out.send(Msg::Lyrics(format!("{t}\n{a}"), l.unwrap_or_default()));
                }
            }
        }
        if !cfg_seen || !(fresh || Instant::now() >= next) {
            continue;
        }
        if fresh {
            turn = 0;
        }
        let on = |w: &str| cfg.widgets.iter().any(|x| x == w);
        // Só sai pela rede o que o usuário ligou.
        let mut ok = true;
        if turn % 3 == 0 {
            if cfg.cidade.is_empty() {
                out.send(Msg::Weather(None));
            } else {
                match weather(&h, &cfg.cidade) {
                    Some(w) => out.send(Msg::Weather(Some(w))),
                    None => ok = false,
                }
            }
            let (ev, err) = calendars(&h, &cfg.calendarios);
            ok &= err.is_none();
            out.send(Msg::Ics(ev, err));
            if on("github") && !cfg.github.is_empty() {
                out.send(Msg::Github(github(&h, &cfg.github)));
            }
        }
        if on("moedas") && !cfg.moedas.is_empty() {
            match coins(&h, &cfg.moedas) {
                Some(c) => out.send(Msg::Coins(c)),
                None => ok = false,
            }
        }
        // Sem internet no arranque: tenta de novo logo, em vez de esperar o ciclo inteiro.
        turn = if ok { turn + 1 } else { 0 };
        next = Instant::now() + Duration::from_secs(if ok { 300 } else { 60 });
    }
}

// ---------------------------------------------------------------- Wi-Fi e Bluetooth

fn radio(kind: RadioKind) -> Option<Radio> {
    Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().find(|r| r.Kind() == Ok(kind))
}

fn bt_devices() -> Result<Vec<(String, Option<u8>)>> {
    const BATTERY: &HSTRING = h!("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
    let none = || Vec::<HSTRING>::new().into();
    let mut names: Vec<String> = Vec::new();
    for proto in ["{e0cbf06c-cd8b-4647-bb8a-263b43f0f974}", "{bb7bb05e-5972-42b5-94fc-76eaa7084d49}"] {
        let q = format!(
            "System.Devices.Aep.ProtocolId:=\"{proto}\" AND System.Devices.Aep.IsConnected:=System.StructuredQueryType.Boolean#True"
        );
        let props: windows_collections::IIterable<HSTRING> = none();
        let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(q),
            &props,
            DeviceInformationKind::AssociationEndpoint,
        )?
        .join()?;
        for d in found {
            let n = d.Name()?.to_string();
            if !n.is_empty() && !names.contains(&n) {
                names.push(n);
            }
        }
    }
    if names.is_empty() {
        return Ok(vec![]);
    }
    let props: windows_collections::IIterable<HSTRING> = vec![BATTERY.clone()].into();
    let nodes = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        h!("System.Devices.DeviceInstanceId:~<\"BTH\""),
        &props,
        DeviceInformationKind::Device,
    )?
    .join()?;
    let mut bat = Vec::new();
    for d in nodes {
        if let Ok(v) = d.Properties().and_then(|p| p.Lookup(BATTERY))
            && let Ok(b) = v.cast::<IReference<u8>>().and_then(|r| r.Value())
        {
            bat.push((d.Name()?.to_string(), b));
        }
    }
    Ok(names
        .into_iter()
        .map(|n| {
            let b = bat.iter().find(|b| b.0.starts_with(&n)).map(|b| b.1);
            (n, b)
        })
        .collect())
}

fn links(rx: Receiver<LinkCmd>, out: Out) {
    let state = |k| radio(k).and_then(|r| r.State().ok()).map(|s| s == RadioState::On);
    while let Ok(cmd) = wait(&rx, Duration::from_secs(5)) {
        if let Some(c) = cmd {
            let k = if c == LinkCmd::Wifi { RadioKind::WiFi } else { RadioKind::Bluetooth };
            if let Some(r) = radio(k) {
                let to = if r.State() == Ok(RadioState::On) { RadioState::Off } else { RadioState::On };
                let done = r.SetStateAsync(to).and_then(|a| a.join());
                if done != Ok(RadioAccessStatus::Allowed) {
                    out.send(Msg::Info(tr("O Windows não deixou mudar esse rádio").into()));
                }
            }
        }
        out.send(Msg::Links(Links {
            net: NetworkInformation::GetInternetConnectionProfile()
                .and_then(|p| p.ProfileName())
                .ok()
                .map(|s| s.to_string()),
            wifi: state(RadioKind::WiFi),
            bt: state(RadioKind::Bluetooth),
            devices: bt_devices().unwrap_or_default(),
        }));
    }
}

// ---------------------------------------------------------------- notificações

fn read_notifs(l: &UserNotificationListener) -> Result<Vec<Notif>> {
    let mut v = Vec::new();
    for n in l.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
        let app = n.AppInfo().and_then(|a| a.DisplayInfo()).and_then(|d| d.DisplayName());
        let texts: Result<Vec<String>> = (|| {
            let b = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
            b.GetTextElements()?.into_iter().map(|t| t.Text().map(|s| s.to_string())).collect()
        })();
        let mut t = texts.unwrap_or_default().into_iter();
        v.push(Notif {
            id: n.Id()?,
            app: app.map(|s| s.to_string()).unwrap_or_default(),
            title: t.next().unwrap_or_default(),
            body: t.collect::<Vec<_>>().join(" "),
        });
    }
    v.reverse();
    Ok(v)
}

fn notifs(rx: Receiver<bool>, out: Out) {
    let mut on = false;
    let mut last: Option<Vec<Notif>> = None;
    let mut asked = false;
    while let Ok(cmd) = wait(&rx, Duration::from_secs(if on { 2 } else { 3600 })) {
        if let Some(v) = cmd {
            if v != on {
                (last, asked) = (None, false);
            }
            on = v;
        }
        if !on {
            continue;
        }
        let r = (|| {
            let l = UserNotificationListener::Current()?;
            let mut s = l.GetAccessStatus()?;
            if s != UserNotificationListenerAccessStatus::Allowed && !asked {
                asked = true;
                s = l.RequestAccessAsync()?.join()?;
            }
            if s == UserNotificationListenerAccessStatus::Allowed { read_notifs(&l).map(Some) } else { Ok(None) }
        })();
        match r {
            Ok(Some(v)) => {
                if last.as_ref() != Some(&v) {
                    last = Some(v.clone());
                    out.send(Msg::Notifs(Ok(v)));
                }
            }
            Ok(None) => {
                on = false;
                out.send(Msg::Notifs(Err(tr(
                    "O Windows bloqueou o acesso às notificações. Libere em Privacidade > Notificações.",
                )
                .into())));
            }
            Err(e) => {
                on = false;
                out.send(Msg::Notifs(Err(tf!("Este Windows não deixou ler notificações: {}", e.message()))));
            }
        }
    }
}

// ---------------------------------------------------------------- widgets do usuário

fn custom(rx: Receiver<Vec<Custom>>, out: Out) {
    let mut list: Vec<(Custom, Instant, Arc<AtomicBool>)> = Vec::new();
    loop {
        let next = list.iter().map(|c| c.1.saturating_duration_since(Instant::now())).min();
        let Ok(cmd) = wait(&rx, next.unwrap_or(Duration::from_secs(3600))) else { return };
        if let Some(v) = cmd
            && !v.iter().eq(list.iter().map(|x| &x.0))
        {
            list = v.into_iter().map(|c| (c, Instant::now(), Arc::default())).collect();
        }
        for (i, (c, at, busy)) in list.iter_mut().enumerate() {
            if *at > Instant::now() {
                continue;
            }
            *at = Instant::now() + Duration::from_secs(c.segundos.clamp(2, 86_400));
            // vazio = ainda sem licença; ocupado = o anterior não terminou
            if c.comando.is_empty() || busy.swap(true, Relaxed) {
                continue;
            }
            // Numa thread própria: um comando travado não segura os outros nem a interface.
            let (cmd, out, busy) = (c.comando.clone(), out.clone(), busy.clone());
            thread::spawn(move || {
                let text = first_line(&cmd, Duration::from_secs(20)).unwrap_or("erro".into());
                busy.store(false, Relaxed);
                out.send(Msg::Custom(i, text));
            });
        }
    }
}

/// Primeira linha que o comando escrever. Passou do tempo, morre junto com tudo que abriu.
fn first_line(cmd: &str, limit: Duration) -> Option<String> {
    use std::io::Read;
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    use std::process::Stdio;
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of_val(&info) as u32;
        let _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const info).cast(), size);
        let child = std::process::Command::new(system("cmd.exe"))
            .raw_arg(format!("/d /s /c \"{cmd}\""))
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn();
        let text = child.ok().and_then(|mut c| {
            let _ = AssignProcessToJobObject(job, HANDLE(c.as_raw_handle()));
            let pipe = c.stdout.take()?;
            let (tx, rx) = channel();
            thread::spawn(move || {
                let mut b = Vec::new();
                let _ = pipe.take(4096).read_to_end(&mut b);
                let _ = tx.send(b);
            });
            let b = rx.recv_timeout(limit).ok()?;
            Some(parse::clean(String::from_utf8_lossy(&b).lines().next().unwrap_or("").trim(), 40))
        });
        let _ = CloseHandle(job);
        text
    }
}

// ---------------------------------------------------------------- ícones, índice e papel de parede

pub fn wallpaper() -> Option<Arc<Img>> {
    gfx::decode(Src::Path(&wallpaper_path()?), 160).ok()
}

fn wallpaper_path() -> Option<String> {
    // as cores da barra seguem o que se vê: o papel animado cobre o parado
    if let Some(p) = crate::vivo::PRINCIPAL.lock().ok().and_then(|p| p.clone()) {
        return Some(p.to_string_lossy().into());
    }
    // Com um papel por monitor, o caminho clássico abaixo fica parado no papel antigo.
    if let Some(p) = papel::on_main_monitor() {
        return Some(p);
    }
    let mut b = [0u16; 1024];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            b.len() as u32,
            Some(b.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let n = b.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&b[..n]))
}

/// A posição existe só dentro desta função: vira o nome de uma cidade grande e é esquecida.
fn place() -> std::result::Result<String, String> {
    use windows::Devices::Geolocation::*;
    let read = || -> Result<Option<(f64, f64)>> {
        if Geolocator::RequestAccessAsync()?.join()? != GeolocationAccessStatus::Allowed {
            return Ok(None);
        }
        let span = |s: i64| TimeSpan { Duration: s * 10_000_000 };
        let p = Geolocator::new()?.GetGeopositionAsyncWithAgeAndTimeout(span(86_400), span(12))?.join()?;
        let p = p.Coordinate()?.Point()?.Position()?;
        Ok(Some((p.Latitude, p.Longitude)))
    };
    match read() {
        Ok(Some((lat, lon))) => crate::cidades::nearest(lat, lon)
            .map(str::to_string)
            .ok_or(tr("Nenhuma cidade grande por perto. Escreva o nome da sua.").into()),
        Ok(None) => Err(tr("A localização está desligada no Windows. Ligue ou escreva a cidade.").into()),
        Err(_) => Err(tr("O Windows não soube dizer onde está. Escreva a cidade.").into()),
    }
}

fn loader(rx: Receiver<LoadCmd>, out: Out) {
    while let Ok(c) = rx.recv() {
        match c {
            LoadCmd::Icon(k) => {
                // de quem só tem um programa genérico (Java, Python), vale o desenho da própria janela
                let i = match k.starts_with('#') {
                    true => wins::drawn(&k).or_else(|| search::icon(&k)),
                    false => search::icon(&k).or_else(|| wins::drawn(&k)),
                };
                out.send(Msg::Icon(k, i));
            }
            LoadCmd::Wallpaper => {
                let photo = wallpaper();
                let p = match &photo {
                    Some(i) => Palette::from_pixels(&i.px),
                    None => {
                        // cor sólida no lugar de foto (COLORREF é 0x00BBGGRR)
                        let c = unsafe { GetSysColor(COLOR_DESKTOP) };
                        Palette::from_pixels(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255])
                    }
                };
                out.send(Msg::Photo(p, photo.map(|i| gfx::blur(&i, 5))));
            }
            LoadCmd::Place => {
                let out = out.clone();
                thread::spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    }
                    let mut r = Err(tr("Não deu para descobrir a cidade. Escreva o nome dela.").to_string());
                    hold(|| r = place());
                    out.send(Msg::Place(r));
                });
            }
            LoadCmd::Index => {
                let out = out.clone();
                thread::spawn(move || unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_LOWEST);
                    out.send(Msg::Index(Index::build()));
                });
            }
            LoadCmd::Disks => {
                let out = out.clone();
                thread::spawn(move || unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    // o disco também atende primeiro os outros: um jogo carregando não sente
                    let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
                    out.send(Msg::Disks(Index::disks()));
                });
            }
        }
    }
}

// ---------------------------------------------------------------- registro

const THEME: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn is_dark() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            THEME,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut v).cast()),
            Some(&mut n),
        );
    }
    v == 0
}

pub fn set_dark(on: bool) {
    let v = u32::from(!on);
    unsafe {
        for name in [w!("AppsUseLightTheme"), w!("SystemUsesLightTheme")] {
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, THEME, name, REG_DWORD.0, Some((&raw const v).cast()), 4);
        }
        let s = w!("ImmersiveColorSet");
        let _ = SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(s.0 as isize));
    }
}

/// Onde o Windows anota o que o usuário (ou um "otimizador") desligou no Gerenciador de Tarefas.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

fn reg_text(key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut v = [0u16; 1024];
    let mut n = size_of_val(&v) as u32;
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_SZ, None, Some(v.as_mut_ptr().cast()), Some(&mut n))
    }
    .is_ok()
    .then(|| String::from_utf16_lossy(&v[..(n as usize / 2).saturating_sub(1)]))
}

/// O primeiro byte ímpar quer dizer desligado.
fn turned_off(approved: PCWSTR, name: PCWSTR) -> bool {
    let mut v = [0u8; 64];
    let mut n = v.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            approved,
            name,
            RRF_RT_REG_BINARY,
            None,
            Some(v.as_mut_ptr().cast()),
            Some(&mut n),
        )
    };
    r.is_ok() && n > 0 && v[0] & 1 == 1
}

fn start_with(run: PCWSTR, approved: PCWSTR, exe: &std::path::Path) -> bool {
    let v: Vec<u16> = format!("\"{}\"\0", exe.display()).encode_utf16().collect();
    unsafe {
        let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, approved, w!("Rovy"));
        RegSetKeyValueW(HKEY_CURRENT_USER, run, w!("Rovy"), REG_SZ.0, Some(v.as_ptr().cast()), v.len() as u32 * 2)
            .is_ok()
    }
}

pub fn autostart() -> bool {
    reg_text(RUN, w!("Rovy")).is_some() && !turned_off(APPROVED, w!("Rovy"))
}

pub fn set_autostart(on: bool) -> bool {
    if !on {
        return unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Rovy")).is_ok() };
    }
    std::env::current_exe().is_ok_and(|exe| start_with(RUN, APPROVED, &exe))
}

/// Entradas de início que apontam para um programa que não existe mais (nome antigo, pasta movida)
/// passam a apontar para este.
fn mend(run: PCWSTR, approved: PCWSTR, exe: &std::path::Path) {
    let gone = |name| reg_text(run, name).is_some_and(|v| !std::path::Path::new(v.trim_matches('"')).exists());
    let old = w!("OctaShell");
    if gone(old) {
        // só some com a antiga depois que a nova está no lugar
        if reg_text(run, w!("Rovy")).is_some() || start_with(run, approved, exe) {
            unsafe {
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, run, old);
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, approved, old);
            }
        }
    }
    // versão nova ou pasta movida: inicia a que está em uso, mas respeita quem desligou. De dentro
    // de um zip o programa roda numa pasta provisória, que não serve para isso
    let name = w!("Rovy");
    let other = reg_text(run, name).is_some_and(|v| !v.trim_matches('"').eq_ignore_ascii_case(&exe.to_string_lossy()));
    if (gone(name) || other && !passing(exe)) && !turned_off(approved, name) {
        start_with(run, approved, exe);
    }
}

fn passing(exe: &std::path::Path) -> bool {
    exe.starts_with(std::env::temp_dir())
}

/// Atalho no menu Iniciar: é por ele que se abre o Rovy quando ele não está aberto.
fn shortcut(at: &std::path::Path, exe: &std::path::Path) -> Result<()> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetDescription(w!("Barra, busca e Alt+Tab"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at), true)
    }
}

/// Ao abrir: garante que dá para abrir de novo depois de reiniciar o PC.
pub fn settle() {
    let Ok(exe) = std::env::current_exe() else { return };
    mend(RUN, APPROVED, &exe);
    let dir = unsafe { SHGetKnownFolderPath(&FOLDERID_Programs, KF_FLAG_DEFAULT, None) };
    let Ok(dir) = dir else { return };
    let at = std::path::PathBuf::from(unsafe { dir.to_string() }.unwrap_or_default()).join("Rovy.lnk");
    unsafe { CoTaskMemFree(Some(dir.0.cast())) };
    let right = search::target(&at.to_string_lossy()).is_some_and(|t| {
        t.eq_ignore_ascii_case(&exe.to_string_lossy()) || passing(&exe) && std::path::Path::new(&t).exists()
    });
    if !right {
        let _ = shortcut(&at, &exe);
    }
}

/// Texto de uma notificação que traz um código de login.
pub fn code_in(n: &Notif) -> Option<String> {
    parse::login_code(&format!("{} {}", n.title, n.body)).filter(|_| !fold(&n.app).is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inicio_com_nome_antigo_e_consertado() {
        let base = format!("Software\\RovyTeste{}", std::process::id());
        let (run, ok) = (HSTRING::from(format!("{base}\\Run")), HSTRING::from(format!("{base}\\Ok")));
        let (run, ok) = (PCWSTR(run.as_ptr()), PCWSTR(ok.as_ptr()));
        let exe = std::env::current_exe().unwrap();
        let text = |name, v: &str| unsafe {
            let v: Vec<u16> = format!("{v}\0").encode_utf16().collect();
            RegSetKeyValueW(HKEY_CURRENT_USER, run, name, REG_SZ.0, Some(v.as_ptr().cast()), v.len() as u32 * 2)
                .ok()
                .unwrap()
        };
        let off = |name| unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, ok, name, REG_BINARY.0, Some([1u8; 12].as_ptr().cast()), 12)
                .ok()
                .unwrap()
        };
        // o caso real: nome antigo, programa que não existe mais, e desligado
        text(w!("OctaShell"), "\"C:\\nao\\existe\\octashell.exe\"");
        off(w!("OctaShell"));
        mend(run, ok, &exe);
        let now = reg_text(run, w!("Rovy"));
        let old = reg_text(run, w!("OctaShell"));
        let alive = !turned_off(ok, w!("Rovy"));
        // outra versão que ainda existe: passa a iniciar a que está aberta
        text(w!("Rovy"), "\"C:\\Windows\\explorer.exe\"");
        mend(run, ok, &exe);
        let newest = reg_text(run, w!("Rovy"));
        // e a que já estava certa fica, mas desligada não volta
        text(w!("Rovy"), "\"C:\\Windows\\explorer.exe\"");
        off(w!("Rovy"));
        mend(run, ok, &exe);
        let asleep = reg_text(run, w!("Rovy")).is_some_and(|v| v.contains("explorer")) && turned_off(ok, w!("Rovy"));
        // desligado pelo usuário com o nome novo: continua desligado, mesmo de pasta movida
        text(w!("Rovy"), "\"C:\\nao\\existe\\rovy.exe\"");
        off(w!("Rovy"));
        mend(run, ok, &exe);
        let kept = turned_off(ok, w!("Rovy"));
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&base)).ok().unwrap() };
        assert_eq!(now.unwrap().trim_matches('"'), exe.to_string_lossy());
        assert!(old.is_none() && alive && kept && asleep);
        assert_eq!(newest.unwrap().trim_matches('"'), exe.to_string_lossy());
    }

    #[test]
    fn atalho_leva_ao_programa() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let exe = std::env::current_exe().unwrap();
        let at = std::env::temp_dir().join(format!("rovy-atalho-{}.lnk", std::process::id()));
        shortcut(&at, &exe).unwrap();
        let t = search::target(&at.to_string_lossy());
        std::fs::remove_file(&at).unwrap();
        assert!(t.unwrap().eq_ignore_ascii_case(&exe.to_string_lossy()));
    }

    #[test]
    #[ignore = "lista os programas com som agora e quais contam como o player"]
    fn quem_faz_som() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().unwrap().join().unwrap();
        let id =
            mgr.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|i| i.to_string()).unwrap_or_default();
        let mine = sounds(&id).unwrap_or_default();
        println!("player: {id}; sons dele: {}", mine.len());
        for v in mine.iter().filter_map(|s| s.1.as_ref()) {
            // grava o mesmo volume que já estava: nada muda para quem ouve
            let was = unsafe { v.GetMasterVolume() }.unwrap();
            let ok = unsafe { v.SetMasterVolume(was, std::ptr::null()) }.is_ok();
            println!("volume dele: {was:.2}; aceita mudar: {ok}");
        }
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let all = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).unwrap();
            let main = e.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap().GetId().unwrap().to_string().unwrap();
            for d in (0..all.GetCount().unwrap()).filter_map(|i| all.Item(i).ok()) {
                println!("aparelho padrao={}", d.GetId().unwrap().to_string().unwrap() == main);
                let Ok(m) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
                let list = m.GetSessionEnumerator().unwrap();
                for i in 0..list.GetCount().unwrap() {
                    let s = list.GetSession(i).unwrap();
                    let pid = s.cast::<IAudioSessionControl2>().unwrap().GetProcessId().unwrap_or(0);
                    let (aumid, exe) = wins::process(pid);
                    let v = s.cast::<IAudioMeterInformation>().unwrap();
                    let mut top = 0f32;
                    for _ in 0..40 {
                        top = top.max(v.GetPeakValue().unwrap_or(0.0));
                        thread::sleep(Duration::from_millis(25));
                    }
                    println!("  {} pico {top:.3} conta={}", stem(&exe), plays(&id, &aumid, &exe));
                }
            }
        }
    }

    #[test]
    #[ignore = "compara, por 25 s, o nível do player com o dos outros programas"]
    fn voz_mexe_no_player() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().unwrap().join().unwrap();
        let who = || {
            mgr.GetCurrentSession().and_then(|s| s.SourceAppUserModelId()).map(|i| i.to_string()).unwrap_or_default()
        };
        let id = who();
        let (mut mine, mut rest) = (vec![], vec![]);
        unsafe {
            let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
            let d = e.GetDefaultAudioEndpoint(eRender, eMultimedia).unwrap();
            let list = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).unwrap().GetSessionEnumerator().unwrap();
            for i in 0..list.GetCount().unwrap() {
                let s = list.GetSession(i).unwrap();
                let (a, x) = wins::process(s.cast::<IAudioSessionControl2>().unwrap().GetProcessId().unwrap_or(0));
                let pair = (s.cast::<IAudioMeterInformation>().unwrap(), s.cast::<ISimpleAudioVolume>().unwrap());
                if plays(&id, &a, &x) { mine.push(pair) } else { rest.push(pair) }
            }
        }
        let top = |v: &[(IAudioMeterInformation, ISimpleAudioVolume)]| {
            v.iter().map(|m| unsafe { m.0.GetPeakValue() }.unwrap_or(0.0)).fold(0.0, f32::max)
        };
        let (mut a, mut vols, mut swaps) = (vec![], vec![], 0);
        for i in 0..500 {
            a.push((top(&mine), top(&rest)));
            vols.extend(mine.iter().map(|m| unsafe { m.1.GetMasterVolume() }.unwrap_or(-1.0)));
            swaps += u32::from(i % 20 == 0 && who() != id);
            thread::sleep(Duration::from_millis(50));
        }
        let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
        let part = |f: &dyn Fn(f32) -> bool| a.iter().filter(|x| f(x.1)).map(|x| x.0).collect::<Vec<_>>();
        let (talk, calm) = (part(&|v| v > 0.02), part(&|v| v < 0.005));
        println!("com voz: {} amostras, player {:.3}", talk.len(), mean(&talk));
        println!("sem voz: {} amostras, player {:.3}", calm.len(), mean(&calm));
        println!(
            "volume do player: {:.2} a {:.2}; trocas de player {swaps}",
            vols.iter().copied().fold(9.0, f32::min),
            vols.iter().copied().fold(-1.0, f32::max)
        );
        let line = |k: usize| {
            a.chunks(10)
                .map(|c| format!("{:.0}", c.iter().map(|x| [x.0, x.1][k]).fold(0.0, f32::max) * 99.0))
                .collect::<Vec<_>>()
                .join(" ")
        };
        println!("player {}\noutros {}", line(0), line(1));
    }

    #[test]
    #[ignore = "roda por 25 s os leitores do app e compara com cada programa"]
    fn leitor_de_verdade_ignora_a_voz() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let (tx, _rx) = channel();
        let out = Out { tx, hwnd: 0 };
        let (_a, _m) = (worker(&out, audio), worker(&out, media));
        LISTEN.store(true, Relaxed);
        thread::sleep(Duration::from_millis(1500));
        let id = PLAYER.lock().unwrap().clone();
        let (mine, whole) = (sounds(&id).unwrap().into_iter().map(|s| s.0).collect::<Vec<_>>(), meter().unwrap());
        let get = |m: &IAudioMeterInformation| unsafe { m.GetPeakValue() }.unwrap_or(0.0);
        let (mut near_whole, mut near_mine, mut n, mut picks) = (0, 0, 0, std::collections::BTreeMap::new());
        for i in 0..500 {
            // pico de cada um em volta da leitura do app, que anda no próprio passo
            let (mut a, mut w) = ((9f32, 0f32), (9f32, 0f32));
            for _ in 0..5 {
                let (x, y) = (mine.iter().map(get).fold(0.0, f32::max), get(&whole));
                (a, w) = ((a.0.min(x), a.1.max(x)), (w.0.min(y), w.1.max(y)));
                thread::sleep(Duration::from_millis(10));
            }
            let v = f32::from_bits(LEVEL.load(Relaxed));
            if w.0 > a.1 + 0.15 {
                n += 1;
                near_whole += u32::from(v > a.1 + 0.1);
                near_mine += u32::from(v <= a.1 + 0.1);
            }
            if i % 25 == 0 {
                *picks.entry(PLAYER.lock().unwrap().clone()).or_insert(0) += 1;
            }
        }
        println!(
            "voz por cima em {n} momentos: leu o player {near_mine}, leu o PC {near_whole}; identificado como {picks:?}"
        );
    }

    #[test]
    fn barrinhas_ouvem_so_o_player() {
        let spot = "C:\\Users\\x\\AppData\\Roaming\\Spotify\\Spotify.exe";
        assert!(plays("Spotify.exe", "", spot) && plays("SpotifyAB.SpotifyMusic_zpd!Spotify", "", spot));
        assert!(plays("Chrome", "", "C:\\Program Files\\Google\\chrome.exe"));
        assert!(plays("A.B_c!App", "a.b_c!app", "C:\\x\\outro.exe"));
        assert!(!plays("Spotify.exe", "", "C:\\x\\Discord.exe") && !plays("Spotify.exe", "", ""));
        assert!(!plays("", "", ""));
        assert!(code("308046B0AF4A39CB") && !code("Spotify.exe") && !code("Chrome") && !code(""));
    }

    #[test]
    #[ignore = "mede a música e os processos de verdade"]
    fn custo_dos_leitores() {
        let ms = |t: Instant| t.elapsed().as_secs_f32() * 1000.0;
        let cpu = || unsafe {
            let (mut c, mut x, mut k, mut u) = Default::default();
            let _ =
                GetProcessTimes(windows::Win32::System::Threading::GetCurrentProcess(), &mut c, &mut x, &mut k, &mut u);
            (ft(k) + ft(u)) as f32 / 1e4
        };
        let mut seen = HashMap::new();
        for _ in 0..4 {
            let (t, c) = (Instant::now(), cpu());
            seen = procs(&seen, 1, &HashMap::new(), Sort::Cpu).1;
            println!("processos: {} em {:.1} ms, cpu {:.1}", seen.len(), ms(t), cpu() - c);
        }
        for _ in 0..3 {
            let (t, c) = (Instant::now(), cpu());
            let mut p = std::ptr::null_mut();
            unsafe {
                if GetIfTable2(&mut p).is_ok() && !p.is_null() {
                    println!("rede: {} placas em {:.1} ms, cpu {:.1}", (*p).NumEntries, ms(t), cpu() - c);
                    FreeMibTable(p.cast());
                }
            }
        }
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let c = cpu();
        let t = Instant::now();
        if let Ok(e) = meter() {
            for _ in 0..500 {
                let _ = unsafe { e.GetPeakValue() };
            }
            println!("medidor: 500 leituras em {:.1} ms, cpu {:.1}", ms(t), cpu() - c);
        }
        let (c, t) = (cpu(), Instant::now());
        for _ in 0..50 {
            let _ = endpoint();
        }
        println!("aparelho de som: 50 aberturas em {:.1} ms, cpu {:.1}", ms(t), cpu() - c);
        let Ok(mgr) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|a| a.join()) else {
            return;
        };
        let (mut art, mut last, c) = (Default::default(), String::new(), cpu());
        let (mut none, mut fail, mut empty, mut zero, mut swap, mut slow) = (0, 0, 0, 0, 0, 0f32);
        for _ in 0..90 {
            let t = Instant::now();
            match mgr.GetCurrentSession() {
                Err(_) => none += 1,
                Ok(s) => match read_media(&s, &mut art) {
                    Err(e) => {
                        fail += 1;
                        println!("falha {:?}", e.code());
                    }
                    Ok(m) => {
                        empty += u32::from(m.title.is_empty());
                        zero += u32::from(m.dur <= 0.0);
                        let id = format!("{}{}{}", m.title, m.artist, m.cover.is_some());
                        swap += u32::from(id != last);
                        last = id;
                    }
                },
            }
            slow = slow.max(ms(t));
            std::thread::sleep(Duration::from_millis(200));
        }
        println!(
            "90 leituras: sem sessao {none}, falhas {fail}, titulo vazio {empty}, duracao zero {zero}, trocas {swap}, pior {slow:.0} ms, cpu por leitura {:.2} ms",
            (cpu() - c) / 90.0
        );
    }

    /// Usa a internet: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn internet_de_verdade() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let h = Http::new();
        let w = weather(&h, "São Paulo").expect("clima");
        assert!(w.city.contains("Paulo") && w.hours.len() == 24 && w.days.len() == 7);
        let c = coins(&h, &["bitcoin".into()]).expect("moedas");
        assert!(c[0].1 > 0.0);
        assert!(github(&h, "torvalds").is_some(), "github");
        assert!(calendars(&h, &["https://example.com/".into()]).1.is_some(), "página comum não é agenda");
    }
    #[test]
    fn comando_travado_morre_com_os_filhos() {
        assert_eq!(first_line("echo ol\u{E1}^&x", Duration::from_secs(20)).map(|s| s.ends_with("&x")), Some(true));
        let t = Instant::now();
        assert_eq!(first_line("ping -n 30 127.0.0.1 >nul & echo tarde", Duration::from_millis(700)), None);
        assert!(t.elapsed().as_secs() < 5);
        // jorra texto sem parar: lê 4 KB e encerra
        let t = Instant::now();
        assert!(first_line("for /l %i in (0,0,1) do @echo aaaa", Duration::from_secs(10)).is_some());
        assert!(t.elapsed().as_secs() < 8);
    }

    #[test]
    fn endereco_nao_ganha_parametro() {
        assert_eq!(esc("são paulo&x=1#/../"), "s%C3%A3o%20paulo%26x%3D1%23%2F..%2F");
    }

    #[test]
    fn json_hostil_nao_derruba() {
        for t in [
            r#"{"current":{"time":"2026-12-24T14:15","temperature_2m":1e308,"weather_code":9e18},"hourly":{"time":["+262142-12-31T23:59","x",3]},"daily":{"time":["262142-12-31"]}}"#,
            r#"{"current":{"time":"9999-12-31T23:59"},"hourly":{"time":[]},"daily":{"time":[]}}"#,
            "[]",
        ] {
            let _ = parse_weather(&serde_json::from_str(t).unwrap(), "x");
        }
        assert!(serde_json::from_str::<Value>(&"[".repeat(1_000_000)).is_err());
    }

    #[test]
    fn navegador_nao_toma_o_player() {
        for id in ["Chrome", "MSEdge", "Brave", "firefox.exe", "308046B0AF4A39CB"] {
            assert!(browser(id), "{id}");
        }
        for id in ["Spotify.exe", "Chrome._crx_cinhimbnkkaeohfgghhklp", "Microsoft.ZuneMusic_8wekyb3d8bbwe!App", ""] {
            assert!(!browser(id), "{id}");
        }
        let (video, paused, song) = ((true, true), (false, false), (false, true));
        // vídeo tocando e música parada: segue a música, e sem app de música não mostra nada
        assert_eq!(prefer(&[video, paused], Some(0), false), Some(1));
        assert_eq!(prefer(&[video], Some(0), false), None);
        assert_eq!(prefer(&[video, paused, song], Some(1), false), Some(2));
        assert_eq!(prefer(&[video, song], Some(0), true), Some(0));
    }

    #[test]
    fn clima_da_api() {
        let v: Value = serde_json::from_str(
            r#"{"current":{"time":"2026-12-24T14:15","temperature_2m":29.4,"apparent_temperature":32.0,
            "relative_humidity_2m":70,"wind_speed_10m":12.1,"weather_code":61},
            "hourly":{"time":["2026-12-24T13:00","2026-12-24T14:00","2026-12-24T15:00"],
            "temperature_2m":[28,29,30],"precipitation_probability":[0,null,80]},
            "daily":{"time":["2026-12-24"],"weather_code":[61],"temperature_2m_max":[31],"temperature_2m_min":[23]}}"#,
        )
        .unwrap();
        let w = parse_weather(&v, "Recife").unwrap();
        assert_eq!(w.hours.len(), 2, "a hora atual entra, a que passou não");
        assert_eq!((w.code, w.days[0].3), (61, 31.0));
        assert!(parse_weather(&Value::Null, "x").is_none());
    }
}
