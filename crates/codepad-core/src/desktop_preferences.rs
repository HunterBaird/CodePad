use crate::{Core, config_file, library_lock, storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProjectSort {
    #[default]
    #[serde(alias = "name")]
    Default,
    #[serde(rename = "alphabetical")]
    Name,
    Recent,
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DesktopPreferences {
    pub theme: String,
    pub dense: bool,
    pub list: bool,
    pub sort: ProjectSort,
    pub collapsed_groups: BTreeSet<String>,
    pub notify_failures: bool,
    pub notify_finished: bool,
    pub match_system: bool,
    pub global_shortcut: String,
    pub window: Option<WindowPlacement>,
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            theme: "Graphite".into(),
            dense: false,
            list: true,
            sort: ProjectSort::Default,
            collapsed_groups: BTreeSet::new(),
            notify_failures: true,
            notify_finished: false,
            match_system: false,
            global_shortcut: String::new(),
            window: None,
        }
    }
}

impl Core {
    pub fn desktop_preferences(&self) -> Result<DesktopPreferences, String> {
        let _guard = library_lock(self);
        storage::read_json(&config_file(self, "desktop.json"))
    }
    pub fn save_desktop_preferences(&self, preferences: &DesktopPreferences) -> Result<(), String> {
        let _guard = library_lock(self);
        storage::write_json(&config_file(self, "desktop.json"), preferences)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_name_sort_reads_as_the_favorites_first_default() {
        let saved: DesktopPreferences = serde_json::from_str(r#"{"sort":"name"}"#).unwrap();
        assert_eq!(saved.sort, ProjectSort::Default);
        assert!(saved.notify_failures, "older files turn notifications on");
        let alphabetical = DesktopPreferences {
            sort: ProjectSort::Name,
            ..Default::default()
        };
        let text = serde_json::to_string(&alphabetical).unwrap();
        assert!(text.contains(r#""sort":"alphabetical""#), "{text}");
        let read: DesktopPreferences = serde_json::from_str(&text).unwrap();
        assert_eq!(read.sort, ProjectSort::Name);
    }

    #[test]
    fn preferences_save_and_reload_with_defaults_for_missing_fields() {
        let folder = std::env::temp_dir().join(format!("codepad-desktop-{}", uuid::Uuid::new_v4()));
        let core = Core::new(folder.clone(), || {}).unwrap();
        assert_eq!(
            core.desktop_preferences().unwrap(),
            DesktopPreferences::default()
        );
        let chosen = DesktopPreferences {
            theme: "Nord".into(),
            dense: true,
            list: false,
            sort: ProjectSort::Recent,
            collapsed_groups: ["Work".to_string()].into(),
            notify_failures: false,
            notify_finished: true,
            match_system: true,
            global_shortcut: "Ctrl+Alt+K".into(),
            window: Some(WindowPlacement {
                x: -1200.,
                y: 40.5,
                width: 900.,
                height: 700.,
                maximized: true,
            }),
        };
        core.save_desktop_preferences(&chosen).unwrap();
        assert_eq!(core.desktop_preferences().unwrap(), chosen);
        let partial: DesktopPreferences = serde_json::from_str(r#"{"theme":"Nord"}"#).unwrap();
        assert_eq!(partial.sort, ProjectSort::Default);
        assert!(partial.list);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
