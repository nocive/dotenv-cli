//! The `.env` file format, checked through the binary.

mod common;
use common::{json_document, Dir, JSON_PAYLOAD};

fn value(content: &str, name: &str) -> String {
    Dir::new(&[(".env", content)]).print(&["--no-expand"], name)
}

#[test]
fn assignments() {
    let d = Dir::new(&[(
        ".env",
        "PLAIN=value\n\
         SPACED = around equals \n\
         \tTABBED\t=\ttabs\t\n\
         export EXPORTED=yes\n\
         export   EXPORTED_SPACES=yes\n\
         COLON: yaml style\n\
         dotted.key-name_1=ok\n\
         lower=case\n",
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("PLAIN"), "value");
    assert_eq!(p("SPACED"), "around equals");
    assert_eq!(p("TABBED"), "tabs");
    assert_eq!(p("EXPORTED"), "yes");
    assert_eq!(p("EXPORTED_SPACES"), "yes");
    assert_eq!(p("COLON"), "yaml style");
    assert_eq!(p("dotted.key-name_1"), "ok");
    assert_eq!(p("lower"), "case");
    assert_eq!(p("export"), "");
}

#[test]
fn a_key_named_export() {
    assert_eq!(value("export = 1\n", "export"), "1");
    assert_eq!(value("export=2\n", "export"), "2");
}

#[test]
fn empty_values() {
    let d = Dir::new(&[(
        ".env",
        "EMPTY=\nBLANK=   \nCOMMENT_ONLY= # nothing\nQUOTED=\"\"\nSINGLE=''\n",
    )]);
    for name in ["EMPTY", "BLANK", "COMMENT_ONLY", "QUOTED", "SINGLE"] {
        assert_eq!(d.print(&[], name), "", "{name}");
    }
    // Defined-but-empty variables are set (they win over later files).
    let d = Dir::new(&[("a.env", "A=\n"), ("b.env", "A=b\n")]);
    assert_eq!(d.print(&["-e", "a.env", "-e", "b.env"], "A"), "");
}

#[test]
fn comments_and_ignored_lines() {
    let d = Dir::new(&[(
        ".env",
        "# full line comment\n\
         \x20  # indented comment\n\
         \n\
         A=1 # trailing comment\n\
         B=2#no space needed\n\
         C=#all comment\n\
         just some words\n\
         =no key\n\
         NO_SEPARATOR\n\
         D=4\n",
    )]);
    assert_eq!(d.print(&[], "A"), "1");
    assert_eq!(d.print(&[], "B"), "2");
    assert_eq!(d.print(&[], "C"), "");
    assert_eq!(d.print(&[], "D"), "4");
    assert_eq!(d.print(&[], "NO_SEPARATOR"), "");
}

#[test]
fn double_quotes() {
    assert_eq!(value("A=\"  keeps spaces  \"\n", "A"), "  keeps spaces  ");
    assert_eq!(value("A=\"has # hash\" # comment\n", "A"), "has # hash");
    assert_eq!(
        value("A=\"has 'single' and `back`\"\n", "A"),
        "has 'single' and `back`"
    );
    assert_eq!(value("A=\"line1\\nline2\"\n", "A"), "line1\nline2");
    assert_eq!(value("A=\"cr\\rhere\"\n", "A"), "cr\rhere");
    assert_eq!(value("A=\"tab\\tstays\"\n", "A"), "tab\\tstays");
    assert_eq!(
        value("A=\"escaped \\\"quote\\\"\"\n", "A"),
        "escaped \"quote\""
    );
    assert_eq!(value("A=   \"after spaces\"\n", "A"), "after spaces");
}

#[test]
fn single_quotes() {
    assert_eq!(value("A='  keeps spaces  '\n", "A"), "  keeps spaces  ");
    assert_eq!(value("A='has # hash' # comment\n", "A"), "has # hash");
    assert_eq!(value("A='no \\n escapes'\n", "A"), "no \\n escapes");
    assert_eq!(value("A='has \"double\"'\n", "A"), "has \"double\"");
}

#[test]
fn backticks() {
    assert_eq!(
        value("A=`has 'single' and \"double\"`\n", "A"),
        "has 'single' and \"double\""
    );
    assert_eq!(value("A=`no \\n escapes`\n", "A"), "no \\n escapes");
}

#[test]
fn multiline_values() {
    let d = Dir::new(&[(
        ".env",
        "DOUBLE=\"first\nsecond\n  third\"\n\
         SINGLE='a\nb'\n\
         BACK=`x\ny`\n\
         KEY=\"-----BEGIN KEY-----\nabc\n-----END KEY-----\"\n\
         AFTER=after\n",
    )]);
    assert_eq!(d.print(&[], "DOUBLE"), "first\nsecond\n  third");
    assert_eq!(d.print(&[], "SINGLE"), "a\nb");
    assert_eq!(d.print(&[], "BACK"), "x\ny");
    assert_eq!(
        d.print(&[], "KEY"),
        "-----BEGIN KEY-----\nabc\n-----END KEY-----"
    );
    assert_eq!(d.print(&[], "AFTER"), "after");
}

#[test]
fn unterminated_quote_is_a_plain_value() {
    let d = Dir::new(&[(".env", "A=\"not closed # comment\nB=2\n")]);
    assert_eq!(d.print(&[], "A"), "\"not closed");
    assert_eq!(d.print(&[], "B"), "2");
}

#[test]
fn quotes_inside_unquoted_values_are_kept() {
    assert_eq!(value("A=it's\n", "A"), "it's");
    assert_eq!(value("A=say \"hi\"\n", "A"), "say \"hi\"");
}

#[test]
fn line_endings() {
    let d = Dir::new(&[(".env", "A=1\r\nB=\"x\r\ny\"\r\nC=3\rD=4")]);
    assert_eq!(d.print(&[], "A"), "1");
    assert_eq!(d.print(&[], "B"), "x\ny");
    assert_eq!(d.print(&[], "C"), "3");
    assert_eq!(d.print(&[], "D"), "4");
}

#[test]
fn byte_order_mark_is_ignored() {
    let d = Dir::new(&[(".env", "\u{feff}FIRST=1\nSECOND=2\n")]);
    assert_eq!(d.print(&[], "FIRST"), "1");
    assert_eq!(d.print(&[], "SECOND"), "2");
}

#[test]
fn unicode_values() {
    assert_eq!(value("A=héllo wörld ✓ 日本\n", "A"), "héllo wörld ✓ 日本");
    assert_eq!(value("A=\"émoji 🎉\"\n", "A"), "émoji 🎉");
}

#[test]
fn file_without_trailing_newline() {
    assert_eq!(value("A=1\nB=last", "B"), "last");
    assert_eq!(value("A=\"last\"", "A"), "last");
}

#[test]
fn trailing_backslash_in_quotes_does_not_swallow_following_lines() {
    let d = Dir::new(&[(
        ".env",
        "DOUBLE=\"C:\\\\dir\\\\\"\nSINGLE='end\\'\nBACK=`x\\`\nAFTER=still here\n",
    )]);
    assert_eq!(d.print(&[], "DOUBLE"), r"C:\dir\");
    assert_eq!(d.print(&[], "SINGLE"), r"end\");
    assert_eq!(d.print(&[], "BACK"), r"x\");
    assert_eq!(d.print(&[], "AFTER"), "still here");
}

#[test]
fn multiline_json_in_single_quotes() {
    let d = Dir::new(&[(
        ".env",
        &format!("BEFORE=1\nJSON='{JSON_PAYLOAD}' # comment\nAFTER=2\n"),
    )]);
    assert_eq!(d.print(&[], "JSON"), JSON_PAYLOAD);
    assert_eq!(d.print(&[], "BEFORE"), "1");
    assert_eq!(d.print(&[], "AFTER"), "2");
}

#[test]
fn large_multiline_json() {
    // About 1 MB over 84,000 lines: parsing has no size limit of its own.
    let json = json_document(14_000);
    assert!(json.len() > 1_000_000);
    let d = Dir::new(&[(".env", &format!("JSON='{json}'\nAFTER=after\n"))]);
    assert_eq!(d.print(&[], "JSON"), json);
    assert_eq!(d.print(&[], "AFTER"), "after");
}

#[test]
fn double_quote_escapes() {
    let d = Dir::new(&[(
        ".env",
        r#"QUOTE="say \"hi\""
BACKSLASH="a\\b"
LITERAL_N="a\\nb"
JSON="{\"key\": \"value\"}"
"#,
    )]);
    assert_eq!(d.print(&[], "QUOTE"), r#"say "hi""#);
    assert_eq!(d.print(&[], "BACKSLASH"), r"a\b");
    assert_eq!(d.print(&[], "LITERAL_N"), r"a\nb");
    assert_eq!(d.print(&[], "JSON"), r#"{"key": "value"}"#);
}

#[test]
fn single_quotes_and_backticks_have_no_escapes() {
    let d = Dir::new(&[(".env", "A='it\\'s'\nB=`a\\`\nC=c\n")]);
    assert_eq!(d.print(&[], "A"), r"it\");
    assert_eq!(d.print(&[], "B"), r"a\");
    assert_eq!(d.print(&[], "C"), "c");
}
