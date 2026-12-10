//! Minimal lexer for Python and TypeScript/JavaScript: blanks comments out (keeping byte
//! offsets and newlines) and lists string literals. It is not a parser; it exists so that
//! regex rules do not match inside comments and model ids are read only from literals.

use crate::rules::Language;

/// A string literal in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    /// Byte offset of the opening quote (including any prefix such as `f` or `r`).
    pub start: usize,
    /// Byte offset just after the closing quote.
    pub end: usize,
    /// Raw content between the quotes, escapes left as written.
    pub text: String,
    /// Contains interpolation (`f"{x}"`, `` `${x}` ``): its value depends on runtime data.
    pub template: bool,
}

/// Source with comments blanked out, plus its literals.
#[derive(Debug)]
pub struct Lexed {
    /// Same length as the input; comments replaced by spaces (newlines kept).
    pub code: String,
    /// Literals in source order.
    pub literals: Vec<Literal>,
}

impl Lexed {
    /// Literal that starts at `pos`, skipping whitespace, `(` and `[` first.
    #[must_use]
    pub fn literal_at(&self, mut pos: usize) -> Option<&Literal> {
        let bytes = self.code.as_bytes();
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t' | b'\n' | b'\r' | b'(' | b'[')
        {
            pos += 1;
        }
        self.literals
            .binary_search_by_key(&pos, |l| l.start)
            .ok()
            .map(|i| &self.literals[i])
    }
}

/// Lexes `src` as `lang` (`Any` is treated as TypeScript).
#[must_use]
pub fn lex(src: &str, lang: Language) -> Lexed {
    let python = lang == Language::Python;
    let b = src.as_bytes();
    let mut code = b.to_vec();
    let mut literals = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        // Comments.
        if python && c == b'#' || !python && c == b'/' && b.get(i + 1) == Some(&b'/') {
            let end = find(b, i, b"\n").unwrap_or(b.len());
            blank(&mut code, i, end);
            i = end;
            continue;
        }
        if !python && c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = find(b, i + 2, b"*/").map_or(b.len(), |e| e + 2);
            blank(&mut code, i, end);
            i = end;
            continue;
        }
        // Strings.
        if c == b'"' || c == b'\'' || !python && c == b'`' {
            let (prefix_start, fstring) = if python { py_prefix(b, i) } else { (i, false) };
            let (end, text, template) = if python {
                py_string(b, i)
            } else {
                js_string(b, i)
            };
            literals.push(Literal {
                start: prefix_start,
                end,
                text,
                template: template || fstring && b[i..end].contains(&b'{'),
            });
            i = end;
            continue;
        }
        i += 1;
    }
    // Blanking only replaced ASCII bytes with ASCII spaces, so UTF-8 stays valid.
    let code = String::from_utf8(code).unwrap_or_else(|_| src.to_owned());
    Lexed { code, literals }
}

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    b.get(from..)?
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn blank(code: &mut [u8], from: usize, to: usize) {
    // Multi-byte characters are kept so the result stays valid UTF-8.
    for byte in &mut code[from..to] {
        if *byte != b'\n' && byte.is_ascii() {
            *byte = b' ';
        }
    }
}

/// Start of a Python string prefix (`r`, `b`, `f`, `rb`, `fr`...) and whether it is an f-string.
fn py_prefix(b: &[u8], quote: usize) -> (usize, bool) {
    let mut s = quote;
    while s > 0 && s + 2 >= quote && b[s - 1].is_ascii_alphabetic() {
        s -= 1;
    }
    // Only accept real prefixes (not the tail of an identifier like `name"`).
    let prefix = &b[s..quote];
    let valid = prefix.len() <= 2
        && prefix
            .iter()
            .all(|c| matches!(c.to_ascii_lowercase(), b'r' | b'b' | b'f' | b'u'))
        && (s == 0 || !(b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_'));
    if valid {
        (s, prefix.iter().any(|c| c.eq_ignore_ascii_case(&b'f')))
    } else {
        (quote, false)
    }
}

#[allow(clippy::many_single_char_names)]
fn py_string(b: &[u8], i: usize) -> (usize, String, bool) {
    let q = b[i];
    let triple = b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q);
    let open = if triple { 3 } else { 1 };
    let mut j = i + open;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if triple {
            if b[j] == q && b.get(j + 1) == Some(&q) && b.get(j + 2) == Some(&q) {
                return (j + 3, text(b, i + open, j), false);
            }
        } else if b[j] == q || b[j] == b'\n' {
            return (j + 1, text(b, i + open, j), false);
        }
        j += 1;
    }
    (b.len(), text(b, i + open, b.len()), false)
}

#[allow(clippy::many_single_char_names)]
fn js_string(b: &[u8], i: usize) -> (usize, String, bool) {
    let q = b[i];
    let mut j = i + 1;
    let mut template = false;
    while j < b.len() {
        match b[j] {
            b'\\' => {
                j += 2;
                continue;
            }
            b'$' if q == b'`' && b.get(j + 1) == Some(&b'{') => {
                template = true;
                // Skip the interpolation, counting braces.
                let mut depth = 0;
                while j < b.len() {
                    match b[j] {
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                }
            }
            c if c == q => return (j + 1, text(b, i + 1, j), template),
            b'\n' if q != b'`' => return (j + 1, text(b, i + 1, j), template),
            _ => {}
        }
        j += 1;
    }
    (b.len(), text(b, i + 1, b.len().min(j)), template)
}

fn text(b: &[u8], from: usize, to: usize) -> String {
    String::from_utf8_lossy(&b[from.min(to)..to]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_comments_are_blanked_and_literals_kept() {
        let src = "x = 'a' # model='gpt-4o' ñ\ny = \"\"\"multi\nline\"\"\"\nz = f\"{v}-x\"\n";
        let l = lex(src, Language::Python);
        assert_eq!(l.code.len(), src.len());
        assert!(!l.code.contains("gpt-4o"));
        let texts: Vec<_> = l.literals.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["a", "multi\nline", "{v}-x"]);
        assert!(l.literals[2].template);
        assert!(!l.literals[0].template);
    }

    #[test]
    fn typescript_comments_templates_and_literal_at() {
        let src =
            "// openai('gpt-4o')\n/* 'x' */ const m = openai(\"gpt-4.1\"); const t = `a${b}c`;";
        let l = lex(src, Language::Typescript);
        let texts: Vec<_> = l.literals.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["gpt-4.1", "a${b}c"]);
        assert!(l.literals[1].template);
        let call = l.code.find("openai(").unwrap() + "openai".len();
        assert_eq!(l.literal_at(call).unwrap().text, "gpt-4.1");
    }

    #[test]
    fn identifier_before_quote_is_not_a_prefix() {
        let l = lex("bf'x'", Language::Python);
        assert_eq!(l.literals[0].start, 0);
        let l = lex("name'x'", Language::Python);
        assert_eq!(l.literals[0].start, 4);
    }
}
