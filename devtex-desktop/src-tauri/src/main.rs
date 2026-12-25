#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use devtex_core::{
    git,
    inspect_workspace,
    list_directory,
    resolve_inside,
    settings::{self, AppPreferences, WorkspaceProject},
    ProjectEntry,
    WorkspaceInfo,
};
use serde::Serialize;
use std::{
    collections::hash_map::DefaultHasher,
    env, fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State};
use tauri_plugin_dialog::DialogExt;

struct ActiveWorkspace(Mutex<Option<PathBuf>>);
struct SettingsLock(Mutex<()>);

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
    let preferences = settings::load_preferences(&settings_file(&app)?)
        .map_err(|error| error.to_string())?;
    if !preferences.projects.iter().any(|project| {
        fs::canonicalize(&project.path).ok().as_ref() == Some(&info.root)
    }) {
        return Err("Open a project registered in DEVTEX before accessing its files.".into());
    }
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
        .manage(SettingsLock(Mutex::new(())))
        .invoke_handler(tauri::generate_handler![
            runtime_version, inspect_project, project_open, project_root, project_tree,
            project_read, project_write, project_create, get_preferences, save_preferences,
            get_projects, choose_and_add_project, remove_project, get_runtime_info,
            git_status_for_project,
            git_diff_for_project, git_stage_files, git_unstage_files, git_commit_changes,
            git_switch_branch, git_sync_repository, git_set_remote, git_initialize_repository
        ])
        .run(tauri::generate_context!())
        .expect("error while running DEVTEX Desktop");
}
