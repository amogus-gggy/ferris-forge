use super::*;
use std::sync::LazyLock;
#[path = "../plugins/rust_literals.rs"]
mod rust_literals;

fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn closer(c: char) -> Option<char> {
    Some(match c {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '"' => '"',
        '\'' => '\'',
        _ => return None,
    })
}

fn in_literal(src: &str, at: usize) -> bool {
    static TOKENS: LazyLock<regex::Regex> =
        LazyLock::new(|| rust_literals::lexer(r#"(?s:/\*.*\z)|"(?:\\.|[^"\\])*\z"#));
    rust_literals::tokens(&TOKENS, src)
        .take_while(|(start, _)| *start < at)
        .any(|(start, t)| {
            let end = start + t.len();
            end > at
                || (end == at && (t.starts_with("//") || t.starts_with("/*") && !t.ends_with("*/")))
        })
}

// Let TextEdit handle the edits, including its normal undo and cursor updates.
fn expand(
    event: &Event,
    src: &str,
    range: text::CCursorRange,
    indent: usize,
) -> Option<Vec<Event>> {
    let typed = match event {
        Event::Text(s) if s.len() == 1 && "()[]{}\"'".contains(s) => Some(s.as_bytes()[0] as char),
        Event::Key {
            key: Key::Backspace | Key::Enter,
            pressed: true,
            modifiers,
            ..
        } if modifiers.is_none() => None,
        _ => return None,
    };
    let [lo, hi] = range.sorted();
    let byte = |n| src.char_indices().nth(n).map_or(src.len(), |(i, _)| i);
    let start = byte(lo.index);
    let end = if lo.index == hi.index {
        start
    } else {
        byte(hi.index)
    };
    let left = &src[..start];
    let right = &src[end..];
    let prev = left.chars().next_back();
    let next = right.chars().next();
    if let Some(c) = typed {
        if start != end {
            let close = closer(c)?;
            return Some(vec![Event::Text(format!("{c}{}{close}", &src[start..end]))]);
        }
        let escaped = left.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1;
        if next == Some(c) && ")]}\"'".contains(c) && !escaped {
            if c == '"' && !in_literal(src, start) {
                return None;
            }
            return Some(vec![key(Key::ArrowRight)]);
        }
        let close = closer(c)?;
        // Plain apostrophes may introduce lifetimes and labels.
        if (c == '\'' && prev != Some('b') && !left.trim_end().ends_with('='))
            || escaped
            || next.is_some_and(|n| n.is_alphanumeric() || n == '_')
            || in_literal(src, start)
        {
            return None;
        }
        let hashes = left.bytes().rev().take_while(|b| *b == b'#').count();
        let suffix = if c == '"' && left.trim_end_matches('#').ends_with('r') {
            hashes
        } else {
            0
        };
        let mut events = vec![Event::Text(format!("{c}{close}{}", "#".repeat(suffix)))];
        events.extend((0..=suffix).map(|_| key(Key::ArrowLeft)));
        return Some(events);
    }
    if start != end || closer(prev?) != next || next.is_none() {
        return None;
    }
    if matches!(
        event,
        Event::Key {
            key: Key::Backspace,
            ..
        }
    ) {
        return Some(vec![key(Key::Delete), key(Key::Backspace)]);
    }
    if prev != Some('{') || in_literal(src, start) {
        return None;
    }
    let line = left.rsplit('\n').next()?;
    let base = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    Some(vec![
        Event::Text(format!("\n{base}{}\n{base}", " ".repeat(indent))),
        key(Key::ArrowUp),
        key(Key::End),
    ])
}

pub fn prepare(ui: &Ui, id: Id, src: &str, indent: usize) -> Option<Vec<Event>> {
    if !ui.memory(|m| m.has_focus(id)) {
        return None;
    }
    let range = TextEdit::load_state(ui.ctx(), id)?.cursor.char_range()?;
    ui.input_mut(|input| {
        for (i, event) in input.events.iter().enumerate() {
            if let Some(replacement) = expand(event, src, range, indent) {
                let original = input.events.clone();
                input.events.splice(i..=i, replacement);
                return Some(original);
            }
            if matches!(
                event,
                Event::Text(_)
                    | Event::Paste(_)
                    | Event::Cut
                    | Event::Ime(_)
                    | Event::PointerButton { pressed: true, .. }
            ) {
                break;
            }
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(src: &str, at: usize, event: Event) -> (String, usize) {
        let ctx = Context::default();
        let mut s = src.to_string();
        let mut pos = 0;
        for i in 0..2 {
            let mut input = RawInput::default();
            if i == 1 {
                input.events.push(event.clone());
            }
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    let id = Id::new("rust");
                    let _ = prepare(ui, id, &s, 4);
                    let mut out = TextEdit::multiline(&mut s).id(id).code_editor().show(ui);
                    if i == 0 {
                        out.response.request_focus();
                        out.state
                            .cursor
                            .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(at))));
                        out.state.store(ctx, id);
                    } else {
                        pos = out.cursor_range.unwrap().primary.ccursor.index;
                    }
                });
            });
        }
        (s, pos)
    }
    #[test]
    fn pairs_and_cursor() {
        for (c, pair) in [("{", "{}"), ("(", "()"), ("[", "[]"), ("\"", "\"\"")] {
            assert_eq!(edit("", 0, Event::Text(c.into())), (pair.into(), 1));
        }
        assert_eq!(edit("{}", 1, Event::Text("}".into())), ("{}".into(), 2));
        assert_eq!(edit("{}", 1, key(Key::Backspace)), ("".into(), 0));
        assert_eq!(
            edit("    {}", 5, key(Key::Enter)),
            ("    {\n        \n    }".into(), 14)
        );
        assert_eq!(edit("я ", 2, Event::Text("(".into())), ("я ()".into(), 3));
    }
    #[test]
    fn wraps_selection() {
        let range = text::CCursorRange::two(text::CCursor::new(1), text::CCursor::new(4));
        let events = expand(&Event::Text("(".into()), " x+y ", range, 4).unwrap();
        assert_eq!(events, vec![Event::Text("(x+y)".into())]);
    }
    #[test]
    fn respects_rust_literals_and_paste() {
        assert_eq!(
            edit("let c = ", 8, Event::Text("'".into())),
            ("let c = ''".into(), 9)
        );
        assert_eq!(edit("&", 1, Event::Text("'".into())).0, "&'");
        assert_eq!(edit("// ", 3, Event::Text("{".into())).0, "// {");
        assert_eq!(edit("\"\"", 1, Event::Text("[".into())).0, "\"[\"");
        assert_eq!(edit("", 0, Event::Paste("{".into())).0, "{");
        assert_eq!(edit("r#", 2, Event::Text("\"".into())).0, "r#\"\"#");
    }
}
