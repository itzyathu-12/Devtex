use serde::Serialize;
use std::{io, path::{Path, PathBuf}, process::{Command, Output}};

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
pub struct GitRemote { pub name: String, pub url: String }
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
fn error(message: impl Into<String>) -> io::Error { io::Error::new(io::ErrorKind::Other, message.into()) }
fn run(root: &Path, args: &[&str]) -> io::Result<String> {
    let out: Output = Command::new("git").arg("-C").arg(root).args(args).output()?;
    if !out.status.success() { return Err(error(String::from_utf8_lossy(&out.stderr).trim().to_owned())); }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}
fn require_repo(root: &Path) -> io::Result<PathBuf> {
    let root = std::fs::canonicalize(root)?;
    if !root.is_dir() { return Err(error("Repository path is not a directory")); }
    run(&root, &["rev-parse", "--show-toplevel"])?;
    Ok(root)
}
pub fn status(root: &Path) -> io::Result<GitRepositoryState> {
    let root = require_repo(root)?;
    let top = run(&root, &["rev-parse", "--show-toplevel"])?;
    let branch_raw = run(&root, &["branch", "--show-current"])?;
    let branch = branch_raw.trim().to_owned();
    let detached = branch.is_empty();
    let upstream_raw = Command::new("git").arg("-C").arg(&root).args(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).output()?;
    let upstream = if upstream_raw.status.success() { Some(String::from_utf8_lossy(&upstream_raw.stdout).trim().to_owned()) } else { None };
    let (ahead, behind) = if upstream.is_some() {
        let counts = run(&root, &["rev-list", "--left-right", "--count", "@{upstream}...HEAD"])?;
        let mut n = counts.split_whitespace();
        let behind = n.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        let ahead = n.next().and_then(|v| v.parse().ok()).unwrap_or(0);
        (ahead, behind)
    } else { (0, 0) };
    let raw = run(&root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let mut changes = Vec::new();
    let mut parts = raw.split('\0').filter(|v| !v.is_empty());
    while let Some(item) = parts.next() {
        if item.len() < 3 { continue; }
        let x = item.as_bytes()[0] as char;
        let y = item.as_bytes()[1] as char;
        let path = item[3..].to_owned();
        let original_path = if x == 'R' || y == 'R' || x == 'C' || y == 'C' { parts.next().map(str::to_owned) } else { None };
        changes.push(GitFileChange {
            path, original_path, index_status: x.to_string(), worktree_status: y.to_string(),
            staged: x != ' ' && x != '?', status: format!("{x}{y}"),
        });
    }
    let branch_output = run(&root, &["branch", "--all", "--format=%(refname:short)"])?;
    let branches = branch_output.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    let log = run(&root, &["log", "-20", "--date=iso-strict", "--format=%H%x1f%h%x1f%s%x1f%an%x1f%ad"])?;
    let commits = log.lines().filter_map(|line| {
        let mut p = line.split('\x1f');
        Some(GitCommit { hash: p.next()?.into(), short_hash: p.next()?.into(), subject: p.next()?.into(), author: p.next()?.into(), date: p.next()?.into() })
    }).collect();
    let remote_output = run(&root, &["remote", "-v"])?;
    let mut remotes: Vec<GitRemote> = Vec::new();
    for line in remote_output.lines() {
        let mut p = line.split_whitespace();
        let Some(name) = p.next() else { continue };
        let Some(url) = p.next() else { continue };
        if !remotes.iter().any(|r| r.name == name) { remotes.push(GitRemote { name: name.into(), url: url.into() }); }
    }
    Ok(GitRepositoryState { root: top.trim().into(), branch, upstream, ahead, behind, detached, changes, branches, commits, remotes })
}
pub fn diff(root: &Path, path: Option<&str>, staged: bool) -> io::Result<String> {
    let root = require_repo(root)?;
    let mut args = vec!["diff"];
    if staged { args.push("--cached"); }
    if let Some(path) = path {
        let safe = crate::resolve_inside(&root, path)?;
        let rel = safe.strip_prefix(&root).map_err(|_| error("Path is outside repository"))?;
        let rel = rel.to_string_lossy().into_owned();
        return run_owned(&root, args, &rel);
    }
    run(&root, &args)
}
fn run_owned(root: &Path, mut args: Vec<&str>, path: &str) -> io::Result<String> {
    args.push("--"); args.push(path); run(root, &args)
}
pub fn stage(root: &Path, paths: &[String], staged: bool) -> io::Result<()> {
    let root = require_repo(root)?;
    if paths.is_empty() { return Err(error("Select at least one file")); }
    let mut safe_paths = Vec::new();
    for path in paths {
        let safe = crate::resolve_inside(&root, path)?;
        let rel = safe.strip_prefix(&root).map_err(|_| error("Path is outside repository"))?;
        safe_paths.push(rel.to_string_lossy().into_owned());
    }
    let mut command = Command::new("git"); command.arg("-C").arg(&root);
    if staged { command.args(["reset", "HEAD", "--"]); } else { command.args(["add", "-A", "--"]); }
    command.args(&safe_paths);
    let out = command.output()?;
    if !out.status.success() { return Err(error(String::from_utf8_lossy(&out.stderr).trim().to_owned())); }
    Ok(())
}
pub fn commit(root: &Path, message: &str) -> io::Result<String> {
    if message.trim().is_empty() || message.len() > 500 { return Err(error("Commit message must be 1–500 characters")); }
    let root = require_repo(root)?;
    run(&root, &["commit", "-m", message])?;
    run(&root, &["rev-parse", "HEAD"])
}
pub fn switch_branch(root: &Path, branch: &str) -> io::Result<()> {
    if branch.is_empty() || branch.len() > 200 || branch.starts_with('-') || branch.chars().any(|c| c == '\\n' || c == '\\r' || c == '\\0') { return Err(error("Invalid branch name")); }
    let root = require_repo(root)?;
    run(&root, &["switch", branch])?; Ok(())
}
pub fn set_remote(root: &Path, name: &str, url: &str) -> io::Result<()> {
    if name.is_empty() || name.starts_with('-') || name.chars().any(|c| c == '\\n' || c == '\\r' || c == '\\0') { return Err(error("Invalid remote name")); }
    if !(url.starts_with("https://") || url.starts_with("ssh://") || url.starts_with("git@")) { return Err(error("Remote must use HTTPS or SSH")); }
    let root = require_repo(root)?;
    let exists = Command::new("git").arg("-C").arg(&root).args(["remote", "get-url", name]).output()?.status.success();
    if exists { run(&root, &["remote", "set-url", name, url])?; } else { run(&root, &["remote", "add", name, url])?; }
    Ok(())
}
pub fn sync_action(root: &Path, action: &str) -> io::Result<()> {
    let root = require_repo(root)?;
    match action {
        "fetch" => { run(&root, &["fetch", "--prune"])?; }
        "pull" => { run(&root, &["pull", "--ff-only"])?; }
        "push" => { run(&root, &["push"])?; }
        _ => return Err(error("Unsupported Git sync action")),
    }
    Ok(())
}
pub fn create_branch(root: &Path, branch: &str) -> io::Result<()> {
    if branch.is_empty() || branch.len() > 200 || branch.starts_with('-') || branch.chars().any(|c| c == '\\n' || c == '\\r' || c == '\\0') { return Err(error("Invalid branch name")); }
    let root = require_repo(root)?;
    run(&root, &["switch", "-c", branch])?; Ok(())
}
pub fn sync(root: &Path) -> io::Result<()> {
    let root = require_repo(root)?;
    run(&root, &["fetch", "--prune"])?;
    run(&root, &["pull", "--ff-only"])?;
    run(&root, &["push"])?;
    Ok(())
}
pub fn initialize(root: &Path, branch: Option<&str>) -> io::Result<()> {
    let root = std::fs::canonicalize(root)?;
    if !root.is_dir() { return Err(error("Repository path is not a directory")); }
    if let Some(name) = branch {
        if name.is_empty() || name.len() > 200 || name.starts_with('-') || name.chars().any(|c| c == '\n' || c == '\r' || c == '\0') { return Err(error("Invalid branch name")); }
        run(&root, &["init", "-b", name])?;
    } else { run(&root, &["init"])?; }
    Ok(())
}
