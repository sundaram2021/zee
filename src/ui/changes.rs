//! The branch comparison and the next commit are different sets of paths.
use super::*;
use fltk::text::{PositionType, StyleTableEntryExt, TextAttr, TextDisplay};
use std::fmt::Write;
use std::sync::Arc;
use workspace::Change;

#[derive(Default)]
pub(super) struct Review {
    loading: Option<Arc<()>>,
    commit: Option<Arc<workspace::CommitReview>>,
    files: Vec<Change>,
    selected: usize,
    preview: Preview,
    display: Option<TextDisplay>,
    top: i32,
    cursor: i32,
    pending_only: bool,
    paths: Option<fltk::browser::HoldBrowser>,
    focus_paths: bool,
    message: Option<String>,
    input: Option<fltk::input::Input>,
    blocker: Option<String>,
}

impl Review {
    pub fn edited_message(&self, title: &str) -> bool {
        if let Some(input) = &self.input {
            input.value() != title
        } else {
            self.message.as_deref().is_some_and(|s| s != title)
        }
    }

    pub fn clear(&mut self) {
        self.remember();
        *self = Self::default();
    }

    pub fn remember(&mut self) {
        if let Some(mut paths) = self.paths.take() {
            self.focus_paths = paths.has_focus();
            // fltk-rs owns the column widths until the next setter call.
            paths.set_column_widths(&[]);
        }
        if let Some(d) = self.display.take() {
            let at = d.xy_to_position(d.x() + 3, d.y() + 3, PositionType::Cursor);
            self.top = 1 + d.count_lines(0, at.max(0), true);
            self.cursor = d.insert_position();
        }
        if let Some(input) = self.input.take() {
            self.message = Some(input.value());
        }
    }

    pub fn refresh(&mut self, repo: Repo, chat: Chat) {
        if self.loading.is_some() {
            return;
        }
        self.commit = None;
        let request = Arc::new(());
        self.loading = Some(request.clone());
        let selected_path = self.files.get(self.selected).map(|f| f.path.clone());
        let only = self.pending_only;
        thread::spawn(move || {
            let result = (|| -> Result<_> {
                let mut files = repo.changes(&chat)?;
                let commit = repo.review_commit(&chat, &files)?;
                let dirty = files.iter().any(|p| p.pending);
                for file in &mut files {
                    file.pending = commit.includes(&file.path);
                }
                let pending = files.iter().position(|p| p.pending);
                let filter = only && pending.is_some();
                let selected = files
                    .iter()
                    .position(|p| (!filter || p.pending) && Some(&p.path) == selected_path.as_ref())
                    .unwrap_or(pending.unwrap_or(0));
                let preview = Preview::load(&repo, &chat, &commit, files.get(selected))?;
                let blocker = if !dirty {
                    repo.preview_merge(&chat).err().map(|e| e.to_string())
                } else {
                    None
                };
                Ok((files, dirty, filter, selected, commit, preview, blocker))
            })();
            post(move |u| {
                if !u
                    .diff
                    .loading
                    .as_ref()
                    .is_some_and(|r| Arc::ptr_eq(r, &request))
                {
                    return Ok(());
                }
                u.diff.loading = None;
                u.redraw = true;
                let (files, dirty, filter, selected, commit, preview, blocker) = result?;
                if u.notice == workspace::STALE_REVIEW {
                    u.notice.clear();
                }
                let review = &mut u.diff;
                let old = review.files.get(review.selected);
                let changed = old.map(|p| &p.path) != files.get(selected).map(|p| &p.path);
                review.remember();
                if changed {
                    review.top = 1;
                    review.cursor = 0;
                }
                if !dirty {
                    review.message = None;
                }
                review.blocker = blocker;
                review.pending_only = filter;
                review.files = files;
                review.commit = Some(Arc::new(commit));
                review.selected = selected;
                review.preview = preview;
                Ok(())
            });
        });
    }
}

#[derive(Default)]
struct Preview {
    text: String,
    marks: String,
    lines: Vec<usize>,
    added: usize,
    removed: usize,
    truncated: bool,
}

impl Preview {
    fn load(
        repo: &Repo,
        chat: &Chat,
        commit: &workspace::CommitReview,
        file: Option<&Change>,
    ) -> Result<Self> {
        let Some(file) = file.filter(|f| !f.untracked) else {
            return Ok(Self::default());
        };
        Ok(Self::parse(&commit.file_diff(repo, chat, &file.path)?))
    }

    fn parse(diff: &str) -> Self {
        const LIMIT: usize = 512 * 1024;
        let mut out = Self::default();
        let mut previous = 0;
        let mut next = 0;
        for line in diff.lines() {
            if out.text.len() + line.len() + 32 > LIMIT {
                out.truncated = true;
                break;
            }
            let start = out.text.len();
            let mut number = next;
            let mark = if line.starts_with("@@ ") {
                let mut ranges = line
                    .split_whitespace()
                    .skip(1)
                    .map(|s| s.get(1..)?.split(',').next()?.parse::<usize>().ok());
                previous = ranges.next().flatten().unwrap_or(0);
                next = ranges.next().flatten().unwrap_or(0);
                number = next;
                'D'
            } else if previous > 0 || next > 0 {
                match line.as_bytes().first() {
                    Some(b'+') => {
                        out.added += 1;
                        next += 1;
                        'B'
                    }
                    Some(b'-') => {
                        out.removed += 1;
                        'C'
                    }
                    Some(b' ') => {
                        next += 1;
                        'A'
                    }
                    _ => 'E',
                }
            } else if ["diff --git ", "index ", "--- ", "+++ "]
                .iter()
                .any(|s| line.starts_with(s))
            {
                continue;
            } else {
                'E'
            };
            if matches!(mark, 'A'..='C') {
                if mark == 'B' {
                    out.text.push_str("     ");
                } else {
                    write!(out.text, "{previous:>5}").unwrap();
                    previous += 1;
                }
                if mark == 'C' {
                    out.text.push_str("       ");
                } else {
                    write!(out.text, "{number:>5}  ").unwrap();
                }
            }
            out.text.push_str(line);
            out.text.push('\n');
            out.lines.push(number.max(1));
            out.marks
                .extend(std::iter::repeat_n(mark, out.text.len() - start));
        }
        out
    }
}

fn choose(u: &mut Ui, index: usize) -> Result<()> {
    if index == u.diff.selected {
        return Ok(());
    }
    let file = u.diff.files.get(index).context("Refresh changes")?;
    let preview = Preview::load(
        &u.repo()?,
        &u.active()?,
        u.diff.commit.as_deref().context("Refresh changes")?,
        Some(file),
    )
    .inspect_err(|_| {
        u.diff.commit = None;
        u.redraw = true;
    })?;
    u.diff.remember();
    u.diff.selected = index;
    u.diff.preview = preview;
    u.diff.top = 1;
    u.diff.cursor = 0;
    u.redraw = true;
    Ok(())
}

fn open_code(u: &mut Ui) -> Result<()> {
    u.saved()?;
    let file = u.diff.files.get(u.diff.selected).context("Select a path")?;
    let rel = PathBuf::from(&file.path);
    let text = workspace::read_file(&u.editor_root()?, &rel)?;
    u.diff.remember();
    let row = u.preview.count_lines(0, u.diff.cursor).max(u.diff.top - 1) as usize;
    let line = u.diff.preview.lines.get(row).copied().unwrap_or(1);
    let offset: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    u.editor.dir = rel.parent().unwrap_or(Path::new("")).into();
    views::load(u, rel, Some(text));
    u.editor.reveal(offset as i32);
    u.page = Page::Code;
    Ok(())
}

pub(super) fn paint(u: &mut Ui, x: i32, w: i32, h: i32) {
    let Ok(c) = u.active() else { return };
    let pending = u.diff.files.iter().filter(|p| p.pending).count();
    let bottom = h - 136;
    let empty_review = u.diff.commit.as_ref().is_some_and(|c| c.matches_head());
    let scope = if empty_review {
        "Reviewed files match HEAD"
    } else if u.diff.pending_only {
        "Pending paths only"
    } else if pending == 0 {
        "Committed changes"
    } else {
        "Committed and pending changes"
    };
    label(
        x,
        44,
        w - 42,
        36,
        &format!("Since branching from {}  ·  {scope}", c.base),
        13,
        SUB,
        FONT,
    );
    icon_button(
        x + w - 32,
        46,
        32,
        "Refresh",
        "Refresh changes",
        BG,
        SUB,
        Ui::review,
    );
    if u.diff.loading.is_some() || u.diff.commit.is_none() {
        let text = if u.diff.loading.is_some() {
            "Checking changes…"
        } else {
            "Refresh to review changes"
        };
        label(x, 140, w, 32, text, 14, SUB, FONT);
        return;
    }
    if let Some((sx, sy, pw, ph)) = u.sidebar_bounds() {
        let (heading, count) = if u.diff.pending_only {
            ("In commit", pending)
        } else {
            ("Changed paths", u.diff.files.len())
        };
        label(
            sx + 6,
            sy,
            pw - 6,
            36,
            &format!("{heading}   {count}"),
            13,
            SUB,
            BOLD,
        );
        let mut list = views::browser(sx, sy + 36, pw, ph - 36, SIDE);
        list.set_text_size(13);
        list.set_selection_color(SOFT);
        list.set_column_widths(&[8, 44]);
        list.draw(|b| {
            if b.has_focus() {
                for inset in 0..2 {
                    fltk::draw::draw_rbox(
                        b.x() + inset,
                        b.y() + inset,
                        b.w() - 2 * inset,
                        b.h() - 2 * inset,
                        6 - inset,
                        false,
                        BLUE,
                    );
                }
            }
        });
        let mut ids = vec![];
        for (i, file) in u.diff.files.iter().enumerate() {
            if u.diff.pending_only && !file.pending {
                continue;
            }
            let (tag, color) = if file.untracked {
                ("New", MINT)
            } else if file.recreated
                && u.diff
                    .commit
                    .as_ref()
                    .is_some_and(|c| !c.has_diff(&file.path))
            {
                ("=", SUB)
            } else {
                match file.kind {
                    'D' => ("D", ROSE),
                    'A' => ("A", MINT),
                    _ => ("M", BLUE),
                }
            };
            let path = file.path.replace(char::is_control, "�");
            // The leading spacer sizes the row independently of the two text columns.
            list.add(&format!(
                "\x1fS24 \t\x1fb\x1fC{}\x1f.{tag}\t\x1f.{path}",
                color.bits()
            ));
            ids.push(i);
            if i == u.diff.selected {
                list.select(list.size());
            }
        }
        let sel = list.value();
        if sel > 0 && !list.displayed(sel) {
            list.middle_line(sel);
        }
        list.set_callback(move |b| {
            if let Some(&i) = ids.get(b.value().wrapping_sub(1) as usize) {
                post(move |u| choose(u, i));
            }
        });
        if std::mem::take(&mut u.diff.focus_paths) {
            let _ = list.take_focus();
        }
        u.diff.paths = Some(list);
    }
    detail(u, x, w, bottom);
    rect(x, bottom, w, 1, 0, LINE);
    dock(u, &c, x, w, h, pending, empty_review);
}

fn detail(u: &mut Ui, x: i32, w: i32, bottom: i32) {
    let Some(file) = u.diff.files.get(u.diff.selected) else {
        label(
            x + 24,
            185,
            w - 48,
            36,
            "No changes to review",
            18,
            FG,
            BOLD,
        );
        label(
            x + 24,
            222,
            w - 48,
            28,
            "Edits in this worktree will appear here.",
            14,
            SUB,
            FONT,
        );
        return;
    };
    let p = &u.diff.preview;
    let right = x + w;
    let action = if file.kind != 'D' || file.untracked {
        button(
            right - 124,
            82,
            124,
            32,
            if file.untracked {
                "Inspect file"
            } else {
                "Open in Code"
            },
            SOFT,
            FG,
            open_code,
        );
        136
    } else {
        0
    };
    let end = right - action;
    let stats = if file.untracked {
        label(end - 82, 80, 82, 36, "New file", 13, MINT, BOLD);
        82
    } else if file.recreated {
        label(
            end - 176,
            80,
            176,
            36,
            "Recreated · vs HEAD",
            13,
            BLUE,
            BOLD,
        );
        176
    } else if !p.lines.is_empty() {
        label(
            end - 140,
            80,
            70,
            36,
            &format!("+{}", p.added),
            13,
            MINT,
            MONO,
        );
        label(
            end - 70,
            80,
            70,
            36,
            &format!("-{}", p.removed),
            13,
            ROSE,
            MONO,
        );
        140
    } else {
        0
    };
    label(x, 80, w - action - stats - 8, 36, &file.path, 15, FG, BOLD);
    rect(x, 119, w, 1, 0, LINE);
    if p.text.is_empty() && !p.truncated {
        let (title, hint) = if file.untracked {
            (
                "New file",
                "Inspect this file in Code before committing it.",
            )
        } else if file.recreated {
            (
                "Matches HEAD",
                "The recreated file cancels the staged deletion.",
            )
        } else if file.pending && file.kind == 'D' {
            (
                "Pending deletion",
                "Commit all will delete this file added on the branch.",
            )
        } else {
            (
                "No net diff from the branch point",
                "Check the working file and index before committing.",
            )
        };
        label(x + 22, 204, w - 44, 34, title, 17, FG, BOLD);
        label(x + 22, 240, w - 44, 28, hint, 14, SUB, FONT);
        return;
    }
    let mut end = bottom - 10;
    if p.truncated {
        end -= 26;
        label(
            x + 14,
            end,
            w - 28,
            26,
            "Preview limited to 512 KiB. Review the full diff before committing.",
            13,
            ACCENT,
            FONT,
        );
    }
    u.preview.set_text(&p.text);
    u.preview_style.set_text(&p.marks);
    let mut d = display(x, 128, w, end - 128, u.preview.clone(), false);
    d.set_highlight_data_ext(
        u.preview_style.clone(),
        [FG, MINT, ROSE, BLUE, SUB]
            .map(|color| {
                let fill = color == MINT || color == ROSE || color == BLUE;
                StyleTableEntryExt {
                    color,
                    font: MONO,
                    size: 15,
                    attr: if fill {
                        TextAttr::BgColorExt
                    } else {
                        TextAttr::None
                    },
                    bgcolor: Color::color_average(color, BG, 0.09),
                }
            })
            .to_vec(),
    );
    d.set_insert_position(u.diff.cursor.min(u.preview.length()));
    d.scroll(u.diff.top.max(1), 0);
    u.diff.display = Some(d);
}

fn commit_actions(u: &mut Ui, x: i32, y: i32, w: i32, pending: usize) {
    let caption = if u.diff.pending_only && !u.sidebar_hidden {
        "Show all paths".into()
    } else {
        format!(
            "Review {pending} {}",
            if pending == 1 { "path" } else { "paths" }
        )
    };
    fltk::draw::set_font(BOLD, 13);
    let review_w = (fltk::draw::width(&caption).ceil() as i32 + 28).max(140);
    button(x, y - 47, review_w, 30, &caption, TILE, FG, |u| {
        let only = u.sidebar_hidden || !u.diff.pending_only;
        if only && !u.diff.files[u.diff.selected].pending {
            let i = u
                .diff
                .files
                .iter()
                .position(|p| p.pending)
                .context("Refresh changes")?;
            choose(u, i)?;
        }
        u.diff.pending_only = only;
        u.sidebar_hidden = false;
        u.redraw = true;
        Ok(())
    });
    label(
        x + review_w + 14,
        y - 47,
        w - review_w - 14,
        30,
        "Commit message   ·   Includes new files",
        13,
        SUB,
        FONT,
    );
    button(
        x + w - 136,
        y,
        136,
        38,
        "Commit all",
        ACCENT,
        ON_ACCENT,
        commit,
    );
}

fn dock(u: &mut Ui, c: &Chat, x: i32, w: i32, h: i32, pending: usize, empty_review: bool) {
    let y = h - 78;
    let editing = pending > 0 || empty_review;
    if editing {
        if empty_review {
            label(
                x,
                y - 47,
                w,
                30,
                "Nothing to commit. Reviewed files match HEAD; staging is unchanged.",
                13,
                SUB,
                FONT,
            );
            label(x + w - 136, y, 136, 38, "No changes", 13, SUB, BOLD);
        } else {
            commit_actions(u, x, y, w, pending);
        }
        rect(x, y, w - 198, 38, 6, LINE);
        rect(x + 1, y + 1, w - 200, 36, 5, TILE);
        let mut input = lifetime::input(x + 12, y + 4, w - 222, 30);
        input.set_frame(FrameType::FlatBox);
        input.set_color(TILE);
        input.set_text_color(FG);
        input.set_text_size(15);
        input.set_cursor_color(ACCENT);
        input.set_selection_color(HIGHLIGHT);
        input.set_tooltip("Commit message");
        input.set_value(u.diff.message.as_deref().unwrap_or(&c.title));
        if u.busy {
            input.deactivate();
        }
        u.diff.input = Some(input);
    } else {
        let hint = u
            .diff
            .blocker
            .as_deref()
            .unwrap_or("Merge this branch locally or open a pull request for review.");
        label(
            x,
            y - 47,
            w,
            30,
            hint,
            13,
            if u.diff.blocker.is_some() {
                ACCENT
            } else {
                SUB
            },
            FONT,
        );
        label(x, y, w - 390, 38, "All changes committed", 15, MINT, BOLD);
        let mut merge = button(
            x + w - 151,
            y,
            151,
            38,
            "Merge locally",
            ACCENT,
            ON_ACCENT,
            merge,
        );
        if u.diff.blocker.is_some() {
            merge.deactivate();
        }
        let resume = c.pr.is_none() && u.inbox.pr_drafts.contains_key(&c.id);
        let mut pr = button(
            x + w - 332,
            y,
            171,
            38,
            if resume {
                "Resume PR draft"
            } else {
                "Open pull request"
            },
            SOFT,
            FG,
            pull_request,
        );
        if c.pr.is_some() {
            pr.deactivate();
        }
    }
    icon_button(
        x + w - if editing { 186 } else { 382 },
        y,
        38,
        "Push",
        "Push branch",
        BG,
        SUB,
        |u| {
            let c = u.active()?;
            if confirm(
                &format!(
                    "Push this branch to origin?\n\n{} → {}",
                    c.branch(),
                    u.repo()?.github.as_deref().unwrap_or("origin")
                ),
                "Push",
            ) {
                u.job("Pushing", move |r| {
                    r.push(&c)?;
                    Ok("Branch pushed".into())
                })?;
            }
            Ok(())
        },
    );
}

fn commit(u: &mut Ui) -> Result<()> {
    u.idle()?;
    let c = u.active()?;
    let initial = u
        .diff
        .input
        .as_ref()
        .context("Enter a commit message")?
        .value();
    let review = u.diff.commit.clone().context("Refresh changes")?;
    let count = u.diff.files.iter().filter(|f| f.pending).count();
    if let Some(msg) = sheet::commit_all(count, &initial) {
        if let Some(input) = &mut u.diff.input {
            input.set_value(&msg);
        }
        ensure!(!msg.trim().is_empty(), "Enter a commit message");
        u.job("Committing", move |r| review.commit(&r, &c, msg.trim()))?;
    }
    Ok(())
}

fn pull_request(u: &mut Ui) -> Result<()> {
    u.idle()?;
    let c = u.active()?;
    let repo = u.repo()?;
    let slug = repo
        .github
        .as_ref()
        .context("Set a GitHub origin before publishing")?;
    // Never replace a damaged or mismatched draft with defaults.
    let saved = repo.pr_draft(&c)?;
    let (title, body) = u
        .inbox
        .pr_drafts
        .entry(c.id.clone())
        .or_insert_with(|| saved.unwrap_or_else(|| (c.title.clone(), String::new())));
    u.redraw = true;
    let next = sheet::edit_draft("Pull request title", title);
    repo.save_pr_draft(&c, title, body)
        .context("PR draft not saved")?;
    if !next {
        return Ok(());
    }
    ensure!(!title.trim().is_empty(), "Enter a pull request title");
    let next = sheet::edit_draft("Pull request description", body);
    repo.save_pr_draft(&c, title, body)
        .context("PR draft not saved")?;
    let title = title.trim();
    if next
        && confirm(
            &format!(
                "Push branch and open a pull request?\n\nRepository: github.com/{slug}\nBranch: {}\nBase: {}\n\nTitle: {title}\nDescription: {body}",
                c.branch(),
                c.base
            ),
            "Push and open PR",
        )
    {
        let title = title.to_owned();
        let body = body.clone();
        u.open_pull_request(c, title, body)?;
    }
    Ok(())
}

fn merge(u: &mut Ui) -> Result<()> {
    let mut c = u.active()?;
    if confirm(
        &format!(
            "Fast-forward {} to {}?\nArchive this chat and remove its clean worktree. The branch is kept.",
            c.base,
            c.branch()
        ),
        "Merge",
    ) {
        u.job("Merging", move |r| {
            r.merge_local(&c)?;
            r.finish(&mut c, None)
                .context("Merged locally. Checkout retained")?;
            Ok("Merged and archived".into())
        })?;
    }
    Ok(())
}

#[test]
fn diff_rows_follow_the_worktree_across_hunks() {
    let p = Preview::parse(
        "--- a/file\n+++ b/file\n@@ -5,2 +5,2 @@\n-λ\n+++i;\n keep\n@@ -14 +14 @@\n-old\n+new",
    );
    assert_eq!(p.lines, [5, 5, 5, 6, 14, 14, 14]);
    assert_eq!((p.added, p.removed), (2, 2));
    assert_eq!(p.text.len(), p.marks.len());
    let deletion = Preview::parse("@@ -1,2 +0,0 @@\n-one\n-two");
    assert_eq!(deletion.removed, 2);
    assert_eq!(deletion.lines, [1, 1, 1]);
}
