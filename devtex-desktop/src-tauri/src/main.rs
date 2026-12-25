#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use devtex_core::{
    ai,
    credentials::{self, CredentialState},
    git,
    inspect_workspace,
    list_directory,
    resolve_inside,
    settings::{self, AppPreferences, WorkspaceProject},
    ProjectEntry,
    WorkspaceInfo,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::hash_map::DefaultHasher,
    env,
    fs::{self, OpenOptions},
    hash::{Hash, Hasher},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

struct ActiveWorkspace(Mutex<Option<PathBuf>>);
struct SettingsLock(Mutex<()>);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProjectFileEditRequest {
    project_path: String,
    file_path: String,
    new_content: Option<String>,
    original_content: Option<String>,
    search_snippet: Option<String>,
    replace_snippet: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectFileReadResult {
    success: bool,
    content: Option<String>,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProjectFileEditResult {
    success: bool,
    error: Option<String>,
    backup_path: Option<String>,
    applied_path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeInfo {
    app_version: &'static str,
    electron_version: &'static str,
    chromium_version: &'static str,
    node_version: &'static str,
    environment: &'static str,
    supabase_url_status: &'static str,
    supabase_publishable_key_status: &'static str,
    github_oauth_client_status: &'static str,
}

fn settings_file(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    let directory = app
        .path()
        .app_config_dir()
        .map_err(|_| "Could not resolve the application settings directory")?;
    fs::create_dir_all(&directory)
        .map_err(|_| "Could not create the application settings directory")?;
    Ok(directory.join("preferences.json"))
}

fn registered_project_root(
    app: &tauri::AppHandle,
    requested: &str,
) -> Result<PathBuf, String> {
    if requested.trim().is_empty() || requested.len() > 4096 {
        return Err("Choose a valid registered project.".into());
    }
    let root = fs::canonicalize(requested)
        .map_err(|_| "Project path is unavailable".to_owned())?;
    let preferences = settings::load_preferences(&settings_file(app)?)
        .map_err(|error| error.to_string())?;
    if !preferences.projects.iter().any(|project| {
        fs::canonicalize(&project.path).ok().as_ref() == Some(&root)
    }) {
        return Err("This folder is not registered in DEVTEX.".into());
    }
    Ok(root)
}

fn configuration_status(name: &str) -> &'static str {
    match env::var(name) {
        Ok(value) if value.trim().is_empty() => "empty",
        Ok(_) => "configured",
        Err(_) => "missing",
    }
}

#[tauri::command]
fn get_preferences(app: tauri::AppHandle) -> Result<AppPreferences, String> {
    settings::load_preferences(&settings_file(&app)?).map_err(|error| error.to_string())
}

#[tauri::command]
fn save_preferences(
    app: tauri::AppHandle,
    preferences: AppPreferences,
    lock: State<'_, SettingsLock>,
) -> Result<AppPreferences, String> {
    let _guard = lock.0.lock().map_err(|_| "Settings are busy".to_owned())?;
    settings::save_preferences(&settings_file(&app)?, &preferences)
        .map_err(|error| error.to_string())?;
    Ok(preferences)
}

#[tauri::command]
fn get_projects(app: tauri::AppHandle) -> Result<Vec<WorkspaceProject>, String> {
    Ok(settings::load_preferences(&settings_file(&app)?)
        .map_err(|error| error.to_string())?.projects)
}

#[tauri::command]
fn choose_and_add_project(
    app: tauri::AppHandle,
    lock: State<'_, SettingsLock>,
) -> Result<Option<Vec<WorkspaceProject>>, String> {
    let Some(selected) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let selected = selected.into_path().map_err(|error| error.to_string())?;
    let info = inspect_workspace(selected).map_err(|error| error.to_string())?;
    let _guard = lock.0.lock().map_err(|_| "Settings are busy".to_owned())?;
    let path = settings_file(&app)?;
    let mut preferences = settings::load_preferences(&path).map_err(|error| error.to_string())?;
    let mut hasher = DefaultHasher::new();
    info.root.hash(&mut hasher);
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .hash(&mut hasher);
    let project = WorkspaceProject {
        id: format!("project-{:016x}", hasher.finish()),
        name: info.name,
        path: info.root.to_string_lossy().into_owned(),
        added_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .to_string(),
    };
    preferences.projects.retain(|item| item.path != project.path);
    preferences.projects.insert(0, project);
    settings::save_preferences(&path, &preferences).map_err(|error| error.to_string())?;
    Ok(Some(preferences.projects))
}

#[tauri::command]
fn remove_project(
    app: tauri::AppHandle,
    id: String,
    lock: State<'_, SettingsLock>,
) -> Result<Vec<WorkspaceProject>, String> {
    if id.trim().is_empty() || id.len() > 256 {
        return Err("Invalid project identifier".into());
    }
    let _guard = lock.0.lock().map_err(|_| "Settings are busy".to_owned())?;
    let path = settings_file(&app)?;
    let mut preferences = settings::load_preferences(&path).map_err(|error| error.to_string())?;
    preferences.projects.retain(|project| project.id != id);
    settings::save_preferences(&path, &preferences).map_err(|error| error.to_string())?;
    Ok(preferences.projects)
}

#[tauri::command]
async fn send_ai_chat(
    app: tauri::AppHandle,
    request: ai::ChatRequest,
) -> Result<ai::AiResult, String> {
    let path = settings_file(&app)?;
    Ok(ai::chat(&path, request).await)
}

#[tauri::command]
async fn test_ai_connection(app: tauri::AppHandle) -> Result<ai::AiResult, String> {
    let path = settings_file(&app)?;
    Ok(ai::test_connection(&path).await)
}

#[tauri::command]
fn get_ai_credential_state(provider: String) -> Result<String, String> {
    Ok(match credentials::state(&provider)? {
        CredentialState::Missing => "missing",
        CredentialState::Stored => "stored",
        CredentialState::Unreadable => "unreadable",
    }.to_owned())
}

#[tauri::command]
fn save_ai_key(provider: String, key: String) -> Result<(), String> {
    credentials::save_secret(&provider, key)
}

#[tauri::command]
fn remove_ai_key(provider: String) -> Result<(), String> {
    credentials::remove_secret(&provider)
}

#[tauri::command]
fn get_runtime_info() -> RuntimeInfo {
    RuntimeInfo {
        app_version: devtex_core::VERSION,
        electron_version: "Tauri 2",
        chromium_version: "System WebView",
        node_version: "Rust",
        environment: if cfg!(debug_assertions) { "development" } else { "production" },
        supabase_url_status: configuration_status("VITE_SUPABASE_URL"),
        supabase_publishable_key_status: configuration_status("VITE_SUPABASE_PUBLISHABLE_KEY"),
        github_oauth_client_status: configuration_status("GITHUB_OAUTH_CLIENT_ID"),
    }
}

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
fn project_open(
    app: tauri::AppHandle,
    path: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<WorkspaceInfo, String> {
    let info = inspect_workspace(path).map_err(|error| error.to_string())?;
    let registered_root = registered_project_root(&app, &info.root.to_string_lossy())?;
    if registered_root != info.root {
        return Err("Open a registered project before accessing its files.".into());
    }
    *state.0.lock().map_err(|error| error.to_string())? = Some(info.root.clone());
    Ok(info)
}

#[tauri::command]
fn read_project_file(
    app: tauri::AppHandle,
    project_path: String,
    file_path: String,
) -> Result<ProjectFileReadResult, String> {
    let root = registered_project_root(&app, &project_path)?;
    if file_path.trim().is_empty() || file_path.len() > 4096 {
        return Err("Choose a valid project-relative file path.".into());
    }
    let target = resolve_inside(&root, &file_path).map_err(|error| error.to_string())?;
    let metadata = fs::metadata(&target).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > 2_000_000 {
        return Err("Only regular files up to 2 MB can be read.".into());
    }
    let content = fs::read_to_string(target).map_err(|error| error.to_string())?;
    Ok(ProjectFileReadResult {
        success: true,
        content: Some(content),
        error: None,
    })
}

#[tauri::command]
async fn apply_project_file_edit(
    app: tauri::AppHandle,
    request: ProjectFileEditRequest,
) -> Result<ProjectFileEditResult, String> {
    let root = registered_project_root(&app, &request.project_path)?;
    if request.file_path.trim().is_empty() || request.file_path.len() > 4096 {
        return Err("Choose a valid project-relative file path.".into());
    }
    let target = resolve_inside(&root, &request.file_path)
        .map_err(|error| error.to_string())?;
    let metadata = fs::metadata(&target).map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > 2_000_000 {
        return Err("Only regular files up to 2 MB can be edited.".into());
    }

    if request.original_content.as_ref().is_some_and(|value| value.len() > 2_000_000)
        || request.search_snippet.as_ref().is_some_and(|value| value.len() > 2_000_000)
        || request.replace_snippet.as_ref().is_some_and(|value| value.len() > 2_000_000)
    {
        return Err("Reviewed edit input exceeds the 2 MB safety limit.".into());
    }
    let current = fs::read_to_string(&target).map_err(|error| error.to_string())?;
    if let Some(original) = request.original_content.as_deref() {
        if original != current {
            return Err("The file changed after it was reviewed. Re-read it before applying edits.".into());
        }
    }

    let updated = match (
        request.new_content,
        request.search_snippet,
        request.replace_snippet,
    ) {
        (Some(content), None, None) => content,
        (None, Some(search), Some(replacement)) if !search.is_empty() => {
            if current.matches(&search).count() != 1 {
                return Err("The reviewed search snippet must match exactly once.".into());
            }
            current.replacen(&search, &replacement, 1)
        }
        _ => return Err("Provide either complete new content or one exact search-and-replace pair.".into()),
    };
    if updated.len() > 2_000_000 {
        return Err("Edited file content exceeds the 2 MB safety limit.".into());
    }

    let file_name = target.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "The selected file name is not valid UTF-8.".to_owned())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let backup = target.with_file_name(format!("{file_name}.{stamp}.devtex.bak"));
    let temporary = target.with_file_name(format!(".{file_name}.{stamp}.tmp"));

    let confirmation = format!(
        "Replace '{}' in project '{}' and keep a backup beside the original file?",
        request.file_path,
        root.file_name().and_then(|name| name.to_str()).unwrap_or("project")
    );
    let approved = app
        .dialog()
        .message(confirmation)
        .title("Confirm DEVTEX file modification")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Apply changes".to_owned(),
            "Cancel".to_owned(),
        ))
        .blocking_show();
    if !approved {
        return Err("The file modification was cancelled.".into());
    }

    let mut temp_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| error.to_string())?;
    if let Err(error) = temp_file.write_all(updated.as_bytes()).and_then(|_| temp_file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }
    drop(temp_file);
    fs::set_permissions(&temporary, metadata.permissions())
        .map_err(|error| error.to_string())?;

    fs::rename(&target, &backup).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        error.to_string()
    })?;
    if let Err(error) = fs::rename(&temporary, &target) {
        let _ = fs::rename(&backup, &target);
        let _ = fs::remove_file(&temporary);
        return Err(error.to_string());
    }

    Ok(ProjectFileEditResult {
        success: true,
        error: None,
        backup_path: Some(backup.to_string_lossy().into_owned()),
        applied_path: Some(target.to_string_lossy().into_owned()),
    })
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
        .manage(SettingsLock(Mutex::new(())))
        .invoke_handler(tauri::generate_handler![
            runtime_version, inspect_project, project_open, project_root, project_tree,
            project_read, project_write, project_create, read_project_file,
            apply_project_file_edit, get_preferences, save_preferences,
            get_projects, choose_and_add_project, remove_project, get_runtime_info,
            get_ai_credential_state, save_ai_key, remove_ai_key,
            send_ai_chat, test_ai_connection,
            git_status_for_project,
            git_diff_for_project, git_stage_files, git_unstage_files, git_commit_changes,
            git_switch_branch, git_sync_repository, git_set_remote, git_initialize_repository
        ])
        .run(tauri::generate_context!())
        .expect("error while running DEVTEX Desktop");
}
