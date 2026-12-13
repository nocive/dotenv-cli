//! `$VAR` / `${VAR}` interpolation in `.env` values.

mod common;
use common::Dir;

fn eval(content: &str, name: &str) -> String {
    Dir::new(&[(".env", content)]).print(&[], name)
}

#[test]
fn references() {
    let d = Dir::new(&[(
        ".env",
        "A=alpha\n\
         BRACED=${A}\n\
         BARE=$A\n\
         MIXED=x-$A-${A}x\n\
         GREEDY=$Ax\n\
         UNSET=[$DOTENV_TEST_UNSET]\n\
         DOTTED_REF=${a.b}\n\
         a.b=dotted\n",
    )]);
    assert_eq!(d.print(&[], "BRACED"), "alpha");
    assert_eq!(d.print(&[], "BARE"), "alpha");
    assert_eq!(d.print(&[], "MIXED"), "x-alpha-alphax");
    assert_eq!(d.print(&[], "GREEDY"), "");
    assert_eq!(d.print(&[], "UNSET"), "[]");
    assert_eq!(d.print(&[], "DOTTED_REF"), "dotted");
}

#[test]
fn defaults_and_alternates() {
    let d = Dir::new(&[(
        ".env",
        "SET=value\n\
         EMPTY=\n\
         D1=${UNSET_VAR:-def}\n\
         D2=${EMPTY:-def}\n\
         D3=${SET:-def}\n\
         D4=${UNSET_VAR-def}\n\
         D5=${EMPTY-def}\n\
         D6=${SET-def}\n\
         A1=${SET:+alt}\n\
         A2=${EMPTY:+alt}\n\
         A3=${UNSET_VAR:+alt}\n\
         A4=${SET+alt}\n\
         A5=${EMPTY+alt}\n\
         A6=${UNSET_VAR+alt}\n\
         NESTED=${UNSET_VAR:-${ALSO_UNSET:-deep}}\n\
         NESTED_REF=${UNSET_VAR:-$SET}\n\
         EMPTY_DEFAULT=[${UNSET_VAR:-}]\n\
         SPACES=${UNSET_VAR:-with spaces}\n",
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("D1"), "def");
    assert_eq!(p("D2"), "def");
    assert_eq!(p("D3"), "value");
    assert_eq!(p("D4"), "def");
    assert_eq!(p("D5"), "");
    assert_eq!(p("D6"), "value");
    assert_eq!(p("A1"), "alt");
    assert_eq!(p("A2"), "");
    assert_eq!(p("A3"), "");
    assert_eq!(p("A4"), "alt");
    assert_eq!(p("A5"), "alt");
    assert_eq!(p("A6"), "");
    assert_eq!(p("NESTED"), "deep");
    assert_eq!(p("NESTED_REF"), "value");
    assert_eq!(p("EMPTY_DEFAULT"), "[]");
    assert_eq!(p("SPACES"), "with spaces");
}

#[test]
fn text_that_is_not_a_reference_is_kept() {
    assert_eq!(eval("A=costs 5$\n", "A"), "costs 5$");
    assert_eq!(eval("A=$\n", "A"), "$");
    assert_eq!(eval("A=$1 $@ $-\n", "A"), "$1 $@ $-");
    assert_eq!(eval("A=${unclosed\n", "A"), "${unclosed");
    assert_eq!(eval("A=${}\n", "A"), "${}");
    assert_eq!(eval("A=${X?error}\n", "A"), "${X?error}");
    assert_eq!(eval("A=c:\\path\\to\n", "A"), "c:\\path\\to");
}

#[test]
fn escaped_dollar_is_literal() {
    let d = Dir::new(&[(".env", "X=x\nA=\\$X\nB=\\${X}\nC=\"\\$X and $X\"\n")]);
    assert_eq!(d.print(&[], "A"), "$X");
    assert_eq!(d.print(&[], "B"), "${X}");
    assert_eq!(d.print(&[], "C"), "$X and x");
}

#[test]
fn quoting_controls_interpolation() {
    let d = Dir::new(&[(
        ".env",
        "X=x\nUNQUOTED=$X\nDOUBLE=\"$X\"\nBACK=`$X`\nSINGLE='$X ${X} \\$X'\n",
    )]);
    assert_eq!(d.print(&[], "UNQUOTED"), "x");
    assert_eq!(d.print(&[], "DOUBLE"), "x");
    assert_eq!(d.print(&[], "BACK"), "x");
    assert_eq!(d.print(&[], "SINGLE"), "$X ${X} \\$X");
}

#[test]
fn references_resolve_in_any_order_and_across_files() {
    let d = Dir::new(&[
        (
            "a.env",
            "URL=http://${HOST}:${PORT}/${NAME}\nHOST=localhost\nCHAIN1=$CHAIN2\nCHAIN2=$CHAIN3\n",
        ),
        ("b.env", "PORT=8080\nNAME=${HOST}-app\nCHAIN3=end\n"),
    ]);
    let args = ["-e", "a.env", "-e", "b.env"];
    assert_eq!(d.print(&args, "URL"), "http://localhost:8080/localhost-app");
    assert_eq!(d.print(&args, "CHAIN1"), "end");
}

#[test]
fn references_see_the_winning_value() {
    let d = Dir::new(&[
        ("a.env", "HOST=a-host\nURL=//$HOST\n"),
        ("b.env", "HOST=b-host\n"),
    ]);
    let args = ["-e", "a.env", "-e", "b.env"];
    assert_eq!(d.print(&args, "URL"), "//a-host");
    assert_eq!(
        d.print_env(&args, "URL", &[("HOST", "env-host")]),
        "//env-host"
    );
    assert_eq!(
        d.print(&["-o", "-e", "a.env", "-e", "b.env"], "URL"),
        "//b-host"
    );
    assert_eq!(
        d.print_env(
            &["-o", "-e", "a.env", "-e", "b.env"],
            "URL",
            &[("HOST", "env-host")]
        ),
        "//b-host"
    );
    assert_eq!(
        d.print(&["-v", "HOST=cli-host", "-e", "a.env"], "URL"),
        "//cli-host"
    );
}

#[test]
fn inherited_and_cli_values_are_never_interpolated() {
    let d = Dir::new(&[(".env", "X=x\nREF=$INHERITED\n")]);
    assert_eq!(d.print_env(&[], "INHERITED", &[("INHERITED", "$X")]), "$X");
    assert_eq!(d.print_env(&[], "REF", &[("INHERITED", "$X")]), "$X");
    assert_eq!(d.print(&["-v", "CLI=$X"], "CLI"), "$X");
}

#[test]
fn substituted_values_are_not_interpolated_again() {
    let d = Dir::new(&[(".env", "X=x\nLITERAL='$X'\nREF=$LITERAL\n")]);
    assert_eq!(d.print(&[], "REF"), "$X");
}

#[test]
fn self_reference_uses_the_inherited_value() {
    let d = Dir::new(&[(".env", "LIST=extra:$LIST\nLEVEL=${LEVEL-info}\n")]);
    assert_eq!(
        d.print_env(&["-o"], "LIST", &[("LIST", "inherited")]),
        "extra:inherited"
    );
    assert_eq!(d.print(&[], "LIST"), "extra:");
    assert_eq!(d.print(&[], "LEVEL"), "info");
    assert_eq!(
        d.print_env(&["-o"], "LEVEL", &[("LEVEL", "debug")]),
        "debug"
    );
}

#[test]
fn reference_cycles_terminate() {
    let d = Dir::new(&[(".env", "A=a$B\nB=b$C\nC=c$A\n")]);
    assert_eq!(d.print(&[], "A"), "abc");
    assert_eq!(d.print(&[], "B"), "bca");
    let d = Dir::new(&[(".env", "A=$B\nB=$A\n")]);
    assert_eq!(
        d.print_env(&["-o"], "A", &[("A", "inherited")]),
        "inherited"
    );
}

#[test]
fn multiline_values_are_interpolated() {
    assert_eq!(
        eval("X=x\nA=\"line $X\nline ${X}\"\n", "A"),
        "line x\nline x"
    );
}

#[test]
fn no_expand_keeps_values_raw() {
    let d = Dir::new(&[(".env", "X=x\nA=$X ${X:-d} \\$X\n")]);
    assert_eq!(d.print(&["--no-expand"], "A"), "$X ${X:-d} \\$X");
}

#[test]
fn nested_references_in_defaults_and_alternates() {
    let d = Dir::new(&[(
        ".env",
        "A=alpha\n\
         B=beta\n\
         ALT_REF=${A:+[${B}]}\n\
         ALT_MIXED=${A:+x-$B-${UNSET_VAR:-y}}\n\
         ALT_UNSET=[${UNSET_VAR:+${B}}]\n\
         DEF_MIXED=${UNSET_VAR:-$A/${B}}\n\
         DEF_BRACES=${UNSET_VAR:-{x}}\n\
         DEF_FORWARD=${UNSET_VAR:-$LATER}\n\
         LATER=later\n",
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("ALT_REF"), "[beta]");
    assert_eq!(p("ALT_MIXED"), "x-beta-y");
    assert_eq!(p("ALT_UNSET"), "[]");
    assert_eq!(p("DEF_MIXED"), "alpha/beta");
    assert_eq!(p("DEF_BRACES"), "{x}");
    assert_eq!(p("DEF_FORWARD"), "later");
}

#[test]
fn variable_names() {
    let d = Dir::new(&[(
        ".env",
        "a=lower\n\
         a.b=dotted\n\
         _U=under\n\
         V1=digit\n\
         BARE_DOT=$a.b\n\
         BRACED_DOT=${a.b}\n\
         UNDERSCORE=$_U/${_U}\n\
         DIGITS=$V1/${V1}\n\
         ADJACENT=$a$_U${V1}${a}\n\
         DASH=$a-x\n",
    )]);
    let p = |n| d.print(&[], n);
    // Bare references stop at the first character that can't be in a name.
    assert_eq!(p("BARE_DOT"), "lower.b");
    assert_eq!(p("BRACED_DOT"), "dotted");
    assert_eq!(p("UNDERSCORE"), "under/under");
    assert_eq!(p("DIGITS"), "digit/digit");
    assert_eq!(p("ADJACENT"), "lowerunderdigitlower");
    assert_eq!(p("DASH"), "lower-x");
}

#[test]
fn backslashes_before_dollar() {
    let d = Dir::new(&[(
        ".env",
        r#"X=x
ONE=\$X
TWO=\\$X
THREE=\\\$X
FOUR=\\\\$X
BRACED=\\${X}
QUOTED="\\$X"
"#,
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("ONE"), "$X");
    assert_eq!(p("TWO"), r"\x");
    assert_eq!(p("THREE"), r"\$X");
    assert_eq!(p("FOUR"), r"\\x");
    assert_eq!(p("BRACED"), r"\x");
    assert_eq!(p("QUOTED"), r"\x");
}

#[test]
fn backslashes_elsewhere_are_kept() {
    let d = Dir::new(&[(
        ".env",
        r#"X=x
WIN=C:\Users\$X\dir
UNC=\\server\share\$X
TRAILING=end\\
DOUBLE="a\\b\tc"
"#,
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("WIN"), r"C:\Users$X\dir");
    assert_eq!(p("UNC"), r"\\server\share$X");
    assert_eq!(p("TRAILING"), r"end\\");
    assert_eq!(p("DOUBLE"), r"a\\b\tc");
}

#[test]
fn unsupported_forms_are_kept_verbatim() {
    let d = Dir::new(&[(
        ".env",
        "A=alpha\n\
         ASSIGN=${A:=x}\n\
         ASSIGN_UNSET=${UNSET_VAR:=x}\n\
         ERROR=${UNSET_VAR:?must be set}\n\
         LENGTH=\"${#A}\"\n\
         SUBSTR=${A:1:2}\n\
         REPLACE=${A/a/b}\n\
         COMMAND=$(echo injected)\n\
         ARITH=$((1+2))\n",
    )]);
    let p = |n| d.print(&[], n);
    assert_eq!(p("ASSIGN"), "${A:=x}");
    assert_eq!(p("ASSIGN_UNSET"), "${UNSET_VAR:=x}");
    // `:=` does not define the variable either.
    assert_eq!(p("UNSET_VAR"), "");
    assert_eq!(p("ERROR"), "${UNSET_VAR:?must be set}");
    assert_eq!(p("LENGTH"), "${#A}");
    assert_eq!(p("SUBSTR"), "${A:1:2}");
    assert_eq!(p("REPLACE"), "${A/a/b}");
    assert_eq!(p("COMMAND"), "$(echo injected)");
    assert_eq!(p("ARITH"), "$((1+2))");
}

#[test]
fn references_to_cascaded_values() {
    let d = Dir::new(&[
        (".env", "HOST=base-host\nURL=//$HOST/${ENV_NAME:-none}\n"),
        (".env.prod", "HOST=prod-host\nENV_NAME=prod\n"),
    ]);
    assert_eq!(d.print(&["-c", "prod"], "URL"), "//prod-host/prod");
    assert_eq!(d.print(&["-c"], "URL"), "//base-host/none");
}

#[test]
fn reference_to_an_unset_variable_with_dollar_in_its_default() {
    assert_eq!(eval("A=${UNSET_VAR:-\\$literal}\n", "A"), "$literal");
    assert_eq!(eval("A=${UNSET_VAR:-cost: 5$}\n", "A"), "cost: 5$");
}
