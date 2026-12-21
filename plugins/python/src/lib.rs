use forge_plugin::*;
use std::sync::LazyLock;
export!(
    r#"{
 "name":"Python",
 "extensions":["py","pyw","pyi"],
 "language":"python",
 "server":["python","-m","pylsp"],
 "server_paths":{"PYTHONPATH":"python-lsp"},
 "symbols":["def","class"],
 "commands":[
   ["Run Python","python","-u","{file}"],
   ["Check Python","python","-m","py_compile","{file}"],
   ["Test file","python","-m","unittest","{file}"],
   ["Discover tests","python","-m","unittest","discover","-v"],
   ["Test by name","python","-m","unittest","-v","{test}"]
 ]
}"#,
    highlight
);

fn highlight(_: &str, s: &str, emit: &mut dyn FnMut(usize, usize, u32)) {
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r#"(?x)
        \#[^\n]* | (?i:fr|rf|br|rb|r|f|u|b)?
        (?:"""(?s:.*?)"""|'''(?s:.*?)'''|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')
        | @[\w.]+ | \b(?:0[xX][\da-fA-F_]+|\d[\d_]*(?:\.[\d_]*)?(?:[eE][+-]?\d+)?j?)
        | [\p{XID_Start}_]\p{XID_Continue}* "#,
        )
        .unwrap()
    });
    let mut declaration = false;
    for m in TOKENS.find_iter(s) {
        let word = m.as_str();
        let color = match word {
            "False" | "None" | "True" | "self" | "cls" => SYMBOL,
            "and" | "as" | "assert" | "async" | "await" | "break" | "class" | "continue"
            | "def" | "del" | "elif" | "else" | "except" | "finally" | "for" | "from"
            | "global" | "if" | "import" | "in" | "is" | "lambda" | "nonlocal" | "not" | "or"
            | "pass" | "raise" | "return" | "try" | "while" | "with" | "yield" | "match"
            | "case" => KEYWORD,
            _ if word.starts_with('#') => COMMENT,
            _ if word.starts_with('@') => DECORATOR,
            _ if word.contains(['\'', '"']) => STRING,
            _ if word.as_bytes()[0].is_ascii_digit() => NUMBER,
            _ if declaration || s[m.end()..].starts_with('(') => FUNCTION,
            _ => 0,
        };
        declaration = matches!(word, "class" | "def");
        if color != 0 {
            emit(m.start(), m.end(), color)
        }
    }
}

actions!(finish_line);
fn finish_line(mut doc: Document) -> Action {
    if !doc.text.is_empty() && !doc.text.ends_with('\n') {
        doc.text.push('\n');
    }
    Action::Replace(doc.text)
}
