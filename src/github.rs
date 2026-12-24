//! Only use the configured github.com origin. No token is read or stored here.
use crate::{
    process::{self, Stop},
    workspace::{Chat, Repo},
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Item {
    pub number: u64,
    pub title: String,
    pub pull_request: Option<Value>,
    pub labels: Vec<Label>,
    pub comments: u64,
}
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Label {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    pub number: u64,
    pub head: Option<String>,
    pub base: String,
    pub text: String,
    pub headings: Vec<std::ops::Range<usize>>,
}

fn api(repo: &Repo, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    let slug = repo
        .github
        .as_ref()
        .context("Set origin to a github.com repository")?;
    let route = format!("repos/{slug}/{path}");
    let mut args = vec!["api", "--hostname", "github.com", "-X", method, &route];
    let mut bytes = vec![];
    if body.is_some() {
        args.extend(["--input", "-"]);
    }
    let plain = process::run(
        &repo.root,
        "gh",
        &args,
        body.map(|b| b.to_string().into_bytes()),
        &Stop::default(),
        25,
        |chunk| {
            ensure!(
                bytes.len() + chunk.len() <= 8 << 20,
                "GitHub response too large"
            );
            bytes.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if bytes.is_empty() {
        bytes = plain;
    }
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn inbox(repo: &Repo) -> Result<Vec<Item>> {
    let mut items: Vec<Item> = serde_json::from_value(api(
        repo,
        "GET",
        "issues?state=open&sort=updated&direction=desc&per_page=60",
        None,
    )?)?;
    items
        .iter_mut()
        .for_each(|i| i.pull_request = i.pull_request.take().map(|_| Value::Bool(true)));
    Ok(items)
}

pub fn detail(repo: &Repo, id: u64, pr: bool) -> Result<Detail> {
    let mut text = String::new();
    let path = if pr { "pulls" } else { "issues" };
    let issue = api(repo, "GET", &format!("{path}/{id}"), None)?;
    let s = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    text.push_str(&format!("#{id}  {}\n", s(&issue["title"])));
    let mut headings = Vec::with_capacity(2);
    headings.push(0..text.len());
    let author = text.len();
    text.push_str(&format!("@{}", s(&issue["user"]["login"])));
    let head = if pr {
        text.push_str(&format!(
            "   ·   {}  →  {}   ·   {}",
            s(&issue["head"]["label"]),
            s(&issue["base"]["ref"]),
            if issue["draft"] == true && issue["state"] == "open" {
                "draft".into()
            } else {
                s(&issue["state"])
            }
        ));
        (issue["state"] == "open" && issue["draft"] != true)
            .then(|| s(&issue["head"]["sha"]))
            .filter(|sha| !sha.is_empty())
    } else {
        if let Some(state) = issue["state"].as_str() {
            text.push_str("   ·   ");
            text.push_str(state);
        }
        None
    };
    headings.push(author..text.len());
    text.push_str(&format!("\n\n{}\n", s(&issue["body"])));
    let count = issue["comments"].as_u64().unwrap_or_default();
    if count > 0 {
        let page = count.div_ceil(30);
        let comments = api(
            repo,
            "GET",
            &format!("issues/{id}/comments?per_page=30&page={page}"),
            None,
        )?;
        if page > 1 {
            text.push_str("\nLast page of comments\n");
        }
        for comment in comments.as_array().context("Invalid comments")? {
            let start = text.len();
            let time = s(&comment["created_at"])
                .replace('T', " ")
                .replace('Z', " UTC");
            text.push_str(&format!(
                "\n@{}   ·   {time}\n",
                s(&comment["user"]["login"])
            ));
            headings.push(start..text.len());
            text.push_str(&format!("{}\n", s(&comment["body"])));
        }
    }
    text = text.replace('\0', "?");
    Ok(Detail {
        number: id,
        base: s(&issue["base"]["ref"]),
        head,
        text,
        headings,
    })
}

#[derive(Debug)]
pub enum Action {
    Issue(String, String),
    Comment(u64, String),
    Label(u64, String),
    Merge(u64, String, String),
}
pub fn submit(repo: &Repo, action: Action) -> Result<String> {
    use Action::*;
    let (method, path, body) = match action {
        Issue(title, body) => (
            "POST",
            "issues".to_owned(),
            json!({"title":title,"body":body}),
        ),
        Comment(id, body) => (
            "POST",
            format!("issues/{id}/comments"),
            json!({"body":body}),
        ),
        Label(id, label) => (
            "POST",
            format!("issues/{id}/labels"),
            json!({"labels":[label]}),
        ),
        Merge(id, sha, base) => {
            let current = api(repo, "GET", &format!("pulls/{id}"), None)?;
            ensure!(
                !base.is_empty()
                    && current["base"]["ref"] == base
                    && current["head"]["sha"] == sha
                    && current["state"] == "open"
                    && current["draft"] != true,
                "Pull request changed. Refresh and review it again before merging."
            );
            ensure!(!sha.is_empty(), "Refresh this pull request before merging");
            (
                "PUT",
                format!("pulls/{id}/merge"),
                json!({"sha":sha,"merge_method":"squash"}),
            )
        }
    };
    let response = api(repo, method, &path, Some(body))?;
    if method == "PUT" {
        ensure!(
            response["merged"] == true,
            "GitHub declined the merge. {}",
            response["message"]
        );
    }
    Ok(response["html_url"]
        .as_str()
        .unwrap_or("GitHub updated")
        .into())
}

pub fn open_pr(repo: &Repo, c: &mut Chat, title: String, body: String) -> Result<u64> {
    ensure!(c.pr.is_none(), "A pull request is already linked");
    ensure!(
        repo.status(c)?.is_empty(),
        "Commit your edits before opening a PR"
    );
    ensure!(repo.head(c)? != c.start, "No commits in this chat yet");
    let pushed = repo.push(c).context("Push failed. No PR requested")?;
    let created = api(
        repo,
        "POST",
        "pulls",
        Some(json!({"head":c.branch(),"base":c.base,"title":title,"body":body})),
    );
    // A timeout can occur after GitHub accepts the request. A user may also
    // have created the PR separately after a token permission error.
    let v = match created {
        Ok(v) => v,
        Err(err) => {
            let owner = repo
                .github
                .as_deref()
                .and_then(|s| s.split_once('/'))
                .context("Missing GitHub owner")?
                .0;
            let query = format!("pulls?state=open&head={owner}%3Azee%2F{}", c.id);
            let found = api(repo, "GET", &query, None).ok();
            found
                .as_ref()
                .and_then(Value::as_array)
                .and_then(|items| {
                    items.iter().find(|v| {
                        v["state"] == "open"
                            && v["head"]["sha"] == pushed
                            && matches_chat(repo, c, v)
                    })
                })
                .cloned()
                .ok_or_else(|| {
                    err.context(format!(
                        "Pushed {}. PR not confirmed. Check GitHub and retry to link it.",
                        c.branch()
                    ))
                })?
        }
    };
    let n = v["number"]
        .as_u64()
        .context("Pushed branch. GitHub did not return a PR number")?;
    repo.update_chat(c, |chat| chat.pr = Some(n))
        .with_context(|| format!("Pushed branch. Could not save the local link to PR #{n}"))?;
    repo.clear_pr_draft(c)
        .with_context(|| format!("Linked PR #{n}, but could not remove the local draft"))?;
    Ok(n)
}

fn matches_chat(repo: &Repo, c: &Chat, v: &Value) -> bool {
    v["head"]["ref"] == c.branch()
        && v["head"]["repo"]["full_name"].as_str().is_some_and(|s| {
            repo.github
                .as_deref()
                .is_some_and(|slug| s.eq_ignore_ascii_case(slug))
        })
        && v["base"]["ref"] == c.base
}

pub fn landed(repo: &Repo, c: &Chat) -> Result<Option<String>> {
    let id = c.pr.context("Missing PR")?;
    let v = api(repo, "GET", &format!("pulls/{id}"), None)?;
    if v["merged"] == true && matches_chat(repo, c, &v) {
        Ok(v["head"]["sha"].as_str().map(String::from))
    } else {
        Ok(None)
    }
}
