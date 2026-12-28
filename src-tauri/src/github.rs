use crate::errors::{AppError, AppResult};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::Read,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const API_VERSION: &str = "2026-03-10";
const MAX_COMMAND_OUTPUT: usize = 1024 * 1024;
const MAX_CACHE_ENTRIES: usize = 12;
const MAX_CACHE_BYTES: usize = 4 * 1024 * 1024;
const CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubAccount {
    pub login: String,
    pub hostname: String,
    pub active: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHubRepository {
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub description: String,
    pub html_url: String,
    pub is_private: bool,
    pub default_branch: String,
    pub updated_at: String,
}

struct CacheEntry {
    key: String,
    value: Value,
    bytes: usize,
    expires_at: Instant,
}

#[derive(Default)]
struct ResponseCache {
    entries: VecDeque<CacheEntry>,
    total_bytes: usize,
}

#[derive(Clone, Default)]
pub struct GitHubManager {
    cache: Arc<Mutex<ResponseCache>>,
}

impl GitHubManager {
    fn cached(&self, key: &str) -> Option<Value> {
        let mut cache = self.cache.lock().ok()?;
        let now = Instant::now();
        while cache
            .entries
            .front()
            .is_some_and(|entry| entry.expires_at <= now)
        {
            if let Some(expired) = cache.entries.pop_front() {
                cache.total_bytes = cache.total_bytes.saturating_sub(expired.bytes);
            }
        }
        let index = cache
            .entries
            .iter()
            .position(|entry| entry.key == key && entry.expires_at > now)?;
        let entry = cache.entries.remove(index)?;
        let value = entry.value.clone();
        cache.entries.push_back(entry);
        Some(value)
    }

    fn store(&self, key: String, value: &Value) {
        let Ok(serialized) = serde_json::to_vec(value) else {
            return;
        };
        let bytes = serialized.len();
        if bytes == 0 || bytes > 512 * 1024 {
            return;
        }
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        if let Some(index) = cache.entries.iter().position(|entry| entry.key == key)
            && let Some(previous) = cache.entries.remove(index)
        {
            cache.total_bytes = cache.total_bytes.saturating_sub(previous.bytes);
        }
        while cache.entries.len() >= MAX_CACHE_ENTRIES
            || cache.total_bytes + bytes > MAX_CACHE_BYTES
        {
            let Some(oldest) = cache.entries.pop_front() else {
                break;
            };
            cache.total_bytes = cache.total_bytes.saturating_sub(oldest.bytes);
        }
        cache.total_bytes += bytes;
        cache.entries.push_back(CacheEntry {
            key,
            value: value.clone(),
            bytes,
            expires_at: Instant::now() + CACHE_TTL,
        });
    }

    fn clear_account(&self, account: &str) {
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        let prefix = format!("github:{account}:");
        cache
            .entries
            .retain(|entry| !entry.key.starts_with(&prefix));
        cache.total_bytes = cache.entries.iter().map(|entry| entry.bytes).sum();
    }
}

fn read_limited<T: Read>(reader: T, limit: usize) -> std::io::Result<(Vec<u8>, bool)> {
    let mut output = Vec::with_capacity(limit.min(64 * 1024));
    let mut limited = reader.take((limit + 1) as u64);
    limited.read_to_end(&mut output)?;
    let overflow = output.len() > limit;
    if overflow {
        output.truncate(limit);
    }
    Ok((output, overflow))
}

fn drain_limited<T: Read>(mut reader: T, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut output = Vec::with_capacity(limit.min(8 * 1024));
    let mut buffer = [0_u8; 4096];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let remaining = limit.saturating_sub(output.len());
        output.extend_from_slice(&buffer[..count.min(remaining)]);
    }
    Ok(output)
}

fn run_gh(arguments: &[String], token: Option<&str>, limit: usize) -> AppResult<Vec<u8>> {
    let mut command = Command::new("gh");
    command
        .args(arguments)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(token) = token {
        command.env("GH_TOKEN", token);
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::new(
                "GITHUB_CLI_NOT_FOUND",
                "GitHub integration requires the GitHub CLI (gh) on PATH.",
            )
        } else {
            AppError::new(
                "GITHUB_ERROR",
                format!("Could not start the GitHub CLI: {error}"),
            )
        }
    })?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::new("GITHUB_ERROR", "GitHub CLI output is unavailable."))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| AppError::new("GITHUB_ERROR", "GitHub CLI error output is unavailable."))?;
    let stderr_reader = thread::spawn(move || drain_limited(stderr, 16 * 1024));
    let (output, overflow) = match read_limited(stdout, limit) {
        Ok(value) => value,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(AppError::new("GITHUB_ERROR", error.to_string()));
        }
    };
    if overflow {
        let _ = child.kill();
        let _ = child.wait();
        return Err(AppError::new(
            "GITHUB_RESPONSE_TOO_LARGE",
            "The GitHub response exceeded the 1 MiB safety limit.",
        ));
    }
    let status = child
        .wait()
        .map_err(|error| AppError::new("GITHUB_ERROR", error.to_string()))?;
    let stderr = stderr_reader
        .join()
        .ok()
        .and_then(Result::ok)
        .map(|output| String::from_utf8_lossy(&output).trim().to_string())
        .unwrap_or_default();
    if !status.success() {
        let details = stderr.lines().next().unwrap_or_default();
        let details = details.chars().take(300).collect::<String>();
        return Err(AppError::new(
            "GITHUB_ERROR",
            if details.is_empty() {
                "The GitHub CLI request failed. Check GitHub CLI authentication and network access."
                    .to_string()
            } else {
                format!("The GitHub CLI request failed: {details}")
            },
        ));
    }
    Ok(output)
}

fn parse_json(bytes: &[u8], action: &str) -> AppResult<Value> {
    serde_json::from_slice(bytes).map_err(|error| {
        AppError::new(
            "GITHUB_RESPONSE_INVALID",
            format!("GitHub returned an invalid response while {action}: {error}"),
        )
    })
}

fn string_at(value: &Value, path: &[&str]) -> String {
    let mut current = value;
    for key in path {
        let Some(next) = current.get(*key) else {
            return String::new();
        };
        current = next;
    }
    current.as_str().unwrap_or_default().to_string()
}

fn safe_segment(value: &str, label: &str) -> AppResult<()> {
    if value.is_empty()
        || value.len() > 100
        || !value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
        || value == "."
        || value == ".."
    {
        return Err(AppError::invalid_path(format!(
            "The selected GitHub {label} is invalid."
        )));
    }
    Ok(())
}

fn map_repository(repository: &Value) -> Option<GitHubRepository> {
    Some(GitHubRepository {
        full_name: repository.get("full_name")?.as_str()?.to_string(),
        name: repository.get("name")?.as_str()?.to_string(),
        owner: string_at(repository, &["owner", "login"]),
        description: string_at(repository, &["description"]),
        html_url: string_at(repository, &["html_url"]),
        is_private: repository
            .get("private")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        default_branch: string_at(repository, &["default_branch"]),
        updated_at: string_at(repository, &["updated_at"]),
    })
}

fn auth_accounts() -> AppResult<Vec<GitHubAccount>> {
    let arguments = vec![
        "auth".to_string(),
        "status".to_string(),
        "--hostname".to_string(),
        "github.com".to_string(),
        "--no-refresh".to_string(),
        "--json".to_string(),
        "hosts".to_string(),
    ];
    let bytes = run_gh(&arguments, None, 64 * 1024)?;
    let value = parse_json(&bytes, "reading GitHub CLI accounts")?;
    let accounts = value
        .get("hosts")
        .and_then(|hosts| hosts.get("github.com"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|host| host.get("state").and_then(Value::as_str) == Some("success"))
        .filter_map(|host| {
            let login = host.get("login").and_then(Value::as_str)?.to_string();
            Some(GitHubAccount {
                login,
                hostname: "github.com".to_string(),
                active: host.get("active").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect();
    Ok(accounts)
}

fn auth_token(account: &str) -> AppResult<String> {
    safe_segment(account, "account")?;
    let arguments = vec![
        "auth".to_string(),
        "token".to_string(),
        "--hostname".to_string(),
        "github.com".to_string(),
        "--user".to_string(),
        account.to_string(),
        "--no-refresh".to_string(),
    ];
    let bytes = run_gh(&arguments, None, 16 * 1024).map_err(|_| {
        AppError::new(
            "GITHUB_ACCOUNT_UNAVAILABLE",
            format!(
                "The saved GitHub account '{account}' could not be used. Check `gh auth status`."
            ),
        )
    })?;
    let token = String::from_utf8_lossy(&bytes).trim().to_string();
    if token.is_empty() {
        return Err(AppError::new(
            "GITHUB_ACCOUNT_UNAVAILABLE",
            format!("The saved GitHub account '{account}' has no usable token."),
        ));
    }
    Ok(token)
}

fn endpoint(account: &str, endpoint: &str, cache: &GitHubManager) -> AppResult<Value> {
    safe_segment(account, "account")?;
    let cache_key = format!("github:{account}:{endpoint}");
    if let Some(value) = cache.cached(&cache_key) {
        return Ok(value);
    }
    let token = auth_token(account)?;
    let arguments = vec![
        "api".to_string(),
        "--hostname".to_string(),
        "github.com".to_string(),
        "-H".to_string(),
        "Accept: application/vnd.github+json".to_string(),
        "-H".to_string(),
        format!("X-GitHub-Api-Version: {API_VERSION}"),
        endpoint.to_string(),
    ];
    let bytes = run_gh(&arguments, Some(&token), MAX_COMMAND_OUTPUT)?;
    let value = parse_json(&bytes, "calling the GitHub API")?;
    cache.store(cache_key, &value);
    Ok(value)
}

pub fn accounts() -> AppResult<Vec<GitHubAccount>> {
    auth_accounts()
}

pub fn repositories(account: &str, cache: &GitHubManager) -> AppResult<Vec<GitHubRepository>> {
    let value = endpoint(
        account,
        "user/repos?affiliation=owner,collaborator,organization_member&sort=updated&per_page=100",
        cache,
    )?;
    let repositories = value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(map_repository)
        .collect();
    Ok(repositories)
}

fn map_pull(value: &Value) -> Value {
    json!({
        "number": value.get("number").cloned().unwrap_or(Value::Null),
        "title": string_at(value, &["title"]),
        "body": string_at(value, &["body"]),
        "state": string_at(value, &["state"]),
        "htmlUrl": string_at(value, &["html_url"]),
        "createdAt": string_at(value, &["created_at"]),
        "updatedAt": string_at(value, &["updated_at"]),
        "mergedAt": string_at(value, &["merged_at"]),
        "draft": value.get("draft").and_then(Value::as_bool).unwrap_or(false),
        "mergeable": value.get("mergeable").cloned().unwrap_or(Value::Null),
        "mergeableState": string_at(value, &["mergeable_state"]),
        "headRef": string_at(value, &["head", "ref"]),
        "headSha": string_at(value, &["head", "sha"]),
        "headRepo": string_at(value, &["head", "repo", "full_name"]),
        "baseRef": string_at(value, &["base", "ref"]),
        "author": string_at(value, &["user", "login"]),
        "requestedReviewers": value
            .get("requested_reviewers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|reviewer| reviewer.get("login").and_then(Value::as_str))
            .collect::<Vec<_>>(),
        "assignees": value
            .get("assignees")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|assignee| assignee.get("login").and_then(Value::as_str))
            .collect::<Vec<_>>(),
        "labels": value
            .get("labels")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|label| label.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>(),
        "reviewCommentCount": value
            .get("review_comments")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    })
}

pub fn pull_requests(
    account: &str,
    owner: &str,
    repository: &str,
    state: &str,
    cache: &GitHubManager,
) -> AppResult<Vec<Value>> {
    safe_segment(owner, "repository owner")?;
    safe_segment(repository, "repository name")?;
    if !matches!(state, "open" | "closed" | "all") {
        return Err(AppError::invalid_path(
            "GitHub pull request state must be open, closed, or all.",
        ));
    }
    let path = format!(
        "repos/{owner}/{repository}/pulls?state={state}&sort=updated&direction=desc&per_page=50"
    );
    let value = endpoint(account, &path, cache)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .map(map_pull)
        .collect())
}

fn map_reviews(value: &Value) -> Vec<Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|review| {
            json!({
                "id": review.get("id").cloned().unwrap_or(Value::Null),
                "user": string_at(review, &["user", "login"]),
                "state": string_at(review, &["state"]),
                "body": string_at(review, &["body"]),
                "submittedAt": string_at(review, &["submitted_at"]),
                "htmlUrl": string_at(review, &["html_url"]),
            })
        })
        .collect()
}

fn map_review_comments(value: &Value) -> Vec<Value> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|comment| {
            json!({
                "id": comment.get("id").cloned().unwrap_or(Value::Null),
                "inReplyToId": comment.get("in_reply_to_id").cloned().unwrap_or(Value::Null),
                "user": string_at(comment, &["user", "login"]),
                "body": string_at(comment, &["body"]),
                "path": string_at(comment, &["path"]),
                "line": comment.get("line").and_then(Value::as_i64),
                "originalLine": comment.get("original_line").and_then(Value::as_i64),
                "side": string_at(comment, &["side"]),
                "diffHunk": string_at(comment, &["diff_hunk"]),
                "commitId": string_at(comment, &["commit_id"]),
                "createdAt": string_at(comment, &["created_at"]),
                "htmlUrl": string_at(comment, &["html_url"]),
            })
        })
        .collect()
}

fn map_check_runs(value: &Value) -> Vec<Value> {
    value
        .get("check_runs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|check| {
            json!({
                "id": check.get("id").cloned().unwrap_or(Value::Null),
                "name": string_at(check, &["name"]),
                "status": string_at(check, &["status"]),
                "conclusion": string_at(check, &["conclusion"]),
                "htmlUrl": string_at(check, &["html_url"]),
                "startedAt": string_at(check, &["started_at"]),
                "completedAt": string_at(check, &["completed_at"]),
            })
        })
        .collect()
}

fn map_timeline(value: &Value) -> Vec<Value> {
    let mut linked = Vec::new();
    for item in value.as_array().into_iter().flatten() {
        if item.get("event").and_then(Value::as_str) != Some("cross-referenced") {
            continue;
        }
        let issue = item.get("source").and_then(|source| source.get("issue"));
        let Some(issue) = issue else {
            continue;
        };
        let pull_request = issue.get("pull_request").is_some();
        linked.push(json!({
            "number": issue.get("number").cloned().unwrap_or(Value::Null),
            "title": string_at(issue, &["title"]),
            "state": string_at(issue, &["state"]),
            "htmlUrl": string_at(issue, &["html_url"]),
            "kind": if pull_request { "pull-request" } else { "issue" },
        }));
    }
    linked
}

fn map_review_threads(value: &Value) -> AppResult<Value> {
    if let Some(errors) = value.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let message = errors
            .first()
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("GitHub could not load review threads.");
        return Err(AppError::new("GITHUB_GRAPHQL_ERROR", message.to_string()));
    }
    Ok(value
        .get("data")
        .and_then(|data| data.get("repository"))
        .and_then(|repository| repository.get("pullRequest"))
        .and_then(|pull| pull.get("reviewThreads"))
        .cloned()
        .unwrap_or_else(|| json!({"nodes": [], "pageInfo": {"hasNextPage": false}})))
}

pub fn pull_details(
    account: &str,
    owner: &str,
    repository: &str,
    number: u64,
    head_sha: &str,
    cache: &GitHubManager,
) -> AppResult<Value> {
    safe_segment(owner, "repository owner")?;
    safe_segment(repository, "repository name")?;
    if number == 0 || head_sha.len() > 64 || !head_sha.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(AppError::invalid_path(
            "The selected pull request or commit is invalid.",
        ));
    }
    let base = format!("repos/{owner}/{repository}");
    let reviews = endpoint(
        account,
        &format!("{base}/pulls/{number}/reviews?per_page=100"),
        cache,
    )?;
    let comments = endpoint(
        account,
        &format!("{base}/pulls/{number}/comments?per_page=100"),
        cache,
    )?;
    let checks = endpoint(
        account,
        &format!("{base}/commits/{head_sha}/check-runs?per_page=100"),
        cache,
    )?;
    let timeline = endpoint(
        account,
        &format!("{base}/issues/{number}/timeline?per_page=100"),
        cache,
    )?;
    let threads = pull_review_threads(account, owner, repository, number, cache)?;
    Ok(json!({
        "reviews": map_reviews(&reviews),
        "comments": map_review_comments(&comments),
        "checks": map_check_runs(&checks),
        "linkedItems": map_timeline(&timeline),
        "reviewThreads": threads.get("nodes").cloned().unwrap_or_else(|| json!([])),
        "reviewThreadsHasMore": threads
            .get("pageInfo")
            .and_then(|info| info.get("hasNextPage"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        "reviewThreadsCursor": threads
            .get("pageInfo")
            .and_then(|info| info.get("endCursor"))
            .cloned()
            .unwrap_or(Value::Null),
    }))
}

fn pull_review_threads(
    account: &str,
    owner: &str,
    repository: &str,
    number: u64,
    cache: &GitHubManager,
) -> AppResult<Value> {
    let cache_key = format!("github:{account}:graphql:threads:{owner}:{repository}:{number}");
    if let Some(value) = cache.cached(&cache_key) {
        return map_review_threads(&value);
    }
    let token = auth_token(account)?;
    let query = "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){pullRequest(number:$number){reviewThreads(first:100){nodes{id isResolved isOutdated path line originalLine comments(first:20){nodes{databaseId body createdAt url author{login} replyTo{databaseId}}}} pageInfo{hasNextPage endCursor}}}}}";
    let arguments = vec![
        "api".to_string(),
        "graphql".to_string(),
        "--hostname".to_string(),
        "github.com".to_string(),
        "-H".to_string(),
        "Accept: application/vnd.github+json".to_string(),
        "-H".to_string(),
        format!("X-GitHub-Api-Version: {API_VERSION}"),
        "-f".to_string(),
        format!("query={query}"),
        "-F".to_string(),
        format!("owner={owner}"),
        "-F".to_string(),
        format!("name={repository}"),
        "-F".to_string(),
        format!("number={number}"),
    ];
    let bytes = run_gh(&arguments, Some(&token), MAX_COMMAND_OUTPUT)?;
    let value = parse_json(&bytes, "loading pull request review threads")?;
    cache.store(cache_key, &value);
    map_review_threads(&value)
}

pub fn assigned_issues(
    account: &str,
    owner: &str,
    repository: &str,
    cache: &GitHubManager,
) -> AppResult<Vec<Value>> {
    safe_segment(owner, "repository owner")?;
    safe_segment(repository, "repository name")?;
    let path = format!("repos/{owner}/{repository}/issues?filter=assigned&state=open&per_page=100");
    let value = endpoint(account, &path, cache)?;
    Ok(value
        .as_array()
        .into_iter()
        .flatten()
        .filter(|issue| issue.get("pull_request").is_none())
        .map(|issue| {
            json!({
                "number": issue.get("number").cloned().unwrap_or(Value::Null),
                "title": string_at(issue, &["title"]),
                "body": string_at(issue, &["body"]),
                "state": string_at(issue, &["state"]),
                "htmlUrl": string_at(issue, &["html_url"]),
                "updatedAt": string_at(issue, &["updated_at"]),
                "author": string_at(issue, &["user", "login"]),
                "assignees": issue.get("assignees").and_then(Value::as_array)
                    .into_iter().flatten()
                    .filter_map(|assignee| assignee.get("login").and_then(Value::as_str))
                    .collect::<Vec<_>>(),
                "labels": issue.get("labels").and_then(Value::as_array)
                    .into_iter().flatten()
                    .filter_map(|label| label.get("name").and_then(Value::as_str))
                    .collect::<Vec<_>>(),
            })
        })
        .collect())
}

pub fn reply_to_review_comment(
    account: &str,
    owner: &str,
    repository: &str,
    number: u64,
    comment_id: u64,
    body: &str,
    cache: &GitHubManager,
) -> AppResult<()> {
    safe_segment(owner, "repository owner")?;
    safe_segment(repository, "repository name")?;
    if number == 0 || comment_id == 0 || body.trim().is_empty() || body.len() > 20_000 {
        return Err(AppError::invalid_path(
            "Enter a reply and select a valid review comment.",
        ));
    }
    let token = auth_token(account)?;
    let endpoint = format!("repos/{owner}/{repository}/pulls/{number}/comments");
    let arguments = vec![
        "api".to_string(),
        "--hostname".to_string(),
        "github.com".to_string(),
        "--method".to_string(),
        "POST".to_string(),
        "-H".to_string(),
        "Accept: application/vnd.github+json".to_string(),
        "-H".to_string(),
        format!("X-GitHub-Api-Version: {API_VERSION}"),
        endpoint,
        "-F".to_string(),
        format!("in_reply_to={comment_id}"),
        "-f".to_string(),
        format!("body={body}"),
    ];
    let bytes = run_gh(&arguments, Some(&token), 64 * 1024)?;
    let _created = parse_json(&bytes, "posting a review reply")?;
    cache.clear_account(account);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_mapping_keeps_only_non_secret_selection_fields() {
        let repository = json!({
            "name": "editor",
            "full_name": "owner/editor",
            "description": "A demo",
            "private": true,
            "html_url": "https://github.com/owner/editor",
            "default_branch": "main",
            "updated_at": "2026-12-23T00:00:00Z",
            "owner": {"login": "owner"},
            "token": "should never appear"
        });
        let mapped = serde_json::to_value(map_repository(&repository).unwrap()).unwrap();
        assert_eq!(mapped["fullName"], "owner/editor");
        assert_eq!(mapped["owner"], "owner");
        assert!(mapped.get("token").is_none());
    }

    #[test]
    fn pull_mapping_retains_review_state_and_branch_data() {
        let pull = map_pull(&json!({
            "number": 4,
            "title": "Add graph",
            "state": "open",
            "draft": true,
            "mergeable": false,
            "mergeable_state": "dirty",
            "head": {"ref": "feature/graph", "sha": "abc123", "repo": {"full_name": "fork/ide"}},
            "base": {"ref": "main"},
            "user": {"login": "contributor"},
            "requested_reviewers": [{"login": "reviewer"}],
            "assignees": [{"login": "owner"}],
            "labels": [{"name": "bug"}],
            "review_comments": 2
        }));
        assert_eq!(pull["number"], 4);
        assert_eq!(pull["mergeableState"], "dirty");
        assert_eq!(pull["headRef"], "feature/graph");
        assert_eq!(pull["headRepo"], "fork/ide");
        assert_eq!(pull["requestedReviewers"][0], "reviewer");
        assert_eq!(pull["labels"][0], "bug");
    }

    #[test]
    fn comment_and_check_mappers_preserve_navigation_and_failure_information() {
        let comments = map_review_comments(&json!([{
            "id": 10,
            "in_reply_to_id": null,
            "user": {"login": "maintainer"},
            "body": "Check this line",
            "path": "src/main.rs",
            "line": 7,
            "original_line": 6,
            "side": "RIGHT",
            "diff_hunk": "@@ -1 +1 @@",
            "commit_id": "deadbeef",
            "html_url": "https://github.com/owner/repo/pull/1"
        }]));
        assert_eq!(comments[0]["path"], "src/main.rs");
        assert_eq!(comments[0]["line"], 7);
        let checks = map_check_runs(&json!({"check_runs": [{
            "name": "Tests",
            "status": "completed",
            "conclusion": "failure",
            "html_url": "https://github.com/owner/repo/actions/runs/1"
        }]}));
        assert_eq!(checks[0]["conclusion"], "failure");
    }

    #[test]
    fn comment_threads_report_resolved_state_and_linked_issues_distinguish_pull_requests() {
        let threads = map_review_threads(&json!({
            "data": {"repository": {"pullRequest": {"reviewThreads": {
                "nodes": [{"isResolved": true, "path": "src/lib.rs", "line": 4}],
                "pageInfo": {"hasNextPage": true, "endCursor": "cursor"}
            }}}}
        }))
        .unwrap();
        assert_eq!(threads["nodes"][0]["isResolved"], true);
        assert_eq!(threads["pageInfo"]["endCursor"], "cursor");
        let links = map_timeline(&json!([
            {
                "event": "cross-referenced",
                "source": {"issue": {"number": 9, "title": "Related PR", "state": "open", "html_url": "https://github.com/o/r/pull/9", "pull_request": {}}}
            },
            {
                "event": "cross-referenced",
                "source": {"issue": {"number": 3, "title": "Bug", "state": "open", "html_url": "https://github.com/o/r/issues/3"}}
            }
        ]));
        assert_eq!(links[0]["kind"], "pull-request");
        assert_eq!(links[1]["kind"], "issue");
    }

    #[test]
    fn safe_path_segments_reject_api_path_injection() {
        assert!(safe_segment("good-name", "repository").is_ok());
        assert!(safe_segment("../issues", "repository").is_err());
        assert!(safe_segment("owner/repo", "account").is_err());
    }
}
