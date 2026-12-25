use super::{
    harness::{self, Provider::*},
    process::call,
    workspace::*,
};
use crate::process::Stop;
use anyhow::Result;
use std::{fs, path::Path, thread};
use tempfile::{TempDir, tempdir};

pub(crate) fn fixture() -> Result<(TempDir, Repo)> {
    let d = tempdir()?;
    let project = d.path().join("source tree");
    fs::create_dir(&project)?;
    let git = |args: &[&str]| call(&project, "git", args);
    git(&["init", "-b", "main"])?;
    git(&["config", "user.name", "Zee test"])?;
    git(&["config", "user.email", "test@example.invalid"])?;
    git(&["config", "commit.gpgsign", "false"])?;
    git(&["config", "core.autocrlf", "false"])?;
    fs::write(project.join("file.rs"), "initial\n")?;
    fs::write(project.join(".gitignore"), "cache/\n")?;
    git(&["add", "."])?;
    git(&["commit", "-m", "initial"])?;
    let repo = Repo::open(&project, &d.path().join("data"))?;
    Ok((d, repo))
}

#[test]
fn archived_rows_cannot_replace_notes_after_external_edits() -> Result<()> {
    let (d, repo) = fixture()?;
    let mut c = repo.create("archive", Codex)?;
    let path = repo.data.join(format!("{}.chat", c.id));
    c.done = true;
    c.notes = "λ".repeat(4096);
    save(&path, &c)?;
    let mut row = repo.chat_list()?.remove(0);
    assert!(row.has_notes() && row.active().is_none() && row.active_mut().is_none());
    assert_eq!(repo.managed()?[0].notes, c.notes);
    c.notes = "external λ\nsecond line".into();
    save(&path, &c)?;
    harness::append(&repo.log(&c), "You", "history")?;
    assert_eq!(harness::history(&row.log(&repo))?.0[0].text, "history");
    assert_eq!(repo.chats()?[0].notes, c.notes);
    assert_eq!(repo.managed()?[0].notes, c.notes);
    c.done = false;
    save(&path, &c)?;
    assert!(row.active().is_none());
    let reopened = Repo::open(&repo.root, &d.path().join("data"))?;
    let mut rows = reopened.chat_list()?;
    let active = rows[0].active_mut().unwrap();
    assert_eq!(active.notes, c.notes);
    reopened.update_chat(active, |c| c.provider = Claude)?;
    let saved = reopened.chat_list()?;
    let prompt = harness::prompt(&reopened, saved[0].active().unwrap(), "go")?;
    assert!(prompt.contains("external λ\\nsecond line"));
    Ok(())
}

#[test]
fn restart_isolates_chat_selection_and_cancelled_pr_edits() -> Result<()> {
    let (d, r) = fixture()?;
    call(
        &r.root,
        "git",
        &["remote", "add", "origin", "https://github.com/org/project"],
    )?;
    let reopen = || Repo::open(&r.root, &d.path().join("data"));
    let repo = reopen()?;
    let mut older = repo.create("Same", Codex)?;
    let newer = repo.create("Same", Codex)?;
    repo.remember_chat(&older)?;
    repo.save_pr_draft(&older, "  first  ", "λ\nbody")?;
    repo.save_pr_draft(&newer, "second", "")?;

    let repo = reopen()?;
    let chats = repo.chat_list()?;
    assert_eq!(repo.initial_chat(&chats), Some(1));
    assert_eq!(
        repo.pr_draft(chats[1].active().unwrap())?,
        Some(("  first  ".into(), "λ\nbody".into()))
    );
    assert_eq!(
        repo.pr_draft(chats[0].active().unwrap())?,
        Some(("second".into(), "".into()))
    );
    assert!(repo.status(&older)?.is_empty());
    assert!(!repo.log(&older).exists());
    let (_other_dir, mut other) = fixture()?;
    other.github = repo.github.clone();
    assert_eq!(other.initial_chat(&chats), Some(0));
    assert_eq!(other.pr_draft(&older)?, None);
    let mut changed = repo.clone();
    changed.github = Some("other/project".into());
    assert!(changed.pr_draft(&older).is_err());
    repo.finish(&mut older, None)?;
    assert_eq!(repo.initial_chat(&repo.chat_list()?), Some(0));
    assert_eq!(repo.pr_draft(&older)?, None);
    fs::write(repo.data.join("active.json"), "{")?;
    assert_eq!(repo.initial_chat(&chats), Some(0));
    fs::write(repo.data.join(format!("{}.pr.json", newer.id)), "{")?;
    assert!(repo.pr_draft(&newer).is_err());
    Ok(())
}

#[test]
fn review_tracks_pending_separately_from_branch_changes() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("review", Codex)?;
    let dir = r.tree(&c);
    fs::create_dir(dir.join("src"))?;
    fs::write(dir.join("src/new λ.rs"), "new")?;
    fs::write(dir.join("file.rs"), "edited")?;
    let paths = r.changes(&c)?;
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| p.pending));
    assert!(paths[1].untracked);
    assert_eq!(paths[1].path, "src/new λ.rs");
    r.commit(&c, "both")?;
    let paths = r.changes(&c)?;
    assert_eq!(paths.len(), 2);
    assert!(paths.iter().all(|p| !p.pending && !p.untracked));
    let review = r.review_commit(&c, &paths)?;
    assert!(review.file_diff(&r, &c, "src/new λ.rs")?.contains("+new"));
    assert!(review.file_diff(&r, &c, "*.rs")?.is_empty());
    r.preview_merge(&c)?;
    fs::write(r.root.join("file.rs"), "dirty")?;
    assert!(r.preview_merge(&c).is_err());
    Ok(())
}

#[test]
fn review_labels_pending_deletions_absent_from_branch_diff() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("deletions", Codex)?;
    let dir = r.tree(&c);
    fs::write(dir.join("added"), "new")?;
    r.commit(&c, "add")?;
    fs::remove_file(dir.join("added"))?;
    for staged in [false, true] {
        if staged {
            call(&dir, "git", &["add", "-u"])?;
        }
        let paths = r.changes(&c)?;
        assert_eq!(paths.len(), 1);
        assert!(paths[0].pending && !paths[0].untracked);
        assert_eq!(paths[0].kind, 'D');
        assert!(
            r.review_commit(&c, &paths)?
                .file_diff(&r, &c, "added")?
                .is_empty()
        );
    }
    Ok(())
}

#[test]
fn review_recreated_file_against_head_without_touching_staging() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("recreated", Codex)?;
    let dir = r.tree(&c);
    let git = |args: &[&str]| call(&dir, "git", args);
    fs::write(dir.join("added"), "before")?;
    r.commit(&c, "add")?;
    git(&["rm", "added", "file.rs"])?;
    fs::write(dir.join("added"), "replacement")?;
    fs::write(dir.join("file.rs"), "initial\n")?;
    fs::write(dir.join("new"), "new")?;
    let paths = r.changes(&c)?;
    assert_eq!(paths.len(), 3);
    assert!(
        paths[..2]
            .iter()
            .all(|p| p.pending && p.recreated && !p.untracked)
    );
    assert!(paths[2].untracked && !paths[2].recreated);
    let review = r.review_commit(&c, &paths)?;
    let diff = review.file_diff(&r, &c, "added")?;
    assert!(diff.contains("-before") && diff.contains("+replacement"));
    assert!(!review.matches_head());
    assert!(review.includes("added") && review.includes("new"));
    assert!(!review.includes("file.rs"));
    assert!(!review.has_diff("file.rs"));
    assert!(review.file_diff(&r, &c, "file.rs")?.is_empty());
    fs::write(dir.join("added"), "later")?;
    assert!(review.file_diff(&r, &c, "added").is_err());
    assert!(review.commit(&r, &c, "stale").is_err());
    assert!(git(&["show", ":added"]).is_err());
    fs::write(dir.join("added"), "replacement")?;
    review.commit(&r, &c, "replace")?;
    assert_eq!(
        git(&["diff", "--name-status", "HEAD^", "HEAD"])?,
        "M\tadded\nA\tnew"
    );
    assert_eq!(git(&["show", "HEAD:added"])?, "replacement");
    Ok(())
}

#[test]
fn identical_recreation_keeps_staged_deletion_and_head() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("empty review", Codex)?;
    let dir = r.tree(&c);
    let git = |args: &[&str]| call(&dir, "git", args);
    git(&["rm", "file.rs"])?;
    fs::write(dir.join("file.rs"), "initial\n")?;
    let staged = git(&["write-tree"])?;
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    assert!(review.matches_head());
    assert!(!review.includes("file.rs"));
    let err = review.commit(&r, &c, "draft").unwrap_err();
    assert!(err.to_string().contains("Nothing to commit"));
    assert_eq!(git(&["write-tree"])?, staged);
    assert_eq!(r.head(&c)?, c.start);
    Ok(())
}

#[cfg(unix)]
#[test]
fn executable_recreation_is_not_an_empty_review() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let (_d, r) = fixture()?;
    let c = r.create("mode change", Codex)?;
    let dir = r.tree(&c);
    call(&dir, "git", &["config", "core.filemode", "true"])?;
    call(&dir, "git", &["rm", "file.rs"])?;
    let file = dir.join("file.rs");
    fs::write(&file, "initial\n")?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    assert!(!review.matches_head());
    assert!(review.includes("file.rs"));
    review.commit(&r, &c, "mode only")?;
    assert!(call(&dir, "git", &["ls-tree", "HEAD", "file.rs"])?.starts_with("100755"));
    Ok(())
}

#[test]
fn review_refuses_stale_content_without_disturbing_the_index() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("review", Codex)?;
    let dir = r.tree(&c);
    let file = dir.join("file.rs");
    let new = dir.join("new.txt");
    let git = |args: &[&str]| call(&dir, "git", args);
    fs::write(&file, "staged")?;
    git(&["add", "file.rs"])?;
    fs::write(&file, "reviewed")?;
    fs::write(&new, "new")?;
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    assert_eq!(git(&["show", ":file.rs"])?, "staged");
    assert!(review.file_diff(&r, &c, "file.rs")?.contains("+reviewed"));
    fs::write(&file, "later")?;
    assert!(review.file_diff(&r, &c, "file.rs").is_err());
    assert!(review.commit(&r, &c, "wrong").is_err());
    assert_eq!(git(&["show", ":file.rs"])?, "staged");
    assert_eq!(fs::read_to_string(&file)?, "later");
    fs::write(&file, "reviewed")?;
    fs::write(&new, "subsequent")?;
    assert!(review.commit(&r, &c, "wrong").is_err());
    assert!(git(&["show", ":new.txt"]).is_err());
    fs::write(&new, "new")?;
    git(&["add", "new.txt"])?;
    assert!(review.commit(&r, &c, "wrong").is_err());
    assert_eq!(git(&["show", ":new.txt"])?, "new");
    assert_eq!(r.head(&c)?, c.start);
    let refreshed = r.review_commit(&c, &r.changes(&c)?)?;
    refreshed.commit(&r, &c, "updated")?;
    assert_eq!(git(&["show", "HEAD:file.rs"])?, "reviewed");
    assert!(r.status(&c)?.is_empty());
    Ok(())
}

#[test]
fn review_rejects_transient_preview_of_deleted_file() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("deleted", Codex)?;
    let dir = r.tree(&c);
    let file = dir.join("file.rs");
    fs::write(dir.join(".gitignore"), "other")?;
    fs::remove_file(&file)?;
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    assert!(review.file_diff(&r, &c, "file.rs")?.contains("-initial"));
    fs::write(&file, "Transient")?;
    assert!(review.file_diff(&r, &c, "file.rs").is_err());
    fs::remove_file(file)?;
    assert!(review.file_diff(&r, &c, "file.rs")?.contains("-initial"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn review_rejects_type_and_mode_changes() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (_d, r) = fixture()?;
    let c = r.create("types", Codex)?;
    let dir = r.tree(&c);
    call(&dir, "git", &["config", "core.filemode", "true"])?;
    let path = dir.join("file.rs");
    fs::write(&path, ".gitignore")?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    assert!(review.file_diff(&r, &c, "file.rs").is_err());
    fs::remove_file(&path)?;
    symlink(".gitignore", &path)?;
    assert!(review.file_diff(&r, &c, "file.rs").is_err());
    let refreshed = r.review_commit(&c, &r.changes(&c)?)?;
    assert!(
        refreshed
            .file_diff(&r, &c, "file.rs")?
            .contains("+.gitignore")
    );
    Ok(())
}

#[test]
fn review_respects_index_modes_when_filemode_is_disabled() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("modes", Codex)?;
    let dir = r.tree(&c);
    let git = |args: &[&str]| call(&dir, "git", args);
    git(&["config", "core.filemode", "false"])?;
    git(&["update-index", "--chmod=+x", "file.rs"])?;
    git(&["commit", "-m", "executable"])?;
    fs::write(dir.join("file.rs"), "reviewed")?;
    fs::write(dir.join(".gitignore"), "other")?;
    fs::write(dir.join("new file"), "new")?;
    fs::write(dir.join("staged"), "new")?;
    git(&["add", "--chmod=+x", "staged"])?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (file, mode) in [
            ("file.rs", 0o644),
            (".gitignore", 0o755),
            ("new file", 0o755),
        ] {
            fs::set_permissions(dir.join(file), fs::Permissions::from_mode(mode))?;
        }
    }
    let review = r.review_commit(&c, &r.changes(&c)?)?;
    assert!(review.file_diff(&r, &c, "file.rs")?.contains("+reviewed"));
    assert!(review.file_diff(&r, &c, ".gitignore")?.contains("+other"));
    assert!(review.file_diff(&r, &c, "staged")?.contains("+new"));
    fs::write(dir.join("file.rs"), "later")?;
    assert!(review.commit(&r, &c, "stale").is_err());
    assert!(git(&["ls-files", "-s", "file.rs"])?.starts_with("100755 "));
    fs::write(dir.join("file.rs"), "reviewed")?;
    review.commit(&r, &c, "content")?;
    for (file, mode) in [
        ("file.rs", "100755"),
        (".gitignore", "100644"),
        ("new file", "100644"),
        ("staged", "100755"),
    ] {
        assert!(git(&["ls-tree", "HEAD", "--", file])?.starts_with(mode));
    }
    assert!(r.status(&c)?.is_empty());
    Ok(())
}

#[test]
fn isolated_roots_and_restart() -> Result<()> {
    let (d, r) = fixture()?;
    let mut a = r.create("first", Codex)?;
    let b = r.create("second", Antigravity)?;
    assert_ne!(r.tree(&a), r.tree(&b));
    fs::write(r.tree(&a).join("file.rs"), "private")?;
    assert_eq!(fs::read_to_string(r.tree(&b).join("file.rs"))?, "initial\n");
    assert_eq!(fs::read_to_string(r.root.join("file.rs"))?, "initial\n");
    r.update_chat(&mut a, |c| c.provider = Claude)?;
    let restored = Repo::open(&r.root, &d.path().join("data"))?.chats()?;
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[1].provider, Claude);
    assert!(r.finish(&mut a, None).is_err());
    assert_eq!(fs::read_to_string(r.tree(&a).join("file.rs"))?, "private");
    Ok(())
}

#[test]
fn refuses_ignored_untracked_and_staged_data() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut a = r.create("first", Codex)?;
    let path = r.tree(&a);
    fs::create_dir(path.join("cache"))?;
    fs::write(path.join("cache/private"), "keep")?;
    assert!(r.finish(&mut a, None).is_err());
    assert!(path.join("cache/private").exists());
    fs::remove_file(path.join("cache/private"))?;
    fs::write(path.join("new file"), "keep")?;
    assert!(r.finish(&mut a, None).is_err());
    call(&path, "git", &["add", "."])?;
    assert!(r.finish(&mut a, None).is_err());
    assert!(path.join("new file").exists());
    Ok(())
}

#[test]
fn clean_merged_sha_required_for_automatic_cleanup() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut c = r.create("chat", Claude)?;
    fs::write(r.tree(&c).join("file.rs"), "pending")?;
    r.commit(&c, "add")?;
    let old = c.start.clone();
    assert!(r.finish(&mut c, Some(&old)).is_err());
    let head = r.head(&c)?;
    r.finish(&mut c, Some(&head))?;
    assert!(r.chats()?[0].done);
    assert!(!r.tree(&c).exists());
    assert_eq!(call(&r.root, "git", &["rev-parse", &c.branch()])?, head);
    assert!(r.checked(&c).is_err());
    Ok(())
}

#[test]
fn local_merge_fast_forward_and_refuse_divergence() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut a = r.create("one", Claude)?;
    let b = r.create("two", Claude)?;
    for c in [&a, &b] {
        fs::write(r.tree(c).join("file.rs"), &c.title)?;
        r.commit(c, &c.title)?;
    }
    fs::write(r.root.join("extra"), "keep")?;
    assert!(r.merge_local(&a).is_err());
    fs::remove_file(r.root.join("extra"))?;
    r.merge_local(&a)?;
    r.finish(&mut a, None)?;
    assert!(r.merge_local(&b).is_err());
    assert_eq!(fs::read_to_string(r.root.join("file.rs"))?, "one");
    assert!(r.tree(&b).exists());
    Ok(())
}

#[test]
fn combined_checkout_check_rejects_detached_and_foreign_worktrees() -> Result<()> {
    let (_data, repo) = fixture()?;
    let chat = repo.create("verify", Codex)?;
    let dir = repo.tree(&chat);
    assert_eq!(repo.checked(&chat)?, dir);
    call(&dir, "git", &["switch", "--detach"])?;
    assert!(repo.checked(&chat).is_err());
    call(&dir, "git", &["switch", &chat.branch()])?;
    assert_eq!(repo.checked(&chat)?, dir);
    let (_other_data, other) = fixture()?;
    let foreign = other.create("foreign", Codex)?;
    call(
        &other.tree(&foreign),
        "git",
        &["branch", "-m", &chat.branch()],
    )?;
    let original = fs::read(dir.join(".git"))?;
    fs::copy(other.tree(&foreign).join(".git"), dir.join(".git"))?;
    assert!(repo.checked(&chat).is_err());
    fs::write(dir.join(".git"), original)?;
    assert_eq!(repo.checked(&chat)?, dir);
    Ok(())
}

#[test]
fn changed_branch_and_forged_ids_fail_closed() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut a = r.create("a", Codex)?;
    call(&r.tree(&a), "git", &["switch", "-c", "different"])?;
    assert!(r.finish(&mut a, None).is_err());
    a.id = "../../source tree".into();
    assert!(r.update_chat(&mut a, |_| {}).is_err());
    assert!(r.checked(&a).is_err());
    assert!(r.root.join("file.rs").exists());
    Ok(())
}

#[test]
fn no_fallback_when_missing_or_empty() -> Result<()> {
    let d = tempdir()?;
    let home = d.path().join("data");
    assert!(Repo::open(d.path(), &home).is_err());
    call(d.path(), "git", &["init"])?;
    assert!(Repo::open(d.path(), &home).is_err());
    let (_d, r) = fixture()?;
    let c = r.create("chat", Claude)?;
    fs::rename(r.tree(&c), r.data.join("moved"))?;
    assert!(r.commit(&c, "no").is_err());
    assert!(harness::turn(&r, &c, "hello", &Stop::default(), |_| {}).is_err());
    Ok(())
}

#[test]
fn editor_blocks_traversal_binary_stale_and_existing_files() -> Result<()> {
    let d = tempdir()?;
    let root = d.path();
    for path in [
        "../file",
        "/file",
        ".git/config",
        ".GIT/HEAD",
        "x:stream",
        "",
    ] {
        assert!(safe_path(root, Path::new(path)).is_err());
    }
    let p = Path::new("新.rs");
    write_file(root, p, None, "🦀")?;
    assert!(write_file(root, p, None, "overwrite").is_err());
    assert!(write_file(root, p, Some("stale"), "overwrite").is_err());
    assert_eq!(read_file(root, p)?, "🦀");
    write_file(root, p, Some("🦀"), "ok")?;
    fs::write(root.join(p), b"x\0y")?;
    assert!(read_file(root, p).is_err());
    fs::write(root.join(p), vec![0; 2 * 1024 * 1024 + 1])?;
    assert!(read_file(root, p).is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_and_keeps_executable_mode() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let d = tempdir()?;
    let root = d.path();
    let p = Path::new("script");
    fs::write(root.join(p), "test")?;
    fs::set_permissions(root.join(p), fs::Permissions::from_mode(0o755))?;
    write_file(root, p, Some("test"), "updated")?;
    assert_eq!(root.join(p).metadata()?.permissions().mode() & 0o777, 0o755);
    symlink(root, root.join("link"))?;
    assert!(read_file(root, Path::new("link/script")).is_err());
    Ok(())
}

#[test]
fn strict_origin_parsing() {
    for url in [
        "git@github.com:a/b.git",
        "https://github.com/a/b/",
        "ssh://git@github.com/a/b.git",
    ] {
        assert_eq!(github_repo(url).as_deref(), Some("a/b"));
    }
    for bad in [
        "https://github.com/x/y/issues",
        "https://example.com/a/b",
        "https://github.com/x/..",
        "git@github.com:/x",
        "https://github.com/a/$b",
    ] {
        assert_eq!(github_repo(bad), None);
    }
}

#[test]
fn large_history_keeps_goal_notes_recent_and_full_local_copy() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut c = r.create("chat", Codex)?;
    r.update_chat(&mut c, |c| c.notes = "never skip tests".into())?;
    let log = r.log(&c);
    harness::append(&log, "You", "initial goal")?;
    for _ in 0..60 {
        harness::append(&log, "Claude Code", &"🦀".repeat(5000))?;
    }
    harness::append(&log, "You", "latest intent")?;
    let text = harness::prompt(&r, &c, "keep going")?;
    for marker in [
        "initial goal",
        "never skip tests",
        "latest intent",
        "keep going",
        "\"earlier_turns_omitted\":true",
    ] {
        assert!(text.contains(marker));
    }
    assert!(text.len() < 104 * 1024);
    assert!(fs::metadata(log)?.len() > 1_000_000);
    Ok(())
}

#[test]
fn switching_after_an_oversized_reply_keeps_the_tail_and_retry_once() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut c = r.create("long thread", OpenCode)?;
    let log = r.log(&c);
    harness::append(&log, "You", "initial request")?;
    harness::append(
        &log,
        "OpenCode",
        &format!("{}last file: एक.rs", "🦀".repeat(42000)),
    )?;
    harness::append(&log, "OpenCode", "final chunk")?;
    harness::append(&log, "You", "resume this\n")?;
    harness::append(&log, "Status", "Turn interrupted")?;
    for provider in [Codex, Claude, Antigravity, OpenCode] {
        r.update_chat(&mut c, |c| c.provider = provider)?;
        for request in ["resume this\n\n", "what changed?"] {
            let prompt = harness::prompt(&r, &c, request)?;
            for marker in [
                "initial request",
                "last file: एक.rs",
                "final chunk",
                "resume this",
            ] {
                assert_eq!(prompt.matches(marker).count(), 1, "{marker}");
            }
            assert!(prompt.contains("\"earlier_turns_omitted\":true"));
            assert!(prompt.len() < 104 * 1024);
        }
    }
    Ok(())
}

#[test]
fn merged_cleanup_rejects_an_unexpected_archive_before_removal() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut c = r.create("chat", Claude)?;
    let head = r.head(&c)?;
    let path = r.data.join(format!("{}.chat", c.id));
    let mut archived = c.clone();
    archived.done = true;
    save(&path, &archived)?;
    let err = r.finish(&mut c, Some(&head)).unwrap_err();
    assert!(err.to_string().contains("Chat changed"));
    assert_eq!(r.head(&c)?, head);
    assert_eq!(r.chats()?, [archived.clone()]);
    let mut recovered = r.managed()?.remove(0);
    assert_eq!(recovered, archived);
    r.finish(&mut recovered, Some(&head))?;
    assert!(!r.tree(&c).exists());
    assert_eq!(r.chats()?, [archived]);
    Ok(())
}

#[test]
fn external_restore_during_edit_wins_over_staged_save() -> Result<()> {
    let (_d, repo) = fixture()?;
    let mut c = repo.create("chat", Codex)?;
    let path = repo.data.join(format!("{}.chat", c.id));
    let mut restored = c.clone();
    restored.notes = "replacement".into();
    let result = repo.update_chat(&mut c, |chat| {
        chat.notes = "not saved".into();
        save(&path, &restored).unwrap();
    });
    assert!(result.is_err());
    assert!(c.notes.is_empty());
    assert_eq!(repo.current_chat(&c)?, restored);
    repo.check_chat(&restored)?;
    assert_eq!(repo.chats()?, [restored]);
    Ok(())
}

#[test]
fn concurrent_pin_saves_have_one_winner() -> Result<()> {
    let (_d, repo) = fixture()?;
    let chat = repo.create("chat", Codex)?;
    let start = std::sync::Barrier::new(2);
    let save_pin = |pin: &str| {
        let mut row = chat.clone();
        start.wait();
        let saved = repo.update_chat(&mut row, |c| c.notes = pin.into());
        if saved.is_err() {
            assert_eq!(row, chat);
        }
        saved.ok().map(|()| row)
    };
    let results = thread::scope(|scope| {
        let other = scope.spawn(|| save_pin("first"));
        [save_pin("second"), other.join().unwrap()]
    });
    let winners: Vec<_> = results.into_iter().flatten().collect();
    assert_eq!(winners.len(), 1);
    assert_eq!(repo.chats()?, winners);
    Ok(())
}

#[test]
fn stale_chat_cannot_replace_pins_send_or_remove_checkout() -> Result<()> {
    let (d, r) = fixture()?;
    let mut stale = r.create("New chat", Codex)?;
    let other = Repo::open(&r.root, &d.path().join("data"))?;
    let mut current = other.chats()?.remove(0);
    let pin = "Preserve 日本語\nand public APIs";
    other.update_chat(&mut current, |c| c.notes = pin.into())?;
    assert!(r.update_chat(&mut stale, |c| c.provider = Claude).is_err());
    assert!(r.update_chat(&mut stale, |c| c.notes.clear()).is_err());
    assert!(
        r.update_chat(&mut stale, |c| c.title = "First".into())
            .is_err()
    );
    assert!(r.update_chat(&mut stale, |c| c.pr = Some(1)).is_err());
    assert!(harness::prompt(&r, &stale, "continue").is_err());
    assert!(r.finish(&mut stale, None).is_err());
    assert_eq!(r.chats()?, [current.clone()]);
    assert!(r.checked(&stale).is_ok());
    let mut fresh = r.chats()?.remove(0);
    let guard = other.lock_live_chat(&current)?;
    assert!(r.update_chat(&mut fresh, |c| c.notes.clear()).is_err());
    assert!(r.finish(&mut fresh, None).is_err());
    drop(guard);
    r.update_chat(&mut fresh, |c| c.provider = Claude)?;
    assert!(harness::prompt(&r, &fresh, "continue")?.contains(&serde_json::to_string(pin)?));
    let tree = r.tree(&fresh);
    let dir = tree.to_str().unwrap();
    call(&r.root, "git", &["worktree", "lock", dir])?;
    assert!(r.finish(&mut fresh, None).is_err());
    assert_eq!(r.chats()?, [fresh.clone()]);
    call(&r.root, "git", &["worktree", "unlock", dir])?;
    r.update_chat(&mut fresh, |c| c.notes.clear())?;
    r.finish(&mut fresh, None)?;
    assert!(fresh.done && fresh.notes.is_empty());
    assert!(
        other
            .update_chat(&mut current, |c| c.provider = Claude)
            .is_err()
    );
    assert_eq!(r.chats()?, [fresh]);
    Ok(())
}

#[test]
fn recovered_cleanup_rejects_restored_records_even_with_identical_notes() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("chat", Claude)?;
    let path = r.data.join(format!("{}.chat", c.id));
    let mut archived = c.clone();
    archived.done = true;
    save(&path, &archived)?;
    let mut recovered = r.managed()?.remove(0);
    save(&path, &c)?;
    assert!(r.finish(&mut recovered, None).is_err());
    fs::remove_file(&path)?;
    let mut missing = r.managed()?.remove(0);
    save(&path, &c)?;
    assert!(r.finish(&mut missing, None).is_err());
    assert!(r.checked(&c).is_ok());
    assert_eq!(r.chats()?, [c]);
    Ok(())
}

#[test]
fn concurrent_creation_and_bulk_cleanup() -> Result<()> {
    let (_d, r) = fixture()?;
    let all: Vec<_> = (0..8)
        .map(|i| {
            let repo = r.clone();
            thread::spawn(move || repo.create(&format!("chat {i}"), Codex))
        })
        .collect();
    let mut chats = Vec::new();
    for t in all {
        chats.push(t.join().unwrap()?);
    }
    assert_eq!(r.chats()?.len(), 8);
    let removals: Vec<_> = chats
        .into_iter()
        .map(|mut c| {
            let repo = r.clone();
            thread::spawn(move || repo.finish(&mut c, None))
        })
        .collect();
    for task in removals {
        task.join().unwrap()?;
    }
    assert!(r.chats()?.iter().all(|chat| chat.done));
    assert_eq!(
        call(&r.root, "git", &["worktree", "list", "--porcelain"])?
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count(),
        1
    );
    Ok(())
}

#[cfg(unix)]
mod cli {
    use super::*;
    use crate::{
        github::{self, Action},
        process,
    };
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    fn stub(bin: &Path, exe: &str, script: &str) -> Result<()> {
        let path = bin.join(exe);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n"))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        process::TEST_BIN.with(|p| *p.borrow_mut() = Some(bin.to_owned()));
        Ok(())
    }
    #[test]
    fn pin_changed_during_codex_startup_is_not_sent_or_logged() -> Result<()> {
        let (d, r) = fixture()?;
        let c = r.create("chat", Codex)?;
        let mut newer = c.clone();
        newer.notes = "new instructions".into();
        save(&r.data.join("replacement"), &newer)?;
        stub(
            d.path(),
            "codex",
            r#"
read -r _
echo '{"id":1,"result":{}}'
read -r _
read -r _
mv ../replacement "../${PWD##*/}.chat"
echo '{"id":2,"result":{"thread":{"id":"chat"},"sandbox":{"type":"workspaceWrite"}}}'
read -r _ && touch unexpected
"#,
        )?;
        for _ in 0..2 {
            let err = harness::turn(&r, &c, "continue", &Stop::default(), |_| {}).unwrap_err();
            assert!(err.to_string().contains("Chat changed"), "{err}");
            assert!(!r.log(&c).exists() && !r.tree(&c).join("unexpected").exists());
            assert_eq!(r.chats()?, [newer.clone()]);
        }
        let mut rows = r.chat_list()?;
        let fresh = rows[0].active_mut().unwrap();
        r.update_chat(fresh, |c| c.provider = Claude)?;
        stub(
            d.path(),
            "claude",
            r#"
cat > ../received
grep -q 'new instructions' ../received
grep -q 'continue' ../received
echo '{"type":"result","subtype":"success","result":"retry succeeded"}'"#,
        )?;
        harness::turn(&r, fresh, "continue", &Stop::default(), |_| {})?;
        let messages = harness::history(&r.log(fresh))?.0;
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].text, "continue");
        assert_eq!(messages[1].text, "retry succeeded");
        Ok(())
    }

    #[test]
    fn git_error_after_deletion_archives_and_reports_failure() -> Result<()> {
        let (d, r) = fixture()?;
        let mut c = r.create("chat", Codex)?;
        r.update_chat(&mut c, |chat| chat.notes = "keep pin".into())?;
        stub(
            d.path(),
            "git",
            r#"
if test "$1 $2" = "worktree remove"; then
    git "$@"
    echo "administrative cleanup failed" >&2
    exit 255
fi
exec git "$@"
"#,
        )?;
        let err = r.finish(&mut c, None).unwrap_err();
        assert!(format!("{err:#}").contains("administrative cleanup failed"));
        assert!(!r.tree(&c).exists());
        assert!(c.done && c.notes == "keep pin");
        assert_eq!(r.chats()?, [c]);
        Ok(())
    }

    #[test]
    fn retained_checkout_restores_only_real_missing_records() -> Result<()> {
        for original in [true, false] {
            let (d, r) = fixture()?;
            let mut c = r.create("chat", Codex)?;
            r.update_chat(&mut c, |chat| chat.notes = "only pin".into())?;
            let path = r.data.join(format!("{}.chat", c.id));
            if !original {
                fs::remove_file(&path)?;
                c = r.managed()?.remove(0);
            }
            stub(
                d.path(),
                "git",
                r#"
if test "$1 $2" = "worktree remove"; then
    rm -f "$3.chat"
    echo "retained checkout" >&2
    exit 1
fi
exec git "$@"
"#,
            )?;
            let err = r.finish(&mut c, None).unwrap_err();
            assert!(format!("{err:#}").contains("retained checkout"));
            assert!(!path.exists());
            assert_eq!(
                r.data.join(format!("{}.archiving", c.id)).exists(),
                original
            );
            let reopened = Repo::open(&r.root, &d.path().join("data"))?;
            if original {
                assert_eq!(reopened.chats()?, [c.clone()]);
                assert_eq!(c.notes, "only pin");
            } else {
                assert!(reopened.chats()?.is_empty() && !path.exists());
            }
            assert!(r.checked(&c).is_ok());
        }
        Ok(())
    }

    #[test]
    fn interrupted_placeholder_never_becomes_a_chat() -> Result<()> {
        for removed in [false, true] {
            let (_d, r) = fixture()?;
            let c = r.create("chat", Codex)?;
            let path = r.data.join(format!("{}.chat", c.id));
            fs::remove_file(&path)?;
            let placeholder = r.managed()?.remove(0);
            let marker = path.with_extension("archiving");
            save(&marker, &(false, &placeholder))?;
            if removed {
                call(
                    &r.root,
                    "git",
                    &["worktree", "remove", r.tree(&c).to_str().unwrap()],
                )?;
            }
            assert!(r.chat_list()?.is_empty());
            assert!(!path.exists() && !marker.exists());
            assert_eq!(r.managed()?.is_empty(), removed);
        }
        Ok(())
    }

    #[test]
    fn partial_checkout_isolated_until_repaired() -> Result<()> {
        let (d, r) = fixture()?;
        let mut c = r.create("partial", Codex)?;
        r.update_chat(&mut c, |chat| chat.notes = "preserved".into())?;
        let other = r.create("unaffected", Claude)?;
        stub(
            d.path(),
            "git",
            r#"
if test "$1 $2" = "worktree remove"; then
    mv "$3/.git" "$3/held"
    echo "partial removal" >&2
    exit 1
fi
exec git "$@"
"#,
        )?;
        let err = r.finish(&mut c, None).unwrap_err();
        assert!(format!("{err:#}").contains("partial removal"));
        let reopened = Repo::open(&r.root, &d.path().join("data"))?;
        let (rows, warning) = reopened.chat_list_with_warning()?;
        assert!(warning.contains("Repair the checkout"));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].active(), Some(&other));
        assert_eq!(reopened.managed()?, [other]);
        let marker = r.data.join(format!("{}.archiving", c.id));
        assert!(marker.is_file());
        fs::rename(r.tree(&c).join("held"), r.tree(&c).join(".git"))?;
        assert!(reopened.chats()?.contains(&c));
        assert!(!marker.exists());
        Ok(())
    }

    #[test]
    fn failed_remove_never_rewrites_a_late_restore() -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        for missing in [false, true] {
            let (d, r) = fixture()?;
            let mut c = r.create("chat", Codex)?;
            let path = r.data.join(format!("{}.chat", c.id));
            let mut restored = c.clone();
            restored.notes = "external pin".into();
            if missing {
                fs::remove_file(&path)?;
                c = r.managed()?.remove(0);
            }
            let replacement = r.data.join("replacement");
            save(&replacement, &restored)?;
            let inode = replacement.metadata()?.ino();
            stub(
                d.path(),
                "git",
                r#"
if test "$1 $2" = "worktree remove"; then
    mv "${3%/*}/replacement" "$3.chat"
    echo "refused removal" >&2
    exit 1
fi
exec git "$@"
"#,
            )?;
            let err = r.finish(&mut c, None).unwrap_err();
            assert!(format!("{err:#}").contains("refused removal"));
            assert_eq!(path.metadata()?.ino(), inode);
            assert_eq!(r.chats()?, [restored.clone()]);
            assert!(r.checked(&restored).is_ok());
        }
        Ok(())
    }

    #[test]
    fn interrupted_archive_recovers_after_data_access_returns() -> Result<()> {
        for removed in [false, true] {
            let (d, r) = fixture()?;
            let mut c = r.create("chat", Codex)?;
            let stale = c.clone();
            let mut latest = c.clone();
            latest.notes = "late restore".into();
            save(&r.data.join("replacement"), &latest)?;
            if removed {
                fs::write(r.data.join("allow-remove"), "")?;
            }
            stub(
                d.path(),
                "git",
                r#"
if test "$1 $2" = "worktree remove"; then
    data=${3%/*}
    mv "$data/replacement" "$3.chat"
    status=1
    if test -f "$data/allow-remove"; then
        git "$@"
        status=0
    else
        echo "refused removal" >&2
    fi
    chmod 500 "$data"
    if test -w "$data"; then
        # Root bypasses mode bits. Block the same finalization paths.
        if test "$status" = 0; then
            mv "$3.chat" "$data/held"
            mkdir "$3.chat"
        else
            mv "$3.archiving" "$data/held"
            mkdir "$3.archiving"
        fi
    fi
    exit "$status"
fi
exec git "$@"
"#,
            )?;
            let result = r.finish(&mut c, None);
            fs::set_permissions(&r.data, fs::Permissions::from_mode(0o700))?;
            let path = r.data.join(format!("{}.chat", c.id));
            let marker = r.data.join(format!("{}.archiving", c.id));
            if r.data.join("held").exists() {
                let blocked = if removed { &path } else { &marker };
                fs::remove_dir(blocked)?;
                fs::rename(r.data.join("held"), blocked)?;
            }
            let error = format!("{:#}", result.unwrap_err());
            if removed {
                assert!(error.contains("archive pending"), "{error}");
            } else {
                assert!(
                    error.contains("refused removal") && error.contains("pending cleanup"),
                    "{error}"
                );
            }
            assert!(marker.is_file());
            assert_eq!(serde_json::from_slice::<Chat>(&fs::read(&path)?)?, latest);
            assert_eq!(r.tree(&c).exists(), !removed);
            assert!(r.check_chat(&stale).is_err());
            assert!(r.check_chat(&latest).is_err());
            let reopened = Repo::open(&r.root, &d.path().join("data"))?;
            let rows = reopened.chat_list()?;
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].done(), removed);
            assert!(rows[0].has_notes());
            latest.done = removed;
            assert_eq!(reopened.chats()?, [latest]);
            assert!(!marker.exists());
        }
        Ok(())
    }

    #[test]
    fn cleanup_reconciles_external_restore_during_git_remove() -> Result<()> {
        for recovered in [false, true] {
            let (d, r) = fixture()?;
            let mut c = r.create("chat", Codex)?;
            let path = r.data.join(format!("{}.chat", c.id));
            if recovered {
                c.done = true;
                save(&path, &c)?;
                c = r.managed()?.remove(0);
            }
            let mut newer = c.clone();
            newer.done = false;
            newer.notes = "late pin".into();
            save(&r.data.join("replacement"), &newer)?;
            stub(
                d.path(),
                "git",
                r#"
if test "$1 $2" = "worktree remove"; then
    mv "${3%/*}/replacement" "$3.chat"
fi
exec git "$@"
"#,
            )?;
            r.finish(&mut c, None)?;
            newer.done = true;
            assert_eq!(c, newer);
            assert_eq!(r.chats()?, [newer]);
            assert!(!r.tree(&c).exists());
        }
        Ok(())
    }

    #[test]
    fn opencode_login_is_not_a_version_check() -> Result<()> {
        use harness::Account;
        let dir = tempdir()?;
        for (version, answer, state) in [
            ("opencode v2.6.6", "[]", Account::Configured),
            ("opencode v2.6.6", r#"[{"id":"local"}]"#, Account::Connected),
            ("2.6.6", "not JSON", Account::Unverified),
            ("1.19.6", "[]", Account::Legacy),
        ] {
            stub(
                dir.path(),
                "opencode",
                &format!(
                    r#"
case "$*" in
    --version) echo '{version}';;
    'auth list --format json --standalone') echo '{answer}';;
    *) exit 1;;
esac"#
                ),
            )?;
            assert_eq!(harness::check(Some(OpenCode)), state);
        }
        Ok(())
    }
    #[test]
    fn restricted_rejects_unsupported_or_unconfirmed_policies_before_prompt() -> Result<()> {
        let (d, repo) = fixture()?;
        let mut chat = repo.create("policy", Antigravity)?;
        stub(d.path(), "agy", "touch unexpected")?;
        stub(
            d.path(),
            "codex",
            r#"
read -r _
echo '{"id":1,"result":{}}'
read -r _
read -r thread
echo "$thread" | grep -q read-only
echo '{"id":2,"result":{"thread":{"id":"chat"},"sandbox":{"type":"workspaceWrite"}}}'
read -r _ && touch unexpected
"#,
        )?;
        for (p, reason) in [
            (Antigravity, "not a permission boundary"),
            (Codex, "did not confirm"),
        ] {
            repo.update_chat(&mut chat, |c| c.provider = p)?;
            let err = harness::run_turn(
                &repo,
                &chat,
                "inspect",
                &Stop::default(),
                &harness::Options {
                    access: harness::Access::Restricted,
                    ..Default::default()
                },
                &Default::default(),
                |_| {},
            )
            .unwrap_err();
            assert!(err.to_string().contains(reason), "{err}");
            assert!(!repo.tree(&chat).join("unexpected").exists());
            assert!(harness::history(&repo.log(&chat))?.0.is_empty());
        }
        Ok(())
    }
    #[test]
    fn interrupted_codex_never_replays_or_commits_partial_text() -> Result<()> {
        let (d, r) = fixture()?;
        let chat = r.create("chat", Codex)?;
        stub(
            d.path(),
            "codex",
            r#"
test "$*" = "app-server"
read -r _
echo '{"id":1,"result":{}}'
read -r _
read -r _
echo '{"id":2,"result":{"thread":{"id":"chat"},"sandbox":{"type":"workspaceWrite"}}}'
read -r _
echo once >> turn_count
echo '{"id":3,"result":{"turn":{"id":"t"}}}'
echo '{"method":"item/agentMessage/delta","params":{"threadId":"unrelated","turnId":"t","itemId":"m","delta":"wrong"}}'
echo '{"method":"item/agentMessage/delta","params":{"threadId":"chat","turnId":"other","itemId":"m","delta":"wrong"}}'
echo '{"method":"item/reasoning/summaryTextDelta","params":{"threadId":"chat","turnId":"t","delta":"private"}}'
echo '{"method":"item/agentMessage/delta","params":{"threadId":"chat","turnId":"t","itemId":"m","delta":"partial"}}'
echo '{"method":"turn/completed","params":{"threadId":"chat","turn":{"id":"t","status":"failed"}}}'
"#,
        )?;
        let mut output = String::new();
        let error = harness::turn(&r, &chat, "explain", &Stop::default(), |s| {
            output.push_str(s)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "Codex • Turn interrupted");
        assert_eq!(
            fs::read_to_string(r.tree(&chat).join("turn_count"))?,
            "once\n"
        );
        assert_eq!(output, "partial");
        let log = fs::read_to_string(r.log(&chat))?;
        assert!(
            log.contains("(interrupted)") && !log.contains("private") && !log.contains("wrong")
        );
        assert!(!harness::prompt(&r, &chat, "try again")?.contains("partial"));
        Ok(())
    }
    #[test]
    fn real_pipes_across_all_providers() -> Result<()> {
        let (d, r) = fixture()?;
        let mut c = r.create("chat", Codex)?;
        stub(
            d.path(),
            "codex",
            r#"
test "$*" = 'app-server'
read -r init
echo '{"id":1,"result":{}}'
read -r ready
read -r thread
echo "$thread"|grep -q workspace-write
echo '{"id":2,"result":{"thread":{"id":"chat"},"sandbox":{"type":"workspaceWrite"}}}'
read -r prompt
echo "$prompt"|grep -q 'first task'
echo edited > file.rs
echo '{"id":3,"result":{"turn":{"id":"t"}}}'
echo '{"method":"item/agentMessage/delta","params":{"threadId":"chat","turnId":"t","itemId":"m","delta":"Codex "}}'
echo '{"method":"item/completed","params":{"threadId":"chat","turnId":"t","item":{"type":"agentMessage","id":"m","text":"Codex reply"}}}'
echo '{"method":"turn/completed","params":{"threadId":"chat","turn":{"id":"t","status":"completed"}}}' "#,
        )?;
        stub(
            d.path(),
            "claude",
            r#"
test "$*" = '-p --no-session-persistence --output-format stream-json --verbose --permission-mode default'
test "$(cat file.rs)" = edited
grep -q 'Codex reply'
echo '{"type":"assistant","message":{"content":[{"type":"text","text":"Claude reply"}]}}'
echo '{"type":"result","subtype":"success","result":"Claude reply"}'"#,
        )?;
        stub(
            d.path(),
            "agy",
            r#"
test "$*" = '--no-server --input-format stream-json --output-format stream-json'
read -r msg
echo "$msg" | grep -q 'Claude reply'
echo "$msg" | grep -q 'Codex reply'
echo '{"event":"step_update","step_update":{"step_type":"agent_response","text_delta":"final"}}'
echo '{"event":"result","result":{"status":"SUCCESS","response":"final"}}'"#,
        )?;
        for (p, input, expected) in [
            (Codex, "first task", "Codex reply"),
            (Claude, "second", "Claude reply"),
            (Antigravity, "third", "final"),
        ] {
            r.update_chat(&mut c, |c| c.provider = p)?;
            let mut output = String::new();
            harness::turn(&r, &c, input, &Stop::default(), |s| output.push_str(s))?;
            assert_eq!(output.trim(), expected);
        }
        assert_eq!(harness::history(&r.log(&c))?.0.len(), 6);
        assert_eq!(fs::read_to_string(r.root.join("file.rs"))?, "initial\n");
        Ok(())
    }
    #[test]
    fn errors_and_incomplete_streams_never_report_success() -> Result<()> {
        let (d, r) = fixture()?;
        let c = r.create("chat", Codex)?;
        for body in [
            "read -r _;exit 1",
            "read -r _;echo 'not json'",
            "read -r _;echo '{\"type\":\"turn.completed\"}'",
            "read -r _;echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"partial\"}}'",
        ] {
            stub(d.path(), "codex", body)?;
            assert!(harness::turn(&r, &c, "do it", &Stop::default(), |_| {}).is_err());
        }
        assert!(r.checked(&c).is_ok());
        Ok(())
    }
    #[test]
    fn timeout_and_cancel_process_group() -> Result<()> {
        let d = tempdir()?;
        let start = Instant::now();
        let stop = Stop::default();
        let signal = stop.clone();
        // Cancel only once the shell has started its child. The marker will
        // appear during the timeout test if cancellation misses descendants.
        let mut ready = Vec::new();
        let cancelled = process::run(
            d.path(),
            "sh",
            &["-c", "(sleep 0.6; touch leaked) & echo ready; wait"],
            Some(vec![]),
            &stop,
            15,
            |part| {
                ready.extend_from_slice(part);
                if ready.ends_with(b"\n") {
                    signal.store(true, Ordering::Release);
                }
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(ready, b"ready\n", "{cancelled:#}");
        assert!(cancelled.to_string().contains("Stopped"), "{cancelled:#}");
        let expired = process::run(
            d.path(),
            "sh",
            &["-c", "sleep 20 & wait"],
            None,
            &Stop::default(),
            1,
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(expired.to_string().contains("timed out"), "{expired:#}");
        assert!(
            !d.path().join("leaked").exists(),
            "cancelled child kept running"
        );
        assert!(start.elapsed() < Duration::from_secs(5));
        Ok(())
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn transient_busy_executable_launches_once() -> Result<()> {
        let d = tempdir()?;
        stub(d.path(), "finishing-install", "echo launched >> calls")?;
        let handle = fs::OpenOptions::new()
            .write(true)
            .open(d.path().join("finishing-install"))?;
        let release = thread::spawn(move || {
            thread::sleep(Duration::from_millis(25));
            drop(handle);
        });
        call(d.path(), "finishing-install", &[])?;
        release.join().unwrap();
        assert_eq!(fs::read_to_string(d.path().join("calls"))?, "launched\n");
        Ok(())
    }
    #[test]
    fn github_routes_bodies_and_stale_merge() -> Result<()> {
        let (d, mut r) = fixture()?;
        r.github = Some("org/project".into());
        stub(
            d.path(),
            "gh",
            r##"
test "$1" = api
test "$3" = github.com
case "$6" in
    *issues\?*) echo '[{"number":1,"title":"Issue","labels":[],"comments":1}]';;
    */issues/1) echo '{"title":"Issue","user":{"login":"tester"},"comments":1}';;
    */issues/1/comments\?*) echo '[{"body":"test123","user":{"login":"tester"}}]';;
    */issues/1/comments) grep -q '"body":"posted"' && echo '{}';;
    */issues/1/labels) grep -q '"labels":\["bug"\]' && echo '[]';;
    */issues) grep -q '"title":"a"' && echo '{"html_url":"created"}';;
    */pulls/2) echo '{"head":{"sha":"abcdef"},"base":{"ref":"main"},"state":"open"}';;
    */pulls/2/merge) test "$5" = PUT; grep -q '"sha":"abcdef"' && echo '{"merged":true}';;
    *) exit 5;;
esac
"##,
        )?;
        assert_eq!(github::inbox(&r)?[0].number, 1);
        let detail = github::detail(&r, 1, false)?;
        assert!(detail.text.contains("test123"));
        assert_eq!(&detail.text[detail.headings[0].clone()], "#1  Issue\n");
        assert!(detail.text[detail.headings[2].clone()].contains("@tester"));
        assert_eq!(
            github::submit(&r, Action::Issue("a".into(), "b".into()))?,
            "created"
        );
        github::submit(&r, Action::Comment(1, "posted".into()))?;
        github::submit(&r, Action::Label(1, "bug".into()))?;
        assert!(github::submit(&r, Action::Merge(2, "abcdef".into(), "other".into())).is_err());
        github::submit(&r, Action::Merge(2, "abcdef".into(), "main".into()))?;
        assert!(github::submit(&r, Action::Merge(2, "stale".into(), "main".into())).is_err());
        Ok(())
    }
    #[test]
    fn pull_request_push_link_and_confirm_merge() -> Result<()> {
        let (d, mut repo) = fixture()?;
        let bare = d.path().join("origin.git");
        call(d.path(), "git", &["init", "--bare", "origin.git"])?;
        call(
            &repo.root,
            "git",
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/org/project.git",
            ],
        )?;
        repo.github = Some("org/project".into());
        let mut c = repo.create("change", Claude)?;
        assert!(github::open_pr(&repo, &mut c, "empty".into(), String::new()).is_err());
        fs::write(repo.tree(&c).join("file.rs"), "a change")?;
        assert!(github::open_pr(&repo, &mut c, "dirty".into(), String::new()).is_err());
        repo.commit(&c, "new")?;
        let sha = repo.head(&c)?;
        // The only push destination in this test is the disposable local bare repo.
        let real = process::executable("git")?;
        stub(
            d.path(),
            "git",
            &format!(
                r#"
if [ "$1" = push ]; then
    test "$2" = origin
    exec "{}" push "$(dirname "$0")/origin.git" "$3"
fi
exec "{}" "$@""#,
                real.display(),
                real.display()
            ),
        )?;
        let response = serde_json::json!({
            "number":17,"merged":true,"base":{"ref":"main"},
            "head":{"ref":c.branch(),"sha":sha,"repo":{"full_name":"org/project"}}
        });
        stub(
            d.path(),
            "gh",
            &format!(
                r#"
case "$6" in
    */pulls) test "$5" = POST; grep -q '"base":"main"'; echo '{{"number":17}}';;
    */pulls/17) echo '{response}';;
    *) exit 1;;
esac"#
            ),
        )?;
        assert_eq!(
            github::open_pr(&repo, &mut c, "example".into(), "test".into())?,
            17
        );
        assert_eq!(repo.chats()?[0].pr, Some(17));
        assert_eq!(call(&bare, "git", &["rev-parse", &c.branch()])?, sha);
        assert!(github::open_pr(&repo, &mut c, "duplicate".into(), String::new()).is_err());
        let confirmed = github::landed(&repo, &c)?.unwrap();
        assert_eq!(confirmed, sha);
        // Simulate an already-open PR after a 403 or a lost POST response.
        repo.update_chat(&mut c, |c| c.pr = None)?;
        let mut existing = response.clone();
        existing["state"] = "open".into();
        existing["merged"] = false.into();
        let mut wrong = existing.clone();
        wrong["head"]["sha"] = "wrong".into();
        let id = c.id.clone();
        let rejected = |values: serde_json::Value| {
            stub(
                d.path(),
                "gh",
                &format!(
                    r#"
case "$5" in
    POST) cat >/dev/null; exit 1;;
    GET) test "$6" = 'repos/org/project/pulls?state=open&head=org%3Azee%2F{}'; echo '{values}';;
    *) exit 5;;
esac"#,
                    id
                ),
            )
        };
        rejected(serde_json::json!([wrong]))?;
        repo.save_pr_draft(&c, "retry", "edited")?;
        let failure = github::open_pr(&repo, &mut c, "retry".into(), String::new()).unwrap_err();
        assert!(
            failure
                .to_string()
                .starts_with(&format!("Pushed {}.", c.branch()))
        );
        assert_eq!(repo.chats()?[0].pr, None);
        let repo = Repo::open(&repo.root, &d.path().join("data"))?;
        let mut c = repo.chats()?.remove(0);
        let (title, body) = repo.pr_draft(&c)?.unwrap();
        assert_eq!((&*title, &*body), ("retry", "edited"));
        rejected(serde_json::json!([wrong, existing]))?;
        assert_eq!(github::open_pr(&repo, &mut c, title, body)?, 17);
        assert!(!repo.data.join(format!("{}.pr.json", c.id)).exists());
        assert_eq!(repo.chats()?[0].pr, Some(17));
        let mut foreign = response;
        foreign["head"]["repo"]["full_name"] = "fork/project".into();
        stub(d.path(), "gh", &format!("echo '{foreign}'"))?;
        assert!(github::landed(&repo, &c)?.is_none());
        repo.finish(&mut c, Some(&confirmed))?;
        assert!(!repo.tree(&c).exists());
        Ok(())
    }
    #[test]
    fn merge_control_only_for_open_non_draft_heads() -> Result<()> {
        let (d, mut repo) = fixture()?;
        repo.github = Some("org/project".into());
        for (state, draft, available) in [
            ("closed", false, false),
            ("open", true, false),
            ("open", false, true),
        ] {
            let answer = serde_json::json!({"state":state,"draft":draft,"head":{"sha":"abc"}});
            stub(d.path(), "gh", &format!("echo '{answer}'"))?;
            assert_eq!(github::detail(&repo, 42, true)?.head.is_some(), available);
        }
        Ok(())
    }
    #[test]
    fn keeps_large_outputs_bounded_and_drains_stderr() -> Result<()> {
        let d = tempdir()?;
        stub(d.path(), "noisy", "head -c 500000 /dev/zero >&2; echo done")?;
        assert_eq!(call(d.path(), "noisy", &[])?, "done");
        stub(d.path(), "noisy", "head -c 9000000 /dev/zero")?;
        let failure = call(d.path(), "noisy", &[]).unwrap_err();
        assert!(failure.to_string().contains("safety limit"));
        Ok(())
    }
}

#[test]
fn account_checks_use_portable_cli_flags() {
    for (p, expected) in [
        (None, "auth status --hostname github.com"),
        (Some(Codex), "login status"),
        (Some(Claude), "auth status"),
        (Some(Antigravity), "login --status"),
        (Some(OpenCode), "--version"),
    ] {
        assert_eq!(harness::account(p).1.join(" "), expected);
    }
}

#[test]
fn switched_chat_preserves_middle_requirements_and_ignores_failed_attempts() -> Result<()> {
    let (d, repo) = fixture()?;
    let mut c = repo.create("chat", Codex)?;
    repo.update_chat(&mut c, |c| c.notes = "keep the public API".into())?;
    let log = repo.log(&c);
    harness::append(&log, "You", "initial goal")?;
    harness::append(&log, "OpenAI Codex", "starting")?;
    harness::append(&log, "You", "support Hindi and 日本語")?;
    for i in 0..40 {
        harness::append(&log, "Claude Code", &format!("{i} {}", "x".repeat(24000)))?;
    }
    harness::append(&log, "You", "retry this prompt")?;
    harness::append(&log, "Claude Code (interrupted)", "unverified claim")?;
    harness::append(&log, "Status", "Turn interrupted")?;
    fs::write(repo.tree(&c).join("file.rs"), "still here")?;
    repo.commit(&c, "real work")?;
    let head = repo.head(&c)?;
    for provider in [Claude, Antigravity, Codex] {
        repo.update_chat(&mut c, |c| c.provider = provider)?;
        let restored = Repo::open(&repo.root, &d.path().join("data"))?;
        let saved = &restored.chats()?[0];
        let prompt = harness::prompt(&restored, saved, "retry this prompt")?;
        for marker in [
            "initial goal",
            "support Hindi and 日本語",
            "keep the public API",
            "39 xxx",
            &head,
            &c.branch(),
            "retry this prompt",
        ] {
            assert_eq!(prompt.matches(marker).count(), 1, "{marker}");
        }
        assert_eq!(saved.provider, provider);
        assert!(!prompt.contains("unverified claim"));
        let follow_up = harness::prompt(&restored, saved, "What remains?")?;
        assert!(follow_up.contains("You (turn interrupted)"));
        assert!(follow_up.contains("retry this prompt"));
        assert!(!follow_up.contains("unverified claim"));
        assert!(prompt.len() < 104 * 1024);
        assert_eq!(
            fs::read_to_string(restored.tree(saved).join("file.rs"))?,
            "still here"
        );
    }
    assert!(fs::read_to_string(log)?.contains("unverified claim"));
    Ok(())
}

#[test]
fn truncated_journals_are_preserved_and_large_escaped_replies_survive() -> Result<()> {
    let (dir, _) = fixture()?;
    let log = dir.path().join("chat.jsonl");
    harness::append(&log, "You", "goal")?;
    let text = "\u{1}".repeat(160000);
    harness::append(&log, "OpenAI Codex", &text)?;
    let (recent, _) = harness::history(&log)?;
    assert_eq!(recent.last().unwrap().text, text);
    let damaged = br#"{"role":"You","text":"unfinished"#;
    fs::write(&log, damaged)?;
    assert!(harness::history(&log).is_err());
    assert!(harness::append(&log, "You", "new").is_err());
    assert_eq!(fs::read(log)?, damaged);
    Ok(())
}

#[cfg(unix)]
#[test]
fn signed_out_json_is_not_a_connection() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let d = tempdir()?;
    let exe = d.path().join("claude");
    fs::write(&exe, "#!/bin/sh\necho '{\"loggedIn\":false}'\n")?;
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    crate::process::TEST_BIN.with(|p| *p.borrow_mut() = Some(d.path().to_owned()));
    assert_eq!(harness::check(Some(Claude)), harness::Account::SignIn);
    for (json, code, expected) in [
        (
            r#"{"loggedIn":false,"authMethod":"none"}"#,
            1,
            harness::Account::SignIn,
        ),
        (r#"{"loggedIn":false}"#, 2, harness::Account::Failed),
        (r#"{"loggedIn":true}"#, 1, harness::Account::Failed),
        ("invalid", 1, harness::Account::Failed),
    ] {
        fs::write(&exe, format!("#!/bin/sh\necho '{json}'\nexit {code}\n"))?;
        assert_eq!(harness::check(Some(Claude)), expected);
        assert!(!expected.can_send());
    }
    fs::write(&exe, "#!/bin/sh\necho 'temporary failure' >&2\nexit 2\n")?;
    assert_eq!(harness::check(Some(Claude)), harness::Account::Failed);
    fs::write(&exe, "#!/bin/sh\necho 'Not authenticated' >&2\nexit 1\n")?;
    assert_eq!(harness::check(Some(Claude)), harness::Account::SignIn);
    Ok(())
}

// Requires intentional opt-in. Never expose credentials to untrusted PR code.
#[test]
#[ignore = "reads the checked-out GitHub repository with the official gh CLI"]
fn live_github_read() -> Result<()> {
    let d = tempdir()?;
    let repo = Repo::open(&std::env::current_dir()?, d.path())?;
    assert_eq!(harness::check(None), harness::Account::Connected);
    let slug = repo.github.as_deref().expect("Set a github.com origin");
    if let Ok(expected) = std::env::var("GITHUB_REPOSITORY") {
        assert!(slug.eq_ignore_ascii_case(&expected));
    }
    let items = crate::github::inbox(&repo)?;
    println!("Read {} open items from {slug}", items.len());
    for pr in [false, true] {
        if let Some(item) = items.iter().find(|i| i.pull_request.is_some() == pr) {
            let detail = crate::github::detail(&repo, item.number, pr)?;
            assert_eq!(detail.number, item.number);
            assert!(detail.text.contains(&format!("#{} ", item.number)));
            println!("Verified live detail for #{}", item.number);
        }
    }
    Ok(())
}

#[test]
#[ignore = "uses personal CLI sessions and may incur provider charges"]
fn live_provider_handoff() -> Result<()> {
    let (d, repo) = fixture()?;
    let mut c = repo.create("verification", Codex)?;
    let marker = format!("VERIFY-{}", &c.id[16..]);
    let pin = format!("PIN-{}", &c.id[8..16]);
    repo.update_chat(&mut c, |c| {
        c.notes = format!("The pinned value for this chat is {pin}")
    })?;
    let mut blocked = false;
    for p in harness::ALL {
        let state = harness::check(Some(p));
        println!("{} account: {state:?}", p.name());
        blocked |= state != harness::Account::Connected;
    }
    anyhow::ensure!(!blocked, "Connect all four agents first");
    for (i, p) in [Codex, Claude, Antigravity, OpenCode, Codex]
        .into_iter()
        .enumerate()
    {
        repo.update_chat(&mut c, |c| c.provider = p)?;
        let restored = Repo::open(&repo.root, &d.path().join("data"))?;
        let chat = &restored.chats()?[0];
        assert_eq!(chat.provider, p);
        assert_eq!(restored.checked(chat)?, repo.tree(&c));
        let question = if i == 0 {
            format!(
                "Remember the verification code {marker}. Reply with exactly SAVED. Do not use tools."
            )
        } else {
            "Return the original verification code and pinned value, separated by one space. No other text or tools.".into()
        };
        let mut output = String::new();
        harness::turn(&restored, chat, &question, &Stop::default(), |s| {
            output.push_str(s)
        })?;
        let expected = if i == 0 {
            "SAVED".into()
        } else {
            format!("{marker} {pin}")
        };
        anyhow::ensure!(output.trim() == expected, "Wrong reply from {}", p.name());
        println!("{} passed turn {}", p.name(), i + 1);
        assert!(repo.status(chat)?.is_empty());
    }
    assert_eq!(harness::history(&repo.log(&c))?.0.len(), 10);
    repo.finish(&mut c, None)?;
    assert!(!repo.tree(&c).exists());
    Ok(())
}

#[test]
fn cleanup_recovers_missing_metadata_and_never_removes_unrelated_checkouts() -> Result<()> {
    let (dir, r) = fixture()?;
    let c = r.create("test", Codex)?;
    let other = dir.path().join("external");
    call(
        &r.root,
        "git",
        &["worktree", "add", "-b", "personal", other.to_str().unwrap()],
    )?;
    let fake = r.data.join("a".repeat(32));
    fs::create_dir(&fake)?;
    fs::remove_file(r.data.join(format!("{}.chat", c.id)))?;
    let mut list = r.managed()?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, c.id);
    let tree = r.tree(&c);
    call(
        &tree,
        "git",
        &["update-index", "--assume-unchanged", "file.rs"],
    )?;
    fs::write(tree.join("file.rs"), "do not lose")?;
    assert!(r.finish(&mut list[0], None).is_err());
    assert_eq!(fs::read_to_string(tree.join("file.rs"))?, "do not lose");
    call(
        &tree,
        "git",
        &["update-index", "--no-assume-unchanged", "file.rs"],
    )?;
    call(&tree, "git", &["restore", "file.rs"])?;
    call(
        &r.root,
        "git",
        &["worktree", "lock", tree.to_str().unwrap()],
    )?;
    assert!(r.finish(&mut list[0], None).is_err());
    call(
        &r.root,
        "git",
        &["worktree", "unlock", tree.to_str().unwrap()],
    )?;
    r.finish(&mut list[0], None)?;
    assert!(r.managed()?.is_empty());
    assert!(fake.is_dir() && other.join("file.rs").is_file());
    Ok(())
}

#[test]
#[ignore = "Run via scripts/opencode_check.py with an installed OpenCode 2 binary and loopback fixture"]
fn native_opencode_loopback() -> Result<()> {
    use harness::{
        Options,
        opencode::{self, Power},
    };
    let url = std::env::var("ZEE_TEST_MODEL")?;
    anyhow::ensure!(url.starts_with("http://127.0.0.1:"));
    let (d, r) = fixture()?;
    let config = serde_json::json!({"model":"fixture/test","providers":{"fixture":{
        "name":"Test","package":"@opencode/ai/providers/openai-compatible",
        "env":["ZEE_FAKE_KEY"],"settings":{"baseURL":url},"models":{"test":{"name":"Test"}}}}});
    fs::write(r.root.join("opencode.json"), serde_json::to_vec(&config)?)?;
    call(&r.root, "git", &["add", "opencode.json"])?;
    call(&r.root, "git", &["commit", "-qm", "loopback"])?;
    assert!(matches!(
        harness::check(Some(OpenCode)),
        harness::Account::Configured | harness::Account::Connected
    ));
    let mut c = r.create("fourth agent", OpenCode)?;
    r.update_chat(&mut c, |c| c.notes = "pinned-α".into())?;
    let log = r.log(&c);
    harness::append(&log, "You", "original goal")?;
    harness::append(&log, "OpenAI Codex", "codex-42")?;
    harness::append(&log, "Claude Code", "claude-31")?;
    harness::append(&log, "Antigravity", "agy-87")?;
    let link = r.data.join(format!("{}.opencode", c.id));
    let mut id = String::new();
    for i in 0..5 {
        let restored = Repo::open(&r.root, &d.path().join("data"))?;
        let chat = restored.chats()?.remove(0);
        assert_eq!(restored.checked(&chat)?, r.tree(&c));
        let mut answer = String::new();
        let options = Options {
            model: "fixture/test".into(),
            power: match i {
                2 | 3 => Power::Balanced,
                4 => Power::Performance,
                _ => Power::Eco,
            },
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let activity = harness::activity::Activity::default();
        harness::run_turn(
            &restored,
            &chat,
            &format!("test-turn-{i}"),
            &Stop::default(),
            &options,
            &activity,
            |s| answer.push_str(s),
        )?;
        println!(
            "OpenCode turn {i} {:?}, {:?} elapsed",
            options.power,
            t.elapsed()
        );
        assert_eq!(answer, format!("verified-{i} ✓"));
        let trail = activity.snapshot();
        assert_eq!(trail.tools, u32::from(i == 0));
        if i == 0 {
            assert!(
                trail
                    .entries()
                    .iter()
                    .any(|e| e.step == harness::activity::Step::Editing)
            );
            let file = r.tree(&c).join("activity.txt");
            assert_eq!(fs::read_to_string(&file)?.trim(), "only in this checkout");
            assert!(!r.root.join("activity.txt").exists());
            fs::remove_file(file)?;
        }
        let bookmark: serde_json::Value = serde_json::from_slice(&fs::read(&link)?)?;
        if i == 0 {
            id = bookmark["id"].as_str().unwrap().into();
        }
        assert_eq!(bookmark["id"], id);
        assert_eq!(
            fs::metadata(&log)?.len(),
            bookmark["offset"].as_u64().unwrap()
        );
        if i == 0 {
            harness::append(&log, "You", "next step")?;
            harness::append(&log, "Claude Code", "intervening-56")?;
        }
    }
    opencode::release();
    r.update_chat(&mut c, |c| c.provider = Antigravity)?;
    let outgoing = harness::prompt(&r, &c, "continue")?;
    for token in [
        "pinned-α",
        "codex-42",
        "verified-0 ✓",
        "verified-4 ✓",
        "intervening-56",
    ] {
        assert!(outgoing.contains(token));
    }
    assert!(r.status(&c)?.is_empty());
    r.finish(&mut c, None)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn opencode_native_failures_stop_and_context_integrity() -> Result<()> {
    use crate::process;
    use std::{
        os::unix::fs::PermissionsExt,
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };
    let (d, repo) = fixture()?;
    let script = d.path().join("opencode");
    // Use an isolated interpreter and no user site hooks for this test.
    fs::write(&script, "#!/bin/sh\nexec python3 -I -S \"$0.py\" \"$@\"\n")?;
    fs::write(
        script.with_extension("py"),
        include_str!("../scripts/opencode_fixture.py"),
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    process::TEST_BIN.with(|p| *p.borrow_mut() = Some(d.path().to_owned()));
    let mut chat = repo.create("streaming", OpenCode)?;
    repo.update_chat(&mut chat, |c| c.notes = "pinned work".into())?;
    let link = repo.data.join(format!("{}.opencode", chat.id));
    let mut observed = None;
    let mut turn = |message: &str, stop: &Stop| {
        let mut answer = String::new();
        let activity = harness::activity::Activity::default();
        let result = harness::run_turn(
            &repo,
            &chat,
            message,
            stop,
            &Default::default(),
            &activity,
            |s| answer.push_str(s),
        );
        if message == "ready" {
            observed = Some(activity.snapshot());
        }
        if let Err(e) = &result {
            eprintln!(
                "Fixture turn {message:?} (server marker present: {}): {e:#}",
                d.path().join("native.pid").exists()
            );
        }
        result.map(|()| answer)
    };
    let first = turn("ready", &Stop::default())?;
    assert_eq!(first, "OpenCode received ✓");
    assert!(!d.path().join("native.pid").exists());
    let data = d.path().join("session.json");
    let mut wrong: serde_json::Value = serde_json::from_slice(&fs::read(&data)?)?;
    wrong["location"]["directory"] = serde_json::json!(repo.root);
    save(&data, &wrong)?;
    assert!(turn("do not forward", &Stop::default()).is_err());
    assert!(!fs::read_to_string(d.path().join("native-prompt"))?.contains("do not forward"));
    fs::remove_file(&data)?;
    assert_eq!(turn("recover", &Stop::default())?, first);
    assert!(fs::read_to_string(d.path().join("native-prompt"))?.contains("ready"));
    for kind in ["fail", "drop", "bad"] {
        let e = turn(kind, &Stop::default()).unwrap_err();
        assert!(!e.to_string().contains("sk-proj"));
        assert!(!link.exists());
    }
    let stop = Stop::default();
    let trigger = stop.clone();
    let marker = d.path().join("native-prompt");
    let start = Instant::now();
    let t = thread::spawn(move || {
        for _ in 0..100 {
            if fs::read_to_string(&marker).is_ok_and(|s| s.ends_with("stall")) {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        thread::sleep(Duration::from_millis(80));
        trigger.store(true, Ordering::Release);
    });
    assert!(turn("stall", &stop).is_err());
    t.join().unwrap();
    assert!(start.elapsed() < Duration::from_secs(6));
    assert_eq!(turn("again", &Stop::default())?, first);
    let trail = observed.unwrap();
    use harness::activity::Step;
    assert_eq!(trail.usage.breakdown(), "485 input   ·   19 output");
    assert_eq!(trail.tools, 2);
    assert_eq!(
        trail.entries().iter().map(|e| e.step).collect::<Vec<_>>(),
        [
            Step::Preparing,
            Step::Connecting,
            Step::Waiting,
            Step::Thinking,
            Step::Reading,
            Step::Writing
        ]
    );
    let marker = d.path().join("native-prompt");
    let prompt = fs::read_to_string(&marker)?;
    assert!(prompt.contains("pinned work"));
    for hidden in ["unfinished", "partial", "private", "unrelated", "sk-proj-"] {
        assert!(!prompt.contains(hidden));
    }
    let restricted = || {
        harness::run_turn(
            &repo,
            &chat,
            "inspect",
            &Stop::default(),
            &harness::Options {
                access: harness::Access::Restricted,
                ..Default::default()
            },
            &Default::default(),
            |_| {},
        )
    };
    restricted()?;
    let mut session: serde_json::Value = serde_json::from_slice(&fs::read(&data)?)?;
    assert_eq!(session["agent"], "plan");
    assert!(
        session["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["action"] == "shell" && r["effect"] == "deny")
    );
    assert!(fs::read_to_string(&marker)?.starts_with("Restricted:"));
    session["permissions"] = serde_json::json!([]);
    save(&data, &session)?;
    fs::remove_file(&marker)?;
    assert!(restricted().is_err());
    assert!(!marker.exists());
    process::TEST_BIN.with(|p| *p.borrow_mut() = None);
    Ok(())
}

#[test]
#[ignore = "Run through scripts/codex_check.py using the real Codex CLI and a local Responses stream"]
fn local_codex_stream() -> Result<()> {
    let (_d, r) = fixture()?;
    let c = r.create("stream", Codex)?;
    let mut answer = String::new();
    let mut first = None;
    let start = std::time::Instant::now();
    harness::turn(&r, &c, "test-chat-284", &Stop::default(), |s| {
        first.get_or_insert(start.elapsed());
        answer.push_str(s);
    })?;
    assert_eq!(answer.trim(), "First token ✓");
    println!(
        "FIRST_MS={} TOTAL_MS={}",
        first.unwrap().as_millis(),
        start.elapsed().as_millis()
    );
    Ok(())
}
