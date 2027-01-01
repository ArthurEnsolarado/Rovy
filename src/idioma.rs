//! Idiomas. O texto em português é a chave; as tabelas em `idiomas/*.tsv` trazem os outros, uma
//! linha por texto: português, tabulação, tradução. `{}` marca o que entra na frase; `{0}`, `{1}`
//! servem para mudar a ordem. O que falta numa tabela aparece em português.

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// Código, nome na própria língua, código longo para os serviços e a tabela.
pub const IDIOMAS: [(&str, &str, &str, &str); 3] = [
    ("pt", "Português", "pt-BR", ""),
    ("en", "English", "en-US", include_str!("idiomas/en.tsv")),
    ("es", "Español", "es-ES", include_str!("idiomas/es.tsv")),
];

static AGORA: AtomicU8 = AtomicU8::new(0);

type Tabela = HashMap<&'static str, &'static str>;

fn tabela(i: usize) -> &'static Tabela {
    static T: [OnceLock<Tabela>; IDIOMAS.len()] = [const { OnceLock::new() }; IDIOMAS.len()];
    T[i].get_or_init(|| IDIOMAS[i].3.lines().filter_map(|l| l.split_once('\t')).collect())
}

/// Usa este idioma; vazio ou desconhecido segue o Windows.
pub fn usar(codigo: &str) {
    let i = IDIOMAS.iter().position(|x| x.0 == codigo).unwrap_or_else(do_windows);
    AGORA.store(i as u8, Relaxed);
}

fn do_windows() -> usize {
    match unsafe { GetUserDefaultUILanguage() } & 0x3FF {
        0x16 => 0,
        0x0A => 2,
        _ => 1,
    }
}

fn agora() -> usize {
    AGORA.load(Relaxed) as usize
}

pub fn codigo() -> &'static str {
    IDIOMAS[agora()].0
}

/// "pt-BR", "en-US"…
pub fn regiao() -> &'static str {
    IDIOMAS[agora()].2
}

pub fn ingles() -> bool {
    agora() == 1
}

/// O que separa os decimais.
pub fn ponto() -> &'static str {
    if ingles() { "." } else { "," }
}

/// O texto no idioma em uso.
pub fn tr(s: &'static str) -> &'static str {
    match agora() {
        0 => s,
        i => tabela(i).get(s).copied().unwrap_or(s),
    }
}

/// Põe os valores no lugar de `{}`, `{0}` e `{:.1}`.
pub fn monta(frase: &str, args: &[&dyn Display]) -> String {
    let (mut out, mut rest, mut next) = (String::new(), frase, 0);
    while let Some((a, b)) = rest.split_once('{') {
        out.push_str(a);
        let Some((mark, tail)) = b.split_once('}') else { return out };
        rest = tail;
        let (at, spec) = mark.split_once(':').unwrap_or((mark, ""));
        let i = at.parse().unwrap_or_else(|_| {
            next += 1;
            next - 1
        });
        let Some(v) = args.get(i) else { continue };
        let _ = match spec.strip_prefix('.').and_then(|p| p.parse::<usize>().ok()) {
            Some(p) => write!(out, "{v:.p$}"),
            None => write!(out, "{v}"),
        };
    }
    out.push_str(rest);
    out
}

/// Como `format!`, com a frase traduzida. Os valores vão todos depois da frase.
#[macro_export]
macro_rules! tf {
    ($s:literal $(, $a:expr)* $(,)?) => {
        $crate::idioma::monta($crate::idioma::tr($s), &[$(&$a as &dyn std::fmt::Display),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marcas(s: &str) -> Vec<String> {
        let mut v: Vec<String> = s
            .split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}'))
            .map(|p| p.0.trim_start_matches(|c: char| c.is_ascii_digit()).to_string())
            .collect();
        v.sort();
        v
    }

    fn fontes(dir: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                fontes(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("idioma.rs") {
                out.push(std::fs::read_to_string(p).unwrap());
            }
        }
    }

    /// Textos entre aspas logo depois de `tr(` e de `tf!(`.
    fn usados() -> Vec<String> {
        let mut all = vec![];
        fontes(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        let mut out = vec![];
        for s in &all {
            for call in ["tr(", "tf!("] {
                for (i, _) in s.match_indices(call) {
                    let alone = !s[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.');
                    let Some(rest) = s[i + call.len()..].trim_start().strip_prefix('"').filter(|_| alone) else {
                        continue;
                    };
                    let mut end = 0;
                    while !rest[end..].starts_with('"') {
                        end += if rest[end..].starts_with('\\') {
                            2
                        } else {
                            rest[end..].chars().next().unwrap().len_utf8()
                        };
                    }
                    out.push(rest[..end].replace("\\u{A0}", "\u{A0}").replace("\\\"", "\""));
                }
            }
        }
        out
    }

    #[test]
    fn nenhum_texto_sem_traducao() {
        let mut need = usados();
        assert!(need.len() > 400, "achou os textos do código: {}", need.len());
        need.extend(crate::model::WIDGETS.iter().map(|w| w.1.to_string()));
        need.extend(crate::model::Aba::ALL.iter().map(|a| a.name().to_string()));
        need.extend(crate::theme::VIDROS.iter().map(|v| v.0.to_string()));
        need.extend(crate::papel::Cat::ALL.iter().map(|c| c.name().to_string()));
        need.extend([crate::papel::BUSCAS, "Outros"].map(String::from));
        need.extend(["segunda", "domingo", "janeiro", "março", "dezembro"].map(String::from));
        need.extend(crate::search::nomes().map(String::from));
        for (code, _, _, file) in &IDIOMAS[1..] {
            let (i, mut bad) = (IDIOMAS.iter().position(|x| x.0 == *code).unwrap(), vec![]);
            let all = tabela(i);
            // nome próprio é igual em toda parte
            let same = ["GitHub", "Touchpad", "Wi-Fi", "VPN", "Proxy", "Windows Update", "PowerShell"];
            bad.extend(need.iter().filter(|n| !all.contains_key(n.as_str()) && !same.contains(&n.as_str())));
            assert!(bad.is_empty(), "{code}: falta {bad:#?}");
            for l in file.lines() {
                let (a, b) = l.split_once('\t').unwrap_or_else(|| panic!("{code}: linha sem tabulação: {l}"));
                assert!(!b.trim().is_empty() && marcas(a) == marcas(b), "{code}: {l}");
            }
        }
    }

    #[test]
    fn frase_montada() {
        assert_eq!(monta("{}, {} de {}", &[&"sexta", &5, &"junho"]), "sexta, 5 de junho");
        assert_eq!(monta("{0}, {2} {1}", &[&"Friday", &5, &"June"]), "Friday, June 5");
        assert_eq!(monta("{:.1}% {", &[&1.25]), "1.2% ");
        assert_eq!(monta("{} {}", &[&"só um"]), "só um ");
    }
}
