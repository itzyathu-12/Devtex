use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_SETTINGS_BYTES: u64 = 2_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceProject {
    pub id: String,
    pub name: String,
    pub path: String,
    pub added_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct AppPreferences {
    pub reduce_motion: bool,
    pub startup_page: String,
    pub gemini_model: String,
    pub ai_provider: String,
    pub provider_models: BTreeMap<String, String>,
    pub projects: Vec<WorkspaceProject>,
    pub ignored_bugs: Vec<String>,
}

impl Default for AppPreferences {
    fn default() -> Self {
        let mut provider_models = BTreeMap::new();
        provider_models.insert("gemini".into(), "gemini-2.5-flash-lite".into());
        provider_models.insert("groq".into(), "openai/gpt-oss-20b".into());
        provider_models.insert("openai".into(), "gpt-4o-mini".into());

        Self {
            reduce_motion: false,
            startup_page: "Dashboard".into(),
            gemini_model: "gemini-2.5-flash-lite".into(),
            ai_provider: "gemini".into(),
            provider_models,
            projects: Vec::new(),
            ignored_bugs: Vec::new(),
        }
    }
}

impl AppPreferences {
    pub fn validate(&self) -> io::Result<()> {
        if !["Dashboard", "Settings", "AI Chat", "Profile"]
            .contains(&self.startup_page.as_str())
        {
            return Err(invalid("Invalid startup page preference"));
        }
        if !["gemini", "groq", "openai"].contains(&self.ai_provider.as_str()) {
            return Err(invalid("Unsupported AI provider"));
        }
        if !valid_gemini_model(&self.gemini_model) {
            return Err(invalid("Invalid Gemini model identifier"));
        }

        for provider in ["gemini", "groq", "openai"] {
            let model = self.provider_models.get(provider)
                .ok_or_else(|| invalid("A model setting is missing"))?;
            if !valid_model_identifier(model) {
                return Err(invalid("Invalid provider model identifier"));
            }
        }

        if self.projects.len() > 500 || self.ignored_bugs.len() > 10_000 {
            return Err(invalid("Settings collection exceeds its safety limit"));
        }
        for project in &self.projects {
            if project.id.trim().is_empty()
                || project.id.len() > 256
                || project.name.trim().is_empty()
                || project.name.len() > 256
                || project.path.trim().is_empty()
                || project.path.len() > 4096
                || project.added_at.len() > 128
            {
                return Err(invalid("Invalid registered project entry"));
            }
        }
        if self.ignored_bugs.iter().any(|item| item.trim().is_empty() || item.len() > 256) {
            return Err(invalid("Invalid ignored bug identifier"));
        }

        Ok(())
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn valid_gemini_model(value: &str) -> bool {
    value.len() >= 8
        && value.len() <= 80
        && value.starts_with("gemini-")
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        })
}

fn valid_model_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 120
        && value.split('/').all(|segment| {
            let mut characters = segment.chars();
            characters
                .next()
                .is_some_and(|first| first.is_ascii_alphanumeric())
                && characters.all(|character| {
                    character.is_ascii_alphanumeric()
                        || matches!(character, '-' | '_' | '.' | ':')
                })
        })
}

fn reject_symlink(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Settings file must not be a symbolic link",
            ))
        }
        Ok(metadata) if !metadata.is_file() => {
            Err(invalid("Settings path is not a regular file"))
        }
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

pub fn load_preferences(path: &Path) -> io::Result<AppPreferences> {
    reject_symlink(path)?;
    let file = match OpenOptions::new().read(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(AppPreferences::default());
        }
        Err(error) => return Err(error),
    };
    let metadata = file.metadata()?;
    if metadata.len() > MAX_SETTINGS_BYTES {
        return Err(invalid("Settings file exceeds the 2 MB safety limit"));
    }

    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_SETTINGS_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(invalid("Settings file exceeds the 2 MB safety limit"));
    }

    let preferences: AppPreferences = serde_json::from_slice(&bytes)
        .map_err(|_| invalid("Settings file is invalid; the original file was left unchanged"))?;
    preferences.validate()?;
    Ok(preferences)
}

pub fn save_preferences(path: &Path, preferences: &AppPreferences) -> io::Result<()> {
    preferences.validate()?;
    reject_symlink(path)?;
    let parent = path.parent().ok_or_else(|| invalid("Invalid settings location"))?;
    fs::create_dir_all(parent)?;

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = path.with_file_name(format!(
        ".preferences-{}-{stamp}.tmp",
        std::process::id()
    ));
    let backup = path.with_file_name(format!(
        ".preferences-{}-{stamp}.bak",
        std::process::id()
    ));

    let serialized = serde_json::to_vec_pretty(preferences)
        .map_err(|_| invalid("Could not serialize settings"))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }

    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(&serialized).and_then(|_| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);

    let had_previous = match fs::symlink_metadata(path) {
        Ok(_) => {
            fs::rename(path, &backup)?;
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
    };

    if let Err(error) = fs::rename(&temporary, path) {
        if had_previous {
            let _ = fs::rename(&backup, path);
        }
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if had_previous {
        let _ = fs::remove_file(backup);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::{SystemTime, UNIX_EPOCH}};

    fn temporary_settings_path() -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "devtex-settings-{}-{stamp}/preferences.json",
            std::process::id()
        ))
    }

    #[test]
    fn defaults_are_valid_and_have_no_credentials() {
        let defaults = AppPreferences::default();
        defaults.validate().unwrap();
        let serialized = serde_json::to_string(&defaults).unwrap();
        assert!(!serialized.to_lowercase().contains("apikey"));
        assert!(!serialized.to_lowercase().contains("token"));
    }

    #[test]
    fn settings_round_trip_without_losing_projects() {
        let path = temporary_settings_path();
        let mut preferences = AppPreferences::default();
        preferences.projects.push(WorkspaceProject {
            id: "project-1".into(),
            name: "sample".into(),
            path: "/tmp/sample".into(),
            added_at: "2026-12-25T00:00:00Z".into(),
        });
        save_preferences(&path, &preferences).unwrap();
        assert_eq!(load_preferences(&path).unwrap(), preferences);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn invalid_provider_is_rejected() {
        let mut preferences = AppPreferences::default();
        preferences.ai_provider = "unknown".into();
        assert!(preferences.validate().is_err());
    }

    #[test]
    fn unknown_fields_are_rejected_instead_of_persisting_secrets() {
        let path = temporary_settings_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            r#"{"reduceMotion":false,"startupPage":"Dashboard","geminiModel":"gemini-2.5-flash-lite","aiProvider":"gemini","providerModels":{"gemini":"gemini-2.5-flash-lite","groq":"openai/gpt-oss-20b","openai":"gpt-4o-mini"},"projects":[],"ignoredBugs":[],"apiKey":"must-not-be-stored"}"#,
        ).unwrap();
        assert!(load_preferences(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
}
