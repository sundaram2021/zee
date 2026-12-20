use super::{
    harness::{self, Provider::*},
    process::call,
    workspace::*,
};
use crate::process::Stop;
use anyhow::Result;
use std::{fs, path::Path, thread};
use tempfile::{TempDir, tempdir};

fn fixture() -> Result<(TempDir, Repo)> {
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
fn isolated_roots_and_restart() -> Result<()> {
    let (d, r) = fixture()?;
    let mut a = r.create("first", Codex)?;
    let b = r.create("second", Antigravity)?;
    assert_ne!(r.tree(&a), r.tree(&b));
    fs::write(r.tree(&a).join("file.rs"), "private")?;
    assert_eq!(fs::read_to_string(r.tree(&b).join("file.rs"))?, "initial\n");
    assert_eq!(fs::read_to_string(r.root.join("file.rs"))?, "initial\n");
    a.provider = Claude;
    r.write(&a)?;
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
fn changed_branch_and_forged_ids_fail_closed() -> Result<()> {
    let (_d, r) = fixture()?;
    let mut a = r.create("a", Codex)?;
    call(&r.tree(&a), "git", &["switch", "-c", "different"])?;
    assert!(r.finish(&mut a, None).is_err());
    a.id = "../../source tree".into();
    assert!(r.write(&a).is_err());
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
    c.notes = "never skip tests".into();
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
    for c in &mut chats {
        r.finish(c, None)?;
    }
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
    fn real_pipes_across_all_providers() -> Result<()> {
        let (d, r) = fixture()?;
        let mut c = r.create("chat", Codex)?;
        stub(
            d.path(),
            "codex",
            r#"
test "$*" = 'exec --ephemeral --json --sandbox workspace-write -'
grep -q 'first task'
echo edited > file.rs
echo '{"type":"item.completed","item":{"type":"agent_message","text":"Codex reply"}}'
echo '{"type":"turn.completed"}'"#,
        )?;
        stub(
            d.path(),
            "claude",
            r#"
test "$*" = '-p --no-session-persistence --output-format stream-json --verbose --permission-mode acceptEdits'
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
            c.provider = p;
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
            "cat >/dev/null;exit 1",
            "cat >/dev/null;echo 'not json'",
            "cat >/dev/null;echo '{\"type\":\"turn.completed\"}'",
            "cat >/dev/null;echo '{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"partial\"}}'",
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
        stub(d.path(), "idle", "sleep 20 & wait")?;
        let start = Instant::now();
        let stop = Stop::default();
        let signal = stop.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            signal.store(true, Ordering::Release);
        });
        assert!(
            process::run(d.path(), "idle", &[], None, &stop, 15, |_| Ok(()))
                .unwrap_err()
                .to_string()
                .contains("Stopped")
        );
        assert!(
            process::run(d.path(), "idle", &[], None, &Stop::default(), 1, |_| Ok(()))
                .unwrap_err()
                .to_string()
                .contains("timed out")
        );
        assert!(start.elapsed() < Duration::from_secs(5));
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
    */pulls/2/merge) test "$5" = PUT; grep -q '"sha":"abcdef"' && echo '{"merged":true}';;
    *) exit 5;;
esac
"##,
        )?;
        assert_eq!(github::inbox(&r)?[0].number, 1);
        assert!(github::detail(&r, 1, false)?.text.contains("test123"));
        assert_eq!(
            github::submit(&r, Action::Issue("a".into(), "b".into()))?,
            "created"
        );
        github::submit(&r, Action::Comment(1, "posted".into()))?;
        github::submit(&r, Action::Label(1, "bug".into()))?;
        github::submit(&r, Action::Merge(2, "abcdef".into()))?;
        assert!(github::submit(&r, Action::Merge(2, "stale".into())).is_err());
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
        let mut foreign = response;
        foreign["head"]["repo"]["full_name"] = "fork/project".into();
        stub(d.path(), "gh", &format!("echo '{foreign}'"))?;
        assert!(github::landed(&repo, &c)?.is_none());
        repo.finish(&mut c, Some(&confirmed))?;
        assert!(!repo.tree(&c).exists());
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
    ] {
        assert_eq!(harness::account(p).1.join(" "), expected);
    }
}

#[test]
fn switched_chat_preserves_middle_requirements_and_ignores_failed_attempts() -> Result<()> {
    let (d, repo) = fixture()?;
    let mut c = repo.create("chat", Codex)?;
    c.notes = "keep the public API".into();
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
        c.provider = provider;
        repo.write(&c)?;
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
    c.notes = format!("The pinned value for this chat is {pin}");
    let mut blocked = false;
    for p in harness::ALL {
        let state = harness::check(Some(p));
        println!("{} account: {state:?}", p.name());
        blocked |= state != harness::Account::Connected;
    }
    anyhow::ensure!(!blocked, "Connect all three CLI accounts first");
    for (i, p) in [Codex, Claude, Antigravity, Codex].into_iter().enumerate() {
        c.provider = p;
        repo.write(&c)?;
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
    assert_eq!(harness::history(&repo.log(&c))?.0.len(), 8);
    repo.finish(&mut c, None)?;
    assert!(!repo.tree(&c).exists());
    Ok(())
}

#[test]
#[ignore = "one-time maintainer-authorized check on a disposable branch only"]
fn zee_single_validation_run() -> Result<()> {
    use crate::github::{self,Action};
    use std::time::{Duration,Instant};
    const BASE:&str="validation/zee-b3323816";
    const SLUG:&str="sundaram2021/zee";
    let d=tempdir()?;
    let repo=Repo::open(&std::env::current_dir()?,d.path())?;
    assert_eq!(repo.github.as_deref(),Some(SLUG));
    assert_eq!(std::env::var("GITHUB_REF_NAME")?,BASE);
    assert_eq!(std::env::var("GITHUB_RUN_ATTEMPT")?,"1");
    assert_eq!(call(&repo.root,"git",&["branch","--show-current"])?,BASE);
    let start=std::env::var("GITHUB_SHA")?;
    let mut c=repo.create("Zee validation",Codex)?;
    assert_eq!(c.base,BASE);
    assert_eq!(c.start,start);
    assert_eq!(harness::check(None),harness::Account::Connected);
    let url=github::submit(&repo,Action::Issue(
        "[Zee validation] Native GitHub integration".into(),
        "One-time, maintainer-approved check of issue creation, labels, comments and pull requests in the Rust IDE. The validation change targets a disposable branch. No action is needed from contributors.".into()))?;
    let issue=url.rsplit('/').next().unwrap().parse::<u64>()?;
    assert_eq!(url,format!("https://github.com/{SLUG}/issues/{issue}"));
    println!("Created issue #{issue}");
    let message="Zee posted this comment through its GitHub client to verify that the conversation refreshes after a write.";
    github::submit(&repo,Action::Comment(issue,message.into()))?;
    let labels=call(&repo.root,"gh",&["api","repos/sundaram2021/zee/labels","--jq",".[].name"])?;
    let label = labels.lines().find(|name| *name=="documentation").or_else(||labels.lines().next()).unwrap();
    github::submit(&repo,Action::Label(issue,label.into()))?;
    for attempt in 0..10 {
        let inbox=github::inbox(&repo)?;
        if inbox.iter().any(|i|i.number==issue && i.comments>=1 && i.labels.iter().any(|l|l.name==label)) &&
            github::detail(&repo,issue,false)?.text.contains(message){break;}
        assert!(attempt<9,"Issue refresh timed out");
        thread::sleep(Duration::from_secs(2));
    }
    println!("Comment and label read back for #{issue}");
    fs::write(repo.tree(&c).join("ZEE_VALIDATION.md"),format!("# Zee GitHub validation\n\nDisposable integration check for issue #{issue}.\n"))?;
    repo.commit(&c,"Verify the native Zee PR workflow")?;
    let head=repo.head(&c)?;
    let title="[Zee validation] Check PR creation and squash merge";
    let body=format!("One-time validation for #{issue}. This single-file change targets a disposable validation branch and leaves main untouched.");
    let id=match github::open_pr(&repo,&mut c,title.into(),body) {
        Ok(n)=>{println!("Created PR #{n} directly with Zee");n}
        Err(e)=>{
            println!("PR submission failed: {e:#}. Waiting for the same branch via the connected account.");
            let start=Instant::now();
            loop {
                let items=github::inbox(&repo)?;
                if let Some(item)=items.iter().find(|i|i.pull_request.is_some() && i.title==title) {
                    c.pr=Some(item.number);repo.write(&c)?;break item.number;
                }
                assert!(start.elapsed().as_secs()<300,"PR not available");
                thread::sleep(Duration::from_secs(6));
            }
        }
    };
    let detail=github::detail(&repo,id,true)?;
    assert_eq!(detail.head.as_ref(),Some(&head));
    let read_pr=||->Result<serde_json::Value>{
        Ok(serde_json::from_str(&call(&repo.root,"gh",&["api",&format!("repos/{SLUG}/pulls/{id}")])?)?)
    };
    let pr=read_pr()?;
    assert_eq!(pr["head"]["ref"],c.branch());
    assert_eq!(pr["base"]["ref"],BASE);
    assert_eq!(pr["base"]["sha"],start);
    assert_eq!(pr["head"]["repo"]["full_name"],SLUG);
    assert_eq!(pr["changed_files"],1);
    assert_eq!(pr["commits"],1);
    assert!(github::landed(&repo,&c)?.is_none());
    thread::sleep(Duration::from_secs(4));
    if let Err(err)=github::submit(&repo,Action::Merge(id,head.clone())) {
        println!("Merge result pending: {err:#}");
    }
    let wait=Instant::now();
    loop {
        if github::landed(&repo,&c)?==Some(head.clone()) {break;}
        assert!(wait.elapsed().as_secs()<180,"Merge not confirmed");
        thread::sleep(Duration::from_secs(5));
    }
    repo.finish(&mut c,Some(&head))?;
    assert!(!repo.tree(&c).exists());
    assert!(repo.chats()?[0].done);
    println!("Verified merged PR #{id}, exact head, automatic worktree removal and archive");
    let merged=read_pr()?;
    assert_eq!(merged["merged"],true);
    let cleanup=|branch:&str,sha:&str|->Result<()> {
        let remote=call(&repo.root,"git",&["ls-remote","--heads","origin",&format!("refs/heads/{branch}")])?;
        if remote.split_whitespace().next()==Some(sha) {
            call(&repo.root,"git",&["push","origin","--delete",branch])?;
            println!("Removed temporary branch {branch}");
        }
        Ok(())
    };
    cleanup(&c.branch(),&head)?;
    cleanup(BASE,merged["merge_commit_sha"].as_str().unwrap())?;
    Ok(())
}
