//! `.env` file parser. Supported syntax:
//!
//! * `KEY=value`, `export KEY=value`, `KEY: value`
//! * keys made of `[A-Za-z0-9_.-]`
//! * unquoted values end at `#` (inline comment) or end of line, and are trimmed
//! * `'single'`, `"double"` and `` `backtick` `` quoted values, which may span
//!   multiple lines; in double quotes `\n` and `\r` are turned into newlines
//! * a repeated key: the last one in the file wins (handled by the caller)
//! * single-quoted values are marked as literal, so they are never
//!   interpolated (as in a POSIX shell)

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub value: String,
    /// Whether `$VAR` references in the value should be interpolated.
    pub expand: bool,
}

fn is_key_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-')
}

fn is_blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\x0b' | b'\x0c')
}

pub fn parse(src: &str) -> Vec<Entry> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let src = if src.contains('\r') {
        src.replace("\r\n", "\n").replace('\r', "\n")
    } else {
        src.to_owned()
    };
    let s = src.as_str();
    let b = s.as_bytes();
    let len = b.len();
    let mut out = Vec::new();
    let mut i = 0;

    let line_end = |from: usize| {
        b[from..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(len, |p| from + p)
    };

    while i < len {
        // Leading whitespace and blank lines.
        while i < len && (is_blank(b[i]) || b[i] == b'\n') {
            i += 1;
        }
        if i >= len {
            break;
        }
        if b[i] == b'#' {
            i = line_end(i);
            continue;
        }

        let line_start = i;
        // Optional `export` prefix (must be followed by blanks).
        if s[i..].starts_with("export") && i + 6 < len && is_blank(b[i + 6]) {
            i += 6;
            while i < len && is_blank(b[i]) {
                i += 1;
            }
            if i >= len || !is_key_byte(b[i]) {
                // A key literally named `export`, e.g. `export = 1`.
                i = line_start;
            }
        }

        let key_start = i;
        while i < len && is_key_byte(b[i]) {
            i += 1;
        }
        if i == key_start {
            i = line_end(i);
            continue;
        }
        let key = &s[key_start..i];

        // Separator: `\s*=` or `:` followed by whitespace.
        let mut j = i;
        while j < len && is_blank(b[j]) {
            j += 1;
        }
        if j < len && b[j] == b'=' {
            i = j + 1;
        } else if i < len
            && b[i] == b':'
            && (i + 1 >= len || is_blank(b[i + 1]) || b[i + 1] == b'\n')
        {
            i += 1;
        } else {
            i = line_end(i);
            continue;
        }

        while i < len && is_blank(b[i]) {
            i += 1;
        }

        // Quoted value?
        if i < len && matches!(b[i], b'\'' | b'"' | b'`') {
            let q = b[i];
            let mut k = i + 1;
            let mut close = None;
            while k < len {
                if b[k] == b'\\' && k + 1 < len && b[k + 1] == q {
                    k += 2;
                } else if b[k] == q {
                    close = Some(k);
                    break;
                } else {
                    k += 1;
                }
            }
            if let Some(k) = close {
                let raw = &s[i + 1..k];
                let value = if q == b'"' {
                    raw.replace("\\n", "\n").replace("\\r", "\r")
                } else {
                    raw.to_owned()
                };
                out.push(Entry {
                    key: key.to_owned(),
                    value,
                    expand: q != b'\'',
                });
                // Anything after the closing quote (normally a comment) is ignored.
                i = line_end(k + 1);
                continue;
            }
            // No closing quote: fall through and treat it as an unquoted value.
        }

        let end = b[i..]
            .iter()
            .position(|&c| c == b'#' || c == b'\n')
            .map_or(len, |p| i + p);
        out.push(Entry {
            key: key.to_owned(),
            value: s[i..end].trim().to_owned(),
            expand: true,
        });
        i = line_end(end);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kv(src: &str) -> Vec<(String, String)> {
        parse(src).into_iter().map(|e| (e.key, e.value)).collect()
    }

    fn one(src: &str) -> String {
        let v = kv(src);
        assert_eq!(v.len(), 1, "{src:?} -> {v:?}");
        v[0].1.clone()
    }

    #[test]
    fn basic() {
        assert_eq!(
            kv("A=1\nB = two \n\n# comment\n  C=3"),
            vec![
                ("A".into(), "1".into()),
                ("B".into(), "two".into()),
                ("C".into(), "3".into())
            ]
        );
    }

    #[test]
    fn export_and_colon() {
        assert_eq!(one("export FOO=bar"), "bar");
        assert_eq!(one("FOO: bar"), "bar");
        assert_eq!(kv("export = 1"), vec![("export".into(), "1".into())]);
    }

    #[test]
    fn empty_and_missing() {
        assert_eq!(one("A="), "");
        assert_eq!(one("A=   "), "");
        assert!(kv("JUSTAKEY\n=novalue\n").is_empty());
    }

    #[test]
    fn inline_comments() {
        assert_eq!(one("A=foo # comment"), "foo");
        assert_eq!(one("A=foo#bar"), "foo");
        assert_eq!(one("A=\"foo # bar\" # comment"), "foo # bar");
    }

    #[test]
    fn quotes() {
        assert_eq!(one("A='single'"), "single");
        assert_eq!(one("A=\"double\""), "double");
        assert_eq!(one("A=`back`"), "back");
        assert_eq!(one("A=\"  padded  \""), "  padded  ");
        assert_eq!(one("A=\"unterminated"), "\"unterminated");
        assert_eq!(one(r#"A="say \"hi\"""#), r#"say \"hi\""#);
    }

    #[test]
    fn newlines() {
        assert_eq!(one(r#"A="a\nb""#), "a\nb");
        assert_eq!(one(r"A='a\nb'"), r"a\nb");
        assert_eq!(one("A=\"line1\nline2\""), "line1\nline2");
        assert_eq!(
            kv("A=1\r\nB=2\r\n"),
            vec![("A".into(), "1".into()), ("B".into(), "2".into())]
        );
    }

    #[test]
    fn single_quotes_are_literal() {
        let e = parse("A='$HOME'\nB=\"$HOME\"\nC=$HOME");
        assert_eq!(
            e.iter().map(|e| e.expand).collect::<Vec<_>>(),
            vec![false, true, true]
        );
    }

    #[test]
    fn byte_order_mark() {
        assert_eq!(
            kv("\u{feff}A=1\nB=2"),
            vec![("A".into(), "1".into()), ("B".into(), "2".into())]
        );
    }

    #[test]
    fn utf8() {
        assert_eq!(one("A=héllo wörld ✓"), "héllo wörld ✓");
    }

    #[test]
    fn key_chars() {
        assert_eq!(kv("a.b-c_D=1"), vec![("a.b-c_D".into(), "1".into())]);
    }
}
