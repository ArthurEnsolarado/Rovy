//! Catálogo do que há nos discos: projetos, pastas e arquivos. Só nomes e lugares, só na memória:
//! nada é lido por dentro, gravado ou enviado.

use crate::idioma::tr;
use crate::parse::{fold, score};
use std::collections::{HashSet, VecDeque};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::HSTRING;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tipo {
    Projeto,
    Pasta,
    Programa,
    Imagem,
    Video,
    Musica,
    Documento,
    Codigo,
    Outro,
}

/// O que a busca mostra. Tab passa de um para o outro.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum So {
    #[default]
    Tudo,
    Apps,
    Projetos,
    Pastas,
    Arquivos,
    Midia,
}

impl So {
    pub const ALL: [So; 6] = [So::Tudo, So::Apps, So::Projetos, So::Pastas, So::Arquivos, So::Midia];

    pub fn name(self) -> &'static str {
        match self {
            So::Tudo => tr("Tudo"),
            So::Apps => tr("Apps"),
            So::Projetos => tr("Projetos"),
            So::Pastas => tr("Pastas"),
            So::Arquivos => tr("Arquivos"),
            So::Midia => tr("Fotos e vídeos"),
        }
    }

    pub fn step(self, back: bool) -> So {
        let (i, n) = (self as usize, So::ALL.len());
        So::ALL[(i + if back { n - 1 } else { 1 }) % n]
    }

    fn takes(self, t: Tipo) -> bool {
        match self {
            So::Tudo => true,
            So::Apps => t == Tipo::Programa,
            So::Projetos => t == Tipo::Projeto,
            So::Pastas => matches!(t, Tipo::Pasta | Tipo::Projeto),
            So::Arquivos => !matches!(t, Tipo::Pasta | Tipo::Projeto),
            So::Midia => matches!(t, Tipo::Imagem | Tipo::Video | Tipo::Musica),
        }
    }
}

#[derive(Clone)]
struct Item {
    name: u32,
    low: u32,
    up: u32,
    /// Que letras o nome tem: descarta quase tudo sem olhar o texto.
    mask: u64,
    tipo: Tipo,
    depth: u8,
    /// Está dentro de um projeto.
    inner: bool,
}

#[derive(Clone, Default)]
pub struct Files {
    names: String,
    lows: String,
    all: Vec<Item>,
    /// Projetos e quando mexeram neles pela última vez.
    projects: Vec<(u32, u64)>,
}

pub struct Hit {
    pub score: i32,
    pub tipo: Tipo,
    pub path: String,
    /// Última mexida, só para projetos.
    pub when: u64,
}

const NONE: u32 = u32::MAX;
const CAP: usize = 500_000;
/// Uma pasta com mais arquivos que isto é depósito de dados, não algo que se procure pelo nome.
const CROWD: usize = 3000;

const NEVER: [&str; 22] = [
    "node_modules",
    "__pycache__",
    "site-packages",
    "venv",
    "appdata",
    "programdata",
    "windows",
    "windows.old",
    "program files",
    "program files (x86)",
    "windowsapps",
    "wpsystem",
    "system volume information",
    "recovery",
    "perflogs",
    "inetpub",
    "steamapps",
    "msocache",
    "cache",
    "caches",
    "deriveddatacache",
    "intermediate",
];
/// Dentro de um projeto, o que as ferramentas geram.
const MADE: [&str; 8] = ["target", "obj", "library", "build", "dist", "out", "vendor", "temp"];

fn mask(low: &str) -> u64 {
    low.bytes().fold(0, |m, b| {
        m | match b {
            b'a'..=b'z' => 1 << (b - b'a'),
            b'0'..=b'9' => 1 << (26 + b - b'0'),
            b' ' => 0,
            _ => 1 << 40,
        }
    })
}

fn tipo(low: &str) -> Tipo {
    match low.rsplit_once('.').map_or("", |x| x.1) {
        "exe" | "lnk" | "url" | "msi" | "bat" | "appref-ms" => Tipo::Programa,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "psd" | "ico" | "heic" | "avif" => Tipo::Imagem,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => Tipo::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "opus" | "aac" => Tipo::Musica,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv" | "odt" | "rtf" | "epub" => {
            Tipo::Documento
        }
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "cpp" | "h" | "hpp" | "cs" | "java" | "kt" | "lua" | "go"
        | "html" | "css" | "json" | "toml" | "yml" | "yaml" | "xml" | "sh" | "ps1" | "gd" | "php" | "rb" => {
            Tipo::Codigo
        }
        _ => Tipo::Outro,
    }
}

/// Um arquivo que só existe na raiz de um projeto.
fn marks(low: &str) -> bool {
    matches!(
        low,
        ".git"
            | "cargo.toml"
            | "package.json"
            | "pyproject.toml"
            | "requirements.txt"
            | "go.mod"
            | "pom.xml"
            | "build.gradle"
            | "build.gradle.kts"
            | "cmakelists.txt"
            | "project.godot"
            | "projectsettings"
            | "default.project.json"
    ) || [".sln", ".slnx", ".csproj", ".uproject", ".vcxproj", ".rbxl", ".rbxlx"].iter().any(|x| low.ends_with(x))
}

impl Files {
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.all.len()
    }

    /// Memória em uso, em bytes.
    #[cfg(test)]
    pub fn weight(&self) -> usize {
        self.names.capacity() + self.lows.capacity() + self.all.capacity() * size_of::<Item>()
    }

    #[cfg(test)]
    pub fn projects(&self) -> usize {
        self.projects.len()
    }

    fn put(&mut self, name: &str, low: &str, up: u32, tipo: Tipo, depth: u8, inner: bool) -> u32 {
        let i = self.all.len() as u32;
        let (n, l) = (self.names.len() as u32, self.lows.len() as u32);
        self.names.push_str(name);
        self.lows.push_str(low);
        self.all.push(Item { name: n, low: l, up, mask: mask(low), tipo, depth, inner });
        i
    }

    fn name(&self, i: u32) -> &str {
        let end = self.all.get(i as usize + 1).map_or(self.names.len(), |x| x.name as usize);
        &self.names[self.all[i as usize].name as usize..end]
    }

    fn low(&self, i: u32) -> &str {
        let end = self.all.get(i as usize + 1).map_or(self.lows.len(), |x| x.low as usize);
        &self.lows[self.all[i as usize].low as usize..end]
    }

    pub fn path(&self, i: u32) -> String {
        let mut parts = vec![self.name(i)];
        let mut up = self.all[i as usize].up;
        while up != NONE {
            parts.push(self.name(up));
            up = self.all[up as usize].up;
        }
        let mut out = String::new();
        for p in parts.iter().rev() {
            if !out.is_empty() && !out.ends_with('\\') {
                out.push('\\');
            }
            out.push_str(p);
        }
        out
    }

    /// Para testes e telas de exemplo.
    pub fn sample(paths: &[(&str, Tipo)]) -> Files {
        let mut f = Files::default();
        for (p, t) in paths {
            let (dir, name) = p.rsplit_once('\\').unwrap_or(("", p));
            let up = f.put(dir, &fold(dir), NONE, Tipo::Pasta, 0, false);
            let i = f.put(name, &fold(name), up, *t, 1, false);
            if *t == Tipo::Projeto {
                f.projects.push((i, u64::from(i)));
            }
        }
        f
    }

    /// Percorre os discos, do raso para o fundo: se o teto chegar, o que falta é o mais enterrado.
    /// O que está em `skip` já foi visto por outra volta.
    pub fn walk(roots: &[PathBuf], skip: &[PathBuf]) -> Files {
        let mut f = Files::default();
        let key = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let own: HashSet<String> = roots.iter().chain(skip).map(|p| key(p)).collect();
        let mut line: VecDeque<(u32, PathBuf)> = VecDeque::new();
        for p in roots {
            let low = p.file_name().map(|n| fold(&n.to_string_lossy())).unwrap_or_default();
            let i = f.put(&p.to_string_lossy(), &low, NONE, Tipo::Pasta, 0, false);
            line.push_back((i, p.clone()));
        }
        while let Some((at, dir)) = line.pop_front() {
            if f.all.len() >= CAP {
                break;
            }
            f.enter(at, &dir, &own, &key, &mut line);
        }
        f.names.shrink_to_fit();
        f.lows.shrink_to_fit();
        f.all.shrink_to_fit();
        f.projects.sort_by_key(|p| std::cmp::Reverse(p.1));
        f
    }

    fn enter(
        &mut self,
        at: u32,
        dir: &Path,
        own: &HashSet<String>,
        key: &impl Fn(&Path) -> String,
        line: &mut VecDeque<(u32, PathBuf)>,
    ) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        let (depth, inside) = (self.all[at as usize].depth, self.all[at as usize].inner);
        let mut found = Vec::new();
        let (mut project, mut newest) = (false, 0);
        for e in rd.flatten() {
            // no Windows isto já veio com a lista: não custa outra ida ao disco
            let Ok(md) = e.metadata() else { continue };
            let name = e.file_name().to_string_lossy().into_owned();
            let low = fold(&name);
            if low == "cachedir.tag" {
                return; // a própria ferramenta avisa que a pasta é descartável
            }
            project |= marks(&low);
            newest = newest.max(md.last_write_time());
            let hidden = md.file_attributes() & 0x6 != 0; // oculto ou do sistema
            if hidden || low.starts_with(['.', '$', '~']) || md.is_symlink() {
                continue;
            }
            found.push((name, low, md.is_dir()));
        }
        // a raiz de um disco e a pasta do usuário não são projetos, mesmo com um arquivo desses solto
        let project = project && !inside && depth > 0;
        if project {
            self.all[at as usize].tipo = Tipo::Projeto;
            self.projects.push((at, newest));
        }
        let inner = inside || project;
        let mut files = 0;
        for (name, low, is_dir) in found {
            if self.all.len() >= CAP {
                return;
            }
            if !is_dir {
                files += 1;
                if files <= CROWD {
                    let t = tipo(&low);
                    self.put(&name, &low, at, t, depth + 1, inner);
                }
                continue;
            }
            if NEVER.contains(&low.as_str()) || (inner && MADE.contains(&low.as_str())) {
                continue;
            }
            let path = dir.join(&name);
            if own.contains(&key(&path)) {
                continue; // já entra por conta própria
            }
            let i = self.put(&name, &low, at, Tipo::Pasta, depth + 1, inner);
            if depth < 11 {
                line.push_back((i, path));
            }
        }
    }

    /// Os projetos em que se mexeu por último.
    pub fn recent(&self, n: usize) -> Vec<Hit> {
        let hit = |p: &(u32, u64)| Hit { score: 0, tipo: Tipo::Projeto, path: self.path(p.0), when: p.1 };
        self.projects.iter().take(n).map(hit).collect()
    }

    /// Os `n` melhores. Uma das palavras tem de estar no nome; as outras podem estar no caminho:
    /// "pvz save" acha a pasta "saves" dentro de "PvZ".
    pub fn find(&self, q: &str, so: So, n: usize, used: impl Fn(&str) -> i32) -> Vec<Hit> {
        let words: Vec<(&str, u64)> = q.split_whitespace().map(|w| (w, mask(w))).collect();
        if words.is_empty() {
            return vec![];
        }
        let whole = mask(q);
        let mut best: Vec<(i32, u32)> = Vec::new();
        for (i, it) in self.all.iter().enumerate() {
            if !so.takes(it.tipo) {
                continue;
            }
            let i = i as u32;
            let mut s = 0;
            if it.mask & whole == whole {
                s = score(q, self.low(i));
            }
            if s == 0 && words.len() > 1 && words.iter().any(|w| it.mask & w.1 == w.1) {
                s = self.spread(i, &words);
            }
            if s > 0 {
                best.push((s + self.worth(it), i));
            }
        }
        // só os melhores pagam por montar o caminho
        let cmp = |a: &(i32, u32), b: &(i32, u32)| b.0.cmp(&a.0).then(a.1.cmp(&b.1));
        let keep = (n * 8).max(60);
        if best.len() > keep {
            best.select_nth_unstable_by(keep, cmp);
            best.truncate(keep);
        }
        let mut v: Vec<Hit> = best
            .into_iter()
            .map(|(s, i)| {
                let path = self.path(i);
                // a cópia de segurança não passa na frente do original
                let low = path.to_lowercase();
                let copy = ["backup", "copia", "cópia"].iter().any(|x| low.contains(x) && !q.contains(x));
                let s = s + used(&path) - if copy { 200 } else { 0 };
                Hit { score: s, tipo: self.all[i as usize].tipo, path, when: 0 }
            })
            .collect();
        v.sort_by(|a, b| b.score.cmp(&a.score).then(a.path.len().cmp(&b.path.len())));
        v.truncate(n);
        v
    }

    fn spread(&self, i: u32, words: &[(&str, u64)]) -> i32 {
        let low = self.low(i);
        let mut here = 0;
        for (w, m) in words {
            if self.all[i as usize].mask & m == *m && low.contains(w) {
                here += 1;
                continue;
            }
            let mut up = self.all[i as usize].up;
            loop {
                if up == NONE {
                    return 0;
                }
                if self.all[up as usize].mask & m == *m && self.low(up).contains(w) {
                    break;
                }
                up = self.all[up as usize].up;
            }
        }
        if here == 0 { 0 } else { 300 + 40 * here - (low.len() as i32).min(60) }
    }

    fn worth(&self, it: &Item) -> i32 {
        let t = match it.tipo {
            Tipo::Projeto => 260,
            Tipo::Pasta => 40,
            Tipo::Programa => 30,
            Tipo::Codigo | Tipo::Outro => -60,
            _ => 0,
        };
        t - 6 * i32::from(it.depth) - if it.inner { 80 } else { 0 }
    }
}

/// Os discos fixos do PC. Rede e pendrive ficam de fora: varrê-los custa caro para outros.
pub fn drives() -> Vec<PathBuf> {
    const FIXED: u32 = 3;
    let set = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| set & (1 << i) != 0)
        .map(|i| format!("{}:\\", (b'A' + i) as char))
        .filter(|d| unsafe { GetDriveTypeW(&HSTRING::from(d.as_str())) } == FIXED)
        .map(PathBuf::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_projeto_pasta_e_arquivo() {
        let base = std::env::temp_dir().join(format!("rovy-acha-{}", std::process::id()));
        for d in ["PvZ/saves", "PvZ/target/lixo", "PvZ/.git", "Fotos/Viagem", "Gerado", "Fotos/node_modules/x"] {
            std::fs::create_dir_all(base.join(d)).unwrap();
        }
        for a in [
            "PvZ/saves/Ação final.txt",
            "PvZ/target/lixo/some.txt",
            "Fotos/Viagem/praia.png",
            "Gerado/CACHEDIR.TAG",
            "Gerado/some2.txt",
            "Fotos/node_modules/x/some3.txt",
        ] {
            std::fs::write(base.join(a), "").unwrap();
        }
        // a pasta de fotos também é raiz: não pode aparecer duas vezes
        let f = Files::walk(&[base.join("Fotos"), base.clone()], &[]);
        let go = |q: &str, so| f.find(q, so, 8, |_| 0);
        let p = go("pvz", So::Tudo);
        assert!(p[0].tipo == Tipo::Projeto && Path::new(&p[0].path) == base.join("PvZ"));
        assert_eq!(f.recent(9).len(), 1);
        let a = go("acao final", So::Arquivos);
        assert!(Path::new(&a[0].path).is_file(), "o caminho montado existe: {}", a[0].path);
        assert!(go("pvz saves", So::Pastas)[0].path.ends_with("saves"), "uma palavra no nome, outra no caminho");
        assert_eq!(go("praia", So::Midia).len(), 1);
        assert!(go("praia", So::Projetos).is_empty());
        assert!(go("some", So::Tudo).is_empty(), "o que é gerado fica de fora");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    #[ignore = "percorre os discos deste PC"]
    fn discos_de_verdade() {
        use std::time::Instant;
        let t = Instant::now();
        let mut roots = vec![PathBuf::from(std::env::var_os("USERPROFILE").unwrap())];
        roots.extend(drives());
        let f = Files::walk(&roots, &[]);
        println!(
            "{} itens {} projetos, {} MB, {:.1} s",
            f.len(),
            f.projects(),
            f.weight() >> 20,
            t.elapsed().as_secs_f32()
        );
        for q in ["o", "pvz", "projeto roblox", "discord bot", "readme", "zzqx", "xenoverse mod", "octa", "rovy"] {
            let t = Instant::now();
            let h = f.find(q, So::Tudo, 5, |_| 0);
            println!("\n“{q}” em {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
            for h in h.iter().take(4) {
                println!("   {:>4} {:?} {}", h.score, h.tipo, h.path);
            }
        }
        println!("\nrecentes:");
        for h in f.recent(12) {
            println!("   {}", h.path);
        }
    }
}
