//! Splits SQL text into tokens.

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Token<'a> {
    Integer(i64),
    /// A keyword or an identifier, as written.
    Word(&'a str),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    /// `=` or `==`.
    Equal,
    /// `<>` or `!=`.
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
    LeftParen,
    RightParen,
    Comma,
    /// The `.` between a table name and a column name.
    Dot,
}

/// Returns the tokens of `sql`.
/// Returns an error for text that is not a supported token.
pub fn lex(sql: &str) -> Result<Vec<Token<'_>>, Error> {
    lex_from(sql, 0)
}

/// True for a byte that is white space between two tokens.
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\x0c' | b'\r')
}

/// True when the text has no token: it is empty, or all of it is white space.
pub fn is_blank(text: &str) -> bool {
    text.bytes().all(is_space)
}

/// Returns the tokens of `sql` from the byte `from` to the end.
/// A script uses this for one statement: `sql` is the script up to the end of the statement,
/// and `from` is the first byte of the statement. So the byte number in an error text is the
/// place in the whole script.
/// Measurements: `docs/sqlite-measurements.md`, section `lex_from`.
pub fn lex_from(sql: &str, from: usize) -> Result<Vec<Token<'_>>, Error> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut i = from;
    while i < bytes.len() {
        let start = i;
        i += 1;
        let token = match bytes[start] {
            byte if is_space(byte) => continue,
            b'+' => Token::Plus,
            // `--` starts a comment in SQLite. It is not two minus signs.
            b'-' if bytes.get(i) == Some(&b'-') => {
                return Err(Error("comments are not supported".to_string()));
            }
            b'-' => Token::Minus,
            b'*' => Token::Star,
            b'/' => Token::Slash,
            b'%' => Token::Percent,
            // The spellings of the comparison operators are from section 2 of
            // https://www.sqlite.org/lang_expr.html.
            // The two characters of an operator have no white space between them:
            // SQLite 3.46.1 gives a syntax error for `1 < > 2`, `1 < = 2` and `1 = = 1`.
            b'=' => {
                if bytes.get(i) == Some(&b'=') {
                    i += 1;
                }
                Token::Equal
            }
            b'!' if bytes.get(i) == Some(&b'=') => {
                i += 1;
                Token::NotEqual
            }
            b'<' => match bytes.get(i) {
                Some(b'=') => {
                    i += 1;
                    Token::LessEqual
                }
                Some(b'>') => {
                    i += 1;
                    Token::NotEqual
                }
                // `<<` is a bit operator. It is not two comparisons.
                Some(b'<') => {
                    return Err(Error("the operator << is not supported".to_string()));
                }
                _ => Token::Less,
            },
            b'>' => match bytes.get(i) {
                Some(b'=') => {
                    i += 1;
                    Token::GreaterEqual
                }
                // `>>` is a bit operator. It is not two comparisons.
                Some(b'>') => {
                    return Err(Error("the operator >> is not supported".to_string()));
                }
                _ => Token::Greater,
            },
            b'(' => Token::LeftParen,
            b')' => Token::RightParen,
            b',' => Token::Comma,
            // A `.` that touches a number is a part of a real literal, such as `1.5`, `1.`
            // and `.5`. There is no real literal, so that is an error and not three tokens.
            // SQLite 3.46.1 gives the column for `SELECT t . a FROM t`, so white space can
            // be on the two sides of the `.` of a name.
            // The text of the error is the one from before the `.` was a token: a test of
            // `server/src/lib.rs` and a test of `site/wasm/src/lib.rs` compare it.
            b'.' => {
                let after_number = matches!(tokens.last(), Some(Token::Integer(_)))
                    && bytes[start - 1].is_ascii_alphanumeric();
                if after_number || bytes.get(i).is_some_and(u8::is_ascii_digit) {
                    return Err(Error(format!("unsupported character at byte {start}")));
                }
                Token::Dot
            }
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                while bytes
                    .get(i)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    i += 1;
                }
                let word = &sql[start..i];
                if bytes[start].is_ascii_digit() {
                    // The parse fails for a number that does not fit i64.
                    // It also fails for text such as `1e5`, `0x10` and `1_000`.
                    let Ok(integer) = word.parse() else {
                        return Err(Error(format!("unsupported number: {word}")));
                    };
                    Token::Integer(integer)
                } else {
                    Token::Word(word)
                }
            }
            _ => {
                return Err(Error(format!("unsupported character at byte {start}")));
            }
        };
        tokens.push(token);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_words_numbers_and_operators() {
        assert_eq!(
            lex("SELECT\t- -\n+ 5*(007/x_1)%2 ,\r\n9223372036854775807").unwrap(),
            [
                Token::Word("SELECT"),
                Token::Minus,
                Token::Minus,
                Token::Plus,
                Token::Integer(5),
                Token::Star,
                Token::LeftParen,
                Token::Integer(7),
                Token::Slash,
                Token::Word("x_1"),
                Token::RightParen,
                Token::Percent,
                Token::Integer(2),
                Token::Comma,
                Token::Integer(i64::MAX),
            ]
        );
        assert_eq!(lex(" \n").unwrap(), []);
    }

    #[test]
    fn splits_comparison_operators() {
        assert_eq!(
            lex("= == <> != < <= > >= <1>2=3").unwrap(),
            [
                Token::Equal,
                Token::Equal,
                Token::NotEqual,
                Token::NotEqual,
                Token::Less,
                Token::LessEqual,
                Token::Greater,
                Token::GreaterEqual,
                Token::Less,
                Token::Integer(1),
                Token::Greater,
                Token::Integer(2),
                Token::Equal,
                Token::Integer(3),
            ]
        );
        // White space ends an operator, and the longest operator wins.
        assert_eq!(
            lex("< > < = = = === =< => >< >=- <=>").unwrap(),
            [
                Token::Less,
                Token::Greater,
                Token::Less,
                Token::Equal,
                Token::Equal,
                Token::Equal,
                Token::Equal,
                Token::Equal,
                Token::Equal,
                Token::Less,
                Token::Equal,
                Token::Greater,
                Token::Greater,
                Token::Less,
                Token::GreaterEqual,
                Token::Minus,
                Token::LessEqual,
                Token::Greater,
            ]
        );
    }

    #[test]
    fn splits_a_name_with_a_dot() {
        let name = [Token::Word("tab0"), Token::Dot, Token::Word("col0")];
        assert_eq!(lex("tab0.col0").unwrap(), name);
        assert_eq!(lex("tab0 . col0").unwrap(), name);
        assert_eq!(lex("tab0\n.\tcol0").unwrap(), name);
        assert_eq!(
            lex("t.*,1 . a").unwrap(),
            [
                Token::Word("t"),
                Token::Dot,
                Token::Star,
                Token::Comma,
                Token::Integer(1),
                Token::Dot,
                Token::Word("a"),
            ]
        );
    }

    #[test]
    fn lex_from_starts_at_a_byte_and_counts_from_the_start_of_the_text() {
        let sql = "SELECT 1;\n SELECT 2 ? 3";
        assert_eq!(
            lex_from(&sql[..8], 0).unwrap(),
            [Token::Word("SELECT"), Token::Integer(1)]
        );
        assert_eq!(
            lex_from(&sql[..19], 9).unwrap(),
            [Token::Word("SELECT"), Token::Integer(2)]
        );
        assert_eq!(lex_from(sql, sql.len()).unwrap(), []);
        // The `?` is byte 20 of the text, and byte 11 of the second statement.
        assert_eq!(
            lex_from(sql, 9).unwrap_err().to_string(),
            "unsupported character at byte 20"
        );
        // A `.` after a number at the first byte is still a part of a real literal.
        assert!(lex_from("1;2.a", 2).is_err());
        assert_eq!(lex_from("1;.a", 2).unwrap(), [Token::Dot, Token::Word("a")]);
    }

    #[test]
    fn is_blank_is_true_for_white_space_only() {
        for text in ["", " ", " \t\n\x0c\r "] {
            assert!(is_blank(text), "{text:?}");
            assert_eq!(lex(text).unwrap(), []);
        }
        for text in ["1", " a ", ";", "\u{a0}", "\x0b"] {
            assert!(!is_blank(text), "{text:?}");
        }
    }

    #[test]
    fn rejects_unsupported_text() {
        for sql in [
            "9223372036854775808",
            "1.5",
            ".5",
            "1e5",
            "0x10",
            "1_000",
            "1x",
            "'text'",
            "\"name\"",
            "1 -- comment",
            "1 --2",
            "1 ! = 2",
            "1 ! 2",
            "!1",
            "1 << 2",
            "8 >> 1",
            "1 <<= 2",
            "1 || 2",
            "1 | 2",
            "1 & 3",
            "~1",
            "1;",
            "1.",
            "1.a",
            "a.5",
            "a1.5",
            "1.5.2",
            "caf\u{e9}",
            "1\u{a0}+ 1",
        ] {
            assert!(lex(sql).is_err(), "lexed: {sql}");
        }
    }
}
