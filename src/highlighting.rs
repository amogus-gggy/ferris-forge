//! One outstanding job per editor. While it runs, edits coalesce in the editor
//! buffer. Only the exact document and plugin generation can use a result.
use super::*;
use std::sync::mpsc::{self, Receiver, Sender};

type Providers = Vec<(String, wasm::Guest)>;

struct Work {
    ext: String,
    text: String,
    generation: u64,
    ctx: Context,
    providers: Providers,
}
struct Answer {
    request: Work,
    spans: Vec<Span>,
    errors: Vec<(String, String)>,
}
struct Worker {
    tx: Sender<Work>,
    rx: Receiver<Answer>,
}
impl Worker {
    fn start() -> Self {
        let (tx, requests) = mpsc::channel::<Work>();
        let (results, rx) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(mut request) = requests.recv() {
                let (spans, errors) = calculate(
                    &request.ext,
                    &request.text,
                    std::mem::take(&mut request.providers),
                );
                let ctx = request.ctx.clone();
                if results
                    .send(Answer {
                        request,
                        spans,
                        errors,
                    })
                    .is_err()
                {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self { tx, rx }
    }
}
#[derive(Default)]
pub(super) struct Syntax {
    worker: Option<Worker>,
    busy: bool,
    answer: Option<Answer>,
    interim: Vec<Span>,
}

fn calculate(ext: &str, text: &str, providers: Providers) -> (Vec<Span>, Vec<(String, String)>) {
    let mut spans = Vec::new();
    let mut errors = Vec::new();
    for (name, guest) in providers {
        let before = spans.len();
        let result = guest
            .lock()
            .map_err(|_| "Plugin stopped".to_owned())
            .and_then(|mut g| g.spans(ext, text, &mut spans));
        if let Err(e) = result {
            spans.truncate(before);
            errors.push((name, e));
        }
    }
    spans.sort_unstable_by_key(|s| s.0);
    (spans, errors)
}

impl Plugins {
    fn providers(&self, ext: &str) -> Providers {
        self.loaded
            .iter()
            .filter(|(_, p)| p.highlights && p.matches(ext))
            .map(|(name, p)| (name.clone(), p.guest.clone()))
            .collect()
    }
    #[cfg(test)]
    pub(super) fn spans(&self, ext: &str, text: &str) -> Vec<Span> {
        let (spans, errors) = calculate(ext, text, self.providers(ext));
        assert!(errors.is_empty(), "{errors:?}");
        spans
    }
    pub fn poll_syntax(&mut self, ext: &str, text: &str) {
        if !self.syntax.busy {
            return;
        }
        let mut answer = match self.syntax.worker.as_ref().unwrap().rx.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return,
            Err(_) => {
                self.syntax = Syntax::default();
                self.cache = None;
                return;
            }
        };
        self.syntax.busy = false;
        // A stale result must also invalidate the plain-text placeholder so
        // the latest revision gets scheduled even if typing has stopped.
        self.cache = None;
        let r = &answer.request;
        if r.ext == ext && r.text == text && r.generation == self.generation {
            self.errors.extend(std::mem::take(&mut answer.errors));
            self.syntax.answer = Some(answer)
        }
    }
    pub fn highlights(&mut self, ctx: &Context, ext: &str, text: &str) -> &[Span] {
        if let Some(a) = self.syntax.answer.as_ref().filter(|a| {
            let r = &a.request;
            r.ext == ext && r.text == text && r.generation == self.generation
        }) {
            return &a.spans;
        }
        if !self.syntax.busy && !text.is_empty() {
            let providers = self.providers(ext);
            if !providers.is_empty() {
                let request = Work {
                    ext: ext.into(),
                    text: text.into(),
                    ctx: ctx.clone(),
                    generation: self.generation,
                    providers,
                };
                let worker = self.syntax.worker.get_or_insert_with(Worker::start);
                self.syntax.busy = worker.tx.send(request).is_ok();
            }
        }
        if let Some(previous) = &self.syntax.answer {
            let r = &previous.request;
            if r.ext == ext && r.generation == self.generation {
                reuse_unchanged(&r.text, text, &previous.spans, &mut self.syntax.interim);
                return &self.syntax.interim;
            }
        }
        &[]
    }
}

// While the guest re-lexes the buffer, retain colors on unchanged bytes only.
// A fresh result replaces this approximation, including multiline changes.
fn reuse_unchanged(old: &str, text: &str, spans: &[Span], result: &mut Vec<Span>) {
    let prefix = old
        .bytes()
        .zip(text.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = old
        .bytes()
        .rev()
        .zip(text.bytes().rev())
        .take(old.len().min(text.len()) - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    result.clear();
    for &(a, b, color) in spans {
        if b <= prefix {
            result.push((a, b, color));
        } else if a >= old.len() - suffix {
            result.push((
                text.len() - (old.len() - a),
                text.len() - (old.len() - b),
                color,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unchanged_colors_shift_on_utf8_edits() {
        let spans = [(0, 1, 1), (1, 5, 2), (5, 6, 3)];
        let mut shifted = vec![];
        reuse_unchanged("a🦀b", "aéb", &spans, &mut shifted);
        assert_eq!(shifted, [(0, 1, 1), (3, 4, 3)]);
        reuse_unchanged("a🦀b", "a🦀🐍b", &spans, &mut shifted);
        assert_eq!(shifted, [(0, 1, 1), (1, 5, 2), (9, 10, 3)]);
        reuse_unchanged("a🦀b", "ab", &spans, &mut shifted);
        assert_eq!(shifted, [(0, 1, 1), (1, 2, 3)]);
    }
}

#[cfg(test)]
impl Syntax {
    pub(super) fn is_busy(&self) -> bool {
        self.busy
    }
}
