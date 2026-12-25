#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use devtex_core::{
    git, inspect_workspace, list_directory, resolve_inside, ProjectEntry, WorkspaceInfo,
};
use std::{fs, path::{Path, PathBuf}, sync::Mutex};
use tauri::State;

struct ActiveWorkspace(Mutex<Option<PathBuf>>);

fn active_project_path(
    requested: &str,
    state: &State<'_, ActiveWorkspace>,
) -> Result<PathBuf, String> {
    if requested.trim().is_empty() || requested.len() > 4096 {
        return Err("Choose a valid active project.".into());
    }
    let requested = fs::canonicalize(requested)
        .map_err(|_| "Project path is unavailable".to_owned())?;
    let guard = state.0.lock().map_err(|_| "Workspace state is unavailable".to_owned())?;
    let active = guard
        .as_ref()
        .ok_or_else(|| "Open a project before using this command.".to_owned())?;
    if &requested != active {
        return Err("This action is limited to the currently open project.".into());
    }
    Ok(active.clone())
}

#[tauri::command]
fn runtime_version() -> &'static str {
    devtex_core::VERSION
}

#[tauri::command]
fn inspect_project(path: String) -> Result<WorkspaceInfo, String> {
    inspect_workspace(path).map_err(|error| error.to_string())
}

#[tauri::command]
fn project_open(path: String, state: State<'_, ActiveWorkspace>) -> Result<WorkspaceInfo, String> {
    let info = inspect_workspace(path).map_err(|error| error.to_string())?;
    *state.0.lock().map_err(|error| error.to_string())? = Some(info.root.clone());
    Ok(info)
}

#[tauri::command]
fn project_root(state: State<'_, ActiveWorkspace>) -> Result<Option<String>, String> {
    Ok(state.0.lock().map_err(|error| error.to_string())?
        .as_ref().map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn project_tree(
    directory: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<Vec<ProjectEntry>, String> {
    let guard = state.0.lock().map_err(|error| error.to_string())?;
    list_directory(guard.as_ref().ok_or("No project is open")?, &directory)
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn project_read(
    relative_path: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<String, String> {
    let guard = state.0.lock().map_err(|error| error.to_string())?;
    let root = guard.as_ref().ok_or("No project is open")?;
    let path = resolve_inside(root, &relative_path).map_err(|error| error.to_string())?;
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > 2_000_000 {
        return Err("Only files up to 2 MB can be opened in the editor.".into());
    }
    fs::read_to_string(path).map_err(|error| error.to_string())
}

#[tauri::command]
fn project_write(
    relative_path: String,
    content: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<bool, String> {
    if content.len() > 2_000_000 {
        return Err("File content exceeds the 2 MB safety limit".into());
    }
    let guard = state.0.lock().map_err(|error| error.to_string())?;
    let root = guard.as_ref().ok_or("No project is open")?;
    let path = resolve_inside(root, &relative_path).map_err(|error| error.to_string())?;
    if path.exists() && !path.is_file() {
        return Err("The selected path is not a regular file.".into());
    }
    fs::write(path, content).map_err(|error| error.to_string())?;
    Ok(true)
}

#[tauri::command]
fn project_create(
    relative_path: String,
    kind: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<Vec<ProjectEntry>, String> {
    let guard = state.0.lock().map_err(|error| error.to_string())?;
    let root = guard.as_ref().ok_or("No project is open")?;
    let path = resolve_inside(root, &relative_path).map_err(|error| error.to_string())?;
    match kind.as_str() {
        "directory" => fs::create_dir_all(&path).map_err(|error| error.to_string())?,
        "file" => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            fs::OpenOptions::new().write(true).create_new(true).open(&path)
                .map_err(|error| error.to_string())?;
        }
        _ => return Err("kind must be file or directory".into()),
    }
    let parent = Path::new(&relative_path).parent().unwrap_or(Path::new(""));
    list_directory(root, if parent == Path::new(".") { "" } else { parent.to_str().unwrap_or("") })
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn git_status_for_project(
    path: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<git::GitRepositoryState, String> {
    let root = active_project_path(&path, &state)?;
    git::status(&root).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_diff_for_project(
    path: String,
    file_path: Option<String>,
    staged: Option<bool>,
    state: State<'_, ActiveWorkspace>,
) -> Result<String, String> {
    let root = active_project_path(&path, &state)?;
    git::diff(&root, file_path.as_deref(), staged.unwrap_or(false))
        .map_err(|error| error.to_string())
}

#[tauri::command]
fn git_stage_files(
    path: String,
    files: Vec<String>,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    git::stage(&root, &files, false).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_unstage_files(
    path: String,
    files: Vec<String>,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    git::stage(&root, &files, true).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_commit_changes(
    path: String,
    message: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<String, String> {
    let root = active_project_path(&path, &state)?;
    git::commit(&root, &message).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_switch_branch(
    path: String,
    branch: String,
    create: Option<bool>,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    if create.unwrap_or(false) {
        git::create_branch(&root, &branch)
    } else {
        git::switch_branch(&root, &branch)
    }.map_err(|error| error.to_string())
}

#[tauri::command]
fn git_sync_repository(
    path: String,
    action: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    git::sync_action(&root, &action).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_set_remote(
    path: String,
    name: String,
    url: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    git::set_remote(&root, &name, &url).map_err(|error| error.to_string())
}

#[tauri::command]
fn git_initialize_repository(
    path: String,
    branch: Option<String>,
    state: State<'_, ActiveWorkspace>,
) -> Result<(), String> {
    let root = active_project_path(&path, &state)?;
    git::initialize(&root, branch.as_deref()).map_err(|error| error.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ActiveWorkspace(Mutex::new(None)))
        .invoke_handler(tauri::generate_handler![
            runtime_version, inspect_project, project_open, project_root, project_tree,
            project_read, project_write, project_create, git_status_for_project,
            git_diff_for_project, git_stage_files, git_unstage_files, git_commit_changes,
            git_switch_branch, git_sync_repository, git_set_remote, git_initialize_repository
        ])
        .run(tauri::generate_context!())
        .expect("error while running DEVTEX Desktop");
}
