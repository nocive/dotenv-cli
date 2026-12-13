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
//! | `${VAR:?msg}`   | value of `VAR`; fails with `msg` if unset or empty |
//! | `${VAR?msg}`    | value of `VAR`; fails with `msg` if unset        |
//! | `\$`            | a literal `$`                                    |
//! | `\\$VAR`        | a literal `\` followed by the value of `VAR`     |
//!
//! `def` / `alt` / `msg` are themselves expanded, so `${A:-${B:-x}}` works.
//! They are only evaluated when used, so `${SET:-${OTHER:?msg}}` never fails.
//! Backslashes are only special in front of `$`; elsewhere they are kept.
//! Anything that does not parse as one of the above is kept verbatim,
//! including the deliberately unsupported forms like `${VAR:=x}`, `${#VAR}`
//! and `$(cmd)` (see the README for the reasons). `$(cmd)` must never run
//! anything.

/// A failed `${VAR?msg}` / `${VAR:?msg}` check.
#[derive(Debug, PartialEq, Eq)]
pub struct Unset {
    /// The variable that was required.
    pub name: String,
    pub message: String,
    /// Index of the `.env` variable whose value contains the check; filled
    /// in by the caller.
    pub origin: Option<usize>,
}

/// Resolves a variable name to its value (`None` if unset).
pub type Lookup<'a> = dyn FnMut(&str) -> Result<Option<String>, Unset> + 'a;

/// Expands `value`, resolving variable names through `lookup`.
pub fn expand(value: &str, lookup: &mut Lookup<'_>) -> Result<String, Unset> {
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
                if let Some(s) = braced(&value[i + 2..close], lookup)? {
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
            if let Some(v) = lookup(&value[start..end])? {
                out.push_str(&v);
            }
            i = end;
        } else {
            out.push('$');
            i += 1;
        }
    }
    Ok(out)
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

/// Evaluates the inside of `${...}`; `Ok(None)` if it is not valid syntax.
fn braced(inner: &str, lookup: &mut Lookup<'_>) -> Result<Option<String>, Unset> {
    let name_len = inner
        .bytes()
        .position(|c| !(c.is_ascii_alphanumeric() || c == b'_' || c == b'.'))
        .unwrap_or(inner.len());
    if name_len == 0 {
        return Ok(None);
    }
    let (name, rest) = inner.split_at(name_len);
    let (colon, rest) = match rest.strip_prefix(':') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let val = lookup(name)?;
    let set = if colon {
        val.as_deref().is_some_and(|v| !v.is_empty())
    } else {
        val.is_some()
    };

    let result = if rest.is_empty() && !colon {
        val.unwrap_or_default()
    } else if let Some(def) = rest.strip_prefix('-') {
        if set {
            val.unwrap_or_default()
        } else {
            expand(def, lookup)?
        }
    } else if let Some(alt) = rest.strip_prefix('+') {
        if set {
            expand(alt, lookup)?
        } else {
            String::new()
        }
    } else if let Some(msg) = rest.strip_prefix('?') {
        if set {
            val.unwrap_or_default()
        } else {
            let mut message = expand(msg, lookup)?;
            if message.is_empty() {
                message = if colon { "not set or empty" } else { "not set" }.to_owned();
            }
            return Err(Unset {
                name: name.to_owned(),
                message,
                origin: None,
            });
        }
    } else {
        return Ok(None);
    };
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn try_ex(s: &str) -> Result<String, Unset> {
        let mut look = |n: &str| {
            Ok(match n {
                "A" => Some("alpha".to_owned()),
                "EMPTY" => Some(String::new()),
                "a.b" => Some("dotted".to_owned()),
                _ => None,
            })
        };
        expand(s, &mut look)
    }

    fn ex(s: &str) -> String {
        try_ex(s).unwrap()
    }

    fn err(s: &str) -> (String, String) {
        let e = try_ex(s).unwrap_err();
        (e.name, e.message)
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
    fn required() {
        assert_eq!(ex("${A:?msg}"), "alpha");
        assert_eq!(ex("${A?msg}"), "alpha");
        assert_eq!(ex("${EMPTY?msg}"), "");
        assert_eq!(err("${EMPTY:?msg}"), ("EMPTY".into(), "msg".into()));
        assert_eq!(
            err("x${MISSING?must be set}y"),
            ("MISSING".into(), "must be set".into())
        );
        assert_eq!(
            err("${MISSING:?}"),
            ("MISSING".into(), "not set or empty".into())
        );
        assert_eq!(err("${MISSING?}"), ("MISSING".into(), "not set".into()));
        assert_eq!(
            err("${MISSING?need $A}"),
            ("MISSING".into(), "need alpha".into())
        );
        assert_eq!(
            err("${MISSING:-${NOPE:?inner}}"),
            ("NOPE".into(), "inner".into())
        );
        assert_eq!(
            err("$A ${MISSING:?first} ${NOPE:?second}"),
            ("MISSING".into(), "first".into())
        );
        // Not evaluated when not needed.
        assert_eq!(ex("${A:-${MISSING:?unused}}"), "alpha");
        assert_eq!(ex("${MISSING:+${NOPE:?unused}}"), "");
    }

    #[test]
    fn unsupported_forms_are_kept() {
        for s in [
            "${A:=x}",
            "${A=x}",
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
        assert_eq!(ex("ünï$A✓"), "ünïalpha✓");
    }
}
