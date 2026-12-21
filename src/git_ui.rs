use super::*;

fn status_color(ui: &Ui, c: char) -> Color32 {
    match c {
        'A' | '?' => chrome::green(ui),
        'M' => chrome::tone(ui, 0x7ab5ff, 0x1459ae),
        'D' | 'U' => chrome::tone(ui, 0xff8989, 0xb02a27),
        _ => chrome::muted(ui),
    }
}
pub(super) fn file_job(path: &str, staged: bool, unborn: bool) -> Job {
    if !staged {
        Job::command(&["add", "--", path])
    } else if unborn {
        Job::command(&["rm", "--cached", "--", path])
    } else {
        Job::command(&["restore", "--staged", "--", path])
    }
}
pub(super) fn hunk_job(view: &View, index: usize, staged: bool) -> Job {
    let mut job = Job::command(&["apply", "--cached", "--whitespace=nowarn"]);
    if staged {
        job.args.push("--reverse".into())
    }
    job.input = Some(view.patch(index));
    job
}
impl Git {
    fn changes(&mut self, ui: &mut Ui) -> Option<Job> {
        let mut next = None;
        let unborn = self.repo.head.is_empty();
        let staged_count = self
            .repo
            .files
            .values()
            .filter(|[x, _]| !matches!(x, ' ' | '?'))
            .count();
        let dirty_count = self.repo.files.values().filter(|[_, y]| *y != ' ').count();
        let height = (ui.available_height() - 165.).max(70.);
        ScrollArea::vertical()
            .id_salt("changes")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (staged, title, count) in [
                    (false, "Changes", dirty_count),
                    (true, "Staged", staged_count),
                ] {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{title}  {count}")).font(chrome::heading()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let title = if staged { "Unstage all" } else { "Stage all" };
                            if ui
                                .add_enabled(count > 0, Button::new(title).frame(false))
                                .clicked()
                            {
                                next = Some(if staged {
                                    if unborn {
                                        Job::command(&["rm", "--cached", "-r", "--", "."])
                                    } else {
                                        Job::command(&["restore", "--staged", "--", "."])
                                    }
                                } else {
                                    Job::command(&["add", "-A"])
                                })
                            }
                        });
                    });
                    if count == 0 {
                        ui.weak(if staged {
                            "Select + to stage changes"
                        } else {
                            "Working tree clean"
                        });
                    }
                    for (path, [x, y]) in &self.repo.files {
                        let c = if staged { *x } else { *y };
                        if c == ' ' || staged && c == '?' {
                            continue;
                        }
                        let target = Target::File(path.clone(), staged);
                        let active =
                            self.view.as_ref().and_then(|v| v.target.as_ref()) == Some(&target);
                        ui.push_id((staged, path), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.;
                                ui.colored_label(
                                    status_color(ui, c),
                                    RichText::new(c.to_string()).monospace(),
                                );
                                let (name, parent) = path
                                    .rsplit_once('/')
                                    .map_or((path.as_str(), ""), |(p, n)| (n, p));
                                let label = if parent.is_empty() {
                                    name.into()
                                } else {
                                    format!("{name}    {parent}")
                                };
                                let w = ui.available_width() - 30.;
                                if ui
                                    .add_sized(
                                        [w, 23.],
                                        Button::new(label)
                                            .truncate()
                                            .frame(active)
                                            .selected(active),
                                    )
                                    .on_hover_text(path)
                                    .clicked()
                                {
                                    next = Some(Job::view(target));
                                }
                                if ui
                                    .add_sized(
                                        [24., 22.],
                                        Button::new(if staged { "−" } else { "+" }).frame(false),
                                    )
                                    .on_hover_text(if staged {
                                        "Unstage file"
                                    } else {
                                        "Stage file"
                                    })
                                    .clicked()
                                {
                                    next = Some(file_job(path, staged, unborn))
                                }
                            })
                        });
                    }
                    ui.add_space(6.);
                }
            });
        ui.separator();
        ui.horizontal(|ui| {
            ui.strong("Commit");
            if !unborn
                && ui.checkbox(&mut self.amend, "Amend").changed()
                && self.amend
                && self.message.is_empty()
            {
                self.message = self
                    .repo
                    .log
                    .first()
                    .and_then(|s| s.splitn(4, '\t').nth(3))
                    .unwrap_or_default()
                    .into();
            }
        });
        let field = ui.add(
            TextEdit::multiline(&mut self.message)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Commit message"),
        );
        if std::mem::take(&mut self.focus) {
            field.request_focus()
        }
        ui.horizontal(|ui| {
            let valid = (staged_count > 0 || self.amend) && !self.message.trim().is_empty();
            if ui
                .add_enabled(
                    valid,
                    Button::new(
                        RichText::new(if self.amend {
                            "Amend commit"
                        } else {
                            "Commit staged"
                        })
                        .color(Color32::WHITE),
                    )
                    .fill(chrome::rgb(0x316ac5)),
                )
                .clicked()
            {
                let mut job = Job::command(&["commit", "-F", "-"]);
                job.input = Some(self.message.clone());
                job.clear_message = true;
                if self.amend {
                    job.args.push("--amend".into());
                    self.ask(
                        format!("Replace the last commit on {}?", self.repo.branch),
                        job,
                    )
                } else {
                    next = Some(job)
                }
            }
            if ui.button("Push…").clicked() {
                self.confirm_push()
            }
        });
        if ui.small_button("Check staged whitespace").clicked() {
            next = Some(Job::command(&["diff", "--cached", "--check"]))
        }
        next
    }

    fn history(&mut self, ui: &mut Ui) -> Option<Job> {
        let mut next = None;
        ui.add(
            TextEdit::singleline(&mut self.query)
                .hint_text("Filter by hash, author or message")
                .desired_width(f32::INFINITY),
        );
        let filter = self.query.to_lowercase();
        ScrollArea::vertical().id_salt("git-log").show(ui, |ui| {
            for entry in &self.repo.log {
                if !entry.to_lowercase().contains(&filter) {
                    continue;
                }
                let mut parts = entry.splitn(4, '\t');
                let id = parts.next().unwrap_or_default();
                let author = parts.next().unwrap_or_default();
                let date = parts.next().unwrap_or_default();
                let title = parts.next().unwrap_or_default();
                let target = Target::Commit(id.into());
                let selected = self.view.as_ref().and_then(|v| v.target.as_ref()) == Some(&target);
                if ui
                    .add_sized(
                        [ui.available_width(), 24.],
                        Button::new(title)
                            .truncate()
                            .frame(false)
                            .selected(selected),
                    )
                    .on_hover_text(title)
                    .clicked()
                {
                    next = Some(Job::view(target))
                }
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().hyperlink_color, RichText::new(id).monospace());
                    ui.add(
                        Label::new(RichText::new(format!("{author} · {date}")).small().weak())
                            .truncate(),
                    );
                });
                ui.separator();
            }
        });
        next
    }
    fn branches(&mut self, ui: &mut Ui) -> Option<Job> {
        let mut next = None;
        ScrollArea::vertical().id_salt("branches").show(ui, |ui| {
            ui.strong("Local branches");
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(&mut self.new_branch)
                        .hint_text("New branch")
                        .desired_width(ui.available_width() - 80.),
                );
                let name = self.new_branch.trim();
                if ui
                    .add_enabled(
                        !name.is_empty() && !name.starts_with('-'),
                        Button::new("Create"),
                    )
                    .clicked()
                {
                    self.ask(
                        format!("Create and switch to {name}?"),
                        Job::worktree(&["switch", "-c", name]),
                    );
                }
            });
            for name in self.repo.branches.clone() {
                ui.horizontal(|ui| {
                    let current = name == self.repo.branch;
                    let w = (ui.available_width() - 85.).max(70.);
                    ui.add_sized(
                        [w, 23.],
                        Label::new(RichText::new(&name).monospace()).truncate(),
                    )
                    .on_hover_text(&name);
                    if current {
                        ui.colored_label(chrome::green(ui), "Current");
                    } else if ui.button("Switch").clicked() {
                        self.ask(
                            format!("Switch to {name}?"),
                            Job::worktree(&["switch", "--", &name]),
                        );
                    }
                });
            }
            ui.separator();
            ui.strong("Remotes");
            if self.repo.remotes.is_empty() {
                ui.weak("No remote configured.");
            }
            for remote in &self.repo.remotes {
                ui.selectable_value(&mut self.remote, remote.clone(), remote);
            }
            ui.add_enabled_ui(!self.remote.is_empty(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Fetch").clicked() {
                        next = Some(Job::command(&["fetch", "--", &self.remote]))
                    }
                    if ui.button("Pull…").clicked() {
                        self.ask(
                            format!(
                                "Fast-forward {} from {}/{}?",
                                self.repo.branch, self.remote, self.repo.branch
                            ),
                            Job::worktree(&[
                                "pull",
                                "--ff-only",
                                "--",
                                &self.remote,
                                &self.repo.branch,
                            ]),
                        )
                    }
                    if ui.button("Push…").clicked() {
                        self.confirm_push()
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong("Stashes");
                if ui.button("Stash tracked…").clicked() {
                    self.ask(
                        "Stash staged and unstaged tracked changes?".into(),
                        Job::worktree(&["stash", "push", "-m", "Ferris Forge"]),
                    )
                }
            });
            for line in self.repo.stashes.clone() {
                if let Some((id, msg)) = line.split_once('\t') {
                    ui.label(msg);
                    if ui.small_button(format!("Apply {id}")).clicked() {
                        self.ask(
                            format!("Apply {id} and keep the stash?"),
                            Job::worktree(&["stash", "apply", id]),
                        )
                    }
                }
            }
        });
        next
    }
}
impl Ide {
    pub fn git_panel(&mut self, ui: &mut Ui) {
        let mut next = None;
        ui.spacing_mut().item_spacing = vec2(5., 5.);
        chrome::strip(ui, 39., |ui| {
            ui.strong("Git");
            ui.add(
                Label::new(RichText::new(self.branch.as_deref().unwrap_or("")).weak()).truncate(),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if chrome::tool(ui, Icon::Hide, "Hide Git", false).clicked() {
                    self.tree = false;
                }
                if chrome::tool(ui, Icon::Refresh, "Refresh", false).clicked() {
                    next = Some(Job::default())
                }
                if self.git.refreshing() {
                    ui.spinner();
                }
            });
        });
        Frame::none()
            .inner_margin(Margin::symmetric(10., 6.))
            .show(ui, |ui| {
                if !self.trusted {
                    ui.label("Trust this project to run Git.");
                    if ui.button("Trust workspace…").clicked() {
                        self.confirm = true
                    }
                    return;
                }
                let root = self.root_path().to_path_buf();
                let g = &mut self.git;
                if !g.failure.is_empty() {
                    ui.add(
                        Label::new(
                            RichText::new(&g.failure).color(chrome::tone(ui, 0xff9393, 0x992020)),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&g.failure);
                } else if !g.notice.is_empty() {
                    ui.add(Label::new(RichText::new(&g.notice).weak()).truncate())
                        .on_hover_text(&g.notice);
                }
                if let Some((title, _)) = &g.confirm {
                    ui.label(title);
                    ui.horizontal(|ui| {
                        if ui.button("Cancel").clicked() {
                            g.confirm = None
                        }
                        if ui
                            .add_enabled(!g.refreshing(), Button::new("Confirm"))
                            .clicked()
                        {
                            next = g.confirm.take().map(|(_, j)| j)
                        }
                    });
                    ui.separator();
                    return;
                }
                if !root.join(".git").exists() {
                    ui.label("No Git repository at the project root.");
                    if ui.button("Initialize repository…").clicked() {
                        g.ask(
                            format!("Run git init in {}?", chrome::display_path(&root)),
                            Job::command(&["init"]),
                        )
                    }
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    for (i, title) in ["Changes", "Log", "Branches"].into_iter().enumerate() {
                        if ui.selectable_label(g.tab == i, title).clicked() {
                            g.tab = i;
                            g.view = None
                        }
                    }
                });
                ui.add(Label::new(RichText::new(&g.repo.tracking).small().weak()).truncate())
                    .on_hover_text(&g.repo.tracking);
                ui.separator();
                let request = match g.tab {
                    0 => g.changes(ui),
                    1 => g.history(ui),
                    _ => g.branches(ui),
                };
                if request.is_some() {
                    next = request
                }
            });
        if let Some(job) = next {
            self.git_start(job)
        }
    }
    pub fn git_diff(&mut self, ui: &mut Ui) {
        let Some(view) = self.git.view.as_ref() else {
            return;
        };
        let Some(target) = view.target.as_ref() else {
            return;
        };
        let mut next = None;
        let mut close = false;
        let mut open = None;

        let title = match target {
            Target::File(p, true) => format!("{p}    HEAD  →  Index"),
            Target::File(p, false) => format!("{p}    Index  →  Working tree"),
            Target::Commit(c) => format!("Commit  {c}"),
            Target::History(p) => format!("History  ·  {p}"),
            Target::Blame(p) => format!("Blame  ·  {p}"),
        };
        ui.horizontal(|ui| {
            ui.add_sized(
                [ui.available_width() - 40., 32.],
                Label::new(RichText::new(title).font(chrome::heading())).truncate(),
            );
            if chrome::tool(ui, Icon::Close, "Close diff", false).clicked() {
                close = true
            }
        });
        if let Target::File(path, staged) = target {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(if *staged {
                        "Unstage file"
                    } else {
                        "Stage file"
                    })
                    .clicked()
                {
                    next = Some(file_job(path, *staged, self.git.repo.head.is_empty()))
                }
                if ui.button("Open file").clicked() {
                    open = Some(self.root_path().join(path))
                }
                if ui.button("History").clicked() {
                    next = Some(Job::view(Target::History(path.clone())))
                }
                if ui.button("Blame").clicked() {
                    next = Some(Job::view(Target::Blame(path.clone())))
                }
            });
        }
        ui.separator();
        let font = FontId::monospace(self.zoom.min(17.));
        let lines: Vec<_> = view.text.lines().collect();
        let h = font.size + 6.;
        ui.spacing_mut().item_spacing.y = 0.;
        ScrollArea::both()
            .id_salt(("patch", format!("{target:?}")))
            .auto_shrink([false, false])
            .show_rows(ui, h, lines.len(), |ui, range| {
                for index in range {
                    let line = lines[index];
                    let marker = if line.starts_with("+++") || line.starts_with("---") {
                        ' '
                    } else {
                        line.chars().next().unwrap_or(' ')
                    };
                    let color = match marker {
                        '+' => chrome::tone(ui, 0x254336, 0xdff5e4),
                        '-' => chrome::tone(ui, 0x512f35, 0xffe5e5),
                        '@' => chrome::tone(ui, 0x263852, 0xe4eeff),
                        _ => ui.visuals().panel_fill,
                    };
                    let galley =
                        ui.painter()
                            .layout_no_wrap(line.into(), font.clone(), chrome::ink(ui));
                    let w = ui.available_width().max(galley.size().x + 140.);
                    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                    ui.painter().rect_filled(rect, 0., color);
                    ui.painter().galley(
                        rect.left_center() + vec2(9., -galley.size().y / 2.),
                        galley,
                        chrome::ink(ui),
                    );
                    if line.starts_with("@@ ") && !view.partial {
                        if let Target::File(_, staged) = target {
                            let i = lines[..index]
                                .iter()
                                .filter(|l| l.starts_with("@@ "))
                                .count();
                            if i < view.hunks.len()
                                && ui
                                    .put(
                                        Rect::from_min_size(
                                            rect.right_top() - vec2(117., 0.),
                                            vec2(113., h),
                                        ),
                                        Button::new(if *staged {
                                            "Unstage hunk"
                                        } else {
                                            "Stage hunk"
                                        }),
                                    )
                                    .clicked()
                            {
                                next = Some(hunk_job(view, i, *staged))
                            }
                        }
                    }
                }
            });
        if let Some(path) = open {
            self.open(path, 0);
            close = true
        }
        if close {
            self.git.view = None
        }
        if let Some(job) = next {
            self.git_start(job)
        }
    }
}
