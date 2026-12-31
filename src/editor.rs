use super::*;
use chrome::{action, heading, ink, measure, muted, popup, strip, text_at, tone, tool};
use icons::{draw, file_icon, file_mark, Icon};
use std::sync::LazyLock;

fn line_height(size: f32) -> f32 {
    (size * 1.52).round()
}

fn highlight(
    ui: &Ui,
    s: &str,
    size: f32,
    extension: &str,
    plugins: &mut plugins::Plugins,
) -> std::sync::Arc<Galley> {
    let dark = ui.visuals().dark_mode;
    let scale = ui.ctx().pixels_per_point();
    plugins.poll_syntax(extension, s);
    if let Some((ext, zoom, theme, ppp, g)) = &plugins.cache {
        if ext == extension && *zoom == size && *theme == dark && *ppp == scale && g.job.text == s {
            return g.clone();
        }
    }
    static TOML: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?m)^[ \t]*\[[^\n]*\]|#[^\n]*|"(?:\\.|[^"\\])*"|'[^'\n]*'|[\w.-]+"#)
            .unwrap()
    });
    static MARKDOWN: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
            r"(?m)^#+ [^\n]*|\x60[^\x60\n]*\x60|\*\*[^*\n]*\*\*|\[[^]\n]*\]\([^)\n]*\)",
        )
        .unwrap()
    });
    let mut job = text::LayoutJob::default();
    let normal = tone(ui, 0xbcbec4, 0x26292d);
    let keyword = tone(ui, 0xcf8e6d, 0x95450f);
    let number = tone(ui, 0x6aabda, 0x1555a6);
    let string = tone(ui, 0x6aab73, 0x177341);
    let comment = tone(ui, 0x85898f, 0x70767e);
    let function = tone(ui, 0x56a8f5, 0x1459ae);
    let attr = tone(ui, 0xc4a16a, 0x88631c);
    let symbol = tone(ui, 0xbd9ddb, 0x7f42a1);
    let colors = [
        normal,
        keyword,
        string,
        number,
        comment,
        function,
        attr,
        symbol,
        tone(ui, 0xffca73, 0xa35b00),
        tone(ui, 0xc792ea, 0x803da0),
        tone(ui, 0x66d9cf, 0x007e72),
        tone(ui, 0xff8585, 0xb13548),
        tone(ui, 0x82baff, 0x2164bb),
        tone(ui, 0xb2d982, 0x557500),
    ];
    let mut write = |text: &str, color| {
        job.append(
            text,
            0.,
            TextFormat {
                line_height: Some(line_height(size)),
                ..TextFormat::simple(FontId::monospace(size), color)
            },
        )
    };
    let spans = plugins.highlights(ui.ctx(), extension, s);
    let mut it = spans.iter().copied().peekable();
    let mut pos = 0;
    let mut append = |end: usize, color| {
        while let Some(&(a, b, c)) = it.peek() {
            if a >= end {
                break;
            }
            it.next();
            if a < pos || b > end {
                continue;
            }
            if pos < a {
                write(&s[pos..a], color)
            }
            write(&s[a..b], colors[c as usize]);
            pos = b;
        }
        if pos < end {
            write(&s[pos..end], color);
            pos = end
        }
    };
    let tokens = match extension {
        "toml" | "lock" => Some(&*TOML),
        "md" => Some(&*MARKDOWN),
        _ => None,
    };

    if let Some(tokens) = tokens {
        for m in tokens.find_iter(s) {
            let word = m.as_str();
            let first = word.as_bytes()[0];
            let color = match extension {
                "md" => match first {
                    b'#' | b'[' => function,
                    96 => string,
                    _ => attr,
                },
                _ => match first {
                    b'#' => comment,
                    b'"' | b'\'' => string,
                    b'0'..=b'9' => number,
                    _ if word.trim_start().starts_with('[') => function,
                    _ if word == "true" || word == "false" => keyword,
                    _ => normal,
                },
            };

            if color == normal {
                continue;
            }
            append(m.start(), normal);
            append(m.end(), color);
        }
    }
    append(s.len(), normal);
    if s.is_empty() {
        write("", normal)
    }
    let g = ui.fonts(|f| f.layout_job(job));
    plugins.cache = Some((extension.to_owned(), size, dark, scale, g.clone()));
    g
}

impl Ide {
    pub fn activate_tab(&mut self, index: usize) {
        if index != self.tabs.active {
            if let Some(d) = self.tabs.docs.get(self.tabs.active) {
                self.tabs.history.push((d.path.clone(), d.cursor))
            }
            self.tabs.forward.clear();
            self.tabs.active = index;
        }
        self.tabs.focus = true;
    }
    pub fn close_tab(&mut self, i: usize) {
        if !self.tabs.docs.get(i).is_some_and(|d| !d.dirty()) {
            self.status = "Save this file before closing it".into();
            return;
        }
        let doc = self.tabs.docs.remove(i);
        if let Some(s) = &mut self.remote.session {
            s.conflicts.remove(&doc.path);
        }
        self.tabs.closed_tabs.push((doc.path, doc.cursor));
        if self.tabs.closed_tabs.len() > 32 {
            self.tabs.closed_tabs.remove(0);
        }
        if self.tabs.active > i || self.tabs.active == self.tabs.docs.len() {
            self.tabs.active = self.tabs.active.saturating_sub(1)
        }
        self.tabs.focus = true;
    }
    pub fn reopen_tab(&mut self) {
        while let Some((path, cursor)) = self.tabs.closed_tabs.pop() {
            if self.remote.session.is_some() {
                self.remote_read(&path, cursor, 0, "offset");
                return;
            }
            let count = self.tabs.docs.len();
            let Some(i) = self.source_index(&path) else {
                continue;
            };
            if i < count {
                continue;
            }
            self.activate_tab(i);
            let doc = &mut self.tabs.docs[i];
            doc.cursor = cursor.min(doc.text.chars().count());
            doc.jump = Some(doc.cursor);
            self.status = "Tab reopened".into();
            return;
        }
        self.status = "No closed tabs available".into();
    }
    fn reopen_action(&mut self, ui: &mut Ui) {
        if !self.tabs.closed_tabs.is_empty()
            && action(
                ui,
                "Reopen closed tab",
                self.settings.values.key("Ctrl+Shift+T"),
            )
        {
            self.reopen_tab()
        }
    }
    fn editor_actions(&mut self, ui: &mut Ui) {
        for (label, keys, method) in [
            ("Definition", "Ctrl+B", "definition"),
            ("Quick fixes", "Alt+Enter", "codeAction"),
            ("Callers", "Ctrl+Alt+H", "callers"),
            ("Callees", "", "callees"),
            ("Quick definition", "Ctrl+Shift+I", "peek"),
            ("Type", "Ctrl+Shift+B", "typeDefinition"),
            ("Implementations", "Ctrl+Alt+B", "implementation"),
            ("Usages", "Alt+F7", "references"),
            ("Documentation", "Ctrl+Q", "hover"),
            ("Complete", "Ctrl+Space", "completion"),
            ("Format", "Ctrl+Alt+L", "formatting"),
        ] {
            if action(ui, label, self.settings.values.key(keys)) {
                self.ask(method)
            }
        }
        if action(ui, "Go to file…", self.settings.values.key("Ctrl+Shift+N")) {
            self.nav.prompt("File")
        }
        if action(ui, "File structure", self.settings.values.key("Ctrl+F12")) {
            self.nav.prompt("Structure")
        }
        if action(ui, "Go to symbol…", self.settings.values.key("Ctrl+Alt+N")) {
            self.nav.prompt("Symbol")
        }
        if action(ui, "Go to line…", self.settings.values.key("Ctrl+G")) {
            self.nav.prompt("Line")
        }
        if let Some(lang) = self.language() {
            for [title, method] in lang.navigation.clone() {
                if action(ui, &title, "") {
                    self.ask(&method)
                }
            }
        }
        self.document_actions(ui);
        if action(ui, "Rename…", self.settings.values.key("Shift+F6")) {
            self.language.rename_open = true;
            self.tabs.focus = false
        }
        if !self.edits.undo.is_empty() && action(ui, "Undo group", "") {
            self.apply(true)
        }
        ui.separator();
        if action(ui, "Close tab", self.settings.values.key("Ctrl+W")) {
            self.close_tab(self.tabs.active)
        }
        self.reopen_action(ui);
    }
    pub fn tabs(&mut self, ui: &mut Ui) {
        let mut close = None;
        let mut select = None;
        strip(ui, 40., |ui| {
            let widths: Vec<_> = self
                .tabs
                .docs
                .iter()
                .map(|d| {
                    measure(
                        ui,
                        &d.path.file_name().unwrap_or_default().to_string_lossy(),
                    )
                    .min(185.)
                        + 53.
                })
                .collect();
            let available = ui.available_width() - 34.;
            let overflow = widths.iter().sum::<f32>() + (widths.len() - 1) as f32 * 3. > available;
            let max = if overflow { available - 31. } else { available };
            let width_id = ui.make_persistent_id("tab-viewport");
            let resized = ui.data_mut(|data| {
                let changed = data.get_temp::<f32>(width_id) != Some(max);
                data.insert_temp(width_id, max);
                changed
            });
            ScrollArea::horizontal()
                .id_salt("tabs")
                .animated(false)
                .max_width(max)
                .auto_shrink([false, true])
                .scroll_bar_visibility(scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.;
                        for (i, d) in self.tabs.docs.iter().enumerate() {
                            let name = d.path.file_name().unwrap_or_default().to_string_lossy();
                            let width = widths[i];
                            let (r, res) = ui.allocate_exact_size(vec2(width, 28.), Sense::click());
                            let active = i == self.tabs.active;
                            if !active && r.intersect(ui.clip_rect()).width() < width * 0.4 {
                                continue;
                            }
                            let mut color = ink(ui);
                            if active {
                                ui.painter()
                                    .rect_filled(r, 5., tone(ui, 0x24364f, 0xe2edfc));
                                ui.painter().rect_stroke(
                                    r,
                                    5.,
                                    Stroke::new(1.0_f32, tone(ui, 0x365984, 0xa1c1ee)),
                                );
                                color = tone(ui, 0xdce8fb, 0x144e9b);
                                if overflow && (self.tabs.focus || resized) {
                                    res.scroll_to_me(None)
                                }
                            } else if res.hovered() {
                                ui.painter().rect_filled(r, 5., chrome::hover(ui));
                            }
                            file_mark(ui, r.left_center() + vec2(15., 0.), file_icon(&d.path));
                            text_at(
                                ui,
                                r.left_center() + vec2(28., 0.),
                                &name,
                                FontId::proportional(13.),
                                color,
                                width - 51.,
                            );
                            let center = r.right_center() - vec2(12., 0.);
                            let over_close = ui
                                .ctx()
                                .pointer_interact_pos()
                                .is_some_and(|p| p.x >= r.right() - 22.);
                            if d.dirty() {
                                ui.painter().circle_filled(
                                    center,
                                    3.,
                                    tone(ui, 0x8dbaff, 0x2465ac),
                                );
                            } else if active || res.hovered() {
                                let over = res.hovered() && over_close;
                                if over {
                                    ui.painter().rect_filled(
                                        Rect::from_center_size(center, Vec2::splat(17.)),
                                        3.,
                                        tone(ui, 0x43506a, 0xc3d5ec),
                                    );
                                }
                                draw(
                                    ui.painter(),
                                    center,
                                    Icon::Close,
                                    if over { color } else { muted(ui) },
                                );
                            }
                            if res.middle_clicked() || (res.clicked() && !d.dirty() && over_close) {
                                close = Some(i)
                            } else if res.clicked() {
                                select = Some(i)
                            }
                            res.on_hover_text(chrome::display_path(&d.path));
                        }
                    });
                });
            if overflow {
                let list = tool(
                    ui,
                    Icon::Down,
                    &self.settings.values.hint("Open tabs", "Ctrl+Tab"),
                    false,
                );
                popup(ui, &list, |ui| {
                    ui.set_width(310.);
                    ScrollArea::vertical().max_height(300.).show(ui, |ui| {
                        for (i, d) in self.tabs.docs.iter().enumerate() {
                            let name = d
                                .path
                                .strip_prefix(self.root_path())
                                .unwrap_or(&d.path)
                                .to_string_lossy();
                            if ui
                                .add(Button::new(name).selected(self.tabs.active == i).truncate())
                                .clicked()
                            {
                                select = Some(i);
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                    });
                });
            }
            let menu = tool(ui, Icon::More, "Editor actions", false);
            popup(ui, &menu, |ui| {
                ui.set_width(290.);
                ScrollArea::vertical()
                    .max_height((ui.ctx().screen_rect().height() - 120.).min(640.))
                    .show(ui, |ui| self.editor_actions(ui));
            })
        });
        if let Some(i) = close {
            self.close_tab(i)
        } else if let Some(i) = select {
            self.activate_tab(i)
        }
    }
    pub fn empty_editor(&mut self, ui: &mut Ui) {
        ui.add_space((ui.available_height() / 2. - 90.).max(25.));
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(APP_NAME)
                    .font(heading())
                    .size(17.)
                    .color(muted(ui)),
            );
            ui.add_space(12.);
            ui.allocate_ui_with_layout(vec2(260., 120.), Layout::top_down(Align::Min), |ui| {
                self.reopen_action(ui);
                if action(ui, "Open file…", self.settings.values.key("Ctrl+O")) {
                    self.pick_file()
                }
                if action(ui, "Open folder…", self.settings.values.key("Ctrl+Shift+O")) {
                    self.pick_folder()
                }
                if action(ui, "Show project", self.settings.values.key("Alt+1")) {
                    self.layout.tree = true;
                    self.layout.side = 0
                }
            });
        });
    }

    pub fn code_view(&mut self, ui: &mut Ui) {
        let size = self.layout.zoom;
        let d = &mut self.tabs.docs[self.tabs.active];
        let extension = d
            .path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        let height = line_height(size);
        let gutter = ((d.text.matches('\n').count() + 1).to_string().len() as f32 * size * 0.6
            + 31.)
            .max(54.);
        let gutter = if self.settings.values.numbers {
            gutter
        } else {
            12.
        };
        let mut scroll = ScrollArea::both()
            .auto_shrink([false, false])
            .id_salt(("editor", &d.path));
        if let Some(c) = d.jump {
            let (line, col) = d.text.chars().take(c).fold((0usize, 0usize), |(l, x), ch| {
                if ch == '\n' {
                    (l + 1, 0)
                } else {
                    (l, x + 1)
                }
            });
            let width = ui.fonts(|f| f.glyph_width(&FontId::monospace(size), ' '));
            scroll = scroll.horizontal_scroll_offset(
                (col as f32 * width - (ui.available_width() - gutter) * 0.55).max(0.),
            );
            scroll = scroll.vertical_scroll_offset(line.saturating_sub(5) as f32 * height)
        }
        let rect = ui.available_rect_before_wrap();
        let numbers = Rect::from_min_size(rect.min, vec2(gutter, rect.height()));
        let mut code = ui.new_child(
            UiBuilder::new().max_rect(Rect::from_min_max(rect.min + vec2(gutter, 0.), rect.max)),
        );
        let line = ui.painter().add(Shape::Noop);
        let marks = ui.painter().add(Shape::Noop);
        let guides = ui.painter().add(Shape::Noop);
        let output = scroll.show(&mut code, |ui| {
            let id = ui.make_persistent_id(&d.path);
            let original = if extension == "rs" && !d.readonly && d.jump.is_none() {
                pairs::prepare(ui, id, &d.text, self.settings.values.indent)
            } else {
                None
            };
            let mut view;
            let buffer: &mut dyn TextBuffer = if d.readonly {
                view = d.text.as_str();
                &mut view
            } else {
                &mut d.text
            };
            let mut out = TextEdit::multiline(buffer)
                .id(id)
                .font(FontId::monospace(size))
                .code_editor()
                .lock_focus(true)
                .frame(false)
                .margin(Margin::symmetric(10., 4.))
                .desired_width(ui.available_width())
                .desired_rows((rect.height() / height).floor() as usize)
                .layouter(&mut |ui, s, _| highlight(ui, s, size, extension, &mut self.plugins))
                .show(ui);
            if let Some(events) = original {
                ui.input_mut(|i| i.events = events);
            }
            if self.tabs.focus {
                out.response.request_focus();
                self.tabs.focus = false
            }
            if let Some(c) = d.jump.take() {
                d.cursor = c.min(d.text.chars().count());
                out.state
                    .cursor
                    .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(d.cursor))));
                out.state.clone().store(ui.ctx(), id)
            } else if let Some(range) = out.cursor_range {
                d.cursor = range.primary.ccursor.index
            }
            out
        });
        let out = output.inner;
        let rows = &out.galley.rows;
        let painter = ui.painter_at(rect);
        let current = d.text.chars().take(d.cursor).filter(|c| *c == '\n').count();
        let first = rows.partition_point(|row| row.rect.bottom() + out.galley_pos.y < rect.top());
        let mut strokes = vec![];
        let step = ui.fonts(|f| f.glyph_width(&FontId::monospace(size), ' '));
        for (n, row) in rows.iter().enumerate().skip(first) {
            let y = row.rect.translate(out.galley_pos.to_vec2());
            if y.top() > rect.bottom() {
                break;
            }
            if self.settings.values.current_line && n == current {
                painter.set(
                    line,
                    Shape::rect_filled(
                        Rect::from_x_y_ranges(rect.x_range(), y.y_range()).intersect(rect),
                        0.,
                        ui.visuals().faint_bg_color,
                    ),
                );
            }
            if self.settings.values.numbers {
                painter.text(
                    pos2(numbers.right() - 13., y.center().y),
                    Align2::RIGHT_CENTER,
                    n + 1,
                    FontId::monospace((size - 1.).max(10.)),
                    if n == current {
                        ink(ui)
                    } else {
                        tone(ui, 0x657285, 0x8491a2)
                    },
                );
            }
            if !self.settings.values.guides {
                continue;
            }
            let spaces = row.glyphs.iter().take_while(|g| g.chr == ' ').count();
            for i in (self.settings.values.indent..spaces).step_by(self.settings.values.indent) {
                let x = out.galley_pos.x + step * i as f32;
                if x > numbers.right() && x < rect.right() {
                    strokes.push(Shape::line_segment(
                        [
                            pos2(x, y.top().max(rect.top())),
                            pos2(x, y.bottom().min(rect.bottom())),
                        ],
                        chrome::separator(ui),
                    ))
                }
            }
        }
        self.search.matches.update(
            &self.search.query,
            self.search.regex,
            self.search.case,
            &d.text,
        );
        painter.set(
            marks,
            Shape::Vec(
                self.search
                    .matches
                    .paint(rows, first, out.galley_pos, rect, d.cursor),
            ),
        );
        painter.set(guides, Shape::Vec(strokes));
        painter.vline(
            numbers.right() - 0.5,
            numbers.y_range(),
            chrome::separator(ui),
        );
        if out.response.secondary_clicked() {
            if let Some(pos) = out.response.interact_pointer_pos() {
                d.cursor = out
                    .galley
                    .cursor_from_pos(pos - out.galley_pos)
                    .ccursor
                    .index;
                let mut state = out.state.clone();
                state
                    .cursor
                    .set_char_range(Some(text::CCursorRange::one(text::CCursor::new(d.cursor))));
                state.store(ui.ctx(), out.response.id);
            }
        }
        out.response.context_menu(|ui| {
            ui.set_width(295.);
            ScrollArea::vertical()
                .max_height(400.)
                .show(ui, |ui| self.editor_actions(ui));
        });
        if let Some(pos) = ui.input(|i| {
            i.pointer
                .hover_pos()
                .filter(|p| i.modifiers.ctrl && rect.contains(*p))
        }) {
            if ui.ctx().layer_id_at(pos) != Some(ui.layer_id()) {
                return;
            }
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            if ui.input(|i| i.pointer.primary_clicked()) {
                self.tabs.docs[self.tabs.active].cursor = out
                    .galley
                    .cursor_from_pos(pos - out.galley_pos)
                    .ccursor
                    .index;
                self.ask("definition");
            }
        }
    }
}
