//! GitHub's repository-scoped reader. Widget handles live for one paint only.
use super::*;
use fltk::{
    browser::HoldBrowser,
    draw,
    input::Input,
    text::{PositionType, TextDisplay},
};
use std::collections::HashMap;

pub(super) const FOREGROUND_INTERVAL: Duration = Duration::from_secs(12);

#[derive(Default, PartialEq)]
pub(super) enum ReadScope {
    #[default]
    Background,
    Foreground(Option<(u64, bool)>),
}

impl ReadScope {
    fn covers_visit(
        &self,
        request: Option<(u64, bool)>,
        syncing: bool,
        age: Option<Duration>,
        failed: bool,
    ) -> bool {
        *self == Self::Foreground(request)
            && (syncing || (!failed && age.is_some_and(|age| age < FOREGROUND_INTERVAL)))
    }
}

struct Reply {
    saved: String,
    text: String,
}

impl Reply {
    fn flush(&mut self, repo: &Repo, id: u64) -> Result<()> {
        if self.text != self.saved {
            ensure!(
                repo.save_reply(id, &self.saved, &self.text)?,
                "Reply #{id} changed on disk"
            );
            self.saved.clone_from(&self.text);
        }
        Ok(())
    }

    fn posted(&mut self, repo: &Repo, id: u64, sent: &str) -> Result<()> {
        if self.text != sent {
            return self.flush(repo, id);
        }
        self.text.clear();
        if !self.saved.is_empty() {
            // The post succeeded. A different draft on disk needs no cleanup.
            let _ = repo.save_reply(id, &self.saved, "")?;
            self.saved.clear();
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct State {
    pub(super) read: ReadScope,
    filter: Option<bool>,
    list: Option<HoldBrowser>,
    offset: i32,
    reader: Option<(u64, TextDisplay, Input)>,
    top: Option<(u64, i32)>,
    drafts: HashMap<u64, Reply>,
    pub(super) pr_drafts: HashMap<String, (String, String)>,
    focus: Option<(u64, i32, i32)>,
}

impl State {
    fn snapshot_reply(&mut self) {
        if let Some((id, _, input)) = &self.reader
            && let Some(reply) = self.drafts.get_mut(id)
        {
            reply.text = input.value();
        }
    }

    pub fn capture(&mut self) {
        self.snapshot_reply();
        if let Some(list) = self.list.take() {
            self.offset = list.position();
        }
        self.focus = None;
        if let Some((id, view, input)) = self.reader.take() {
            let first = view.xy_to_position(view.x() + 3, view.y() + 3, PositionType::Cursor);
            self.top = Some((id, 1 + view.count_lines(0, first.max(0), true)));
            if input.has_focus() {
                self.focus = Some((id, input.position(), input.mark()));
            }
        }
    }
}

impl Ui {
    pub(super) fn save_replies(&mut self) -> bool {
        let Some(repo) = &self.repo else { return true };
        self.inbox.snapshot_reply();
        let drafts = &mut self.inbox.drafts;
        let mut dirty: Vec<_> = drafts
            .iter()
            .filter_map(|(&id, reply)| (reply.text != reply.saved).then_some(id))
            .collect();
        dirty.sort_unstable();
        for id in dirty {
            let reply = drafts.get_mut(&id).unwrap();
            if let Err(error) = reply.flush(repo, id) {
                if !sheet::discard_reply(id, &reply.text, &error) {
                    return false;
                }
                // A later prompt or folder picker can still cancel navigation.
                // Reload only this reply on the next paint, never the stale input.
                drafts.remove(&id);
                if self.inbox.reader.as_ref().is_some_and(|r| r.0 == id) {
                    self.inbox.reader = None;
                }
                self.redraw = true;
            }
        }
        true
    }

    pub(super) fn visit_github(&mut self) {
        self.start_github();
        if !self.inbox.read.covers_visit(
            self.request,
            self.sync,
            self.last.map(|last| last.elapsed()),
            !self.sync_error.is_empty(),
        ) {
            self.poll(true);
        }
    }

    pub(super) fn open_pull_request(
        &mut self,
        mut c: Chat,
        title: String,
        body: String,
    ) -> Result<()> {
        let chat_id = c.id.clone();
        self.job_then(
            "Opening pull request",
            move |r| github::open_pr(&r, &mut c, title, body),
            move |u, n| {
                u.inbox.pr_drafts.remove(&chat_id);
                u.page = Page::GitHub;
                u.inbox.filter = None;
                u.inbox.offset = 0;
                u.request = Some((n, true));
                u.detail = None;
                u.start_github();
                format!("Linked PR #{n}")
            },
        )
    }
}

pub(super) fn show(u: &mut Ui, x: i32, w: i32, h: i32) {
    let slug = u.repo.as_ref().and_then(|r| r.github.as_deref());
    icons::icon("GitHub", x + 4, 54, 16, SUB);
    label(
        x + 28,
        44,
        w - 104,
        36,
        slug.unwrap_or("GitHub"),
        13,
        SUB,
        FONT,
    );
    rect(x, 79, w, 1, 0, LINE);
    if slug.is_none() || u.accounts[0] != Account::Connected {
        let checking = matches!(u.accounts[0], Account::Checking | Account::Unchecked);
        let (title, help) = if slug.is_none() {
            (
                "No GitHub origin",
                "Set origin to a GitHub repository and reopen this project.",
            )
        } else if checking {
            (
                "Checking GitHub…",
                "Checking the GitHub CLI connection for this repository.",
            )
        } else {
            (
                "Connect GitHub",
                "Sign in through Settings to see issues and pull requests.",
            )
        };
        label(x, 174, w, 30, title, 17, FG, BOLD);
        label(x, 208, w, 25, help, 14, SUB, FONT);
        label(
            x,
            235,
            w,
            25,
            "Local editing and review are still available.",
            14,
            SUB,
            FONT,
        );
        if slug.is_some() && !checking {
            button(x, 282, 120, 36, "Settings", TILE, FG, Ui::toggle_settings);
        }
        return;
    }
    icon_button(
        x + w - 64,
        47,
        30,
        "Refresh",
        "Refresh GitHub",
        BG,
        SUB,
        |u| {
            u.poll(true);
            Ok(())
        },
    );
    icon_button(
        x + w - 30,
        47,
        30,
        "New chat",
        "Create a GitHub issue",
        BG,
        FG,
        |u| {
            if let Some(title) = ask("Create an issue on GitHub · Title", "")
                && let Some(body) = sheet::input("Issue description", "")
                && confirm(
                    &format!(
                        "Publish this issue on GitHub?\n\n{}\n{title}\n\n{body}",
                        u.repo()?.github.context("No GitHub origin")?
                    ),
                    "Create issue",
                )
            {
                u.job("Creating issue", move |r| {
                    github::submit(&r, github::Action::Issue(title, body))
                })?;
            }
            Ok(())
        },
    );
    if let Some((sx, sy, sw, sh)) = u.sidebar_bounds() {
        threads(u, sx, sy, sw, sh);
    }
    if !u.sync_error.is_empty() {
        label(x, 80, w, 36, "GitHub refresh failed", 15, ROSE, BOLD);
        let mut buf = readonly();
        buf.set_text(&u.sync_error.replace('\0', "�"));
        display(x, 128, w, h - 168, buf, true);
        return;
    }
    let Some(d) = &u.detail else {
        let (title, help) = if u.request.is_some() || u.last.is_none() {
            ("Loading GitHub…", "Fetching the latest conversation.")
        } else if u.items.is_empty() {
            (
                "No open items",
                "Create an issue or refresh to check again.",
            )
        } else if u.sidebar_bounds().is_none() {
            (
                "Choose a thread",
                "Show the sidebar to select an issue or pull request.",
            )
        } else {
            (
                "Choose a thread",
                "Select an issue or pull request to read and reply.",
            )
        };
        icons::icon("Chat", x, 200, 26, SUB);
        label(x, 242, w, 30, title, 18, FG, BOLD);
        label(x, 276, w, 24, help, 14, SUB, FONT);
        return;
    };
    let id = d.number;
    let pr = u.request == Some((id, true));
    let mergeable = pr && d.head.is_some() && !d.base.is_empty();
    let label_x = x + w - if mergeable { 180 } else { 30 };
    let (kind, color, icon) = if pr {
        ("Pull request", BLUE, "Open pull request")
    } else {
        ("Issue", MINT, "Issue")
    };
    icons::icon(icon, x + 4, 90, 16, color);
    draw::set_font(BOLD, 13);
    let width = draw::width(kind).ceil() as i32;
    label(x + 28, 80, width, 36, kind, 13, color, BOLD);
    if let Some(item) = u.items.iter().find(|i| i.number == id) {
        let suffix = if item.comments == 1 { "" } else { "s" };
        let mut summary = format!("{} comment{suffix}", item.comments);
        for label in &item.labels {
            summary.push_str("   ·   ");
            summary.push_str(&label.name);
        }
        let start = x + width + 46;
        label(start, 80, label_x - start - 8, 36, &summary, 13, SUB, FONT);
    }
    icon_button(
        label_x,
        83,
        30,
        "Label",
        "Add an existing GitHub label",
        BG,
        SUB,
        move |u| {
            if let Some(label) = ask(&format!("Add an existing GitHub label to #{id}"), "") {
                u.job("Adding label", move |r| {
                    github::submit(&r, github::Action::Label(id, label))
                })?;
            }
            Ok(())
        },
    );
    if let Some(sha) = d.head.clone().filter(|_| mergeable) {
        let base = d.base.clone();
        button(
            x + w - 142,
            83,
            142,
            30,
            "Squash merge…",
            TINT,
            ACCENT,
            move |u| {
                let (base, sha) = (base.clone(), sha.clone());
                let repo = u.repo()?;
                let slug = repo.github.context("No GitHub origin")?;
                if confirm(
                    &format!(
                        "Squash and merge PR #{id} on GitHub?\nTarget: {slug} · {base}\nHead: {sha}\nThis updates the remote branch."
                    ),
                    "Squash merge",
                ) {
                    u.job("Merging pull request", move |r| {
                        github::submit(&r, github::Action::Merge(id, sha, base))
                    })?;
                }
                Ok(())
            },
        );
    }
    rect(x, 116, w, 1, 0, LINE);
    let mut buf = u.preview.clone();
    buf.set_text(&d.text);
    let mut view = display(x + 4, 136, w - 8, h - 264, buf, true);
    if d.text.len() <= 128 * 1024 {
        let mut marks = vec![b'A'; d.text.len()];
        for (i, range) in d.headings.iter().enumerate() {
            marks[range.clone()].fill(if i == 0 { b'B' } else { b'C' });
        }
        u.preview_style
            .set_text(std::str::from_utf8(&marks).unwrap());
        highlight::thread(&mut view, &u.preview_style);
    }
    if let Some((number, line)) = u.inbox.top
        && number == id
    {
        view.scroll(line, 0);
    }
    let y = h - 116;
    let repo = u.repo.as_ref().unwrap();
    let reply = match u.inbox.drafts.entry(id) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => {
            let Ok(text) = repo.reply(id) else {
                label(
                    x,
                    y,
                    w,
                    36,
                    "Cannot read local reply draft. Posting disabled.",
                    14,
                    ROSE,
                    BOLD,
                );
                return;
            };
            entry.insert(Reply {
                saved: text.clone(),
                text,
            })
        }
    };
    rect(x, y, w, 79, 6, LINE);
    rect(x + 1, y + 1, w - 2, 77, 5, TILE);
    label(
        x + 14,
        y + 7,
        w - 28,
        22,
        &format!("Reply on GitHub  ·  #{id}"),
        13,
        SUB,
        FONT,
    );
    let mut input = lifetime::input(x + 14, y + 34, w - 76, 32);
    input.set_tooltip("Write a reply visible to repository readers");
    input.super_handle_first(false);
    input.handle(|field, event| {
        if event != Event::Paste || field.readonly() {
            return false;
        }
        // FLTK strips trailing spaces. Override only that case; leave
        // multiline and other pastes to the native single-line handler.
        let text = app::event_text();
        let line = text.trim_end_matches(['\r', '\n']);
        text.len() == app::event_length() as usize
            && line.ends_with([' ', '\t'])
            && !line.contains(['\r', '\n'])
            && field.insert(line).is_ok()
    });
    input.draw(|b| {
        let color = if b.has_focus() { BLUE } else { TILE };
        for inset in 0..2 {
            draw::draw_rbox(
                b.x() + inset,
                b.y() + inset,
                b.w() - 2 * inset,
                b.h() - 2 * inset,
                6 - inset,
                false,
                color,
            );
        }
    });
    input.set_frame(FrameType::FlatBox);
    input.set_color(TILE);
    input.set_cursor_color(ACCENT);
    input.set_selection_color(HIGHLIGHT);
    input.set_text_color(FG);
    input.set_text_size(15);
    input.set_value(&reply.text);
    if let Some((number, pos, mark)) = u.inbox.focus
        && number == id
    {
        let _ = input.take_focus();
        let _ = input.set_position(pos);
        let _ = input.set_mark(mark);
    }
    u.inbox.reader = Some((id, view, input));
    icon_button(
        x + w - 46,
        y + 32,
        34,
        "Send",
        "Review and post comment on GitHub",
        ACCENT,
        ON_ACCENT,
        move |u| {
            let Some((_, _, input)) = u.inbox.reader.as_ref().filter(|(number, ..)| *number == id)
            else {
                return Ok(());
            };
            let draft = input.value();
            let text = draft.trim().to_owned();
            ensure!(!text.is_empty(), "Enter a reply first");
            if confirm(
                &format!(
                    "Post a comment on GitHub?\n\n{}#{id} · Visible to repository readers\n\n{text}",
                    u.repo()?.github.context("No GitHub origin")?
                ),
                "Post comment",
            ) {
                u.job_then(
                    "Posting comment",
                    move |r| github::submit(&r, github::Action::Comment(id, text)),
                    move |u, notice| {
                        u.inbox.capture();
                        if let Some(reply) = u.inbox.drafts.get_mut(&id)
                            && let Some(repo) = &u.repo
                            && let Err(error) = reply.posted(repo, id, &draft)
                        {
                            return format!("Posted; local reply not updated: {error}");
                        }
                        notice
                    },
                )?;
            }
            Ok(())
        },
    );
}

fn threads(u: &mut Ui, x: i32, y: i32, w: i32, h: i32) {
    let compact = w < 220;
    let first = if compact { 40 } else { 44 };
    let second = if compact { 66 } else { 68 };
    for (offset, width, name, filter) in [
        (0, first, "All", None),
        (first, second, "Issues", Some(false)),
        (
            first + second,
            w - first - second,
            if compact { "PRs" } else { "Pull requests" },
            Some(true),
        ),
    ] {
        let (bg, fg) = if u.inbox.filter == filter {
            (SOFT, FG)
        } else {
            (SIDE, SUB)
        };
        button(x + offset, y + 3, width, 30, name, bg, fg, move |u| {
            u.inbox.filter = filter;
            u.inbox.list = None;
            u.inbox.offset = 0;
            u.redraw = true;
            Ok(())
        });
    }
    let hint = if compact {
        "Recent open · up to 60"
    } else {
        "Recent open items · up to 60"
    };
    label(x + 4, y + 36, w - 8, 32, hint, 13, SUB, FONT);
    let mut list = views::browser(x, y + 68, w, h - 68, SIDE);
    list.set_selection_color(SOFT);
    list.set_text_size(13);
    draw::set_font(FONT, 13);
    lifetime::retire_icons(list.clone());
    let row_icon = (draw::height() + 6).clamp(20, 24);
    let available = f64::from(w - row_icon - app::scrollbar_size() - 8);
    let mut ids = vec![];
    for i in &u.items {
        let pr = i.pull_request.is_some();
        if u.inbox.filter.is_some_and(|f| f != pr) {
            continue;
        }
        let title = i.title.replace(char::is_control, " ");
        let mut row = format!(" #{}  {title}", i.number);
        if draw::width(&row) > available {
            let limit = available - draw::width("…");
            let mut lo = 0;
            let mut hi = row.len();
            while lo < hi {
                let end = row.ceil_char_boundary((lo + hi).div_ceil(2));
                if draw::width(&row[..end]) <= limit {
                    lo = end;
                } else {
                    hi = row.floor_char_boundary(end - 1);
                }
            }
            row.truncate(lo);
            row.push('…');
        }
        list.add(&row);
        let (icon, color) = if pr {
            ("Open pull request", BLUE)
        } else {
            ("Issue", MINT)
        };
        list.set_icon(list.size(), Some(icons::image(icon, row_icon, color)));
        ids.push((i.number, pr));
        if u.request == Some((i.number, pr)) {
            list.select(list.size());
        }
    }
    if ids.is_empty() {
        let text = if !u.sync_error.is_empty() {
            "Refresh failed"
        } else if u.last.is_none() {
            "Loading…"
        } else {
            "No matching items"
        };
        list.add(text);
    }
    list.set_position(u.inbox.offset);
    list.set_trigger(CallbackTrigger::ReleaseAlways);
    list.set_callback(move |b| {
        if let Some(&id) = ids.get(b.value().wrapping_sub(1) as usize) {
            post(move |u| {
                if u.request != Some(id) {
                    u.detail = None;
                    u.request = Some(id);
                    u.poll(true);
                }
                u.redraw = true;
                Ok(())
            });
        }
    });
    u.inbox.list = Some(list);
}

#[test]
fn only_matching_foreground_reads_cover_visits() {
    let fresh = Some(Duration::ZERO);
    let issue = Some((7, false));
    let read = ReadScope::Foreground(issue);
    assert!(
        !State::default()
            .read
            .covers_visit(None, false, fresh, false)
    );
    assert!(!ReadScope::Background.covers_visit(None, true, fresh, false));
    assert!(ReadScope::Foreground(None).covers_visit(None, false, fresh, false));
    assert!(read.covers_visit(issue, true, None, true));
    assert!(read.covers_visit(issue, false, fresh, false));
    assert!(!read.covers_visit(issue, false, Some(FOREGROUND_INTERVAL), false));
    assert!(!read.covers_visit(issue, false, fresh, true));
    assert!(!read.covers_visit(issue, false, None, false));
    assert!(!read.covers_visit(Some((8, false)), true, fresh, false));
    assert!(!read.covers_visit(Some((7, true)), false, fresh, false));
}

#[test]
fn posting_only_retires_the_reviewed_reply() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let repo = Repo {
        root: tmp.path().join("project"),
        data: tmp.path().to_owned(),
        github: Some("example/a".into()),
        local: false,
    };
    workspace::save(&repo.data.join("root.json"), &repo.root)?;
    let mut reply = Reply {
        saved: String::new(),
        text: "  café\n  ".into(),
    };
    reply.flush(&repo, 7)?;
    assert_eq!(repo.reply(7)?, "  café\n  ");
    assert!(repo.reply(9)?.is_empty());
    let mut other = repo.clone();
    other.github = Some("example/b".into());
    assert!(other.reply(7)?.is_empty());
    reply.text.push('!');
    reply.posted(&repo, 7, "  café\n  ")?;
    assert_eq!(repo.reply(7)?, "  café\n  !");
    reply.posted(&repo, 7, "  café\n  !")?;
    assert!(repo.reply(7)?.is_empty());

    reply.text = "reviewed".into();
    reply.flush(&repo, 7)?;
    assert!(repo.save_reply(7, "reviewed", "external edit")?);
    reply.posted(&repo, 7, "reviewed")?;
    assert!(reply.text.is_empty());
    reply.flush(&repo, 7)?;
    assert_eq!(repo.reply(7)?, "external edit");
    Ok(())
}
