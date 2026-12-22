//! HyperTalk lexer: words, numbers, strings, symbols and line ends. `--` starts a comment and a
//! `¬` at the end of a line continues it.

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Word(String),
    Num(String),
    Str(String),
    Sym(&'static str),
    /// A character HyperTalk has no use for: the statement it is in fails, not the whole script.
    Other(char),
    Nl,
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParseError {
    pub msg: String,
    pub line: u32,
}

impl ParseError {
    pub fn new(msg: impl Into<String>, line: u32) -> Self {
        ParseError { msg: msg.into(), line }
    }
}

const SYMS: [&str; 17] = ["&&", "<>", "<=", ">=", "+", "-", "*", "/", "^", "&", "(", ")", ",", "=", "<", ">", "\u{2260}"];

pub fn lex(src: &str) -> Result<Vec<Token>, ParseError> {
    let cs: Vec<char> = src.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line) = (0usize, 1u32);
    let push = |out: &mut Vec<Token>, tok: Tok, line: u32| out.push(Token { tok, line });
    while i < cs.len() {
        let c = cs[i];
        if c == '\n' {
            push(&mut out, Tok::Nl, line);
            line += 1;
            i += 1;
        } else if c == '\u{ac}' {
            // continuation: skip to just after the line end
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
            i += 1;
            line += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '-' && cs.get(i + 1) == Some(&'-') {
            while i < cs.len() && cs[i] != '\n' {
                i += 1;
            }
        } else if matches!(c, '\u{2260}' | '\u{2264}' | '\u{2265}') {
            // HyperCard scripts write <>, <= and >= as the Mac characters ≠ ≤ ≥.
            let s = match c {
                '\u{2260}' => "<>",
                '\u{2264}' => "<=",
                _ => ">=",
            };
            push(&mut out, Tok::Sym(s), line);
            i += 1;
        } else if c == '"' {
            let st = i + 1;
            i = st;
            while i < cs.len() && cs[i] != '"' && cs[i] != '\n' {
                i += 1;
            }
            if cs.get(i) != Some(&'"') {
                return Err(ParseError::new("a string is not closed", line));
            }
            push(&mut out, Tok::Str(cs[st..i].iter().collect()), line);
            i += 1;
        } else if c.is_ascii_digit() || (c == '.' && cs.get(i + 1).map_or(false, |d| d.is_ascii_digit())) {
            let st = i;
            while i < cs.len() && (cs[i].is_ascii_digit() || (cs[i] == '.' && cs.get(i + 1).map_or(false, |d| d.is_ascii_digit()))) {
                i += 1;
            }
            push(&mut out, Tok::Num(cs[st..i].iter().collect()), line);
        } else if c.is_alphabetic() || c == '_' {
            let st = i;
            while i < cs.len() && (cs[i].is_alphanumeric() || cs[i] == '_') {
                i += 1;
            }
            push(&mut out, Tok::Word(cs[st..i].iter().collect()), line);
        } else {
            let two: String = cs[i..(i + 2).min(cs.len())].iter().collect();
            let one: String = c.to_string();
            let sym = SYMS.iter().find(|s| **s == two).or_else(|| SYMS.iter().find(|s| **s == one));
            match sym {
                Some(s) => {
                    i += s.chars().count();
                    push(&mut out, Tok::Sym(s), line);
                }
                None => {
                    push(&mut out, Tok::Other(c), line);
                    i += 1;
                }
            }
        }
    }
    push(&mut out, Tok::Nl, line);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(s: &str) -> Vec<Tok> {
        lex(s).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn words_numbers_strings_and_symbols() {
        assert_eq!(
            kinds("put 3.5 & \"a b\" into x -- c"),
            vec![Tok::Word("put".into()), Tok::Num("3.5".into()), Tok::Sym("&"), Tok::Str("a b".into()), Tok::Word("into".into()), Tok::Word("x".into()), Tok::Nl]
        );
        assert_eq!(kinds("a<=b<>c"), vec![Tok::Word("a".into()), Tok::Sym("<="), Tok::Word("b".into()), Tok::Sym("<>"), Tok::Word("c".into()), Tok::Nl]);
    }

    #[test]
    fn continuation_joins_lines_and_counts_them() {
        let t = lex("put 1 \u{ac}\n+ 2\nx").unwrap();
        assert!(!t.iter().take(4).any(|k| k.tok == Tok::Nl));
        assert_eq!(t.last().unwrap().line, 3);
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(lex("put \"abc").is_err());
        assert!(lex("put @").unwrap().iter().any(|t| matches!(t.tok, Tok::Other('@'))));
    }
}
