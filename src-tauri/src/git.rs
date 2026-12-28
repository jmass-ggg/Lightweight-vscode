use crate::errors::{AppError, AppResult};
use serde::Serialize;
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub repository_root: String,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub files: Vec<GitFileStatus>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileStatus {
    pub path: String,
    pub index_status: String,
    pub worktree_status: String,
    pub untracked: bool,
    pub conflicted: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    pub name: String,
    pub commit: String,
    pub upstream: Option<String>,
    pub current: bool,
    pub remote: bool,
    pub ahead: usize,
    pub behind: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitTag {
    pub name: String,
    pub commit: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub timestamp: String,
    pub message: String,
    pub references: Vec<String>,
    pub head: bool,
    pub unpushed: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitLogPage {
    pub commits: Vec<GitCommit>,
    pub has_more: bool,
    pub next_offset: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitChangedFile {
    pub path: String,
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitOperationResult {
    pub message: String,
    pub status: GitStatus,
}

fn command_error(action: &str, stderr: &[u8]) -> AppError {
    let details = String::from_utf8_lossy(stderr).trim().to_string();
    let details = redact_url_credentials(&details);
    let message = if details.is_empty() {
        format!("Git could not {action}.")
    } else {
        format!("Git could not {action}: {details}")
    };
    AppError::new("GIT_ERROR", message)
}

fn redact_url_credentials(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut remainder = text;

    while let Some(scheme_start) = remainder.find("://") {
        let scheme_end = scheme_start + 3;
        output.push_str(&remainder[..scheme_end]);
        remainder = &remainder[scheme_end..];
        let authority_end = remainder
            .find(['/', '\\', ' ', '\'', '"', '\n'])
            .unwrap_or(remainder.len());
        let authority = &remainder[..authority_end];
        if let Some(at) = authority.rfind('@') {
            output.push_str("<redacted>@");
            output.push_str(&authority[at + 1..]);
        } else {
            output.push_str(authority);
        }
        remainder = &remainder[authority_end..];
    }
    output.push_str(remainder);
    output
}

fn run_git(cwd: &Path, args: &[String]) -> AppResult<Output> {
    let output = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                AppError::new("GIT_NOT_FOUND", "Git is not installed or is not on PATH.")
            } else {
                AppError::new("GIT_ERROR", format!("Could not start Git: {error}"))
            }
        })?;
    if !output.status.success() {
        let action = args
            .first()
            .map(String::as_str)
            .unwrap_or("complete the operation");
        return Err(command_error(action, &output.stderr));
    }
    Ok(output)
}

fn output_text(output: Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn repository_root(workspace: &Path) -> AppResult<PathBuf> {
    let args = vec!["rev-parse".to_string(), "--show-toplevel".to_string()];
    let output = run_git(workspace, &args).map_err(|error| {
        if error.code == "GIT_ERROR" {
            let details = error.message.to_ascii_lowercase();
            if details.contains("not a git repository") {
                return AppError::new(
                    "NOT_A_GIT_REPOSITORY",
                    "The open workspace is not inside a Git repository.",
                );
            }
        }
        error
    })?;
    let root = PathBuf::from(output_text(output).trim());
    root.canonicalize()
        .map_err(|error| AppError::io("Resolve Git repository", &root, error))
}

fn args(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_string()).collect()
}

fn valid_path(path: &str) -> AppResult<String> {
    let value = Path::new(path);
    if path.is_empty()
        || path.contains('\0')
        || value.is_absolute()
        || value.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(AppError::invalid_path(
            "Git paths must be relative to the repository and cannot traverse outside it.",
        ));
    }
    Ok(format!(":(literal){path}"))
}

fn valid_hash(hash: &str) -> AppResult<()> {
    if (hash.len() != 40 && hash.len() != 64)
        || !hash.chars().all(|character| character.is_ascii_hexdigit())
    {
        return Err(AppError::invalid_path(
            "The requested commit hash is invalid.",
        ));
    }
    Ok(())
}

fn branch_tracking_counts(track: &str) -> (usize, usize) {
    let mut ahead = 0;
    let mut behind = 0;
    let text = track.trim().trim_start_matches('[').trim_end_matches(']');
    for item in text.split(',') {
        let mut parts = item.split_whitespace();
        let Some(kind) = parts.next() else {
            continue;
        };
        let count = parts
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        match kind {
            "ahead" => ahead = count,
            "behind" => behind = count,
            _ => {}
        }
    }
    (ahead, behind)
}

fn raw_status(root: &Path) -> AppResult<(String, Vec<GitFileStatus>)> {
    let output = run_git(
        root,
        &args(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--branch",
            "--untracked-files=all",
        ]),
    )?;
    let raw = String::from_utf8_lossy(&output.stdout);
    let mut entries = raw.split('\0');
    let header = entries
        .next()
        .unwrap_or_default()
        .trim_start_matches("## ")
        .to_string();
    let mut files = Vec::new();

    while let Some(entry) = entries.next() {
        if entry.is_empty() || entry.len() < 4 {
            continue;
        }
        let index_status = entry[0..1].to_string();
        let worktree_status = entry[1..2].to_string();
        let path = entry[3..].to_string();
        let untracked = index_status == "?" && worktree_status == "?";
        let conflicted = matches!(
            (index_status.as_str(), worktree_status.as_str()),
            ("D", "D")
                | ("A", "A")
                | ("U", "U")
                | ("U", "A")
                | ("A", "U")
                | ("D", "U")
                | ("U", "D")
        );
        files.push(GitFileStatus {
            path,
            index_status: if untracked {
                String::new()
            } else {
                index_status.clone()
            },
            worktree_status: if untracked {
                String::new()
            } else {
                worktree_status.clone()
            },
            untracked,
            conflicted,
        });
        if index_status == "R"
            || index_status == "C"
            || worktree_status == "R"
            || worktree_status == "C"
        {
            let _original_path = entries.next();
        }
    }
    Ok((header, files))
}

pub fn status(workspace: &Path) -> AppResult<GitStatus> {
    let root = repository_root(workspace)?;
    let (header, files) = raw_status(&root)?;
    let head = run_git(&root, &args(&["rev-parse", "--verify", "HEAD"]))
        .ok()
        .map(output_text)
        .map(|value| value.trim().to_string());
    let symbolic_head = run_git(
        &root,
        &args(&["symbolic-ref", "--quiet", "--short", "HEAD"]),
    )
    .ok()
    .map(output_text)
    .map(|value| value.trim().to_string());
    let branch = symbolic_head.clone().or_else(|| {
        let short = header.split("...").next().unwrap_or_default();
        if short.is_empty() || short == "HEAD" {
            None
        } else {
            Some(short.to_string())
        }
    });
    let upstream = run_git(
        &root,
        &args(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ]),
    )
    .ok()
    .map(output_text)
    .map(|value| value.trim().to_string())
    .filter(|value| !value.is_empty());
    let (ahead, behind) = if upstream.is_some() {
        run_git(
            &root,
            &args(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"]),
        )
        .ok()
        .map(output_text)
        .map(|value| {
            let mut counts = value
                .split_whitespace()
                .filter_map(|part| part.parse::<usize>().ok());
            (counts.next().unwrap_or(0), counts.next().unwrap_or(0))
        })
        .map(|(behind, ahead)| (ahead, behind))
        .unwrap_or((0, 0))
    } else {
        (0, 0)
    };

    Ok(GitStatus {
        repository_root: root.to_string_lossy().into_owned(),
        branch,
        head,
        detached: symbolic_head.is_none(),
        upstream,
        ahead,
        behind,
        files,
    })
}

pub fn branches(workspace: &Path) -> AppResult<Vec<GitBranch>> {
    let root = repository_root(workspace)?;
    let output = run_git(
        &root,
        &args(&[
            "for-each-ref",
            "--format=%(refname:short)%00%(objectname)%00%(upstream:short)%00%(HEAD)%00%(upstream:track)%00%(refname)",
            "refs/heads",
            "refs/remotes",
        ]),
    )?;
    let mut result = Vec::new();
    for line in output_text(output).lines() {
        let mut fields = line.split('\0');
        let Some(name) = fields.next().filter(|value| !value.is_empty()) else {
            continue;
        };
        let commit = fields.next().unwrap_or_default().to_string();
        let upstream = fields
            .next()
            .filter(|value| !value.is_empty())
            .map(str::to_string);
        let current = fields.next().unwrap_or_default() == "*";
        let (ahead, behind) = branch_tracking_counts(fields.next().unwrap_or_default());
        let refname = fields.next().unwrap_or_default();
        result.push(GitBranch {
            name: name.to_string(),
            commit,
            upstream,
            current,
            remote: refname.starts_with("refs/remotes/"),
            ahead,
            behind,
        });
    }
    Ok(result)
}

pub fn tags(workspace: &Path) -> AppResult<Vec<GitTag>> {
    let root = repository_root(workspace)?;
    let output = run_git(
        &root,
        &args(&[
            "for-each-ref",
            "--format=%(refname:short)%00%(objectname)%00%(*objectname)",
            "refs/tags",
        ]),
    )?;
    let mut result = Vec::new();
    for line in output_text(output).lines() {
        let mut fields = line.split('\0');
        let Some(name) = fields.next().filter(|value| !value.is_empty()) else {
            continue;
        };
        let object = fields.next().unwrap_or_default();
        let peeled = fields.next().unwrap_or_default();
        result.push(GitTag {
            name: name.to_string(),
            commit: if peeled.is_empty() {
                object.to_string()
            } else {
                peeled.to_string()
            },
        });
    }
    Ok(result)
}

pub fn log_page(workspace: &Path, offset: usize, limit: usize) -> AppResult<GitLogPage> {
    let root = repository_root(workspace)?;
    let limit = limit.clamp(1, 100);
    let offset = offset.min(1_000_000);
    let output = run_git(
        &root,
        &[
            "log".to_string(),
            "--all".to_string(),
            "--topo-order".to_string(),
            "--date=iso-strict".to_string(),
            "--format=%H%x00%P%x00%an%x00%ae%x00%aI%x00%s%x00".to_string(),
            format!("--max-count={}", limit + 1),
            format!("--skip={offset}"),
        ],
    )?;
    let refs = branches(workspace)?;
    let tags = tags(workspace)?;
    let current_head = status(workspace)?.head;
    let unpushed_output = run_git(
        &root,
        &args(&["rev-list", "--branches", "--not", "--remotes"]),
    )
    .ok();
    let unpushed = unpushed_output
        .map(output_text)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect::<HashSet<_>>();

    let mut fields = output_text(output)
        .split('\0')
        .map(str::to_string)
        .collect::<Vec<_>>();
    if fields.first().is_some_and(|value| value.trim().is_empty()) {
        fields.remove(0);
    }
    let mut commits = Vec::new();
    let mut index = 0;
    while index + 5 < fields.len() {
        let hash = fields[index].trim().to_string();
        if hash.is_empty() {
            index += 1;
            continue;
        }
        let parents = fields[index + 1]
            .split_whitespace()
            .map(str::to_string)
            .collect::<Vec<_>>();
        let author = fields[index + 2].trim().to_string();
        let email = fields[index + 3].trim().to_string();
        let timestamp = fields[index + 4].trim().to_string();
        let message = fields[index + 5].trim().to_string();
        let mut references = refs
            .iter()
            .filter(|reference| reference.commit == hash)
            .map(|reference| {
                if reference.current {
                    format!("HEAD → {}", reference.name)
                } else {
                    reference.name.clone()
                }
            })
            .collect::<Vec<_>>();
        references.extend(
            tags.iter()
                .filter(|tag| tag.commit == hash)
                .map(|tag| format!("tag: {}", tag.name)),
        );
        commits.push(GitCommit {
            head: current_head.as_deref() == Some(hash.as_str()),
            unpushed: unpushed.contains(&hash),
            hash,
            parents,
            author,
            email,
            timestamp,
            message,
            references,
        });
        index += 6;
        if index < fields.len() {
            fields[index] = fields[index].trim_start_matches('\n').to_string();
        }
    }
    let has_more = commits.len() > limit;
    if has_more {
        commits.truncate(limit);
    }
    let next_offset = offset + commits.len();
    Ok(GitLogPage {
        commits,
        has_more,
        next_offset,
    })
}

pub fn changed_files(workspace: &Path, hash: &str) -> AppResult<Vec<GitChangedFile>> {
    valid_hash(hash)?;
    let root = repository_root(workspace)?;
    let output = run_git(
        &root,
        &args(&[
            "diff-tree",
            "--root",
            "-m",
            "--first-parent",
            "--no-commit-id",
            "-r",
            "--name-status",
            "-z",
            "-M",
            hash,
        ]),
    )?;
    let mut fields = String::from_utf8_lossy(&output.stdout)
        .split('\0')
        .map(str::to_string)
        .collect::<Vec<_>>();
    if fields.first().is_some_and(|field| field.is_empty()) {
        fields.remove(0);
    }
    let mut result = Vec::new();
    let mut index = 0;
    while index + 1 < fields.len() {
        let status = fields[index].clone();
        let is_rename = status.starts_with('R') || status.starts_with('C');
        let path = if is_rename && index + 2 < fields.len() {
            fields[index + 2].clone()
        } else {
            fields[index + 1].clone()
        };
        if !path.is_empty() {
            result.push(GitChangedFile {
                path: path.clone(),
                status: status.clone(),
            });
        }
        index += if is_rename { 3 } else { 2 };
    }
    Ok(result)
}

pub fn commit_diff(workspace: &Path, hash: &str, path: &str) -> AppResult<String> {
    valid_hash(hash)?;
    let path = valid_path(path)?;
    let root = repository_root(workspace)?;
    let commit = run_git(&root, &args(&["rev-list", "--parents", "-n", "1", hash]))?;
    let parents = output_text(commit)
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect::<Vec<_>>();
    let output = if let Some(parent) = parents.first() {
        run_git(
            &root,
            &[
                "diff".to_string(),
                "--no-ext-diff".to_string(),
                "--no-color".to_string(),
                parent.clone(),
                hash.to_string(),
                "--".to_string(),
                path,
            ],
        )?
    } else {
        run_git(
            &root,
            &[
                "show".to_string(),
                "--root".to_string(),
                "--format=".to_string(),
                "--no-ext-diff".to_string(),
                "--no-color".to_string(),
                hash.to_string(),
                "--".to_string(),
                path,
            ],
        )?
    };
    Ok(output_text(output))
}

pub fn working_diff(workspace: &Path, path: &str, staged: bool) -> AppResult<String> {
    let path = valid_path(path)?;
    let root = repository_root(workspace)?;
    let mut command = vec![
        "diff".to_string(),
        "--no-ext-diff".to_string(),
        "--no-color".to_string(),
    ];
    if staged {
        command.push("--cached".to_string());
    }
    command.extend(["--".to_string(), path]);
    let output = run_git(&root, &command)?;
    Ok(output_text(output))
}

fn operate(workspace: &Path, action: &str, command: Vec<String>) -> AppResult<GitOperationResult> {
    let root = repository_root(workspace)?;
    let output = run_git(&root, &command)?;
    let message = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok(GitOperationResult {
        message: if message.is_empty() {
            format!("Git {action} completed.")
        } else {
            redact_url_credentials(&message)
        },
        status: status(workspace)?,
    })
}

pub fn stage(workspace: &Path, paths: &[String]) -> AppResult<GitOperationResult> {
    if paths.is_empty() {
        return Err(AppError::invalid_path("Select at least one file to stage."));
    }
    let mut command = args(&["add", "--"]);
    command.extend(
        paths
            .iter()
            .map(|path| valid_path(path))
            .collect::<AppResult<Vec<_>>>()?,
    );
    operate(workspace, "stage", command)
}

pub fn unstage(workspace: &Path, paths: &[String]) -> AppResult<GitOperationResult> {
    if paths.is_empty() {
        return Err(AppError::invalid_path(
            "Select at least one file to unstage.",
        ));
    }
    let mut command = args(&["reset", "-q", "HEAD", "--"]);
    command.extend(
        paths
            .iter()
            .map(|path| valid_path(path))
            .collect::<AppResult<Vec<_>>>()?,
    );
    let root = repository_root(workspace)?;
    let output = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(&command)
        .output()
        .map_err(|error| AppError::new("GIT_ERROR", error.to_string()))?;
    if !output.status.success() {
        let has_head = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["rev-parse", "--verify", "HEAD"])
            .output()
            .is_ok_and(|head| head.status.success());
        if has_head {
            return Err(command_error("unstage", &output.stderr));
        }
        let mut fallback = args(&["rm", "--cached", "--ignore-unmatch", "--"]);
        fallback.extend(
            paths
                .iter()
                .map(|path| valid_path(path))
                .collect::<AppResult<Vec<_>>>()?,
        );
        run_git(&root, &fallback)?;
    }
    Ok(GitOperationResult {
        message: "Git unstage completed.".to_string(),
        status: status(workspace)?,
    })
}

pub fn commit(workspace: &Path, message: &str) -> AppResult<GitOperationResult> {
    let message = message.trim();
    if message.is_empty() {
        return Err(AppError::invalid_path("Enter a commit message first."));
    }
    if message.len() > 10_000 {
        return Err(AppError::invalid_path(
            "Commit messages must be 10,000 bytes or fewer.",
        ));
    }
    operate(
        workspace,
        "commit",
        vec!["commit".to_string(), "-m".to_string(), message.to_string()],
    )
}

pub fn checkout_branch(workspace: &Path, name: &str) -> AppResult<GitOperationResult> {
    validate_branch(workspace, name)?;
    operate(
        workspace,
        "branch switch",
        vec!["switch".to_string(), "--".to_string(), name.to_string()],
    )
}

pub fn create_branch(workspace: &Path, name: &str) -> AppResult<GitOperationResult> {
    validate_branch(workspace, name)?;
    operate(
        workspace,
        "branch creation",
        vec!["switch".to_string(), "-c".to_string(), name.to_string()],
    )
}

fn validate_branch(workspace: &Path, name: &str) -> AppResult<()> {
    if name.trim().is_empty() || name.len() > 240 {
        return Err(AppError::invalid_path("Enter a valid Git branch name."));
    }
    let root = repository_root(workspace)?;
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["check-ref-format", "--branch", name])
        .output()
        .map_err(|error| AppError::new("GIT_ERROR", error.to_string()))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(AppError::invalid_path("Git rejected this branch name."))
    }
}

pub fn fetch(workspace: &Path) -> AppResult<GitOperationResult> {
    operate(workspace, "fetch", args(&["fetch", "--all"]))
}

pub fn pull(workspace: &Path) -> AppResult<GitOperationResult> {
    if status(workspace)?.upstream.is_none() {
        return Err(AppError::new(
            "NO_UPSTREAM",
            "This branch has no upstream. Push it with an upstream first.",
        ));
    }
    operate(workspace, "pull", args(&["pull", "--ff-only"]))
}

pub fn push(workspace: &Path) -> AppResult<GitOperationResult> {
    let current = status(workspace)?;
    if current.branch.is_none() {
        return Err(AppError::new(
            "DETACHED_HEAD",
            "Push is unavailable while HEAD is detached.",
        ));
    }
    if current.upstream.is_some() {
        return operate(workspace, "push", args(&["push"]));
    }
    let remote = run_git(
        &repository_root(workspace)?,
        &args(&["remote", "get-url", "origin"]),
    );
    if remote.is_err() {
        return Err(AppError::new(
            "NO_REMOTE",
            "This branch has no upstream and the repository has no origin remote.",
        ));
    }
    operate(
        workspace,
        "push",
        vec![
            "push".to_string(),
            "--set-upstream".to_string(),
            "origin".to_string(),
            current.branch.unwrap_or_default(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    struct TestRepo {
        _directory: tempfile::TempDir,
        root: PathBuf,
    }

    impl TestRepo {
        fn new() -> Self {
            let directory = tempdir().unwrap();
            let root = directory.path().to_path_buf();
            for command in [
                vec!["init", "--initial-branch=main"],
                vec!["config", "user.name", "Lumen Test"],
                vec!["config", "user.email", "lumen@example.test"],
            ] {
                let output = Command::new("git")
                    .current_dir(&root)
                    .args(command)
                    .output()
                    .unwrap();
                assert!(output.status.success());
            }
            Self {
                _directory: directory,
                root,
            }
        }

        fn git(&self, command: &[&str]) {
            let output = Command::new("git")
                .current_dir(&self.root)
                .args(command)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "git {:?}: {}",
                command,
                String::from_utf8_lossy(&output.stderr)
            );
        }

        fn commit_file(&self, path: &str, content: &str, message: &str) {
            fs::write(self.root.join(path), content).unwrap();
            self.git(&["add", "--", path]);
            self.git(&["commit", "-m", message]);
        }
    }

    #[test]
    fn reports_real_branch_merge_tag_history_and_commit_diff() {
        let repo = TestRepo::new();
        repo.commit_file("base.txt", "base\n", "base commit");
        repo.git(&["switch", "-c", "feature/graph"]);
        repo.commit_file("feature.txt", "feature\n", "feature change");
        repo.git(&["switch", "main"]);
        repo.commit_file("main.txt", "main\n", "main change");
        repo.git(&["merge", "--no-ff", "feature/graph", "-m", "merge feature"]);
        repo.git(&["tag", "v0.1"]);

        let page = log_page(&repo.root, 0, 20).unwrap();
        let merge = page
            .commits
            .iter()
            .find(|commit| commit.message == "merge feature")
            .unwrap();
        assert_eq!(merge.parents.len(), 2);
        assert!(merge.head);
        assert!(
            merge
                .references
                .iter()
                .any(|reference| reference == "HEAD → main")
        );
        assert!(
            merge
                .references
                .iter()
                .any(|reference| reference == "tag: v0.1")
        );
        assert!(
            branches(&repo.root)
                .unwrap()
                .iter()
                .any(|branch| branch.name == "feature/graph" && !branch.remote)
        );
        assert!(
            tags(&repo.root)
                .unwrap()
                .iter()
                .any(|tag| tag.name == "v0.1" && tag.commit == merge.hash)
        );
        assert!(
            changed_files(&repo.root, &merge.hash)
                .unwrap()
                .iter()
                .any(|file| file.path == "feature.txt")
        );
        assert!(
            commit_diff(&repo.root, &merge.hash, "feature.txt")
                .unwrap()
                .contains("+feature")
        );
    }

    #[test]
    fn reports_the_destination_path_for_renames() {
        let repo = TestRepo::new();
        repo.commit_file("before.txt", "same contents\n", "initial file");
        repo.git(&["mv", "before.txt", "after.txt"]);
        repo.git(&["commit", "-m", "rename file"]);
        let hash = status(&repo.root).unwrap().head.unwrap();

        let files = changed_files(&repo.root, &hash).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].status.starts_with('R'));
        assert_eq!(files[0].path, "after.txt");
        assert!(
            commit_diff(&repo.root, &hash, "after.txt")
                .unwrap()
                .contains("after.txt")
        );
    }

    #[test]
    fn fetch_pull_and_push_update_real_tracking_branch_counts() {
        let repo = TestRepo::new();
        repo.commit_file("base.txt", "base\n", "base");
        let remote_directory = tempdir().unwrap();
        let remote = remote_directory.path().join("origin.git");
        let output = Command::new("git")
            .current_dir(remote_directory.path())
            .args(["init", "--bare", "--initial-branch=main"])
            .arg(&remote)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        repo.git(&[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("test path must be UTF-8"),
        ]);
        repo.git(&["push", "--set-upstream", "origin", "main"]);

        let clone = remote_directory.path().join("clone");
        let output = Command::new("git")
            .current_dir(remote_directory.path())
            .args(["clone"])
            .arg(&remote)
            .arg(&clone)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let clone_git = |arguments: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&clone)
                .args(arguments)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        clone_git(&["config", "user.name", "Remote Test"]);
        clone_git(&["config", "user.email", "remote@example.test"]);
        fs::write(clone.join("remote.txt"), "remote update\n").unwrap();
        clone_git(&["add", "remote.txt"]);
        clone_git(&["commit", "-m", "remote update"]);
        clone_git(&["push"]);

        fetch(&repo.root).unwrap();
        let behind = status(&repo.root).unwrap();
        assert_eq!(behind.ahead, 0);
        assert_eq!(behind.behind, 1);
        pull(&repo.root).unwrap();
        assert_eq!(status(&repo.root).unwrap().behind, 0);
        assert!(repo.root.join("remote.txt").exists());

        repo.commit_file("local.txt", "local update\n", "local update");
        assert_eq!(status(&repo.root).unwrap().ahead, 1);
        push(&repo.root).unwrap();
        assert_eq!(status(&repo.root).unwrap().ahead, 0);
        assert!(
            branches(&repo.root)
                .unwrap()
                .iter()
                .any(|branch| branch.name == "origin/main" && branch.remote)
        );
    }

    #[test]
    fn status_stage_unstage_commit_and_branch_operations_use_git_cli() {
        let repo = TestRepo::new();
        repo.commit_file("tracked.txt", "one\n", "initial");
        fs::write(repo.root.join("tracked.txt"), "two\n").unwrap();
        fs::write(repo.root.join("untracked name.txt"), "new\n").unwrap();

        let initial = status(&repo.root).unwrap();
        assert!(initial.files.iter().any(|file| file.path == "tracked.txt"));
        assert!(
            initial
                .files
                .iter()
                .any(|file| file.path == "untracked name.txt" && file.untracked)
        );

        stage(
            &repo.root,
            &["tracked.txt".to_string(), "untracked name.txt".to_string()],
        )
        .unwrap();
        assert!(
            status(&repo.root)
                .unwrap()
                .files
                .iter()
                .all(|file| !file.index_status.is_empty() || file.untracked)
        );
        unstage(&repo.root, &["untracked name.txt".to_string()]).unwrap();
        let after_unstage = status(&repo.root).unwrap();
        assert!(
            after_unstage
                .files
                .iter()
                .any(|file| file.path == "untracked name.txt" && file.untracked)
        );
        commit(&repo.root, "update tracked file").unwrap();
        create_branch(&repo.root, "feature/test").unwrap();
        assert_eq!(
            status(&repo.root).unwrap().branch.as_deref(),
            Some("feature/test")
        );
        checkout_branch(&repo.root, "main").unwrap();
        assert_eq!(status(&repo.root).unwrap().branch.as_deref(), Some("main"));
    }

    #[test]
    fn history_is_paged_and_path_inputs_cannot_escape_or_expand_git_pathspecs() {
        let repo = TestRepo::new();
        repo.commit_file("one.txt", "one\n", "first");
        repo.commit_file("two.txt", "two\n", "second");
        let first = log_page(&repo.root, 0, 1).unwrap();
        assert_eq!(first.commits.len(), 1);
        assert!(first.has_more);
        assert_eq!(first.next_offset, 1);
        let second = log_page(&repo.root, first.next_offset, 1).unwrap();
        assert_eq!(second.commits.len(), 1);
        assert_ne!(first.commits[0].hash, second.commits[0].hash);
        assert!(valid_path("../outside").is_err());
        assert_eq!(valid_path(":(glob)*").unwrap(), ":(literal):(glob)*");
    }

    #[test]
    fn credential_redaction_masks_url_authority_user_information() {
        let message = "failed at https://alice:secret@example.test/repo.git";
        assert_eq!(
            redact_url_credentials(message),
            "failed at https://<redacted>@example.test/repo.git"
        );
    }
}
