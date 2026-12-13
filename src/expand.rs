//! Variable interpolation for `.env` values.
//!
//! Supported syntax (a subset of POSIX parameter expansion):
//!
//! | syntax          | result                                           |
//! |-----------------|--------------------------------------------------|
//! | `$VAR`, `${VAR}`| value of `VAR`, or empty if unset                |
//! | `${VAR:-def}`   | `def` if `VAR` is unset **or empty**             |
//! | `${VAR-def}`    | `def` if `VAR` is unset                          |
//! | `${VAR:+alt}`   | `alt` if `VAR` is set and non-empty, else empty  |
//! | `${VAR+alt}`    | `alt` if `VAR` is set, else empty                |
//! | `\$`            | a literal `$`                                    |
//! | `\\$VAR`        | a literal `\` followed by the value of `VAR`     |
//!
//! `def` / `alt` are themselves expanded, so `${A:-${B:-x}}` works.
//! Backslashes are only special in front of `$`; elsewhere they are kept.
//! Anything that does not parse as one of the above is kept verbatim,
//! including unsupported forms like `${VAR:=x}`, `${#VAR}` and `$(cmd)`.

/// Expands `value`, resolving variable names through `lookup`.
pub fn expand(value: &str, lookup: &mut dyn FnMut(&str) -> Option<String>) -> String {
    let b = value.as_bytes();
    let len = b.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // Copy everything up to the next special byte in one go.
        let next = b[i..]
            .iter()
            .position(|&c| c == b'$' || c == b'\\')
            .map_or(len, |p| i + p);
        out.push_str(&value[i..next]);
        i = next;
        if i >= len {
            break;
        }

        if b[i] == b'\\' {
            // A run of backslashes is only special right before a `$`:
            // each pair is one literal backslash, and an odd one out
            // escapes the `$`. Elsewhere (e.g. `C:\dir`, `\\host\share`)
            // backslashes are kept as they are.
            let run = b[i..].iter().take_while(|&&c| c == b'\\').count();
            let next = i + run;
            if next < len && b[next] == b'$' {
                out.extend(std::iter::repeat('\\').take(run / 2));
                if run % 2 == 1 {
                    out.push('$');
                    i = next + 1;
                } else {
                    i = next;
                }
            } else {
                out.push_str(&value[i..next]);
                i = next;
            }
            continue;
        }

        // b[i] == '$'
        if i + 1 < len && b[i + 1] == b'{' {
            if let Some(close) = matching_brace(b, i + 2) {
                if let Some(s) = braced(&value[i + 2..close], lookup) {
                    out.push_str(&s);
                    i = close + 1;
                    continue;
                }
            }
            out.push('$');
            i += 1;
        } else if i + 1 < len && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') {
            let start = i + 1;
            let mut end = start;
            while end < len && (b[end].is_ascii_alphanumeric() || b[end] == b'_') {
                end += 1;
            }
            if let Some(v) = lookup(&value[start..end]) {
                out.push_str(&v);
            }
            i = end;
        } else {
            out.push('$');
            i += 1;
        }
    }
    out
}

/// Index of the `}` closing a `${` whose content starts at `from`.
fn matching_brace(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (k, &c) in b.iter().enumerate().skip(from) {
        match c {
            b'{' => depth += 1,
            b'}' if depth == 0 => return Some(k),
            b'}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// Evaluates the inside of `${...}`; `None` if it is not valid syntax.
fn braced(inner: &str, lookup: &mut dyn FnMut(&str) -> Option<String>) -> Option<String> {
    let name_len = inner
        .bytes()
        .position(|c| !(c.is_ascii_alphanumeric() || c == b'_' || c == b'.'))
        .unwrap_or(inner.len());
    if name_len == 0 {
        return None;
    }
    let (name, rest) = inner.split_at(name_len);
    let (colon, rest) = match rest.strip_prefix(':') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let val = lookup(name);
    let set = if colon {
        val.as_deref().is_some_and(|v| !v.is_empty())
    } else {
        val.is_some()
    };

    if rest.is_empty() && !colon {
        return Some(val.unwrap_or_default());
    }
    if let Some(def) = rest.strip_prefix('-') {
        return Some(if set {
            val.unwrap_or_default()
        } else {
            expand(def, lookup)
        });
    }
    if let Some(alt) = rest.strip_prefix('+') {
        return Some(if set {
            expand(alt, lookup)
        } else {
            String::new()
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(s: &str) -> String {
        let mut look = |n: &str| match n {
            "A" => Some("alpha".to_owned()),
            "EMPTY" => Some(String::new()),
            "a.b" => Some("dotted".to_owned()),
            _ => None,
        };
        expand(s, &mut look)
    }

    #[test]
    fn simple() {
        assert_eq!(ex("$A"), "alpha");
        assert_eq!(ex("${A}"), "alpha");
        assert_eq!(ex("x-$A-y"), "x-alpha-y");
        assert_eq!(ex("x${A}y"), "xalphay");
        assert_eq!(ex("$Ax"), "");
        assert_eq!(ex("$MISSING"), "");
        assert_eq!(ex("${a.b}"), "dotted");
    }

    #[test]
    fn defaults() {
        assert_eq!(ex("${MISSING:-def}"), "def");
        assert_eq!(ex("${MISSING-def}"), "def");
        assert_eq!(ex("${EMPTY:-def}"), "def");
        assert_eq!(ex("${EMPTY-def}"), "");
        assert_eq!(ex("${A:-def}"), "alpha");
        assert_eq!(ex("${MISSING:-${A}}"), "alpha");
        assert_eq!(ex("${MISSING:-${NOPE:-deep}}"), "deep");
        assert_eq!(ex("${MISSING:-}"), "");
    }

    #[test]
    fn alternates() {
        assert_eq!(ex("${A:+alt}"), "alt");
        assert_eq!(ex("${EMPTY:+alt}"), "");
        assert_eq!(ex("${EMPTY+alt}"), "alt");
        assert_eq!(ex("${MISSING+alt}"), "");
    }

    #[test]
    fn backslash_runs_before_dollar() {
        assert_eq!(ex(r"\$A"), "$A");
        assert_eq!(ex(r"\\$A"), r"\alpha");
        assert_eq!(ex(r"\\\$A"), r"\$A");
        assert_eq!(ex(r"\\\\$A"), r"\\alpha");
        assert_eq!(ex(r"\\${A}"), r"\alpha");
        assert_eq!(ex(r"x\\"), r"x\\");
        assert_eq!(ex(r"\\host\share\$A"), r"\\host\share$A");
        assert_eq!(ex(r"\\host\share\\$A"), r"\\host\share\alpha");
    }

    #[test]
    fn nesting() {
        assert_eq!(ex("${A:+[${A}]}"), "[alpha]");
        assert_eq!(ex("${A:+x-${MISSING:-y}}"), "x-y");
        assert_eq!(ex("${MISSING:-{braces}}"), "{braces}");
        assert_eq!(ex("${MISSING:-a}b}"), "ab}");
    }

    #[test]
    fn unsupported_forms_are_kept() {
        for s in [
            "${A:=x}",
            "${A=x}",
            "${A:?err}",
            "${#A}",
            "${A:1:2}",
            "${A/a/b}",
            "$(echo hi)",
            "`echo`",
        ] {
            assert_eq!(ex(s), s);
        }
    }

    #[test]
    fn literals() {
        assert_eq!(ex(r"\$A"), "$A");
        assert_eq!(ex(r"\${A}"), "${A}");
        assert_eq!(ex(r"a\b"), r"a\b");
        assert_eq!(ex("$"), "$");
        assert_eq!(ex("$1"), "$1");
        assert_eq!(ex("cost: 5$"), "cost: 5$");
        assert_eq!(ex("${"), "${");
        assert_eq!(ex("${}"), "${}");
        assert_eq!(ex("${A?err}"), "${A?err}");
        assert_eq!(ex("ünï$A✓"), "ünïalpha✓");
    }
}
