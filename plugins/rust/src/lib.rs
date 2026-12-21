#[path = "../../rust_literals.rs"]
mod rust_literals;
use forge_plugin::*;
use std::sync::LazyLock;
export!(
    r#"{
 "name":"Rust","extensions":["rs"],"language":"rust","workspace":"cargo",
 "server":["rust-analyzer"],
 "actions":[["Find TODO comments","todos"]],
 "server_env":{"RA_NUM_THREADS":"1"},
 "options":{"numThreads":1,"checkOnSave":false,"cargo":{"extraEnv":{"CARGO_BUILD_JOBS":"1"}}},
 "symbols":["fn","struct","union","trait","enum","impl","mod","type","const","static","macro_rules!"],
 "navigation":[["Parent module","rust-analyzer/parentModule"],["Expand macro","rust-analyzer/expandMacro"],["View HIR","rust-analyzer/viewHir"]],
 "commands":[
   ["cargo run","cargo","run"],
   ["cargo build","cargo","build","--message-format=json"],
   ["cargo check","cargo","check","--message-format=json"],
   ["cargo test","cargo","test","--workspace"],
   ["cargo doc","cargo","doc","--no-deps"],
   ["cargo fmt","cargo","fmt","--all","--","--check"],
   ["cargo clippy","cargo","clippy","--message-format=json"]
 ]
}"#,
    highlight
);
fn highlight(_: &str, s: &str, emit: &mut dyn FnMut(usize, usize, u32)) {
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        rust_literals::lexer(
            r"#!?\[[^\n\]]*\]|'[\p{XID_Start}_]\w*|\b[0-9][\w]*(?:\.\d+)?|[\p{XID_Start}_]\w*!?",
        )
    });
    let mut decl = false;
    for (start, word) in rust_literals::tokens(&TOKENS, s) {
        let end = start + word.len();
        let color = match word {
            "Self" | "Some" | "None" | "Ok" | "Err" => SYMBOL,
            "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn"
            | "else" | "enum" | "extern" | "false" | "fn" | "for" | "gen" | "if" | "impl"
            | "in" | "let" | "loop" | "match" | "mod" | "move" | "mut" | "pub" | "ref"
            | "return" | "self" | "static" | "struct" | "super" | "trait" | "true" | "type"
            | "union" | "unsafe" | "use" | "where" | "while" | "yield" | "str" | "bool"
            | "char" | "usize" | "isize" | "u8" | "u16" | "u32" | "u64" | "u128" | "i8" | "i16"
            | "i32" | "i64" | "i128" | "f32" | "f64" => KEYWORD,
            _ if word.starts_with('/') => COMMENT,
            _ if word.starts_with('#') => DECORATOR,
            _ if word.contains('"') || word.ends_with('\'') => STRING,
            _ if word.starts_with('\'') || word.ends_with('!') => SYMBOL,
            _ if word.as_bytes()[0].is_ascii_digit() => NUMBER,
            _ if decl || s[end..].starts_with('(') => FUNCTION,
            _ => 0,
        };
        decl = word == "fn";
        if color != 0 {
            emit(start, end, color)
        }
    }
}

actions!(todos);
fn todos(doc: Document) -> Action {
    let mut hits = Vec::new();
    highlight("rs", &doc.text, &mut |a, b, color| {
        if color == COMMENT && hits.len() < 1000 {
            let comment = &doc.text[a..b];
            for (offset, _) in comment.match_indices("TODO").take(1000 - hits.len()) {
                let label = comment[offset..]
                    .chars()
                    .take_while(|c| *c != '\n')
                    .take(160)
                    .collect();
                hits.push(((a + offset) as u32, label));
            }
        }
    });
    Action::Locations(hits)
}
