//! Turns source code into tokens, one character after the other.
//!
//! All of the source is read here, once. What can hold other code, such as `${value}` in a text or
//! `{value}` in HTML, becomes the tokens of that code, between tokens that say where it starts and
//! ends. So nothing after this has to look for the end of anything in the source.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Tok<'a> {
    Ident(&'a str),
    Int(i64),
    Float((f64, f32)),
    /// Still escaped.
    Str(&'a str),
    /// The backtick at the start of a text. After it come `Piece`s, and values between `{` and `}`.
    Tick,
    /// Part of a text in backticks, still escaped.
    Piece(&'a str),
    /// The backtick at the end.
    Tock,
    P(&'a str),
    /// `<name`, where the name is empty in `<>`.
    Open(&'a str),
    /// The name in front of an attribute's value.
    Attr(&'a str),
    /// Text in HTML, as it was written.
    Words(&'a str),
    /// `</name>`.
    Close(&'a str),
    End,
}

// `>>` isn't here, because it can also end two types. The operator is two of `>`.
// Try only spellings with the same first byte, longest first.
fn punctuation(first: u8) -> &'static [&'static str] {
    match first {
        b'=' => &["===", "=>", "==", "="],
        b'!' => &["!==", "!=", "!"],
        b'.' => &["...", "."],
        b'+' => &["+%=", "+%", "++", "+=", "+"],
        b'-' => &["-%=", "-%", "--", "-=", "-"],
        b'*' => &["*%=", "*%", "**", "*=", "*"],
        b'<' => &["<<=", "<<", "<=", "<"],
        b'>' => &[">=", ">"],
        b'&' => &["&=", "&&", "&"],
        b'|' => &["|=", "||", "|"],
        b'^' => &["^=", "^"],
        b'?' => &["??", "?"],
        b'/' => &["/=", "/"],
        b'%' => &["%=", "%"],
        b'(' => &["("],
        b')' => &[")"],
        b'{' => &["{"],
        b'}' => &["}"],
        b'[' => &["["],
        b']' => &["]"],
        b',' => &[","],
        b':' => &[":"],
        b';' => &[";"],
        b'~' => &["~"],
        _ => &[],
    }
}

#[test]
fn punctuation_by_first_byte() {
    let mut count = 0;
    for byte in 0..=255 {
        for &mark in punctuation(byte) {
            count += 1;
            assert_eq!(mark.as_bytes()[0], byte);
            let source = format!("\n{mark}");
            let tokens = lex(&source).unwrap();
            assert_eq!(tokens, [(Tok::P(mark), 2), (Tok::End, 2)]);
            let Tok::P(slice) = tokens[0].0 else { unreachable!() };
            assert_eq!(slice.as_ptr(), source[1..].as_ptr());
        }
    }
    assert_eq!(count, 54);
    assert_eq!(lex(">>").unwrap(), [(Tok::P(">"), 1), (Tok::P(">"), 1), (Tok::End, 1)]);
    assert!(punctuation(0xff).is_empty());
}

/// Which characters a name can have after its first.
const IN_NAME: [bool; 256] = {
    let mut all = [false; 256];
    let mut c = 0;
    while c < 256 {
        all[c] = (c as u8).is_ascii_alphanumeric() || c as u8 == b'_' || c as u8 == Names::TAG as u8;
        c += 1;
    }
    all
};
/// How deep code can be in texts and HTML that are in code.
const DEEPEST: u32 = 100;

/// Each token, and the line that it is on. A text in quotes ends on the line where it starts.
pub(super) fn lex(src: &str) -> Res<Vec<(Tok<'_>, u32)>> {
    let mut l = Lexer::new(src);
    l.code(None)?;
    l.push(Tok::End);
    Ok(l.out)
}

pub(super) struct Lexer<'a> {
    pub src: &'a str,
    /// The next character, as an offset in bytes.
    pub at: usize,
    /// The line of the next character.
    pub line: u32,
    pub out: Vec<(Tok<'a>, u32)>,
    depth: u32,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, at: 0, line: 1, out: Vec::with_capacity(src.len() / 4), depth: 0 }
    }

    // ---- The characters ----

    /// The next character, which stays. The bytes of one that isn't ASCII are never equal to an
    /// ASCII one, so looking at bytes is enough.
    pub fn peek(&self) -> Option<u8> {
        self.peek_after(0)
    }
    pub fn peek_after(&self, n: usize) -> Option<u8> {
        self.src.as_bytes().get(self.at + n).copied()
    }
    pub fn next(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.at += 1;
        self.line += (c == b'\n') as u32;
        Some(c)
    }
    pub fn starts(&self, s: &str) -> bool {
        self.src.as_bytes()[self.at..].starts_with(s.as_bytes())
    }
    /// Takes `s`, if that is what comes next. There are no line breaks in it.
    pub fn eat(&mut self, s: &str) -> bool {
        let hit = self.starts(s);
        self.at += if hit { s.len() } else { 0 };
        hit
    }
    /// Takes all characters up to the first one that isn't like this.
    pub fn take(&mut self, like: impl Fn(u8) -> bool) -> &'a str {
        let start = self.at;
        while self.peek().is_some_and(&like) {
            self.next();
        }
        &self.src[start..self.at]
    }
    pub fn push(&mut self, t: Tok<'a>) {
        // Keep the original slice for editor positions, including punctuation
        // at the end of a function signature.
        let token = match t {
            Tok::P(s) => Tok::P(&self.src[self.at - s.len()..self.at]),
            _ => t,
        };
        self.out.push((token, self.line));
    }
    pub fn fail<T>(&self, line: u32, msg: impl Into<String>) -> Res<T> {
        Err(Error { line, msg: msg.into() })
    }

    // ---- The tokens ----

    /// Reads the code up to the end or, if it starts after a `{` on line `inside`, up to the `}`
    /// that belongs to that one.
    fn code(&mut self, inside: Option<u32>) -> Res<()> {
        let mut open = 0;
        while let Some(c) = self.peek() {
            match c {
                b'}' if inside.is_some() && open == 0 => return Ok(()),
                b'{' => open += 1,
                b'}' => open -= 1,
                _ => {}
            }
            let line = self.line;
            match c {
                _ if c.is_ascii_whitespace() => drop(self.next()),
                b'/' if self.starts("//") => drop(self.take(|c| c != b'\n')),
                b'/' if self.eat("/*") => {
                    while !self.eat("*/") {
                        if self.next().is_none() {
                            return self.fail(line, "this comment has no closing `*/`");
                        }
                    }
                }
                b'<' if self.peek_after(1).is_some_and(|n| n.is_ascii_alphabetic() || n == b'>') && html::can_start(&self.out, line) => self.tag()?,
                b'`' => self.template()?,
                b'"' | b'\'' => {
                    let text = self.quoted(c)?;
                    self.push(Tok::Str(text));
                }
                _ if c.is_ascii_alphabetic() || c == b'_' => {
                    let name = self.take(|c| IN_NAME[c as usize]);
                    self.push(Tok::Ident(name));
                }
                _ if c.is_ascii_digit() => self.number()?,
                _ => {
                    let Some(p) = punctuation(c).iter().find(|p| self.eat(p)) else {
                        let c = self.src[self.at..].chars().next().unwrap();
                        return self.fail(line, format!("unexpected character `{c}`"));
                    };
                    self.push(Tok::P(p));
                }
            }
        }
        match inside {
            Some(line) => self.fail(line, "this `{` has no closing `}`"),
            None => Ok(()),
        }
    }
    /// `{code}`, with the `{` and the `}`.
    pub fn hole(&mut self) -> Res<()> {
        let first = self.line;
        self.next();
        self.push(Tok::P("{"));
        self.code(Some(first))?;
        self.next();
        self.push(Tok::P("}"));
        Ok(())
    }
    /// Counts what is inside of something else.
    pub fn deeper(&mut self, f: impl FnOnce(&mut Self) -> Res<()>) -> Res<()> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return self.fail(self.line, "this is nested too deeply");
        }
        f(self)?;
        self.depth -= 1;
        Ok(())
    }
    /// A text between two of `quote`, on one line.
    fn quoted(&mut self, quote: u8) -> Res<&'a str> {
        let line = self.line;
        self.next();
        let start = self.at;
        while self.peek() != Some(quote) {
            if self.peek() == Some(b'\\') {
                self.next();
            }
            if matches!(self.peek(), None | Some(b'\n')) {
                return self.fail(line, "this text has no closing quote");
            }
            self.next();
        }
        self.next();
        Ok(&self.src[start..self.at - 1])
    }
    /// A text in backticks, with `${value}` in it.
    fn template(&mut self) -> Res<()> {
        let first = self.line;
        self.next();
        self.push(Tok::Tick);
        loop {
            let (start, line) = (self.at, self.line);
            while !self.starts("`") && !self.starts("${") {
                if self.next() == Some(b'\\') {
                    self.next();
                }
                if self.peek().is_none() {
                    return self.fail(first, "this text has no closing backtick");
                }
            }
            if self.at > start {
                self.out.push((Tok::Piece(&self.src[start..self.at]), line));
            }
            if self.eat("`") {
                self.push(Tok::Tock);
                return Ok(());
            }
            self.eat("$");
            self.deeper(Self::hole)?;
        }
    }
    fn number(&mut self) -> Res<()> {
        let start = self.at;
        let digits = |l: &mut Self| { l.take(|c| c.is_ascii_digit() || c == b'_'); };
        let hex = self.eat("0x");
        let mut float = false;
        if hex {
            self.take(|c| c.is_ascii_hexdigit() || c == b'_');
        } else {
            digits(self);
            if self.peek() == Some(b'.') && self.peek_after(1).is_some_and(|c| c.is_ascii_digit()) {
                float = true;
                self.next();
                digits(self);
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                float = true;
                self.next();
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.next();
                }
                digits(self);
            }
        }
        // `12px` is a mistake, and not a number and a name.
        self.take(|c| c.is_ascii_alphanumeric() || c == b'_');
        let written = &self.src[start..self.at];
        let text = written.replace('_', "");
        let tok = if hex {
            i64::from_str_radix(&text[2..], 16).ok().map(Tok::Int)
        } else if float {
            // FLOAT_BITS can be in another file. Only a middle between two f32 values
            // can round twice, and it has at most 25 significant bits.
            text.parse::<f64>().ok().and_then(|n| {
                let f = n as f32;
                let single = if n.to_bits() & ((1 << 28) - 1) == 0 && n != f as f64 { text.parse().ok()? } else { f };
                Some(Tok::Float((n, single)))
            })
        } else {
            // The smallest int has a minus in front, and no other int is as large without it.
            let minus = self.out.last().is_some_and(|t| t.0 == Tok::P("-"));
            text.parse().ok().or((minus && text == "9223372036854775808").then_some(i64::MIN)).map(Tok::Int)
        };
        let Some(tok) = tok else {
            return self.fail(self.line, format!("`{written}` is not a {}", if float { "number" } else { "64-bit integer" }));
        };
        self.push(tok);
        Ok(())
    }
}

/// A diagnostic can suggest replacing a word. Only offer the edit when the token
/// is unambiguous, including in code embedded in text. LSP counts UTF-16 units.
#[cfg(live)]
pub(crate) fn identifier(src: &str, line: u32, word: &str) -> Option<usize> {
    let mut matches = lex(src).ok()?.into_iter().filter_map(|(tok, at)| match tok {
        Tok::Ident(s) if at == line && s == word => Some(s),
        _ => None,
    });
    let token = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let before = &src[..token.as_ptr() as usize - src.as_ptr() as usize];
    Some(before.rsplit('\n').next()?.encode_utf16().count())
}

/// The start column of each identifier or punctuation token, counting UTF-16 code units. All these
/// names are slices of the input, in order, including code in templates.
pub(super) fn columns(src: &str, toks: &[(Tok, u32)]) -> Vec<(u32, usize)> {
    let (mut previous, mut column) = (0, 0);
    toks.iter().map(|(tok, _)| {
        let name = match tok {
            Tok::Ident(n) | Tok::Open(n) | Tok::Attr(n) | Tok::Close(n) | Tok::P(n) => n,
            _ => return (0, 0),
        };
        let at = name.as_ptr() as usize - src.as_ptr() as usize;
        for c in src[previous..at].chars() {
            column = if c == '\n' { 0 } else { column + c.len_utf16() as u32 };
        }
        previous = at;
        (column, at)
    }).collect()
}

/// Put a field at the cursor for a temporary check. A comment or a string
/// swallows the probe, so it cannot be mistaken for a member access.
/// The prefix alone also works while the enclosing blocks are unfinished.
#[cfg(live)]
pub(crate) fn member_source(src: &str, line: usize, col: usize) -> Option<(usize, String, String)> {
    let mut lines = src.split_inclusive('\n');
    let mut at = 0;
    for _ in 0..line { at += lines.next()?.len(); }
    let mut units = 0;
    for c in lines.next()?.chars() {
        if units >= col || c == '\n' { break; }
        units += c.len_utf16();
        at += c.len_utf8();
    }
    if units != col { return None; }
    let probe = format!("{}_member", &src[..at]);
    // An open template reports an error at the end. Only keep the tokens
    // if the lexer got all the way to the probe and read it as a name.
    let mut lexer = Lexer::new(&probe);
    let _ = lexer.code(None);
    let [before @ .., (Tok::P("."), _), (Tok::Ident(word), _)] = lexer.out.as_slice() else { return None };
    let start = word.as_ptr() as usize - probe.as_ptr() as usize;
    if start + word.len() != probe.len() { return None; }
    let mut close = Vec::new();
    // Supply the missing parts of the enclosing expressions in the
    // temporary source. Only semicolons in the loop header count here.
    let mut previous = Tok::End;
    for &(token, _) in before {
        match token {
            Tok::P("(") => close.push(match previous {
                Tok::Ident("if" | "while") => ") {}",
                Tok::Ident("for") => ";;) {}",
                Tok::Ident("match") => ") { _ => 0 }",
                _ => ")",
            }),
            Tok::Ident("of") if close.last() == Some(&";;) {}") => *close.last_mut()? = ") {}",
            Tok::P(";") => {
                if let Some(end) = close.last_mut() {
                    if let Some(rest) = end.strip_prefix(';') { *end = rest; }
                }
            }
            Tok::P("?") => close.push(": 0"),
            Tok::P(":") if close.last() == Some(&": 0") => { close.pop(); }
            Tok::P("[") => close.push("]"),
            Tok::P("{") => close.push("}"),
            Tok::Tick => close.push("`"),
            Tok::P(")" | "]" | "}") | Tok::Tock => { close.pop()?; }
            _ => {}
        }
        previous = token;
    }
    let mut prefix = format!("{}length", &src[..start]);
    while src.as_bytes().get(at).is_some_and(|&b| IN_NAME[b as usize]) { at += 1; }
    let full = format!("{prefix}{}", &src[at..]);
    prefix.extend(close.into_iter().rev());
    Some((start, full, prefix))
}
