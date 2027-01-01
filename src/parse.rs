//! Tudo que entende texto: contas, comandos, datas, códigos de login, ICS e letras.
//! Nada aqui toca no Windows, então é tudo testável.

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Minúsculas e sem acento, para comparar textos.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Texto vindo de fora, seguro para mostrar: sem caracteres de controle, sem os que invertem
/// a direção da escrita (disfarçam "exe.gpj" de foto) e com tamanho limitado.
pub fn clean(s: &str, max: usize) -> String {
    let odd =
        |c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}');
    s.chars().filter(|c| !odd(*c)).map(|c| if c.is_control() { ' ' } else { c }).take(max).collect()
}

/// Anos em que a conta de datas nunca estoura.
fn sane(d: NaiveDate) -> bool {
    (1900..=2200).contains(&d.year())
}

/// Nota de 0 (não bate) para cima. `query` e `text` já passados por `fold`.
pub fn score(query: &str, text: &str) -> i32 {
    if query.is_empty() {
        return 1;
    }
    if text == query {
        return 1000;
    }
    if text.starts_with(query) {
        return 800 - (text.len() as i32).min(200);
    }
    let words = || text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    if words().any(|w| w.starts_with(query)) {
        return 600 - (text.len() as i32).min(200);
    }
    let initials: String = words().filter_map(|w| w.chars().next()).collect();
    if query.len() >= 2 && initials.starts_with(query) {
        return 390;
    }
    if text.contains(query) {
        return 380 - (text.len() as i32).min(200);
    }
    // várias palavras, em qualquer ordem
    if query.contains(' ') && query.split_whitespace().all(|q| text.contains(q)) {
        return 170;
    }
    0
}

/// Quantos erros separam `q` do começo de `w`: letra a mais, a menos, trocada ou fora de ordem.
/// O começo basta: "discrd" vale enquanto se digita "discord".
fn slips(q: &[char], w: &[char]) -> usize {
    let n = w.len().min(q.len() + 2);
    let (mut two, mut one) = (vec![0; n + 1], (0..=n).collect::<Vec<usize>>());
    for i in 1..=q.len() {
        let mut row = vec![i; n + 1];
        for j in 1..=n {
            let miss = usize::from(q[i - 1] != w[j - 1]);
            row[j] = (one[j] + 1).min(row[j - 1] + 1).min(one[j - 1] + miss);
            if i > 1 && j > 1 && q[i - 1] == w[j - 2] && q[i - 2] == w[j - 1] {
                row[j] = row[j].min(two[j - 2] + 1);
            }
        }
        two = std::mem::replace(&mut one, row);
    }
    one.into_iter().min().unwrap_or(usize::MAX)
}

/// Com erros de digitação: quantos, se ainda dá para reconhecer. Um erro em palavras curtas, dois
/// nas longas, e cada palavra digitada precisa lembrar alguma do texto.
pub fn near(query: &str, text: &str) -> Option<usize> {
    let split = |s: &str| -> Vec<Vec<char>> {
        let words = s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
        words.map(|w| w.chars().collect()).collect()
    };
    let (q, mut t) = (split(query), split(text));
    if q.is_empty() || q.len() > 8 || q.iter().map(Vec::len).sum::<usize>() > 40 {
        return None;
    }
    // "counterstrike" e "counter strike" são a mesma coisa
    t.push(t.concat());
    let word = |q: &Vec<char>| {
        let allowed = match q.len() {
            0..4 => 0,
            4..7 => 1,
            _ => 2,
        };
        let ok = |w: &&Vec<char>| w.len() + allowed >= q.len() && (q.len() > 4 || w.first() == q.first());
        t.iter().filter(ok).map(|w| slips(q, w)).min().filter(|n| *n <= allowed)
    };
    q.iter().map(word).sum::<Option<usize>>().or_else(|| word(&q.concat()))
}

/// O texto sem espaços nem pontuação.
pub fn squeeze(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `score`, que também perdoa espaços no lugar errado e erros de digitação.
pub fn rate(q: &str, low: &str) -> i32 {
    let s = score(q, low);
    if s >= 380 || q.chars().count() < 4 {
        return s;
    }
    let (a, b) = (squeeze(q), squeeze(low));
    let long = (b.len() as i32).min(200);
    if !a.is_empty() && b.starts_with(&a) {
        return 560 - long;
    }
    let loose = if a.len() > 4 && b.contains(&a) { 300 - long } else { 0 };
    match s.max(loose) {
        0 => near(q, low).map_or(0, |n| 240 - 50 * n as i32),
        s => s,
    }
}

// ---------------------------------------------------------------- contas

struct Calc<'a> {
    s: &'a [char],
    i: usize,
    ops: u32,
    depth: u32,
}

impl Calc<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, opts: &[char]) -> Option<char> {
        self.ws();
        let c = *self.s.get(self.i)?;
        opts.contains(&c).then(|| {
            self.i += 1;
            c
        })
    }
    /// Devolve (valor, era uma porcentagem solta).
    fn sum(&mut self) -> Option<(f64, bool)> {
        let (mut a, mut pct) = self.product()?;
        while let Some(op) = self.eat(&['+', '-', '−']) {
            self.ops += 1;
            let (b, bp) = self.product()?;
            // 200 + 10% = 220, como numa calculadora de mesa
            let b = if bp { a * b } else { b };
            a = if op == '+' { a + b } else { a - b };
            pct = false;
        }
        Some((a, pct))
    }
    fn product(&mut self) -> Option<(f64, bool)> {
        let (mut a, mut pct) = self.power()?;
        while let Some(op) = self.eat(&['*', '/', '×', '÷', 'x']) {
            self.ops += 1;
            let (b, _) = self.power()?;
            a = if matches!(op, '/' | '÷') { a / b } else { a * b };
            pct = false;
        }
        Some((a, pct))
    }
    fn power(&mut self) -> Option<(f64, bool)> {
        self.depth += 1;
        if self.depth > 64 {
            return None;
        }
        let r = self.power_inner();
        self.depth -= 1;
        r
    }
    fn power_inner(&mut self) -> Option<(f64, bool)> {
        if self.eat(&['-', '−']).is_some() {
            let (v, p) = self.power()?;
            return Some((-v, p));
        }
        let mut a = self.atom()?;
        let mut pct = false;
        if self.eat(&['%']).is_some() {
            self.ops += 1;
            a /= 100.0;
            pct = true;
        }
        if self.eat(&['^']).is_some() {
            self.ops += 1;
            a = a.powf(self.power()?.0);
            pct = false;
        }
        Some((a, pct))
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat(&['(']).is_some() {
            let v = self.sum()?.0;
            self.eat(&[')'])?;
            return Some(v);
        }
        self.ws();
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_alphabetic()) {
            self.i += 1;
        }
        if self.i > start {
            let name: String = self.s[start..self.i].iter().collect();
            if name == "pi" {
                return Some(std::f64::consts::PI);
            }
            self.ops += 1;
            self.depth += 1;
            if self.depth > 64 {
                return None;
            }
            let v = self.atom()?;
            self.depth -= 1;
            return match name.as_str() {
                "raiz" | "sqrt" => Some(v.sqrt()),
                "sen" | "sin" => Some(v.to_radians().sin()),
                "cos" => Some(v.to_radians().cos()),
                "tan" => Some(v.to_radians().tan()),
                "log" => Some(v.log10()),
                "ln" => Some(v.ln()),
                _ => None,
            };
        }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || matches!(c, '.' | ',')) {
            self.i += 1;
        }
        let t: String = self.s[start..self.i].iter().collect();
        parse_number(&t)
    }
}

fn parse_number(t: &str) -> Option<f64> {
    if crate::idioma::ingles() {
        t.replace(',', "").parse().ok()
    } else if t.contains(',') {
        t.replace('.', "").replace(',', ".").parse().ok()
    } else if t.matches('.').count() > 1 {
        t.replace('.', "").parse().ok()
    } else {
        t.parse().ok()
    }
}

/// Resolve uma conta. `None` se o texto não for uma conta de verdade.
pub fn calc(q: &str) -> Option<f64> {
    let t = fold(q.trim().trim_start_matches('=').trim_end_matches('='));
    if !t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let t = t.replace("% de ", "% * ").replace("% of ", "% * ");
    let s: Vec<char> = t.chars().collect();
    let mut p = Calc { s: &s, i: 0, ops: 0, depth: 0 };
    let (v, _) = p.sum()?;
    p.ws();
    (p.i == s.len() && p.ops > 0 && v.is_finite()).then_some(v)
}

/// 1234567.5 -> "1.234.567,5"
pub fn fmt_num(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e15 || v.abs() < 1e-8) {
        return format!("{v:e}").replace('.', crate::idioma::ponto());
    }
    let s = format!("{:.8}", v.abs());
    let (int, frac) = s.split_once('.').unwrap_or((&s, ""));
    let frac = frac.trim_end_matches('0');
    let mut out = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(if crate::idioma::ingles() { ',' } else { '.' });
        }
        out.push(c);
    }
    if !frac.is_empty() {
        out.push_str(crate::idioma::ponto());
        out.push_str(frac);
    }
    if v < 0.0 && out != "0" { format!("-{out}") } else { out }
}

// ---------------------------------------------------------------- comandos

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Timer { secs: u64, focus: bool },
    Todo(String),
    Event(Event),
    Lock,
    Sleep,
    Restart,
    Shutdown,
    SignOut,
}

/// "10", "10 min", "90s", "1h30", "1h 20min" -> segundos
pub fn duration(s: &str) -> Option<u64> {
    let t: String = fold(s).split_whitespace().collect();
    let (mut total, mut num, mut last, mut any) = (0u64, String::new(), 'm', false);
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            if num.len() > 5 {
                return None;
            }
            num.push(c);
            continue;
        }
        let mut unit = String::from(c);
        while chars.peek().is_some_and(|c| c.is_alphabetic()) {
            unit.extend(chars.next());
        }
        let n: u64 = num.parse().ok()?;
        num.clear();
        any = true;
        total += match unit.as_str() {
            "h" | "hora" | "horas" | "hour" | "hours" => {
                last = 'h';
                n * 3600
            }
            "m" | "min" | "mins" | "minuto" | "minutos" | "minute" | "minutes" => {
                last = 'n';
                n * 60
            }
            "s" | "seg" | "segundo" | "segundos" | "sec" | "secs" | "seconds" => {
                last = 's';
                n
            }
            _ => return None,
        };
    }
    if !num.is_empty() {
        let n: u64 = num.parse().ok()?;
        any = true;
        // "10" sozinho e "1h30" são minutos; "2min30" são segundos
        total += if last == 'n' { n } else { n * 60 };
    }
    (any && total > 0 && total <= 86_400).then_some(total)
}

pub fn command(q: &str, now: NaiveDateTime) -> Option<Command> {
    let q = q.trim();
    let (head, rest) = q.split_once(char::is_whitespace).unwrap_or((q, ""));
    let rest = rest.trim();
    Some(match fold(head).as_str() {
        "timer" | "cronometro" | "temporizador" | "alarme" | "alarma" | "countdown" => {
            Command::Timer { secs: duration(rest)?, focus: false }
        }
        "foco" | "focus" | "enfoque" | "pomodoro" => {
            let secs = if rest.is_empty() { 25 * 60 } else { duration(rest)? };
            Command::Timer { secs, focus: true }
        }
        "tarefa" | "todo" | "remind" | "reminder" | "lembrar" | "tarea" | "recordar" if !rest.is_empty() => {
            Command::Todo(rest.into())
        }
        "evento" | "agenda" | "agendar" | "event" | "calendar" if !rest.is_empty() => Command::Event(event(rest, now)?),
        "bloquear" | "lock" => Command::Lock,
        "suspender" | "dormir" | "sleep" => Command::Sleep,
        "reiniciar" | "restart" | "reboot" => Command::Restart,
        "desligar" | "shutdown" | "apagar" => Command::Shutdown,
        "sair" | "salir" | "signout" | "logout" | "logoff" => Command::SignOut,
        _ => return None,
    })
}

// ---------------------------------------------------------------- agenda

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    #[serde(default)]
    pub all_day: bool,
}

fn weekday(w: &str) -> Option<Weekday> {
    let w = w.trim_end_matches("-feira");
    Some(match w {
        "seg" | "segunda" | "lun" | "lunes" | "mon" | "monday" => Weekday::Mon,
        "ter" | "terca" | "martes" | "tue" | "tuesday" => Weekday::Tue,
        "qua" | "quarta" | "mie" | "miercoles" | "wed" | "wednesday" => Weekday::Wed,
        "qui" | "quinta" | "jue" | "jueves" | "thu" | "thursday" => Weekday::Thu,
        "sex" | "sexta" | "vie" | "viernes" | "fri" | "friday" => Weekday::Fri,
        "sab" | "sabado" | "sat" | "saturday" => Weekday::Sat,
        "dom" | "domingo" | "sun" | "sunday" => Weekday::Sun,
        _ => return None,
    })
}

fn clock(w: &str) -> Option<NaiveTime> {
    let hm = |h: &str, m: &str, add: u32| {
        let h: u32 = h.parse().ok()?;
        let m: u32 = if m.is_empty() { 0 } else { m.parse().ok()? };
        let h = match add {
            0 => h,
            _ if h > 12 => return None,
            1 => h % 12,
            _ => h % 12 + 12,
        };
        NaiveTime::from_hms_opt(h, m, 0)
    };
    for (suffix, add) in [("am", 1), ("pm", 2)] {
        if let Some(t) = w.strip_suffix(suffix) {
            let (h, m) = t.split_once(':').unwrap_or((t, ""));
            return hm(h, m, add);
        }
    }
    let (h, m) = w.split_once(':').or_else(|| w.split_once('h'))?;
    hm(h, m.trim_end_matches("min"), 0)
}

/// Uma tarefa com hora no texto: "remédio 22h", "ligar pra Ana em 20 min", "conta amanhã".
/// Devolve o que fazer e quando lembrar.
pub fn remind(s: &str, now: NaiveDateTime) -> (String, Option<NaiveDateTime>) {
    let w: Vec<&str> = s.split_whitespace().collect();
    for i in 1..w.len() {
        let at = match fold(w[i]).as_str() {
            "em" | "in" | "en" => i + 1,
            "daqui" if w.get(i + 1).is_some_and(|x| fold(x) == "a") => i + 2,
            "daqui" => i + 1,
            _ => continue,
        };
        for n in [2, 1] {
            let Some(t) = w.get(at..at + n).map(|t| t.join(" ")) else { continue };
            // só com unidade: "em 2026" não é uma espera
            if !t.starts_with(|c: char| c.is_ascii_digit()) || !t.contains(char::is_alphabetic) {
                continue;
            }
            if let Some(secs) = duration(&t).filter(|d| (1..=31 * 86_400).contains(d)) {
                let rest: Vec<&str> = w[..i].iter().chain(&w[at + n..]).copied().collect();
                return (rest.join(" "), Some(now + Duration::seconds(secs as i64)));
            }
        }
    }
    match event(s, now) {
        Some(e) if !e.all_day => (e.title, Some(e.start)),
        // só o dia: lembra de manhã
        Some(e) if e.start > now => (e.title, Some(e.start + Duration::hours(9))),
        _ => (s.trim().into(), None),
    }
}

/// Nome e artista sem os enfeites do player, para procurar a letra.
pub fn song(title: &str, artist: &str) -> (String, String) {
    let low = title.to_ascii_lowercase(); // mantém as posições em bytes
    let marks = [" - ", " (feat", " [feat", " (with ", " (ft", " (remaster", " feat. ", " ft. "];
    let end = marks.iter().filter_map(|k| low.find(k)).filter(|i| *i > 0).min().unwrap_or(title.len());
    let first = artist.split([',', ';']).next().unwrap_or(artist);
    (title[..end].trim().into(), first.trim().into())
}

/// "Academia sex 7h", "Gym Fri 7am", "Dentista 28/12 14:30"
pub fn event(s: &str, now: NaiveDateTime) -> Option<Event> {
    let (mut date, mut time, mut title) = (None, None, Vec::<&str>::new());
    for raw in s.split_whitespace() {
        let w = fold(raw.trim_matches(','));
        if date.is_none() {
            let d = match w.as_str() {
                "hoje" | "today" | "hoy" => Some(now.date()),
                "amanha" | "tomorrow" | "manana" => now.date().succ_opt(),
                _ => weekday(&w)
                    .map(|wd| {
                        let ahead =
                            (7 + wd.num_days_from_monday() as i64 - now.weekday().num_days_from_monday() as i64) % 7;
                        now.date() + Duration::days(ahead)
                    })
                    .or_else(|| {
                        let mut p = w.split('/');
                        let (d, m): (u32, u32) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
                        // em inglês o mês vem antes, a não ser que só o contrário exista
                        let (d, m) = if crate::idioma::ingles() && d <= 12 { (m, d) } else { (d, m) };
                        match p.next() {
                            Some(y) => NaiveDate::from_ymd_opt(y.parse().ok()?, m, d),
                            None => NaiveDate::from_ymd_opt(now.year(), m, d)
                                .filter(|x| *x >= now.date())
                                .or_else(|| NaiveDate::from_ymd_opt(now.year() + 1, m, d)),
                        }
                    }),
            };
            if d.is_some() {
                date = d;
                continue;
            }
        }
        if time.is_none()
            && let Some(t) = clock(&w)
        {
            time = Some(t);
            continue;
        }
        title.push(raw);
    }
    // "reunião às 14h": o conector antes da hora não faz parte do nome
    while title.last().is_some_and(|w| {
        matches!(fold(w).as_str(), "as" | "a" | "las" | "la" | "at" | "em" | "en" | "el" | "na" | "no" | "on" | "dia")
    }) {
        title.pop();
    }
    if title.is_empty() || (date.is_none() && time.is_none()) {
        return None;
    }
    let mut day = date.unwrap_or(now.date());
    if !sane(day) {
        return None;
    }
    let all_day = time.is_none();
    let t = time.unwrap_or_default();
    if !all_day && day.and_time(t) < now {
        if date.is_none() {
            day += Duration::days(1);
        } else if day == now.date() && !["hoje", "today", "hoy"].iter().any(|w| fold(s).contains(w)) {
            day += Duration::days(7); // "sex 7h" dito na sexta às 10h
        }
    }
    let start = day.and_time(t);
    let end = start + if all_day { Duration::days(1) } else { Duration::hours(1) };
    Some(Event { title: title.join(" "), start, end, all_day })
}

// ---------------------------------------------------------------- código de login

/// Acha um código de verificação num texto de notificação.
pub fn login_code(text: &str) -> Option<String> {
    let t = fold(text);
    const KEYS: [&str; 10] =
        ["codigo", "code", "verifica", "verific", "otp", "token", "2fa", "senha", "login", "autentica"];
    if !KEYS.iter().any(|k| t.contains(k)) {
        return None;
    }
    let c: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut digits = String::new();
        while i < c.len() {
            if c[i].is_ascii_digit() {
                digits.push(c[i]);
            } else if !(matches!(c[i], '-' | ' ')
                && digits.len() == 3
                && c.get(i + 1..i + 4).is_some_and(|n| n.iter().all(char::is_ascii_digit))
                && !c.get(i + 4).is_some_and(char::is_ascii_digit))
            {
                break;
            }
            i += 1;
        }
        let before = start.checked_sub(1).and_then(|p| c.get(p));
        let after = c.get(i);
        let glued = |x: Option<&char>| x.is_some_and(|x| x.is_alphabetic() || matches!(x, '/' | '$' | '+'));
        let money = c[..start].iter().rev().find(|x| !x.is_whitespace()) == Some(&'$');
        let decimal = matches!(after, Some(',' | '.' | ':')) && c.get(i + 1).is_some_and(char::is_ascii_digit);
        if (4..=8).contains(&digits.len()) && !glued(before) && !glued(after) && !money && !decimal {
            return Some(digits);
        }
    }
    None
}

// ---------------------------------------------------------------- letras (LRC)

pub fn lrc(s: &str) -> Vec<(f32, String)> {
    let mut out = Vec::new();
    for line in s.lines() {
        let mut rest = line.trim();
        let mut at = Vec::new();
        while let Some((tag, r)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some((m, s)) = tag.split_once(':')
                && let (Ok(m), Ok(s)) = (m.parse::<f32>(), s.parse::<f32>())
                && (m * 60.0 + s).is_finite()
            {
                at.push(m * 60.0 + s);
            }
            rest = r.trim_start();
        }
        out.extend(at.into_iter().map(|t| (t, rest.to_string())));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

// ---------------------------------------------------------------- ICS

fn tz_local(naive: NaiveDateTime, tz: Option<&str>) -> NaiveDateTime {
    let Some(tz) = tz else { return naive };
    let iana = match tz.trim_matches('"') {
        "E. South America Standard Time" => "America/Sao_Paulo",
        "SA Eastern Standard Time" => "America/Fortaleza",
        "SA Western Standard Time" => "America/Manaus",
        "Eastern Standard Time" => "America/New_York",
        "Central Standard Time" => "America/Chicago",
        "Mountain Standard Time" => "America/Denver",
        "Pacific Standard Time" => "America/Los_Angeles",
        "GMT Standard Time" => "Europe/London",
        "Romance Standard Time" | "W. Europe Standard Time" => "Europe/Paris",
        "UTC" => "Etc/UTC",
        t => t,
    };
    iana.parse::<chrono_tz::Tz>()
        .ok()
        .and_then(|z| z.from_local_datetime(&naive).earliest())
        .map(|d| d.with_timezone(&Local).naive_local())
        .unwrap_or(naive)
}

fn ics_time(v: &str, tz: Option<&str>) -> Option<(NaiveDateTime, bool)> {
    // as contas mais adiante somam dias e anos: data absurda não entra
    let year: i32 = v.get(..4)?.parse().ok()?;
    if !(1900..=2200).contains(&year) || v.len() > 20 {
        return None;
    }
    if v.len() == 8 {
        return Some((NaiveDate::parse_from_str(v, "%Y%m%d").ok()?.and_time(NaiveTime::MIN), true));
    }
    if let Some(u) = v.strip_suffix('Z') {
        let n = NaiveDateTime::parse_from_str(u, "%Y%m%dT%H%M%S").ok()?;
        return Some((DateTime::<Utc>::from_naive_utc_and_offset(n, Utc).with_timezone(&Local).naive_local(), false));
    }
    Some((tz_local(NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok()?, tz), false))
}

#[derive(Default)]
struct Raw {
    uid: String,
    title: String,
    start: Option<(NaiveDateTime, bool)>,
    end: Option<NaiveDateTime>,
    rrule: HashMap<String, String>,
    exdates: Vec<NaiveDateTime>,
    rec_id: Option<NaiveDateTime>,
    cancelled: bool,
}

/// Eventos de um calendário ICS entre `from` e `to`, com as repetições abertas.
pub fn ics(text: &str, from: NaiveDateTime, to: NaiveDateTime) -> Vec<Event> {
    let text = text.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut raws: Vec<Raw> = Vec::new();
    let mut cur: Option<Raw> = None;
    let mut nested = 0;
    for line in text.lines() {
        if raws.len() >= 20_000 {
            break;
        }
        match line {
            "BEGIN:VEVENT" => {
                cur = Some(Raw::default());
                continue;
            }
            "END:VEVENT" => {
                raws.extend(cur.take());
                continue;
            }
            _ => {}
        }
        let Some(e) = cur.as_mut() else { continue };
        if line.starts_with("BEGIN:") {
            nested += 1;
        }
        if line.starts_with("END:") {
            nested -= 1;
        }
        let Some((key, val)) = line.split_once(':').filter(|_| nested == 0) else { continue };
        let mut parts = key.split(';');
        let name = parts.next().unwrap_or("");
        let tz = parts.find_map(|p| p.strip_prefix("TZID="));
        // TZID="GMT-03:00" tem dois-pontos dentro; o valor é sempre o último pedaço
        let val = if tz.is_some_and(|t| t.starts_with('"') && !t.ends_with('"')) {
            val.rsplit(':').next().unwrap_or(val)
        } else {
            val
        };
        match name {
            "UID" => e.uid = val.into(),
            "SUMMARY" => {
                e.title =
                    clean(&val.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ").replace("\\\\", "\\"), 300)
            }
            "DTSTART" => e.start = ics_time(val, tz),
            "DTEND" => e.end = ics_time(val, tz).map(|x| x.0),
            "EXDATE" => e.exdates.extend(val.split(',').filter_map(|v| ics_time(v, tz)).map(|x| x.0)),
            "RECURRENCE-ID" => e.rec_id = ics_time(val, tz).map(|x| x.0),
            "STATUS" => e.cancelled = val == "CANCELLED",
            "RRULE" => {
                e.rrule = val
                    .split(';')
                    .filter_map(|p| p.split_once('='))
                    .map(|(a, b)| (a.to_string(), b.to_string()))
                    .collect()
            }
            _ => {}
        }
    }
    let moved: HashSet<(String, NaiveDateTime)> =
        raws.iter().filter_map(|r| Some((r.uid.clone(), r.rec_id?))).collect();
    let mut out = Vec::new();
    // Um arquivo malicioso não consegue segurar o processador: o total de dias visitados tem teto.
    let mut budget = 3_000_000u32;
    for r in raws.iter().filter(|r| !r.cancelled) {
        let Some((start, all_day)) = r.start else { continue };
        let len = r.end.map(|e| e - start).filter(|d| *d > Duration::zero()).unwrap_or(if all_day {
            Duration::days(1)
        } else {
            Duration::zero()
        });
        let mut push = |s: NaiveDateTime| {
            if out.len() < 50_000 && s < to && (s + len > from || (len.is_zero() && s >= from)) {
                out.push(Event { title: r.title.clone(), start: s, end: s + len, all_day });
            }
        };
        if r.rrule.is_empty() || r.rec_id.is_some() {
            push(start);
            continue;
        }
        let gone: HashSet<_> = r.exdates.iter().collect();
        for s in occurrences(start, &r.rrule, to, &mut budget) {
            if !gone.contains(&s) && !moved.contains(&(r.uid.clone(), s)) {
                push(s);
            }
        }
    }
    out.sort_by_key(|e| e.start);
    out
}

fn occurrences(
    start: NaiveDateTime,
    rule: &HashMap<String, String>,
    to: NaiveDateTime,
    budget: &mut u32,
) -> Vec<NaiveDateTime> {
    let get = |k: &str| rule.get(k).map(String::as_str);
    let interval: i64 = get("INTERVAL").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let count: usize = get("COUNT").and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let until =
        get("UNTIL").and_then(|v| ics_time(v, None)).map(|(t, day)| if day { t + Duration::days(1) } else { t });
    let bydays: Vec<(i32, Weekday)> = get("BYDAY")
        .map(|v| {
            v.split(',')
                .filter_map(|d| {
                    let at = d.len().checked_sub(2)?;
                    let wd = match d.get(at..)? {
                        "MO" => Weekday::Mon,
                        "TU" => Weekday::Tue,
                        "WE" => Weekday::Wed,
                        "TH" => Weekday::Thu,
                        "FR" => Weekday::Fri,
                        "SA" => Weekday::Sat,
                        "SU" => Weekday::Sun,
                        _ => return None,
                    };
                    Some((d[..at].parse().unwrap_or(0), wd))
                })
                .collect()
        })
        .unwrap_or_default();
    let monthday: Option<u32> = get("BYMONTHDAY").and_then(|v| v.parse().ok());
    let d0 = start.date();
    let monday = |d: NaiveDate| d - Duration::days(d.weekday().num_days_from_monday() as i64);
    let by_ordinal = |d: NaiveDate| {
        bydays.iter().any(|(n, wd)| {
            let last = (d + Duration::days(7)).month() != d.month();
            *wd == d.weekday() && (*n == 0 || *n == ((d.day() - 1) / 7 + 1) as i32 || (*n == -1 && last))
        })
    };
    let mut out = Vec::new();
    let mut d = d0;
    let freq = get("FREQ");
    for _ in 0..20_000 {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let at = d.and_time(start.time());
        if at >= to || until.is_some_and(|u| at > u) || out.len() >= count {
            break;
        }
        let days = (d - d0).num_days();
        let months = (d.year() - d0.year()) as i64 * 12 + d.month() as i64 - d0.month() as i64;
        let day_ok = |fallback: bool| if bydays.is_empty() { fallback } else { by_ordinal(d) };
        let hit = match freq {
            Some("DAILY") => days % interval == 0 && day_ok(true),
            Some("WEEKLY") => {
                (monday(d) - monday(d0)).num_days() / 7 % interval == 0 && day_ok(d.weekday() == d0.weekday())
            }
            Some("MONTHLY") => months % interval == 0 && day_ok(d.day() == monthday.unwrap_or(d0.day())),
            Some("YEARLY") => {
                (d.year() - d0.year()) as i64 % interval == 0 && d.month() == d0.month() && day_ok(d.day() == d0.day())
            }
            _ => d == d0,
        };
        if hit {
            out.push(at);
        }
        d += Duration::days(1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    #[test]
    fn nome_da_musica_sem_enfeites() {
        let t = |a: &str| song(a, "Fulano, Beltrano");
        assert_eq!(t("Canção - Remastered 2011"), ("Canção".into(), "Fulano".into()));
        assert_eq!(t("ÇÃO (feat. Alguém)").0, "ÇÃO");
        assert_eq!(t("Sem nada (ao vivo)").0, "Sem nada (ao vivo)");
        assert_eq!(t(" - ").0, "-", "só enfeite: fica como veio");
    }

    #[test]
    fn lembrete_no_texto_da_tarefa() {
        let now = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap().and_hms_opt(14, 30, 0).unwrap();
        let go = |s: &str| {
            let (t, at) = remind(s, now);
            (t, at.map(|a| a.format("%d %H:%M").to_string()).unwrap_or_default())
        };
        let is = |s: &str, t: &str, at: &str| assert_eq!(go(s), (t.into(), at.into()), "{s}");
        is("ligar pra Ana em 20 min", "ligar pra Ana", "24 14:50");
        is("desligar o forno daqui a 1h30", "desligar o forno", "24 16:00");
        is("remédio 22h", "remédio", "24 22:00");
        is("remédio às 9h", "remédio", "25 09:00");
        is("pagar a conta amanhã", "pagar a conta", "25 09:00");
        is("comprar pão", "comprar pão", "");
        is("ficar em casa", "ficar em casa", "");
        is("viagem em 2026", "viagem em 2026", "");
    }

    #[test]
    fn contas() {
        let ok = |q: &str, v: f64| assert!((calc(q).unwrap_or(f64::NAN) - v).abs() < 1e-9, "{q} = {:?}", calc(q));
        ok("18% de 240", 43.2);
        ok("18% of 240", 43.2);
        ok("200 + 10%", 220.0);
        ok("2+3*4", 14.0);
        ok("(2+3)*4", 20.0);
        ok("1.234,50 * 2", 2469.0);
        ok("2^3^2", 512.0);
        ok("-4 x 3", -12.0);
        ok("raiz(81)", 9.0);
        for q in ["", "abc", "42", "windows 11", "1/0", "2 +", "7zip", "(((("] {
            assert_eq!(calc(q), None, "{q}");
        }
        assert_eq!(calc(&"(".repeat(100_000)), None); // sem estourar a pilha
        assert_eq!(calc(&format!("{}1", "-".repeat(100_000))), None);
        assert_eq!(fmt_num(1234567.5), "1.234.567,5");
        assert_eq!(fmt_num(-0.25), "-0,25");
    }

    #[test]
    fn texto_de_fora_nao_engana() {
        assert_eq!(clean("foto\u{202E}gpj.exe", 99), "fotogpj.exe");
        assert_eq!(clean("a\0b\nc\u{200B}", 99), "a b c");
        assert_eq!(clean(&"é".repeat(5000), 10).chars().count(), 10);
    }

    #[test]
    fn datas_absurdas_nao_derrubam() {
        let now = at("2026-12-24 10:00");
        for s in ["x 31/12/262142", "x 1/1/-262143", "x 31/12/99999 23:59", "x 29/2/2201"] {
            assert_eq!(event(s, now), None, "{s}");
        }
        assert_eq!(calc(&format!("{}1", "ln ".repeat(100_000))), None);
    }

    /// Pedaços válidos embaralhados: chega bem mais fundo que bytes ao acaso.
    #[test]
    fn entradas_hostis_nao_derrubam() {
        const BITS: [&str; 64] = [
            "BEGIN:VCALENDAR\n",
            "BEGIN:VEVENT\n",
            "END:VEVENT\n",
            "BEGIN:VALARM\n",
            "END:VALARM\n",
            "DTSTART:",
            "DTEND:",
            "DTSTART;TZID=America/Sao_Paulo:",
            "DTSTART;TZID=\"GMT-03:00\":",
            "RRULE:FREQ=DAILY",
            "RRULE:FREQ=MONTHLY",
            "RRULE:FREQ=YEARLY",
            ";INTERVAL=",
            ";COUNT=",
            ";UNTIL=",
            ";BYDAY=",
            ";BYMONTHDAY=",
            "MO,TU",
            "-1FR",
            "é",
            "EXDATE:",
            "RECURRENCE-ID:",
            "SUMMARY:",
            "UID:x\n",
            "\n",
            "\r\n ",
            "19000101",
            "22001231",
            "99991231T235959Z",
            "20261224T100000",
            "20260308T023000",
            "0",
            "-9223372036854775808",
            "9223372036854775807",
            "00000000",
            "[",
            "]",
            "[00:12.5]",
            "[nan:inf]",
            "[1e38:1]",
            ":",
            ";",
            "=",
            ",",
            "(",
            ")",
            "^",
            "%",
            "/",
            "-",
            "raiz",
            "ln ",
            "1e308",
            "99999",
            "amanhã ",
            "sex ",
            "31/12/",
            "262142 ",
            "23:59 ",
            "7pm ",
            "codigo 123-456",
            "\u{1F600}",
            "\0",
            "h30min",
        ];
        let (from, to) = (at("2026-01-01 00:00"), at("2027-01-01 00:00"));
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = |n: usize| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s >> 11) as usize % n
        };
        let start = std::time::Instant::now();
        let mut n = 0;
        while start.elapsed().as_secs() < 5 && n < 200_000 {
            let t: String = (0..rnd(40)).map(|_| BITS[rnd(BITS.len())]).collect();
            ics(&t, from, to);
            lrc(&t);
            if let Some(v) = calc(&t) {
                fmt_num(v);
            }
            duration(&t);
            command(&t, from);
            event(&t, from);
            login_code(&t);
            score(&fold(&t), &fold(&clean(&t, 50)));
            n += 1;
        }
        assert!(n > 2_000, "lento demais: {n}");
    }

    #[test]
    fn agenda_bomba_tem_teto() {
        let one = "BEGIN:VEVENT\nDTSTART:19000101T000000Z\nRRULE:FREQ=DAILY\nSUMMARY:x\nEND:VEVENT\n";
        let t = std::time::Instant::now();
        let v = ics(&one.repeat(100_000), at("2026-01-01 00:00"), at("2027-01-01 00:00"));
        assert!(v.len() <= 50_000 && t.elapsed().as_secs() < 20, "{} em {:?}", v.len(), t.elapsed());
    }

    #[test]
    fn duracoes() {
        for (s, v) in [("10", 600), ("10 min", 600), ("90s", 90), ("1h30", 5400), ("1h 20min", 4800), ("2min30", 150)] {
            assert_eq!(duration(s), Some(v), "{s}");
        }
        for s in ["", "abc", "0", "10 bananas", "999999999999h"] {
            assert_eq!(duration(s), None, "{s}");
        }
    }

    #[test]
    fn eventos_em_texto() {
        let now = at("2026-12-24 10:00"); // quinta
        assert_eq!(event("Gym Fri 7am", now).unwrap().start, at("2026-12-25 07:00"));
        assert_eq!(event("Academia sex 7h", now).unwrap().start, at("2026-12-25 07:00"));
        let e = event("Reunião com Ana às 14h30", now).unwrap();
        assert_eq!((e.title.as_str(), e.start), ("Reunião com Ana", at("2026-12-24 14:30")));
        assert_eq!(event("Café 9h", now).unwrap().start, at("2026-12-25 09:00"), "hora que já passou vai para amanhã");
        assert_eq!(event("Aula qui 9h", now).unwrap().start, at("2026-12-31 09:00"));
        assert_eq!(event("Dentista 05/01 14:30", now).unwrap().start, at("2027-01-05 14:30"));
        assert!(event("Aniversário amanhã", now).unwrap().all_day);
        assert_eq!(event("só um texto", now), None);
        assert_eq!(event("sex 7h", now), None);
    }

    #[test]
    fn codigos() {
        let c = |s: &str| login_code(s);
        assert_eq!(c("Seu código de verificação é 482913").as_deref(), Some("482913"));
        assert_eq!(c("G-482913 is your Google verification code"), Some("482913".into()));
        assert_eq!(c("Use 123-456 to login").as_deref(), Some("123456"));
        assert_eq!(c("Código 123 456.").as_deref(), Some("123456"));
        assert_eq!(c("Compra de R$ 4500 aprovada, código abaixo"), None);
        assert_eq!(c("Reunião em 2026 às 1400"), None, "sem palavra-chave");
        assert_eq!(c("code: 12"), None);
    }

    #[test]
    fn calendario() {
        let t = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Daily\\, time\r\nDTSTART:20261201T090000\r\n\
DTEND:20261201T093000\r\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH\r\nEXDATE:20261224T090000\r\nBEGIN:VALARM\r\nSUMMARY:x\r\nEND:VALARM\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID:20261229T090000\r\nSUMMARY:Daily movida\r\nDTSTART:20261229T150000\r\nDTEND:20261229T153000\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Nat\r\n al\r\nDTSTART;VALUE=DATE:20201225\r\nRRULE:FREQ=YEARLY\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let ev = ics(t, at("2026-12-21 00:00"), at("2027-01-01 00:00"));
        let got: Vec<_> = ev.iter().map(|e| (e.title.as_str(), e.start)).collect();
        assert_eq!(
            got,
            [
                ("Daily, time", at("2026-12-22 09:00")),
                ("Natal", at("2026-12-25 00:00")),
                ("Daily movida", at("2026-12-29 15:00")),
                ("Daily, time", at("2026-12-31 09:00")),
            ]
        );
    }

    #[test]
    fn repeticao_mensal_e_limite() {
        let rule =
            |s: &str| s.split(';').map(|p| p.split_once('=').unwrap()).map(|(a, b)| (a.into(), b.into())).collect();
        let r =
            occurrences(at("2026-01-30 10:00"), &rule("FREQ=MONTHLY;BYDAY=-1FR"), at("2026-04-01 00:00"), &mut 9999);
        assert_eq!(r, [at("2026-01-30 10:00"), at("2026-02-27 10:00"), at("2026-03-27 10:00")]);
        assert_eq!(
            occurrences(
                at("2026-01-01 10:00"),
                &rule("FREQ=DAILY;INTERVAL=2;COUNT=3"),
                at("2027-01-01 00:00"),
                &mut 9999
            )
            .len(),
            3
        );
    }

    #[test]
    fn letras() {
        let l = lrc("[ar:x]\n[00:12.50]um\n[00:10.00][01:00.00]dois");
        assert_eq!(l, [(10.0, "dois".into()), (12.5, "um".into()), (60.0, "dois".to_string())]);
    }

    #[test]
    fn um_erro_de_digitacao() {
        for q in ["discrod", "dscord", "discoord", "disxord", "discor"] {
            assert!(near(q, "discord").is_some(), "{q}");
        }
        for q in ["disco duro", "dcsrod", "spotify", "dxs"] {
            assert!(near(q, "discord").is_none(), "{q}");
        }
        assert!(near("chorme", "google chrome").is_some());
        assert!(
            near("cookei rum", "cookierun kingdom").is_some()
                && near("gerenciadr tarfas", "gerenciador de tarefas").is_some()
        );
        assert!(near("casa", "gerenciador de tarefas").is_none() && near("abc", "abd").is_none());
        assert!(rate("cookie run", "cookierun kingdom") > rate("coookie", "cookierun kingdom"));
    }

    #[test]
    fn busca_prioriza_comeco() {
        let s = |t: &str| score("cod", &fold(t));
        assert!(s("Code") > s("Visual Studio Code"));
        assert!(s("Visual Studio Code") > s("Decodificador"));
        assert_eq!(s("Paint"), 0);
        assert!(score("vsc", "visual studio code") > 0);
    }
}
