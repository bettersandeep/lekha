//! Splits SQL text into tokens.

use crate::Error;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Token<'a> {
    Integer(i64),
    /// A real literal of the form `<digits>.<digits>`.
    Real(f64),
    /// A string literal: the text between its first `'` and its last `'`, as written.
    /// `string_text` gives the text that it stands for.
    Text(&'a str),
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

/// The text of a string literal from the text between its two outer `'`: each `''` is one `'`.
/// Measurements: `docs/sqlite-measurements.md`, section `string_text`.
pub fn string_text(raw: &str) -> String {
    raw.replace("''", "'")
}

/// The highest number of digits of a real literal: the digits before the point with no zero
/// in front, and each digit after the point. A literal with more digits is an error.
/// Rust gives the nearest real number of the text. SQLite gives another number for some
/// long literals, and up to 15 digits it gives the same one for each measured literal.
/// Measurements: `docs/sqlite-measurements.md`, section `real_literal`.
const MAX_REAL_DIGITS: usize = 15;

/// The value of a real literal. `text` has the form `<digits>.<digits>`.
/// Measurements: `docs/sqlite-measurements.md`, section `real_literal`.
fn real_literal(text: &str) -> Result<f64, Error> {
    let digits = text
        .trim_start_matches('0')
        .bytes()
        .filter(u8::is_ascii_digit)
        .count();
    if digits > MAX_REAL_DIGITS {
        return Err(Error(format!(
            "a real literal with more than {MAX_REAL_DIGITS} digits is not supported: {text}"
        )));
    }
    match text.parse::<f64>() {
        Ok(real) if real.is_finite() => Ok(real),
        _ => Err(Error(format!("unsupported number: {text}"))),
    }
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
            // A string literal ends at the next `'` that is not the first of two.
            // Measurements: `docs/sqlite-measurements.md`, section `string_text`.
            b'\'' => loop {
                match bytes.get(i) {
                    Some(b'\'') if bytes.get(i + 1) == Some(&b'\'') => i += 2,
                    Some(b'\'') => {
                        i += 1;
                        break Token::Text(&sql[start + 1..i - 1]);
                    }
                    Some(_) => i += 1,
                    None => {
                        return Err(Error(format!(
                            "the string literal at byte {start} has no end"
                        )));
                    }
                }
            },
            // A `.` that touches a number is a part of a real literal, such as `1.` and
            // `.5`. Only the form `<digits>.<digits>` is a real literal, and the arm for a
            // digit reads it. So this is an error and not three tokens.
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
                let digit_after_point =
                    bytes.get(i) == Some(&b'.') && bytes.get(i + 1).is_some_and(u8::is_ascii_digit);
                if digit_after_point && word.bytes().all(|b| b.is_ascii_digit()) {
                    // A real literal `<digits>.<digits>`. A letter, a digit, a `_` or a `.`
                    // directly after it makes another form, such as `1.5e3`, `1.5x` and
                    // `1.5.2`, and each of them is an error.
                    i += 1;
                    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                        i += 1;
                    }
                    let end = i;
                    while bytes
                        .get(i)
                        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
                    {
                        i += 1;
                    }
                    if i > end {
                        return Err(Error(format!("unsupported number: {}", &sql[start..i])));
                    }
                    Token::Real(real_literal(&sql[start..end])?)
                } else if bytes[start].is_ascii_digit() {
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

    // Each number is the answer of SQLite 3.46.1 for `SELECT CAST(<literal> * <power of 2> AS
    // INTEGER)`. The product is exact, so it shows each bit of the number of the literal.
    #[test]
    fn real_literal_gives_the_number_of_sqlite() {
        let two = |power: i32| 2f64.powi(power);
        for (text, power, want) in [
            ("562.42", 43, 4947098637550223i64),
            ("1087.50", 42, 4782875580825600),
            ("0.1", 56, 7205759403792794),
            ("2.27", 51, 5111585577065513),
            ("49.74", 47, 7000282670794015),
            ("0.3", 54, 5404319552844595),
            ("123456789.012345", 26, 8285044863706155),
            ("0.000123456789012", 65, 4554751582132643),
            ("999999999999.999", 13, 8191999999999992),
            ("0.999999999999999", 53, 9007199254740983),
            ("5.90", 50, 6642809450371482),
            ("3.14159265358979", 51, 7074237752028433),
            ("0.07", 56, 5044031582654956),
            ("99999.99999", 36, 6871947672912805),
            ("1.00000000000001", 52, 4503599627370541),
            ("0.000000000000001", 100, 1267650600228229),
            ("8.5", 49, 4785074604081152),
            ("67.60", 46, 4756927106410086),
            ("0.01", 59, 5764607523034235),
            ("72057594037927.9", 7, 9223372036854772),
            ("4.35", 50, 4897664594765414),
            ("0.615", 53, 5539427541665710),
            ("1.005", 52, 4526117625507348),
        ] {
            let tokens = lex(text).unwrap();
            let [Token::Real(real)] = tokens[..] else {
                panic!("{text}: {tokens:?}");
            };
            assert_eq!((real * two(power)) as i64, want, "{text}");
        }
        // Zeros in front of the digits before the point are no digits of the number.
        assert_eq!(lex("007.250").unwrap(), [Token::Real(7.25)]);
        assert_eq!(lex("00.50").unwrap(), [Token::Real(0.5)]);
        assert_eq!(
            lex("1.0 2.5").unwrap(),
            [Token::Real(1.0), Token::Real(2.5)]
        );
        assert_eq!(
            lex("1.5+2").unwrap(),
            [Token::Real(1.5), Token::Plus, Token::Integer(2)]
        );
    }

    #[test]
    fn real_literal_with_more_than_15_digits_is_an_error() {
        // 15 digits: the zeros in front do not count.
        for text in [
            "12345678901234.5",
            "0.000000000000001",
            "000000001.00000000000001",
        ] {
            assert!(matches!(lex(text).unwrap()[..], [Token::Real(_)]), "{text}");
        }
        // SQLite 3.46.1 gives a number for each one, and for some of them it is not the
        // nearest real number of the text.
        for text in [
            "9007199254740993.0",
            "900719925474099.2",
            "0.1234567890123456",
            "1.000000000000000111022302462515654042363166809082031251",
            "123456789012345678901234567890.0",
            "0.0000000000000001",
        ] {
            assert_eq!(
                lex(text).unwrap_err().to_string(),
                format!("a real literal with more than 15 digits is not supported: {text}")
            );
        }
    }

    #[test]
    fn string_literal_ends_at_the_next_quote() {
        assert_eq!(lex("'abc'").unwrap(), [Token::Text("abc")]);
        assert_eq!(lex("''").unwrap(), [Token::Text("")]);
        assert_eq!(lex("'it''s'").unwrap(), [Token::Text("it''s")]);
        assert_eq!(string_text("it''s"), "it's");
        assert_eq!(lex("''''").unwrap(), [Token::Text("''")]);
        assert_eq!(string_text("''"), "'");
        assert_eq!(string_text("''''"), "''");
        assert_eq!(
            lex("('a b',' 1.5; -- \"x\" caf\u{e9}')").unwrap(),
            [
                Token::LeftParen,
                Token::Text("a b"),
                Token::Comma,
                Token::Text(" 1.5; -- \"x\" caf\u{e9}"),
                Token::RightParen,
            ]
        );
        assert_eq!(
            lex("'a''b' 'c'").unwrap(),
            [Token::Text("a''b"), Token::Text("c")]
        );
        for (text, at) in [("'abc", 0), ("1 'abc''", 2), ("'", 0), ("'''", 0)] {
            assert_eq!(
                lex(text).unwrap_err().to_string(),
                format!("the string literal at byte {at} has no end"),
                "{text}"
            );
        }
        // The byte number is the place in the whole script.
        assert_eq!(
            lex_from("SELECT 1; 'a", 9).unwrap_err().to_string(),
            "the string literal at byte 10 has no end"
        );
    }

    #[test]
    fn rejects_unsupported_text() {
        for sql in [
            "9223372036854775808",
            "1.5e3",
            ".5",
            "1e5",
            "0x10",
            "1_000",
            "1x",
            "'text",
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
