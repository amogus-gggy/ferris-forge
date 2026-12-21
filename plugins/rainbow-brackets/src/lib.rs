#[path = "../../rust_literals.rs"]
mod rust_literals;
use forge_plugin::*;
use std::sync::LazyLock;
export!(
    r#"{"name":"Rainbow Brackets","actions":[["Count colored brackets","count"]],"extensions":["rs","py","pyw","pyi","toml","json","js","ts","c","cpp","h"]}"#,
    highlight
);
fn highlight(ext: &str, s: &str, emit: &mut dyn FnMut(usize, usize, u32)) {
    static C: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r##"//[^\n]*|(?s:/\*.*?\*/)|r#"(?s:.*?)"#|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\\n])'|[(){}\[\]]"##).unwrap()
    });
    static PY: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r##"#[^\n]*|"""(?s:.*?)"""|'''(?s:.*?)'''|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|[(){}\[\]]"##).unwrap()
    });
    static RUST: LazyLock<regex::Regex> = LazyLock::new(|| rust_literals::lexer(r"[(){}\[\]]"));
    let mut stack = Vec::new();
    let mut bracket = |start: usize, word: &str| {
        let depth = stack.len();
        let level = match word {
            "(" => {
                stack.push(")");
                depth
            }
            "{" => {
                stack.push("}");
                depth
            }
            "[" => {
                stack.push("]");
                depth
            }
            close if stack.last() == Some(&close) => {
                stack.pop();
                depth - 1
            }
            _ => return,
        };
        emit(start, start + 1, BRACKET + (level % 6) as u32);
    };
    if ext.eq_ignore_ascii_case("rs") {
        for (start, token) in rust_literals::tokens(&RUST, s) {
            bracket(start, token)
        }
    } else {
        let tokens = if matches!(ext, "py" | "pyi" | "pyw" | "toml") {
            &*PY
        } else {
            &*C
        };
        for m in tokens.find_iter(s) {
            bracket(m.start(), m.as_str())
        }
    }
}

actions!(count);
fn count(doc: Document) -> Action {
    let mut total = 0;
    highlight(&doc.extension, &doc.text, &mut |_, _, _| total += 1);
    Action::Message(format!("{total} colored brackets"))
}
