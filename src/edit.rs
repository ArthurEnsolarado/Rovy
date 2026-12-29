//! Cursor e seleção dos campos de texto. O texto fica com o dono; aqui só as posições.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Posições em bytes. Além do fim vale como o fim: um texto trocado por fora não quebra nada.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Edit {
    pub at: usize,
    /// O outro lado da seleção; igual a `at` quando não há nenhuma.
    pub from: usize,
}

impl Default for Edit {
    fn default() -> Self {
        Edit { at: usize::MAX, from: usize::MAX }
    }
}

fn snap(s: &str, i: usize) -> usize {
    (0..=i.min(s.len())).rev().find(|i| s.is_char_boundary(*i)).unwrap_or(0)
}

fn left(s: &str, at: usize, word: bool) -> usize {
    let t = &s[..at];
    if word {
        return t
            .trim_end()
            .rfind(char::is_whitespace)
            .map_or(0, |i| i + t[i..].chars().next().map_or(1, char::len_utf8));
    }
    t.char_indices().next_back().map_or(0, |c| c.0)
}

fn right(s: &str, at: usize, word: bool) -> usize {
    let t = &s[at..];
    if word {
        let gap = t.find(char::is_whitespace).unwrap_or(t.len());
        return at + gap + (t[gap..].len() - t[gap..].trim_start().len());
    }
    at + t.chars().next().map_or(0, char::len_utf8)
}

impl Edit {
    pub fn caret(&self, s: &str) -> usize {
        snap(s, self.at)
    }
    /// Começo e fim da seleção.
    pub fn span(&self, s: &str) -> (usize, usize) {
        let (a, b) = (snap(s, self.at), snap(s, self.from));
        (a.min(b), a.max(b))
    }
    pub fn picked<'a>(&self, s: &'a str) -> &'a str {
        let (a, b) = self.span(s);
        &s[a..b]
    }
    pub fn all(&mut self) {
        *self = Edit { at: usize::MAX, from: 0 };
    }
    pub fn go(&mut self, at: usize, keep: bool) {
        self.at = at;
        if !keep {
            self.from = at;
        }
    }
    /// Troca a seleção por `t`.
    pub fn put(&mut self, s: &mut String, t: &str) {
        let (a, b) = self.span(s);
        s.replace_range(a..b, t);
        self.go(a + t.len(), false);
    }
    /// Apaga a seleção ou, sem ela, o que há ao lado do cursor.
    pub fn erase(&mut self, s: &mut String, forward: bool, word: bool) {
        let at = self.caret(s);
        if self.picked(s).is_empty() {
            self.go(at, false);
            self.at = if forward { right(s, at, word) } else { left(s, at, word) };
        }
        self.put(s, "");
    }
    /// Setas, Home, End e Delete. Falso se a tecla não é do campo.
    pub fn key(&mut self, s: &mut String, vk: VIRTUAL_KEY, shift: bool, ctrl: bool) -> bool {
        let at = self.caret(s);
        let (a, b) = self.span(s);
        let jump = a != b && !shift && !ctrl;
        match vk {
            VK_LEFT => self.go(if jump { a } else { left(s, at, ctrl) }, shift),
            VK_RIGHT => self.go(if jump { b } else { right(s, at, ctrl) }, shift),
            VK_HOME => self.go(0, shift),
            VK_END => self.go(s.len(), shift),
            VK_DELETE => self.erase(s, true, ctrl),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escrever_no_meio_e_trocar_a_selecao() {
        let (mut s, mut e) = (String::from("pão de queijo"), Edit::default());
        e.key(&mut s, VK_LEFT, false, true);
        e.put(&mut s, "bom ");
        assert_eq!(s, "pão de bom queijo");
        e.key(&mut s, VK_HOME, true, false);
        assert_eq!(e.picked(&s), "pão de bom ");
        e.put(&mut s, "é ");
        assert_eq!(s, "é queijo");
        e.all();
        assert_eq!(e.picked(&s), s);
        e.erase(&mut s, false, false);
        assert!(s.is_empty());
        e.erase(&mut s, false, true);
        e.erase(&mut s, true, true);
    }

    #[test]
    fn posicao_velha_ou_no_meio_de_um_acento_nao_quebra() {
        for at in 0..12 {
            for from in 0..12 {
                for vk in [VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_DELETE] {
                    for m in 0..4 {
                        let (mut s, mut e) = (String::from("é\u{A0}🙂 ç"), Edit { at, from });
                        e.key(&mut s, vk, m & 1 == 1, m & 2 == 2);
                        e.put(&mut s, "ã");
                        e.erase(&mut s, false, m & 2 == 2);
                    }
                }
            }
        }
    }
}
