// ------------------------------------------------------------
// Module: settings
// Purpose: Persists theme, volume, shuffle, repeat, the last
//          queue, and the last open tab as JSON in the per-user
//          data folder.
// ------------------------------------------------------------

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config;
use crate::queue::RepeatMode;
use crate::theme::ThemeId;

pub(crate) mod credentials;

fn default_volume() -> f32 {
    0.8
}

fn default_skip_back() -> u32 {
    15
}

fn default_skip_forward() -> u32 {
    30
}

// ------------------------------------------------------------
// Struct: SkipAmount
// Purpose: A jump size the Settings pick list can display as "15 s".
// ------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SkipAmount(pub u32);

impl std::fmt::Display for SkipAmount {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} s", self.0)
    }
}

// ------------------------------------------------------------
// Enum: Tab
// Purpose: The page open when the window was last closed.
// ------------------------------------------------------------
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Tab {
    #[default]
    Library,
    Podcasts,
    Saved,
    Settings,
}

// ------------------------------------------------------------
// Struct: Settings
// Purpose: Everything the player restores on the next launch.
// ------------------------------------------------------------
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub theme: ThemeId,
    #[serde(default = "default_volume")]
    pub volume: f32,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub repeat: RepeatMode,
    #[serde(default)]
    pub queue: Vec<PathBuf>,
    #[serde(default)]
    pub queue_index: Option<usize>,
    #[serde(default)]
    pub music_folders: Vec<PathBuf>,
    #[serde(default)]
    pub browse_folders: bool,
    // Read pre-keyring settings once, never put credentials in a new file.
    #[serde(default, skip_serializing)]
    pub podcast_index_key: String,
    #[serde(default, skip_serializing)]
    pub podcast_index_secret: String,
    #[serde(default = "default_skip_back")]
    pub skip_back_secs: u32,
    #[serde(default = "default_skip_forward")]
    pub skip_forward_secs: u32,
    #[serde(default)]
    pub tab: Tab,
    // Feed URL of the last open favorite. Empty picks the first favorite.
    #[serde(default)]
    pub selected_show: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeId::MatteBlack,
            volume: default_volume(),
            shuffle: false,
            repeat: RepeatMode::Off,
            queue: Vec::new(),
            queue_index: None,
            music_folders: Vec::new(),
            browse_folders: false,
            podcast_index_key: String::new(),
            podcast_index_secret: String::new(),
            skip_back_secs: default_skip_back(),
            skip_forward_secs: default_skip_forward(),
            tab: Tab::Library,
            selected_show: String::new(),
        }
    }
}

impl Settings {
    // --------------------------------------------------------
    // Function: load
    // Purpose: Reads the installed (or dev) settings file.
    //          Missing or unreadable files return defaults.
    // --------------------------------------------------------
    pub fn load() -> Self {
        let path = config::settings_path();
        let mut settings = Self::load_from(&path);
        if (!settings.podcast_index_key.is_empty() || !settings.podcast_index_secret.is_empty())
            && let Some(mut pending) = Self::read(&path.with_extension("pending.json"))
        {
            pending.podcast_index_key = settings.podcast_index_key;
            pending.podcast_index_secret = settings.podcast_index_secret;
            settings = pending;
        }
        settings
    }

    // --------------------------------------------------------
    // Function: load_from
    // Purpose: Reads settings from an explicit path. Used by tests.
    // --------------------------------------------------------
    pub fn load_from(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    fn read(path: &Path) -> Option<Self> {
        let mut settings = serde_json::from_slice::<Settings>(&fs::read(path).ok()?).ok()?;
        if !settings.volume.is_finite() {
            settings.volume = default_volume();
        }
        settings.volume = settings.volume.clamp(0.0, config::MAX_VOLUME);
        settings.skip_back_secs = settings.skip_back_secs.clamp(1, config::MAX_SKIP_SECS);
        settings.skip_forward_secs = settings.skip_forward_secs.clamp(1, config::MAX_SKIP_SECS);
        Some(settings)
    }

    // --------------------------------------------------------
    // Function: save
    // Purpose: Writes settings to the per-user data folder.
    // --------------------------------------------------------
    pub fn save(&self) -> io::Result<()> {
        let path = config::settings_path();
        self.save_to(&path)?;
        let _ = fs::remove_file(path.with_extension("pending.json"));
        Ok(())
    }

    // Keep preferences and the queue current without rewriting the user's
    // only copy of legacy credentials when the OS keychain is locked.
    pub fn save_pending(&self) -> io::Result<()> {
        self.save_to(&config::settings_path().with_extension("pending.json"))
    }

    // --------------------------------------------------------
    // Function: save_to
    // Purpose: Writes settings to an explicit path.
    // --------------------------------------------------------
    pub fn save_to(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
        serde_json::to_writer_pretty(&file, self).map_err(io::Error::other)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file() -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "soundkeep-settings-{}-{nanos}.json",
            std::process::id()
        ))
    }

    #[test]
    fn missing_file_uses_defaults() {
        let settings = Settings::load_from(Path::new("this-file-does-not-exist.json"));
        assert_eq!(settings.theme, ThemeId::MatteBlack);
        assert!((settings.volume - 0.8).abs() < f32::EPSILON);
        assert!(!settings.shuffle);
        assert_eq!(settings.skip_back_secs, 15);
        assert_eq!(settings.skip_forward_secs, 30);
        assert_eq!(settings.repeat, RepeatMode::Off);
        assert!(settings.queue.is_empty());
        assert_eq!(settings.tab, Tab::Library);
        assert!(settings.selected_show.is_empty());
    }

    #[test]
    fn round_trip_and_corrupt_file() {
        let path = temp_file();
        let mut settings = Settings::default();
        settings.theme = ThemeId::OsakaJade;
        settings.volume = 0.4;
        settings.shuffle = true;
        settings.repeat = RepeatMode::One;
        settings.queue = vec![PathBuf::from("C:/Music/song.mp3")];
        settings.queue_index = Some(0);
        settings.music_folders = vec![PathBuf::from("C:/Music")];
        settings.browse_folders = true;
        settings.save_to(&path).unwrap();

        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.theme, ThemeId::OsakaJade);
        assert!((loaded.volume - 0.4).abs() < f32::EPSILON);
        assert!(loaded.shuffle);
        assert_eq!(loaded.repeat, RepeatMode::One);
        assert_eq!(loaded.queue.len(), 1);
        assert_eq!(loaded.queue_index, Some(0));
        assert_eq!(loaded.music_folders, settings.music_folders);
        assert!(loaded.browse_folders);

        fs::write(&path, "{not json").unwrap();
        let fallback = Settings::load_from(&path);
        assert_eq!(fallback.theme, ThemeId::MatteBlack);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn volume_above_full_scale_round_trips_and_oversized_values_clamp() {
        let path = temp_file();
        let mut settings = Settings::default();
        settings.volume = 1.5;
        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);
        assert!((loaded.volume - 1.5).abs() < f32::EPSILON);

        let mut loud = Settings::default();
        loud.volume = 5.0;
        loud.save_to(&path).unwrap();
        let clamped = Settings::load_from(&path);
        assert!((clamped.volume - config::MAX_VOLUME).abs() < f32::EPSILON);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn skip_amounts_round_trip_and_out_of_range_values_clamp() {
        let path = temp_file();
        let mut settings = Settings::default();
        settings.skip_back_secs = 10;
        settings.skip_forward_secs = 60;
        settings.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.skip_back_secs, 10);
        assert_eq!(loaded.skip_forward_secs, 60);

        let mut extreme = Settings::default();
        extreme.skip_back_secs = 0;
        extreme.skip_forward_secs = 5000;
        extreme.save_to(&path).unwrap();
        let clamped = Settings::load_from(&path);
        assert_eq!(clamped.skip_back_secs, 1);
        assert_eq!(clamped.skip_forward_secs, config::MAX_SKIP_SECS);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn old_settings_without_skip_fields_use_the_defaults() {
        let path = temp_file();
        let mut settings = Settings::default();
        settings.volume = 0.3;
        settings.save_to(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("skip_back_secs");
        object.remove("skip_forward_secs");
        object.remove("tab");
        object.remove("music_folders");
        object.remove("browse_folders");
        object.remove("selected_show");
        fs::write(&path, serde_json::to_string(&value).unwrap()).unwrap();
        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.skip_back_secs, 15);
        assert!(loaded.music_folders.is_empty());
        assert!(!loaded.browse_folders);
        assert_eq!(loaded.skip_forward_secs, 30);
        assert_eq!(loaded.tab, Tab::Library);
        assert!(loaded.selected_show.is_empty());
        assert!((loaded.volume - 0.3).abs() < f32::EPSILON);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn last_tab_and_show_round_trip() {
        let path = temp_file();
        let mut settings = Settings::default();
        settings.tab = Tab::Podcasts;
        settings.selected_show = "https://example.com/feed.xml".to_string();
        settings.volume = 0.5;
        settings.save_to(&path).unwrap();

        let loaded = Settings::load_from(&path);
        assert_eq!(loaded.tab, Tab::Podcasts);
        assert_eq!(loaded.selected_show, "https://example.com/feed.xml");
        assert!((loaded.volume - 0.5).abs() < f32::EPSILON);
        let _ = fs::remove_file(path);
    }
}
