//! O que o painel Sistema mostra além do básico: que peças são e o que cada uma está fazendo.
//!
//! Os contadores são os do próprio Windows, os mesmos do Gerenciador de Tarefas, e valem para
//! qualquer marca de placa. Só trabalham com o painel aberto.

use crate::idioma::tr;
use crate::model::{Hard, Live, Video};
use crate::tf;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8};
use std::thread::Thread;
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::{CloseHandle, LUID};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::Performance::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::*;
use windows::core::*;

/// O painel está aberto?
pub static WATCH: AtomicBool = AtomicBool::new(false);
/// Por qual coluna a lista de programas é ordenada (o `Sort` do modelo).
pub static SORT: AtomicU8 = AtomicU8::new(0);
static SLEEPER: OnceLock<Thread> = OnceLock::new();

/// Quem mede dorme aqui, e acorda antes da hora quando o painel abre.
pub fn rest(d: std::time::Duration) {
    SLEEPER.get_or_init(std::thread::current);
    std::thread::park_timeout(d);
}

pub fn wake() {
    if let Some(t) = SLEEPER.get() {
        t.unpark();
    }
}

fn reg(path: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut b = [0u16; 256];
    let mut n = size_of_val(&b) as u32;
    let to = Some(b.as_mut_ptr().cast());
    unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, path, name, RRF_RT_REG_SZ, None, to, Some(&mut n)) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..(n as usize / 2).min(b.len())]).trim_end_matches('\0').trim().to_string())
}

/// "AMD Ryzen 5 5500 6-Core Processor" → "AMD Ryzen 5 5500"
pub fn short(name: &str) -> String {
    let name = name.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    let name = name.split(" @ ").next().unwrap_or("");
    let skip = |w: &&str| !w.ends_with("-Core") && !matches!(*w, "Processor" | "CPU");
    let words: Vec<&str> = name.split_whitespace().filter(skip).collect();
    words.join(" ")
}

/// Os pentes de memória, da tabela que a BIOS entrega: "DDR4 3200, 2 pentes".
fn sticks(t: &[u8]) -> Option<String> {
    let mut at = 8; // o cabeçalho do Windows vem antes
    let (mut n, mut kind, mut speed) = (0, "", 0);
    while let (Some(&id), Some(&len)) = (t.get(at), t.get(at + 1)) {
        let len = len as usize;
        let word =
            |o: usize| (o + 2 <= len).then(|| Some(u16::from_le_bytes([*t.get(at + o)?, *t.get(at + o + 1)?])))?;
        if len < 4 || id == 127 {
            break;
        }
        if id == 17 && word(0x0C).is_some_and(|s| s != 0) {
            n += 1;
            kind = match t.get(at + 0x12) {
                Some(0x18) => "DDR3",
                Some(0x1A) => "DDR4",
                Some(0x1E) => "LPDDR4",
                Some(0x22) => "DDR5",
                Some(0x23) => "LPDDR5",
                _ => kind,
            };
            // a velocidade em uso; a outra é só a que o pente aguenta
            speed = word(0x20).filter(|s| *s != 0).or(word(0x15)).unwrap_or(0);
        }
        // depois da parte fixa vêm textos, até dois zeros seguidos
        at += len;
        while t.get(at..at + 2).is_some_and(|z| z != [0, 0]) {
            at += 1;
        }
        at += 2;
    }
    let pens = if n == 1 { tr("1 pente").to_string() } else { tf!("{} pentes", n) };
    (n > 0).then(|| match (kind, speed) {
        ("", _) => pens,
        (k, 0) => format!("{k}, {pens}"),
        (k, s) => format!("{k} {s}, {pens}"),
    })
}

fn drive() -> Option<String> {
    unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = CreateFileW(w!(r"\\.\C:"), 0, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None).ok()?;
        let ask = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            ..Default::default()
        };
        let (mut b, mut n) = ([0u8; 1024], 0);
        let (p, size) = (&raw const ask, size_of_val(&ask) as u32);
        let to = Some(b.as_mut_ptr().cast());
        let ok = DeviceIoControl(h, IOCTL_STORAGE_QUERY_PROPERTY, Some(p.cast()), size, to, 1024, Some(&mut n), None);
        let _ = CloseHandle(h);
        ok.ok()?;
        // o nome do produto está no endereço guardado aos 16 bytes
        let at = u32::from_le_bytes(b[16..20].try_into().ok()?) as usize;
        let s = b.get(at..n as usize).filter(|_| at > 0)?;
        let s = String::from_utf8_lossy(s.split(|c| *c == 0).next()?).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

/// As peças não mudam com o PC ligado: pergunta uma vez.
pub fn hard() -> (Hard, Option<LUID>) {
    let mut h = Hard::default();
    let cpu = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    h.cpu = short(&reg(cpu, w!("ProcessorNameString")).unwrap_or_default());
    let mut luid = None;
    unsafe {
        let (mut mhz, mut n) = (0u32, 4u32);
        let to = Some((&raw mut mhz).cast());
        let _ = RegGetValueW(HKEY_LOCAL_MACHINE, cpu, w!("~MHz"), RRF_RT_REG_DWORD, None, to, Some(&mut n));
        h.mhz = mhz;
        let mut n = 0;
        let _ = GetLogicalProcessorInformation(None, &mut n);
        let one = size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
        let mut v = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n as usize / one];
        if !v.is_empty() && GetLogicalProcessorInformation(Some(v.as_mut_ptr()), &mut n).is_ok() {
            h.cores = v.iter().filter(|x| x.Relationship == RelationProcessorCore).count() as u32;
        }
        h.threads = std::thread::available_parallelism().map_or(0, |n| n.get() as u32);
        let n = GetSystemFirmwareTable(RSMB, 0, None);
        let mut b = vec![0u8; (n as usize).min(1 << 20)];
        if n > 0 && GetSystemFirmwareTable(RSMB, 0, Some(&mut b)) > 0 {
            h.ram = sticks(&b).unwrap_or_default();
        }
        // a placa de vídeo com mais memória própria é a que os jogos usam
        if let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() {
            let all = (0..16).map_while(|i| f.EnumAdapters1(i).ok()).filter_map(|a| a.GetDesc1().ok());
            let real = all.filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0);
            if let Some(d) = real.max_by_key(|d| d.DedicatedVideoMemory) {
                let end = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
                h.gpu = short(&String::from_utf16_lossy(&d.Description[..end]));
                h.vram = d.DedicatedVideoMemory as u64;
                luid = Some(d.AdapterLuid);
            }
        }
    }
    h.disk = drive().unwrap_or_default();
    (h, luid)
}

const RSMB: FIRMWARE_TABLE_PROVIDER = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));

/// "pid_4_luid_0x0_0xC5A3_phys_0_eng_3_engtype_Copy" → (4, o resto)
fn engine(name: &str) -> Option<(u32, &str)> {
    let (pid, rest) = name.strip_prefix("pid_")?.split_once('_')?;
    Some((pid.parse().ok()?, rest))
}

/// Uso da placa e de cada programa. Ela tem vários motores (3D, vídeo, cópia): como no
/// Gerenciador, vale o mais ocupado, e não a soma.
fn busy(items: &[(String, f64)], card: &str) -> (f32, HashMap<u32, f32>) {
    let (mut by, mut each) = (HashMap::<&str, f64>::new(), HashMap::<u32, f32>::new());
    for (name, v) in items {
        let Some((pid, eng)) = engine(name).filter(|e| e.1.starts_with(card)) else { continue };
        *by.entry(eng).or_default() += v;
        let e = each.entry(pid).or_default();
        *e = e.max((*v / 100.0) as f32);
    }
    ((by.into_values().fold(0.0, f64::max) / 100.0).clamp(0.0, 1.0) as f32, each)
}

pub struct Probe {
    q: PDH_HQUERY,
    speed: PDH_HCOUNTER,
    eng: PDH_HCOUNTER,
    vram: PDH_HCOUNTER,
    idle: PDH_HCOUNTER,
    read: PDH_HCOUNTER,
    write: PDH_HCOUNTER,
    luid: Option<LUID>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.q) };
    }
}

impl Probe {
    pub fn new(luid: Option<LUID>) -> Option<Probe> {
        unsafe {
            let mut q = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut q) != 0 {
                return None;
            }
            // contador que não existe neste PC fica vazio, e só aquele número não aparece
            let add = |path: PCWSTR| {
                let mut c = PDH_HCOUNTER::default();
                PdhAddEnglishCounterW(q, path, 0, &mut c);
                c
            };
            let p = Probe {
                q,
                speed: add(w!(r"\Processor Information(_Total)\% Processor Performance")),
                eng: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
                vram: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                idle: add(w!(r"\PhysicalDisk(*)\% Idle Time")),
                read: add(w!(r"\PhysicalDisk(*)\Disk Read Bytes/sec")),
                write: add(w!(r"\PhysicalDisk(*)\Disk Write Bytes/sec")),
                luid,
            };
            PdhCollectQueryData(q); // quase tudo é diferença entre duas leituras
            Some(p)
        }
    }

    fn list(&self, c: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if c.is_invalid() {
            return vec![];
        }
        unsafe {
            let (mut size, mut n) = (0, 0);
            // sem teto em 100 (PDH_FMT_NOCAP100): o processador passa da velocidade base
            let kind = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
            PdhGetFormattedCounterArrayW(c, kind, &mut size, &mut n, None);
            if size == 0 || size > 8 << 20 {
                return vec![];
            }
            // os textos vêm no mesmo bloco, depois dos itens; u64 garante o alinhamento
            let mut b = vec![0u64; (size as usize).div_ceil(8)];
            let p = b.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(c, kind, &mut size, &mut n, Some(p)) != 0 {
                return vec![];
            }
            let items = std::slice::from_raw_parts(p, n as usize).iter();
            let good = items.filter(|i| i.FmtValue.CStatus <= 1 && i.FmtValue.Anonymous.doubleValue.is_finite());
            good.map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue)).collect()
        }
    }

    pub fn read(&self, h: &Hard) -> (Live, HashMap<u32, f32>) {
        unsafe { PdhCollectQueryData(self.q) };
        let disk = |c| self.list(c).into_iter().find(|x| x.0.contains("C:")).map(|x| x.1);
        let mut l = Live {
            ghz: self.list(self.speed).first().map_or(0.0, |x| (x.1 / 100.0) as f32 * h.mhz as f32 / 1000.0),
            read: disk(self.read).unwrap_or(0.0) as u64,
            write: disk(self.write).unwrap_or(0.0) as u64,
            busy: disk(self.idle).map(|i| (1.0 - i / 100.0).clamp(0.0, 1.0) as f32),
            video: None,
        };
        let Some(id) = self.luid else { return (l, HashMap::new()) };
        let card = format!("luid_0x{:08X}_0x{:08X}", id.HighPart, id.LowPart);
        let (load, each) = busy(&self.list(self.eng), &card);
        let used = self.list(self.vram).into_iter().find(|x| x.0.starts_with(&card)).map_or(0, |x| x.1 as u64);
        l.video = Some(Video { load, used, temp: heat(id) });
        (l, each)
    }
}

/// Temperatura da placa de vídeo, em graus, pelo caminho que serve a qualquer marca.
fn heat(luid: LUID) -> Option<f32> {
    unsafe {
        let mut a = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        D3DKMTOpenAdapterFromLuid(&mut a).ok().ok()?;
        let mut d = D3DKMT_ADAPTER_PERFDATA::default();
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: a.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: (&raw mut d).cast(),
            PrivateDriverDataSize: size_of_val(&d) as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut q).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: a.hAdapter });
        let t = d.Temperature as f32 / 10.0;
        (ok && t > 0.0 && t < 150.0).then_some(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomes_curtos_e_pentes() {
        assert_eq!(short("AMD Ryzen 5 5500 6-Core Processor   "), "AMD Ryzen 5 5500");
        assert_eq!(short("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz"), "Intel Core i7-9700K");
        let mut stick = vec![0u8; 0x22];
        (stick[0], stick[1], stick[0x0C], stick[0x12]) = (17, 0x22, 1, 0x1A);
        stick[0x20..0x22].copy_from_slice(&3200u16.to_le_bytes());
        let mut empty = stick.clone();
        empty[0x0C] = 0;
        let mut t = vec![0u8; 8];
        for s in [&stick, &empty, &stick] {
            t.extend(s.iter().chain(b"texto\0\0"));
        }
        assert_eq!(sticks(&t).as_deref(), Some("DDR4 3200, 2 pentes"));
        // tabela cortada ou estragada em qualquer ponto não derruba nada
        for n in 0..t.len() {
            sticks(&t[..n]);
            let mut bad = t.clone();
            bad[n] ^= 0xFF;
            sticks(&bad);
        }
    }

    #[test]
    fn placa_vale_o_motor_mais_ocupado() {
        let at = |s: &str, v| (s.to_string(), v);
        let v = [
            at("pid_10_luid_A_phys_0_eng_0_engtype_3D", 40.0),
            at("pid_20_luid_A_phys_0_eng_0_engtype_3D", 20.0),
            at("pid_20_luid_A_phys_0_eng_1_engtype_Copy", 30.0),
            at("pid_30_luid_B_phys_0_eng_0_engtype_3D", 99.0),
            at("lixo", 99.0),
        ];
        let (load, each) = busy(&v, "luid_A");
        assert!((load - 0.6).abs() < 1e-4);
        assert!((each[&20] - 0.3).abs() < 1e-4 && !each.contains_key(&30));
    }

    #[test]
    #[ignore = "mostra o que este PC responde"]
    fn que_pecas_sao() {
        let (h, luid) = hard();
        println!("{h:?}");
        let p = Probe::new(luid).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(1));
        let t = std::time::Instant::now();
        let (l, each) = p.read(&h);
        println!(
            "{l:?}\n{} programas usando a placa; leitura em {:?}",
            each.values().filter(|v| **v > 0.0).count(),
            t.elapsed()
        );
    }
}
