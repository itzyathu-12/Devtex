#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use devtex_core::{inspect_workspace, list_directory, resolve_inside, ProjectEntry, WorkspaceInfo};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tauri::State;
use tauri_plugin_dialog::DialogExt;

struct ActiveWorkspace(Mutex<Option<PathBuf>>);

#[tauri::command]
fn project_open(
    app: tauri::AppHandle,
    state: State<'_, ActiveWorkspace>,
) -> Result<Option<WorkspaceInfo>, String> {
    let Some(selected) = app.dialog().file().blocking_pick_folder() else {
        return Ok(None);
    };
    let selected = selected.into_path().map_err(|error| error.to_string())?;
    let info = inspect_workspace(selected).map_err(|error| error.to_string())?;
    *state.0.lock().map_err(|error| error.to_string())? = Some(info.root.clone());
    Ok(Some(info))
}

#[tauri::command]
fn project_set_root(
    path: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<WorkspaceInfo, String> {
    let info = inspect_workspace(path).map_err(|error| error.to_string())?;
    *state.0.lock().map_err(|error| error.to_string())? = Some(info.root.clone());
    Ok(info)
}

#[tauri::command]
fn project_root(state: State<'_, ActiveWorkspace>) -> Result<Option<String>, String> {
    Ok(state
        .0
        .lock()
        .map_err(|error| error.to_string())?
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn project_tree(
    directory: String,
    state: State<'_, ActiveWorkspace>,
) -> Result<Vec<ProjectEntry>, String> {
    let guard = state.0.lock().map_err(|error| error.to_string())?;
    list_directory(
        guard.as_ref().ok_or("No project is open")?,
        &directory,
    )
    .map_err(|error| error.to_string())
}

#[tauri::command]
fn file_read(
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
fn file_write(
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
fn file_create(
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
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|error| error.to_string())?;
        }
        _ => return Err("kind must be file or directory".into()),
    }

    let parent = Path::new(&relative_path)
        .parent()
        .unwrap_or(Path::new(""));
    let directory = if parent == Path::new(".") {
        ""
    } else {
        parent.to_str().unwrap_or("")
    };

    list_directory(root, directory).map_err(|error| error.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(ActiveWorkspace(Mutex::new(None)))
        .invoke_handler(tauri::generate_handler![
            project_open,
            project_set_root,
            project_root,
            project_tree,
            file_read,
            file_write,
            file_create
        ])
        .run(tauri::generate_context!())
        .expect("error while running DEVTEX IDE");
}
