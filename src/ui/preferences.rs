use super::*;
use harness::DurationLimit;

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Section {
    #[default]
    General,
    Editor,
    Agents,
    Worktrees,
}
impl Ui {
    pub(super) fn choose_access(&mut self, p: Provider) -> Result<()> {
        self.idle()?;
        let modes = [Access::Restricted, Access::Default, Access::Full];
        let rows = modes.map(|mode| {
            format!(
                "{} · {}",
                mode.name(),
                match mode {
                    Access::Restricted if mode.check(p).is_err() => "Unavailable for this agent",
                    Access::Restricted => "Inspect and plan only",
                    Access::Default => "Work with standard permissions",
                    Access::Full if mode.check(p).is_err() => "Requires Codex app-server",
                    Access::Full => "Confirm each send · resets on restart",
                }
            )
        });
        let Some(choice) = picker::select("Agent access", rows.to_vec()) else {
            return Ok(());
        };
        let Some(index) = rows.iter().position(|row| row == &choice) else {
            return Ok(());
        };
        let access = modes[index];
        access.check(p)?;
        self.save_settings(Settings {
            access,
            ..self.settings.clone()
        })
    }

    pub(super) fn choose_model(&mut self, p: Provider) -> Result<()> {
        self.idle()?;
        let repo = self.repo.clone();
        let chat = self.active().ok();
        self.busy = true;
        thread::spawn(move || {
            let project = repo
                .filter(|_| p == Provider::OpenCode)
                .and_then(|repo| match chat {
                    Some(c) => repo.checked(&c).ok(),
                    None => Some(repo.root),
                });
            let suggestions = harness::models::suggestions(p, project.as_deref());
            post(move |u| {
                u.busy = false;
                u.model_picker(p, suggestions)
            });
        });
        Ok(())
    }

    fn model_picker(
        &mut self,
        p: Provider,
        suggestions: Vec<(String, &'static str)>,
    ) -> Result<()> {
        let i = p as usize;
        let current = &self.settings.agents[i].model;
        let mut rows = vec!["Provider default".to_owned(), "Custom model ID…".to_owned()];
        let mut ids = Vec::new();
        for model in std::iter::once(current).chain(self.settings.recent_models[i].iter().take(6)) {
            if !model.is_empty() && !ids.contains(model) {
                let label = if model == current {
                    "Current"
                } else {
                    "Recent"
                };
                rows.push(format!("{model}   ·   {label}"));
                ids.push(model.clone());
            }
        }
        let note = if suggestions.is_empty() {
            "No local list"
        } else {
            "Access unverified"
        };
        for (model, source) in suggestions {
            if !ids.contains(&model) {
                rows.push(format!("{model}   ·   {source}"));
                ids.push(model);
            }
        }
        let initial = if current.is_empty() { 0 } else { 2 };
        let heading = format!("{}   /   {note}   /   {}", p.name(), rows[initial]);
        let rows = std::rc::Rc::new(rows);
        let Some(index) = picker::select_index("Choose model", rows.clone(), &heading, initial)
        else {
            return Ok(());
        };
        let model = match index {
            0 => String::new(),
            1 => {
                let title = if p == Provider::OpenCode {
                    "OpenCode · provider/model ID"
                } else {
                    "Model ID or alias supported by your CLI"
                };
                let Some(id) = sheet::input(title, current) else {
                    return Ok(());
                };
                id.trim().to_owned()
            }
            _ => ids[index - 2].clone(),
        };
        let mut next = self.settings.clone();
        let opt = &mut next.agents[i];
        opt.model = model;
        if p == Provider::OpenCode && opt.model.is_empty() {
            opt.effort.clear();
        }
        opt.validate(p)?;
        let recent = &mut next.recent_models[i];
        for id in [current, &opt.model] {
            if !id.is_empty() {
                recent.retain(|s| s != id);
                recent.insert(0, id.clone());
            }
        }
        recent.truncate(6);
        self.save_settings(next)
    }
    fn section(&mut self, tab: Section) -> Result<()> {
        self.idle()?;
        self.section = tab;
        self.managed.clear();
        self.tree_page = 0;
        self.redraw = true;
        if tab == Section::Worktrees {
            self.refresh_worktrees()?;
        }
        Ok(())
    }
    fn refresh_worktrees(&mut self) -> Result<()> {
        self.idle()?;
        let Some(repo) = self.repo.clone() else {
            return Ok(());
        };
        self.busy = true;
        self.redraw = true;
        thread::spawn(move || {
            let res = repo.managed();
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                u.managed = res?;
                u.tree_page = u.tree_page.min(u.managed.len().saturating_sub(1) / 5);
                Ok(())
            })
        });
        Ok(())
    }
    fn remove_tree(&mut self, index: usize) -> Result<()> {
        self.idle()?;
        let mut c = self
            .managed
            .get(index)
            .cloned()
            .context("Refresh the worktree list")?;
        if self.chat().is_ok_and(|selected| selected.id == c.id) {
            self.saved()?;
            ensure!(
                self.draft.length() == 0,
                "Send or clear the unsent draft first."
            );
        }
        let repo = self.repo()?;
        if !confirm(
            &format!(
                "Remove the clean worktree for “{}”?\n{}\n\nThe branch and chat history will stay on this device.",
                c.title,
                repo.tree(&c).display()
            ),
            "Remove",
        ) {
            return Ok(());
        }
        self.busy = true;
        self.redraw = true;
        thread::spawn(move || {
            let result = repo.finish(&mut c, None);
            post(move |u| {
                u.busy = false;
                u.redraw = true;
                result?;
                let active = u.chat().is_ok_and(|s| s.id == c.id);
                let selected = u.chat().ok().map(|s| s.id);
                u.chats = repo.chats()?;
                u.selected = u
                    .chats
                    .iter()
                    .position(|s| Some(&s.id) == selected.as_ref());
                if active {
                    u.editor.reset();
                    u.page = Page::Chat;
                    u.archive = true;
                    u.diff.clear();
                }
                u.notice = "Worktree removed. Branch and chat kept.".into();
                u.refresh_worktrees()
            })
        });
        Ok(())
    }
}

pub(super) fn body(u: &Ui, x: i32, y: i32) -> bool {
    for (i, (title, tab)) in [
        ("General", Section::General),
        ("Editor", Section::Editor),
        ("Agents", Section::Agents),
        ("Worktrees", Section::Worktrees),
    ]
    .into_iter()
    .enumerate()
    {
        let current = tab == u.section;
        button(
            x + 300 + i as i32 * 113,
            y,
            109,
            34,
            title,
            if current { TINT } else { BG },
            if current { ACCENT } else { SUB },
            move |u| u.section(tab),
        );
    }
    match u.section {
        Section::General => return false,
        Section::Editor => editor(u, x, y),
        Section::Agents => agents(u, x, y),
        Section::Worktrees => worktrees(u, x, y),
    }
    true
}

fn editor(u: &Ui, x: i32, y: i32) {
    label(x, y + 78, 748, 32, "Editor and startup", 20, FG, BOLD);
    for (i, (title, info, enabled)) in [
        (
            "Line numbers",
            "Show line numbers alongside the editor.",
            u.settings.line_numbers,
        ),
        (
            "Wrap long lines",
            "Fit code to the window without changing the file.",
            u.settings.wrap,
        ),
        (
            "Reopen last project",
            "Return to the last workspace when Zee starts.",
            u.settings.restore,
        ),
        (
            "Automatic GitHub refresh",
            "Turn off periodic checks and refresh manually in the GitHub tab.",
            u.settings.auto_sync,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let py = y + 130 + i as i32 * 92;
        rect(x, py, 748, 1, 0, LINE);
        label(x, py + 14, 620, 26, title, 15, FG, BOLD);
        label(x, py + 43, 620, 24, info, 13, SUB, FONT);
        button(
            x + 651,
            py + 26,
            94,
            35,
            if enabled { "On" } else { "Off" },
            if enabled { TINT } else { SOFT },
            if enabled { ACCENT } else { SUB },
            move |u| {
                let mut s = u.settings.clone();
                let field = match i {
                    0 => &mut s.line_numbers,
                    1 => &mut s.wrap,
                    2 => &mut s.restore,
                    _ => &mut s.auto_sync,
                };
                *field = !*field;
                u.save_settings(s)
            },
        );
    }
}
fn agents(u: &Ui, x: i32, y: i32) {
    for (i, p) in ALL.into_iter().enumerate() {
        let active = u.profile == i;
        button(
            x + 189 * i as i32,
            y + 75,
            179,
            39,
            p.name(),
            if active { TINT } else { SIDE },
            if active { ACCENT } else { FG },
            move |u| {
                u.profile = i;
                u.redraw = true;
                Ok(())
            },
        );
    }
    let i = u.profile;
    let s = &u.settings.agents[i];
    let open = ALL[i] == Provider::OpenCode;
    let model = if s.model.is_empty() {
        "Provider default"
    } else {
        &s.model
    };
    let effort = if s.effort.is_empty() || s.effort == "default" {
        "Provider default"
    } else {
        &s.effort
    };
    for (row, (name, info, value)) in [
        (
            "Model",
            if open {
                "Use provider/model or leave the OpenCode default."
            } else {
                "Use a model ID or alias supported by your account."
            },
            model,
        ),
        (
            "Reasoning effort",
            "Higher levels can take longer and cost more.",
            effort,
        ),
        (
            "Access · all agents",
            "Full Access asks before each turn. Restricted limits tools.",
            u.settings.access.name(),
        ),
        (
            "Shared history",
            "Recent messages sent with each request.",
            if s.extended {
                "Extended · 384 KiB"
            } else {
                "Standard · 96 KiB"
            },
        ),
        (
            "Run time",
            "The Stop button is always available during a turn.",
            match s.duration {
                DurationLimit::Hour => "1 hour",
                DurationLimit::FourHours => "4 hours",
                DurationLimit::Manual => "Until stopped",
            },
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let py = y + 131 + row as i32 * 73;
        rect(x, py, 748, 1, 0, LINE);
        label(x, py + 9, 488, 23, name, 15, FG, BOLD);
        label(x, py + 34, 488, 22, info, 13, SUB, FONT);
        button(x + 501, py + 17, 245, 37, value, SOFT, FG, move |u| {
            let mut next = u.settings.clone();
            let opt = &mut next.agents[i];
            let p = ALL[i];
            match row {
                0 => return u.choose_model(p),
                1 => {
                    let Some(choice) = picker::select(
                        "Reasoning effort",
                        p.efforts().iter().map(|s| s.to_string()).collect(),
                    ) else {
                        return Ok(());
                    };
                    opt.effort = choice;
                }
                2 => return u.choose_access(p),
                3 => opt.extended = !opt.extended,
                _ => {
                    opt.duration = match opt.duration {
                        DurationLimit::Hour => DurationLimit::FourHours,
                        DurationLimit::FourHours => DurationLimit::Manual,
                        DurationLimit::Manual => DurationLimit::Hour,
                    }
                }
            }
            opt.validate(p)?;
            u.save_settings(next)
        })
        .set_tooltip(value);
    }
    if open {
        use harness::opencode::Power;
        let (mode, desc) = match s.power {
            Power::Eco => ("Eco", "Shut down after each reply."),
            Power::Balanced => ("Balanced", "Keep warm for 30 seconds."),
            Power::Performance => ("Performance", "Keep warm in this chat until you switch."),
        };
        label(x, y + 501, 330, 24, "OpenCode power", 15, FG, BOLD);
        label(x, y + 525, 359, 22, desc, 13, SUB, FONT);
        button(x + 362, y + 511, 226, 34, mode, TINT, ACCENT, move |u| {
            let mut next = u.settings.clone();
            next.agents[i].power = match picker::select(
                "OpenCode power",
                vec!["Eco".into(), "Balanced".into(), "Performance".into()],
            )
            .as_deref()
            {
                Some("Eco") => Power::Eco,
                Some("Balanced") => Power::Balanced,
                Some("Performance") => Power::Performance,
                _ => return Ok(()),
            };
            u.save_settings(next)
        });
    } else {
        label(
            x,
            y + 505,
            590,
            24,
            "Availability depends on your model, account and CLI version.",
            13,
            SUB,
            FONT,
        );
        label(
            x,
            y + 530,
            590,
            24,
            "Applies to the next request. Provider permissions stay in force.",
            13,
            SUB,
            FONT,
        );
    }
    button(
        x + 610,
        y + 511,
        137,
        34,
        "Reset agent",
        TILE,
        FG,
        move |u| {
            let mut next = u.settings.clone();
            next.agents[i] = Default::default();
            u.save_settings(next)
        },
    );
}
fn worktrees(u: &Ui, x: i32, y: i32) {
    let Some(repo) = u.repo.as_ref() else {
        label(
            x,
            y + 100,
            748,
            34,
            "Open a project to manage its worktrees.",
            16,
            SUB,
            FONT,
        );
        return;
    };
    label(
        x,
        y + 68,
        602,
        33,
        &format!(
            "{}   /   {} worktree{}",
            repo.root.file_name().unwrap_or_default().to_string_lossy(),
            u.managed.len(),
            if u.managed.len() == 1 { "" } else { "s" }
        ),
        18,
        FG,
        BOLD,
    );
    button(
        x + 626,
        y + 68,
        120,
        33,
        "Refresh",
        TILE,
        FG,
        Ui::refresh_worktrees,
    );
    label(
        x,
        y + 105,
        748,
        22,
        "Only clean Zee worktrees can be removed. The Git branch and conversation are kept.",
        13,
        SUB,
        FONT,
    );
    if u.busy || u.managed.is_empty() {
        label(
            x,
            y + 217,
            748,
            34,
            if u.busy {
                "Checking worktrees…"
            } else {
                "No worktrees to clean up."
            },
            16,
            SUB,
            FONT,
        );
    } else {
        for (offset, c) in u.managed.iter().skip(u.tree_page * 5).take(5).enumerate() {
            let idx = u.tree_page * 5 + offset;
            let py = y + 143 + offset as i32 * 68;
            rect(x, py, 748, 1, 0, LINE);
            let selected = u.chat().is_ok_and(|s| s.id == c.id);
            icons::icon(
                "Changes",
                x + 4,
                py + 20,
                21,
                if selected { ACCENT } else { SUB },
            );
            label(
                x + 37,
                py + 7,
                545,
                24,
                &format!("{}{}", if selected { "Current  ·  " } else { "" }, c.title),
                14,
                FG,
                BOLD,
            );
            label(x + 37, py + 32, 483, 23, &c.branch(), 12, SUB, MONO);
            let dir = repo.tree(c).display().to_string();
            let path = dir.clone();
            button(x + 518, py + 16, 110, 35, "Copy path", SIDE, FG, move |u| {
                app::copy(&path);
                u.notice = "Worktree path copied".into();
                u.redraw = true;
                Ok(())
            })
            .set_tooltip(&dir);
            button(x + 638, py + 16, 108, 35, "Remove", TILE, ROSE, move |u| {
                u.remove_tree(idx)
            });
        }
    }
    label(x, y + 504, 486, 28, &u.notice, 13, SUB, FONT);
    if u.tree_page > 0 {
        button(x + 520, y + 501, 102, 33, "Previous", SIDE, FG, |u| {
            u.tree_page = u.tree_page.saturating_sub(1);
            u.redraw = true;
            Ok(())
        });
    }
    if (u.tree_page + 1) * 5 < u.managed.len() {
        button(x + 631, y + 501, 112, 33, "Next", SIDE, FG, |u| {
            u.tree_page += 1;
            u.redraw = true;
            Ok(())
        });
    }
}
