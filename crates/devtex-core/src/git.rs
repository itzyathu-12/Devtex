use serde::Serialize;
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileChange {
    pub path: String,
    pub original_path: Option<String>,
    pub index_status: String,
    pub worktree_status: String,
    pub staged: bool,
    pub status: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommit {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRemote {
    pub name: String,
    pub url: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRepositoryState {
    pub root: String,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    pub detached: bool,
    pub changes: Vec<GitFileChange>,
    pub branches: Vec<String>,
    pub commits: Vec<GitCommit>,
    pub remotes: Vec<GitRemote>,
}

fn error(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::Other, message.into())
}

/// Remove URL user-info before errors or remote details cross into the renderer.
fn redact_url(value: &str) -> String {
    let Some((scheme, rest)) = value.split_once("://") else {
        return value.to_owned();
    };
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some((_, host)) = authority.rsplit_once('@') else {
        return value.to_owned();
    };
    let suffix = &rest[authority_end..];
    format!("{scheme}://{host}{suffix}")
}

fn redact_credentials(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut remaining = value;
    while let Some(index) = remaining.find("://") {
        let scheme_start = remaining[..index]
            .rfind(|character: char| {
                character.is_whitespace() || character == 39_u8 as char || character == '"'
            })
            .map(|position| position + 1)
            .unwrap_or(0);
        output.push_str(&remaining[..scheme_start]);
        let token_end = remaining[scheme_start..]
            .find(|character: char| {
                character.is_whitespace() || character == 39_u8 as char || character == '"'
            })
            .map(|position| scheme_start + position)
            .unwrap_or(remaining.len());
        let token = &remaining[scheme_start..token_end];
        output.push_str(&redact_url(token));
        remaining = &remaining[token_end..];
    }
    output.push_str(remaining);
    output.trim().to_owned()
}

fn run(root: &Path, args: &[&str]) -> io::Result<String> {
    let out: Output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()?;
    if !out.status.success() {
        let message = redact_credentials(&String::from_utf8_lossy(&out.stderr));
        return Err(error(if message.is_empty() {
            "Git command failed".into()
        } else {
            message
        }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn run_owned(root: &Path, args: &[&str], path: &str) -> io::Result<String> {
    let mut command = Command::new("git");
    command.arg("-C").arg(root).args(args).arg("--").arg(path);
    let out = command.env("GIT_TERMINAL_PROMPT", "0").output()?;
    if !out.status.success() {
        let message = redact_credentials(&String::from_utf8_lossy(&out.stderr));
        return Err(error(if message.is_empty() { "Git command failed".into() } else { message }));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Resolve the actual repository root, including when the selected project is a subdirectory.
fn require_repo(path: &Path) -> io::Result<PathBuf> {
    let selected = std::fs::canonicalize(path)?;
    if !selected.is_dir() {
        return Err(error("Repository path is not a directory"));
    }
    let top = run(&selected, &["rev-parse", "--show-toplevel"])?;
    std::fs::canonicalize(top.trim()).map_err(|_| error("Could not resolve repository root"))
}

fn parse_porcelain(raw: &str) -> Vec<GitFileChange> {
    let mut changes = Vec::new();
    let mut parts = raw.split('\0').filter(|part| !part.is_empty());
    while let Some(item) = parts.next() {
        if item.len() < 3 {
            continue;
        }
        let bytes = item.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let path = item[3..].to_owned();
        // With -z, Git emits the destination path first and the source path second.
        let original_path = if matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C') {
            parts.next().map(str::to_owned)
        } else {
            None
        };
        changes.push(GitFileChange {
            path,
            original_path,
            index_status: x.to_string(),
            worktree_status: y.to_string(),
            staged: x != ' ' && x != '?',
            status: format!("{x}{y}"),
        });
    }
    changes
}

pub fn status(path: &Path) -> io::Result<GitRepositoryState> {
    let root = require_repo(path)?;
    let branch = run(&root, &["branch", "--show-current"])?.trim().to_owned();
    let detached = branch.is_empty();

    let upstream_output = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"])
        .output()?;
    let upstream = upstream_output.status.success().then(|| {
        String::from_utf8_lossy(&upstream_output.stdout).trim().to_owned()
    });

    let (ahead, behind) = if upstream.is_some() {
        let counts = run(&root, &["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])?;
        let mut values = counts.split_whitespace();
        let behind = values.next().and_then(|value| value.parse().ok()).unwrap_or(0);
        let ahead = values.next().and_then(|value| value.parse().ok()).unwrap_or(0);
        (ahead, behind)
    } else {
        (0, 0)
    };

    let raw = run(&root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let changes = parse_porcelain(&raw);
    let branch_output = run(&root, &["branch", "--all", "--format=%(refname:short)"])?;
    let branches = branch_output
        .lines()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect();

    // An unborn repository has no HEAD yet; that is a normal empty history, not a status failure.
    let log_output = Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["log", "-20", "--date=iso-strict", "--format=%H%x1f%h%x1f%s%x1f%an%x1f%ad"])
        .output()?;
    let commits = if log_output.status.success() {
        String::from_utf8_lossy(&log_output.stdout)
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\x1f');
                Some(GitCommit {
                    hash: fields.next()?.into(),
                    short_hash: fields.next()?.into(),
                    subject: fields.next()?.into(),
                    author: fields.next()?.into(),
                    date: fields.next()?.into(),
                })
            })
            .collect()
    } else {
        Vec::new()
    };

    let remote_output = run(&root, &["remote", "-v"])?;
    let mut remotes: Vec<GitRemote> = Vec::new();
    for line in remote_output.lines() {
        let mut fields = line.split_whitespace();
        let Some(name) = fields.next() else { continue };
        let Some(url) = fields.next() else { continue };
        if !remotes.iter().any(|remote| remote.name == name) {
            remotes.push(GitRemote {
                name: name.into(),
                url: redact_url(url),
            });
        }
    }

    Ok(GitRepositoryState {
        root: root.to_string_lossy().into_owned(),
        branch,
        upstream,
        ahead,
        behind,
        detached,
        changes,
        branches,
        commits,
        remotes,
    })
}

pub fn diff(root: &Path, path: Option<&str>, staged: bool) -> io::Result<String> {
    let root = require_repo(root)?;
    let args = if staged { vec!["diff", "--cached"] } else { vec!["diff"] };
    if let Some(path) = path {
        let safe = crate::resolve_inside(&root, path)?;
        let relative = safe.strip_prefix(&root)
            .map_err(|_| error("Path is outside repository"))?
            .to_string_lossy()
            .into_owned();
        return run_owned(&root, &args, &relative);
    }
    run(&root, &args)
}

pub fn stage(root: &Path, paths: &[String], unstage: bool) -> io::Result<()> {
    let root = require_repo(root)?;
    if paths.is_empty() || paths.len() > 500 {
        return Err(error("Select between 1 and 500 files"));
    }
    let mut safe_paths = Vec::with_capacity(paths.len());
    for path in paths {
        if path.trim().is_empty() || path.len() > 4096 {
            return Err(error("Invalid project-relative file path"));
        }
        let safe = crate::resolve_inside(&root, path)?;
        let relative = safe.strip_prefix(&root)
            .map_err(|_| error("Path is outside repository"))?
            .to_string_lossy()
            .into_owned();
        safe_paths.push(relative);
    }

    let mut command = Command::new("git");
    command.arg("-C").arg(&root);
    if unstage {
        let has_head = Command::new("git").arg("-C").arg(&root)
            .args(["rev-parse", "--verify", "HEAD"]).output()?.status.success();
        if has_head {
            command.args(["reset", "HEAD", "--"]);
        } else {
            command.args(["rm", "--cached", "--ignore-unmatch", "-f", "--"]);
        }
    } else {
        command.args(["add", "-A", "--"]);
    }
    command.args(&safe_paths);
    let output = command.env("GIT_TERMINAL_PROMPT", "0").output()?;
    if !output.status.success() {
        let message = redact_credentials(&String::from_utf8_lossy(&output.stderr));
        return Err(error(if message.is_empty() {
            "Git staging operation failed".into()
        } else {
            message
        }));
    }
    Ok(())
}

pub fn commit(root: &Path, message: &str) -> io::Result<String> {
    if message.trim().is_empty() || message.len() > 500 || message.contains('\0') {
        return Err(error("Commit message must be 1–500 characters"));
    }
    let root = require_repo(root)?;
    run(&root, &["commit", "-m", message])?;
    run(&root, &["rev-parse", "HEAD"]).map(|value| value.trim().to_owned())
}

fn validate_branch(branch: &str) -> io::Result<()> {
    if branch.is_empty() || branch.len() > 200 || branch.starts_with('-')
        || branch.chars().any(|c| c.is_control()) || branch.contains("..")
        || branch.ends_with('/') || branch.ends_with('.') || branch.contains("//")
        || branch.contains("@{") || branch == "@"
    {
        return Err(error("Invalid branch name"));
    }
    Ok(())
}

pub fn switch_branch(root: &Path, branch: &str) -> io::Result<()> {
    validate_branch(branch)?;
    let root = require_repo(root)?;
    run(&root, &["switch", branch])?;
    Ok(())
}

pub fn create_branch(root: &Path, branch: &str) -> io::Result<()> {
    validate_branch(branch)?;
    let root = require_repo(root)?;
    run(&root, &["switch", "-c", branch])?;
    Ok(())
}

pub fn set_remote(root: &Path, name: &str, url: &str) -> io::Result<()> {
    if name.is_empty() || name.len() > 128 || name.starts_with('-')
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(error("Invalid remote name"));
    }
    if url.len() > 2048
        || url
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
    {
        return Err(error("Invalid remote URL"));
    }
    let valid_url = if let Some(rest) = url.strip_prefix("https://") {
        !rest.is_empty() && !rest.starts_with('/') && !rest.contains('@')
    } else if let Some(rest) = url.strip_prefix("ssh://") {
        let authority = rest.split('/').next().unwrap_or("");
        let host = authority
            .rsplit_once('@')
            .map(|(user, host)| user == "git" && !host.contains('@') && !host.is_empty())
            .unwrap_or(!authority.is_empty() && !authority.contains('@'));
        host && rest.contains('/')
    } else if let Some(rest) = url.strip_prefix("git@") {
        let mut parts = rest.splitn(2, ':');
        parts.next().is_some_and(|host| !host.is_empty())
            && parts.next().is_some_and(|path| !path.is_empty() && !path.starts_with('-'))
    } else {
        false
    };
    if !valid_url {
        return Err(error("Remote must be a valid HTTPS or SSH URL without embedded credentials"));
    }

    let root = require_repo(root)?;
    let exists = Command::new("git").arg("-C").arg(&root)
        .args(["remote", "get-url", name]).output()?.status.success();
    if exists {
        run(&root, &["remote", "set-url", name, url])?;
    } else {
        run(&root, &["remote", "add", name, url])?;
    }
    Ok(())
}

pub fn sync_action(root: &Path, action: &str) -> io::Result<()> {
    let root = require_repo(root)?;
    match action {
        "fetch" => { run(&root, &["fetch", "--all", "--prune"])?; }
        "pull" => { run(&root, &["pull", "--ff-only"])?; }
        "push" => { run(&root, &["push"])?; }
        _ => return Err(error("Unsupported Git sync action")),
    }
    Ok(())
}

pub fn initialize(root: &Path, branch: Option<&str>) -> io::Result<()> {
    let root = std::fs::canonicalize(root)?;
    if !root.is_dir() {
        return Err(error("Repository path is not a directory"));
    }
    if let Some(branch) = branch {
        validate_branch(branch)?;
        run(&root, &["init", "-b", branch])?;
    } else {
        run(&root, &["init"])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::{SystemTime, UNIX_EPOCH}};

    struct TestRepo(PathBuf);
    impl TestRepo {
        fn new() -> Self {
            let unique = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
            let root = std::env::temp_dir().join(format!(
                "devtex-git-test-{}-{unique}",
                std::process::id()
            ));
            fs::create_dir_all(&root).unwrap();
            let repo = Self(root);
            run(&repo.0, &["init", "-b", "main"]).unwrap();
            run(&repo.0, &["config", "user.name", "DEVTEX Test"]).unwrap();
            run(&repo.0, &["config", "user.email", "devtex-test@example.invalid"]).unwrap();
            repo
        }
        fn commit_file(&self, name: &str, content: &str) {
            fs::write(self.0.join(name), content).unwrap();
            run(&self.0, &["add", "--", name]).unwrap();
            run(&self.0, &["commit", "-m", "test commit"]).unwrap();
        }
    }
    impl Drop for TestRepo {
        fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn status_supports_an_unborn_repository_and_untracked_files() {
        let repo = TestRepo::new();
        fs::write(repo.0.join("new.txt"), "new").unwrap();
        let state = status(&repo.0).unwrap();
        assert_eq!(state.branch, "main");
        assert!(state.commits.is_empty());
        assert_eq!(state.changes.len(), 1);
        assert_eq!(state.changes[0].status, "??");
    }

    #[test]
    fn status_reports_staged_and_unstaged_changes() {
        let repo = TestRepo::new();
        repo.commit_file("sample.txt", "first");
        fs::write(repo.0.join("sample.txt"), "second").unwrap();
        run(&repo.0, &["add", "--", "sample.txt"]).unwrap();
        fs::write(repo.0.join("sample.txt"), "third").unwrap();
        let state = status(&repo.0).unwrap();
        assert!(state
            .changes
            .iter()
            .any(|change| change.index_status != " " && change.path == "sample.txt"));
        assert!(state
            .changes
            .iter()
            .any(|change| change.worktree_status != " " && change.path == "sample.txt"));
    }

    #[test]
    fn unstage_works_before_first_commit() {
        let repo = TestRepo::new();
        fs::write(repo.0.join("new.txt"), "new").unwrap();
        stage(&repo.0, &["new.txt".to_owned()], false).unwrap();
        stage(&repo.0, &["new.txt".to_owned()], true).unwrap();
        let state = status(&repo.0).unwrap();
        assert_eq!(state.changes[0].status, "??");
    }

    #[test]
    fn remote_urls_reject_embedded_credentials_and_control_characters() {
        let repo = TestRepo::new();
        assert!(set_remote(&repo.0, "origin", "https://user:secret@example.com/repo.git").is_err());
        assert!(set_remote(
            &repo.0,
            "origin",
            "https://example.com/repo.git\n--upload-pack=bad"
        )
        .is_err());
        assert!(set_remote(&repo.0, "origin", "https://example.com/repo.git").is_ok());
    }

    #[test]
    fn command_errors_redact_embedded_url_credentials() {
        let message = redact_credentials(
            "fatal: failed to fetch 'https://user:secret@example.com/repo.git'",
        );
        assert_eq!(
            message,
            "fatal: failed to fetch 'https://example.com/repo.git'"
        );
        assert!(!message.contains("secret"));
    }

    #[test]
    fn remote_status_redacts_embedded_user_info() {
        let repo = TestRepo::new();
        run(
            &repo.0,
            &[
                "remote",
                "add",
                "origin",
                "https://user:secret@example.com/owner/repo.git",
            ],
        )
        .unwrap();
        let state = status(&repo.0).unwrap();
        assert_eq!(state.remotes[0].url, "https://example.com/owner/repo.git");
        assert!(!state.remotes[0].url.contains("secret"));
    }

    #[test]
    fn project_subdirectory_resolves_to_repository_root() {
        let repo = TestRepo::new();
        fs::create_dir_all(repo.0.join("nested")).unwrap();
        assert_eq!(
            require_repo(&repo.0.join("nested")).unwrap(),
            fs::canonicalize(&repo.0).unwrap()
        );
    }
}
