use forge_plugin::*;
use std::sync::LazyLock;
export!(
    r#"{"name":"Rainbow Brackets","extensions":["rs","py","pyw","pyi","toml","json","js","ts","c","cpp","h"]}"#,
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
    let tokens = if matches!(ext, "py" | "pyi" | "pyw" | "toml") {
        &*PY
    } else {
        &*C
    };
    let mut stack = Vec::new();
    for m in tokens.find_iter(s) {
        let depth = stack.len();
        let level = match m.as_str() {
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
            _ => continue,
        };
        emit(m.start(), m.end(), BRACKET + (level % 6) as u32);
    }
}
