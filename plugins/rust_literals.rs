//! Shared Rust literal boundaries for the syntax and bracket plugins.
use regex::Regex;

pub fn lexer(other: &str) -> Regex {
    let literals =
        r##"//[^\n]*|(?s:/\*.*?\*/)|\b[bc]?r#*"|[bc]?"(?:\\(?s:.)|[^"\\])*"|'(?:\\.|[^'\\\n])'"##;
    Regex::new(&format!("{literals}|{other}")).unwrap()
}

pub fn tokens<'a>(lexer: &'a Regex, src: &'a str) -> impl Iterator<Item = (usize, &'a str)> {
    let mut offset = 0;
    std::iter::from_fn(move || {
        let token = lexer.find_at(src, offset)?;
        offset = token.end();
        let opener = token.as_str();
        if let Some(suffix) = opener.strip_suffix('"').and_then(|s| {
            s.strip_prefix("br")
                .or_else(|| s.strip_prefix("cr"))
                .or_else(|| s.strip_prefix('r'))
        }) {
            // Backslashes have no special meaning. Match the opening count of '#'
            // immediately after a quote, including the zero-hash form.
            let hashes = suffix.len();
            let rest = &src[offset..];
            offset += rest
                .match_indices('"')
                .find(|(i, _)| rest[i + 1..].starts_with(suffix))
                .map_or(rest.len(), |(i, _)| i + 1 + hashes);
        }
        Some((token.start(), &src[token.start()..offset]))
    })
}
