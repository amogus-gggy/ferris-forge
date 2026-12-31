use super::*;
use regex::Regex;
use std::ops::Range;

// The editor uses scalar indices. Search results and LSP links share UTF-16 columns.
#[derive(Default)]
pub struct Matches {
    key: (String, bool, bool),
    source: String,
    ranges: Vec<Range<usize>>,
    pub hidden: bool,
    error: Option<String>,
}
fn pattern(query: &str, regex: bool, case: bool) -> Result<Regex, regex::Error> {
    regex::RegexBuilder::new(&if regex {
        query.to_owned()
    } else {
        regex::escape(query)
    })
    .case_insensitive(!case)
    .multi_line(true)
    .build()
}
impl Matches {
    pub fn update(&mut self, query: &str, regex: bool, case: bool, s: &str) {
        if query.is_empty() {
            self.source.clear();
            self.ranges.clear();
            self.key.0.clear();
            self.error = None;
            return;
        }
        if self.key.0 == query && self.key.1 == regex && self.key.2 == case && self.source == s {
            return;
        }
        self.key = (query.to_owned(), regex, case);
        self.source.clear();
        self.source.push_str(s);
        self.ranges.clear();
        self.error = None;
        let re = match pattern(query, regex, case) {
            Ok(re) => re,
            Err(e) => {
                self.error = Some(e.to_string());
                return;
            }
        };
        let (mut byte, mut chars) = (0, 0);
        for m in re.find_iter(s).take(100_000) {
            chars += s[byte..m.start()].chars().count();
            let end = chars + m.as_str().chars().count();
            self.ranges.push(chars..end);
            chars = end;
            byte = m.end();
        }
    }
    pub fn paint(
        &self,
        rows: &[epaint::text::Row],
        first: usize,
        origin: Pos2,
        clip: Rect,
        cursor: usize,
    ) -> Vec<Shape> {
        let mut shapes = vec![];
        if self.hidden || self.ranges.is_empty() {
            return shapes;
        }
        let mut start: usize = rows[..first]
            .iter()
            .map(|row| row.char_count_including_newline())
            .sum();
        let mut index = self.ranges.partition_point(|m| m.end < start);
        for row in &rows[first..] {
            let top = origin.y + row.rect.top();
            if top > clip.bottom() {
                break;
            }
            let end = start + row.glyphs.len();
            while let Some(m) = self.ranges.get(index) {
                if m.start > end {
                    break;
                }
                if m.end > start || m.is_empty() {
                    let a = origin.x + row.x_offset(m.start.saturating_sub(start));
                    let b = origin.x + row.x_offset(m.end.min(end) - start);
                    let rect =
                        Rect::from_min_max(pos2(a, top), pos2(b.max(a + 2.), top + row.height()));
                    let active = m.contains(&cursor) || m.start == cursor;
                    let color = if active {
                        Color32::from_rgba_unmultiplied(38, 113, 220, 112)
                    } else {
                        Color32::from_rgba_unmultiplied(235, 202, 43, 60)
                    };
                    let mut shape = epaint::RectShape::filled(rect, 1., color);
                    if active {
                        shape.stroke = Stroke::new(1.0_f32, Color32::from_rgb(100, 166, 249));
                    }
                    shapes.push(Shape::Rect(shape));
                }
                if m.end > end {
                    break;
                }
                index += 1;
            }
            start += row.char_count_including_newline();
        }
        shapes
    }
}
impl Ide {
    pub fn match_counter(&mut self) -> String {
        let Some(d) = self.tabs.docs.get(self.tabs.active) else {
            return String::new();
        };
        self.search.matches.update(
            &self.search.query,
            self.search.regex,
            self.search.case,
            &d.text,
        );
        if let Some(error) = &self.search.matches.error {
            return error.clone();
        }
        let ranges = &self.search.matches.ranges;
        let cursor = d.jump.unwrap_or(d.cursor);
        let n = ranges.partition_point(|m| m.start <= cursor);
        if n > 0 && (ranges[n - 1].contains(&cursor) || ranges[n - 1].start == cursor) {
            format!("{n} / {}", ranges.len())
        } else {
            format!("{} matches", ranges.len())
        }
    }
    pub fn next_match(&mut self, previous: bool, include: bool) {
        let Some(d) = self.tabs.docs.get_mut(self.tabs.active) else {
            return;
        };
        self.search.matches.hidden = false;
        self.search.matches.update(
            &self.search.query,
            self.search.regex,
            self.search.case,
            &d.text,
        );
        let ranges = &self.search.matches.ranges;
        if ranges.is_empty() {
            return;
        }
        let cursor = d.jump.unwrap_or(d.cursor);
        let index = if previous {
            ranges
                .partition_point(|m| m.start < cursor)
                .checked_sub(1)
                .unwrap_or(ranges.len() - 1)
        } else {
            ranges.partition_point(|m| m.start < cursor || !include && m.start == cursor)
                % ranges.len()
        };
        d.jump = Some(ranges[index].start);
        self.tabs.focus = true;
    }

    pub fn find(&mut self, project: bool, replace: bool) {
        self.search.matches.hidden = false;
        self.search.results.clear();
        self.edits.preview.clear();
        if self.search.query.is_empty() {
            return;
        }
        let re = match pattern(&self.search.query, self.search.regex, self.search.case) {
            Ok(r) => r,
            Err(e) => {
                self.status = e.to_string();
                return;
            }
        };
        if !project && !replace {
            self.next_match(false, true);
            return;
        }
        if project {
            if let Some(s) = &self.remote.session {
                if replace {
                    self.status = "Remote replace is available in the active file".into();
                    return;
                }
                let rel = |p: &Path| transport::unix(p.strip_prefix(self.root_path()).unwrap_or(p));
                s.request(json!([
                    "search",
                    self.search.query,
                    self.search.regex,
                    self.search.case,
                    self.project.scope.as_deref().map(rel),
                    self.tabs
                        .docs
                        .iter()
                        .map(|d| rel(&d.path))
                        .collect::<Vec<_>>()
                ]));
            }
        }
        let paths = if project {
            self.workspace
                .files
                .iter()
                .filter(|p| {
                    self.project
                        .scope
                        .as_ref()
                        .is_none_or(|dir| p.starts_with(dir))
                })
                .cloned()
                .collect()
        } else {
            self.tabs
                .docs
                .get(self.tabs.active)
                .map(|d| vec![d.path.clone()])
                .unwrap_or_default()
        };
        if !replace {
            self.layout.panel = PanelTab::Search;
            self.layout.bottom = true;
        }
        'files: for p in paths {
            let owned;
            let d = if let Some(d) = self.tabs.docs.iter().find(|d| d.path == p) {
                d
            } else {
                if self.remote.session.is_some() {
                    continue;
                }
                let Ok(doc) = Doc::load(&p) else { continue };
                owned = doc;
                &owned
            };
            if d.readonly {
                continue;
            }
            if replace {
                let new = if self.search.regex {
                    re.replace_all(&d.text, self.search.replace.as_str())
                } else {
                    re.replace_all(&d.text, regex::NoExpand(&self.search.replace))
                };
                if new != d.text {
                    self.edits
                        .preview
                        .push((p, d.text.clone(), new.into_owned()))
                }
            } else {
                let (mut line, mut start, mut prev, mut column) = (0, 0, 0, 0);
                for m in re.find_iter(&d.text) {
                    let delta = &d.text[prev..m.start()];
                    if let Some(pos) = delta.rfind('\n') {
                        line += delta.matches('\n').count();
                        start = prev + pos + 1;
                        column = d.text[start..m.start()].encode_utf16().count()
                    } else {
                        column += delta.encode_utf16().count()
                    }
                    prev = m.start();
                    let label = d.text[start..]
                        .chars()
                        .take_while(|c| *c != '\n')
                        .take(160)
                        .collect();
                    self.search.results.push((p.clone(), line, column, label));
                    if self.search.results.len() >= 1000 {
                        break 'files;
                    }
                }
            }
        }
        for (p, _, _) in self.edits.preview.clone() {
            self.ensure(&p);
        }
        self.status = format!(
            "{} matches · {} files to change",
            self.search.results.len(),
            self.edits.preview.len()
        );
    }
}

#[derive(Default)]
pub(crate) struct Search {
    pub matches: search::Matches,
    pub query: String,
    pub replace: String,
    pub results: Vec<Location>,
    pub focus: bool,
    pub case: bool,
    pub regex: bool,
}
