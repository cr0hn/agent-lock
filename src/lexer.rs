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
    // End of the last string or regex literal: a `/` right after it is a division.
    let mut last_lit_end = 0;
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
        // Regex literals (skipped: neither code literals nor comments).
        if let Some(end) = (!python && c == b'/' && regex_allowed(&code, i, last_lit_end))
            .then(|| regex_end(b, i))
            .flatten()
        {
            last_lit_end = end;
            i = end;
            continue;
        }
        // Strings.
        if c == b'"' || c == b'\'' || !python && c == b'`' {
            let (prefix_start, fstring) = if python { py_prefix(b, i) } else { (i, false) };
            let (end, text, template, keep) = if python {
                py_string(b, i, fstring)
            } else {
                js_string(b, i)
            };
            // A JS quoted string never spans a newline: an unterminated one (an apostrophe in
            // JSX text) is dropped and the next line stays intact.
            if keep {
                literals.push(Literal {
                    start: prefix_start,
                    end,
                    text,
                    template: template || fstring && b[i..end].contains(&b'{'),
                });
            }
            last_lit_end = end;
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
fn py_string(b: &[u8], i: usize, fstring: bool) -> (usize, String, bool, bool) {
    let q = b[i];
    let triple = b.get(i + 1) == Some(&q) && b.get(i + 2) == Some(&q);
    let open = if triple { 3 } else { 1 };
    let mut j = i + open;
    // Open `{...}` replacement fields of an f-string (3.12 allows the same quote inside).
    let mut depth = 0;
    while j < b.len() {
        if b[j] == b'\\' {
            j += 2;
            continue;
        }
        if fstring {
            match b[j] {
                b'{' if depth == 0 && b.get(j + 1) == Some(&b'{') => {
                    j += 2;
                    continue;
                }
                b'{' => depth += 1,
                b'}' if depth > 0 => depth -= 1,
                b'}' if b.get(j + 1) == Some(&b'}') => {
                    j += 2;
                    continue;
                }
                b'"' | b'\'' if depth > 0 => {
                    // Nested string inside a field: skip it whole.
                    j = nested_string(b, j);
                    continue;
                }
                _ => {}
            }
        }
        if triple {
            if b[j] == q && b.get(j + 1) == Some(&q) && b.get(j + 2) == Some(&q) {
                return (j + 3, text(b, i + open, j), false, true);
            }
        } else if b[j] == q || b[j] == b'\n' {
            return (j + 1, text(b, i + open, j), false, true);
        }
        j += 1;
    }
    (b.len(), text(b, i + open, b.len()), false, true)
}

/// End of the plain quoted string starting at `i` (stops at a newline).
fn nested_string(b: &[u8], i: usize) -> usize {
    let mut j = i + 1;
    while j < b.len() && b[j] != b[i] && b[j] != b'\n' {
        j += if b[j] == b'\\' { 2 } else { 1 };
    }
    (j + 1).min(b.len())
}

/// Whether a `/` at `i` starts a regex literal, from the previous significant token.
fn regex_allowed(code: &[u8], i: usize, last_lit_end: usize) -> bool {
    let mut k = i;
    while k > 0 && code[k - 1].is_ascii_whitespace() {
        k -= 1;
    }
    if k == 0 {
        return true;
    }
    if k == last_lit_end {
        return false;
    }
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || !c.is_ascii();
    if is_word(code[k - 1]) {
        let mut s = k;
        while s > 0 && is_word(code[s - 1]) {
            s -= 1;
        }
        return matches!(
            &code[s..k],
            b"return"
                | b"typeof"
                | b"case"
                | b"do"
                | b"else"
                | b"in"
                | b"of"
                | b"new"
                | b"delete"
                | b"void"
                | b"throw"
                | b"yield"
                | b"await"
                | b"instanceof"
        );
    }
    !matches!(code[k - 1], b')' | b']' | b'}')
}

/// End (after the flags) of the regex literal starting at `i`, or `None` if the line ends first.
fn regex_end(b: &[u8], i: usize) -> Option<usize> {
    let mut j = i + 1;
    let mut class = false;
    while j < b.len() && b[j] != b'\n' {
        match b[j] {
            b'\\' => j += 1,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => {
                j += 1;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                return Some(j);
            }
            _ => {}
        }
        j += 1;
    }
    None
}

/// Returns `(end, text, template, keep)`; `keep` is false for an unterminated quoted string.
#[allow(clippy::many_single_char_names)]
fn js_string(b: &[u8], i: usize) -> (usize, String, bool, bool) {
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
                // Skip the interpolation, counting braces and skipping nested strings/templates.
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
                        b'"' | b'\'' | b'`' => {
                            j = js_string(b, j).0;
                            continue;
                        }
                        _ => {}
                    }
                    j += 1;
                }
            }
            c if c == q => return (j + 1, text(b, i + 1, j), template, true),
            b'\n' if q != b'`' => return (j, text(b, i + 1, j), template, false),
            _ => {}
        }
        j += 1;
    }
    (b.len(), text(b, i + 1, b.len().min(j)), template, true)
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

    fn texts(l: &Lexed) -> Vec<&str> {
        l.literals.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn regex_with_quote_does_not_open_a_string() {
        let l = lex(
            "s.replace(/'/g, \"\");\nconst m = \"a\";",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["", "a"]);
    }

    #[test]
    fn regex_with_backtick_or_comment_marker() {
        let l = lex(
            "x = /`/g;\nconst m = \"a\"; y = /[^/]*/.test(z); w = \"b\";",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["a", "b"]);
        assert!(l.code.contains("/[^/]*/"));
        let l = lex("return /'/.test(s); const m = \"a\";", Language::Typescript);
        assert_eq!(texts(&l), ["a"]);
    }

    #[test]
    fn division_is_not_a_regex_and_comments_still_blank() {
        let l = lex("x = a / b / c; s = \"a'\"; // 'c'\n", Language::Typescript);
        assert_eq!(texts(&l), ["a'"]);
        assert!(!l.code.contains("'c'"));
        let l = lex("x = y / 2 // comment 'q'\nz = \"m\"", Language::Typescript);
        assert!(!l.code.contains("comment"));
        assert_eq!(texts(&l), ["m"]);
        let l = lex(
            "x = f(a) / 2; y = \"a\" / 2; z = \"b\";",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["a", "b"]);
    }

    #[test]
    fn urls_in_strings_are_not_comments() {
        let l = lex(
            "const u = \"http://x/y\"; const m = 'gpt-4o';",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["http://x/y", "gpt-4o"]);
    }

    #[test]
    fn unterminated_quote_in_jsx_text_is_dropped() {
        let l = lex(
            "<p>Don't</p>\nconst m = \"gpt-4o\";\n",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["gpt-4o"]);
    }

    #[test]
    fn python_fstring_with_nested_same_quote() {
        let src = "x = f\"{d[\"k\"]} gpt-4o-2024-08-06\"\ny = f\"{{\" + \"z\"\n";
        let l = lex(src, Language::Python);
        assert_eq!(texts(&l), ["{d[\"k\"]} gpt-4o-2024-08-06", "{{", "z"]);
        assert!(l.literals[0].template);
    }

    #[test]
    fn js_template_field_with_nested_strings_and_templates() {
        let l = lex(
            "a = `x ${\"}\"} y`; b = `a ${`b ${c}`} d`; c = \"e\";",
            Language::Typescript,
        );
        assert_eq!(texts(&l), ["x ${\"}\"} y", "a ${`b ${c}`} d", "e"]);
    }
}
