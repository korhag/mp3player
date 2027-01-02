// ------------------------------------------------------------
// Module: app
// Purpose: Window state, messages, and which module handles each one.
// ------------------------------------------------------------

mod folders;
mod menu;
mod playback;
mod podcasts;
mod saved;
mod server;
mod settings;
mod updates;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use iced::widget::image;
use iced::window::{self, icon};
use iced::{Element, Point, Size, Subscription, Task, Theme};

use crate::audio::AudioHandle;
use crate::config;
use crate::library::{self, PlaylistEntry};
use crate::podcast::{FavoritesTransfer, PodcastState};
use crate::queue::Queue;
use crate::settings::Settings;
use crate::theme::{self, ThemeId};
use crate::ui;

pub use crate::settings::Tab;
pub use folders::FolderMessage;
pub use menu::{MenuState, MenuTarget};
pub use podcasts::PodcastMessage;
pub use saved::{ClipField, DeleteSaved, SavedMessage, SavedSection, TransferAction};
pub(crate) use saved::{Dialog as SavedDialog, item_text as saved_item_text};
pub use server::ServerMessage;
pub use settings::{FavoritesTransferAction, SettingsTab};
pub(crate) use updates::Updater;

static STARTUP: OnceLock<Vec<PathBuf>> = OnceLock::new();

// ------------------------------------------------------------
// Enum: LoadMode
// Purpose: What to do with tracks once metadata has been read.
// ------------------------------------------------------------
#[derive(Debug, Clone)]
pub enum LoadMode {
    /// Append. `interrupt` starts the first new track immediately.
    Append {
        interrupt: bool,
    },
    ReplaceAndPlay,
    Restore {
        index: Option<usize>,
    },
}

// ------------------------------------------------------------
// Enum: Message
// Purpose: Everything the interface can ask the player to do.
// ------------------------------------------------------------
#[derive(Debug, Clone)]
pub enum Message {
    Server(ServerMessage),
    Tick,
    TogglePlay,
    Next,
    Previous,
    SeekChanged(f32),
    SeekReleased,
    SkipBack,
    SkipForward,
    SkipBackChanged(crate::settings::SkipAmount),
    SkipForwardChanged(crate::settings::SkipAmount),
    VolumeChanged(f32),
    VolumeReleased,
    VolumeBy(f32),
    ToggleShuffle,
    CycleRepeat,
    PlayIndex(usize),
    RemoveIndex(usize),
    ClearQueue,
    AddFiles,
    AddFolder,
    PathsPicked(Option<Vec<PathBuf>>),
    Folder(FolderMessage),
    PlaylistNameChanged(String),
    SavePlaylist,
    LoadPlaylist(String),
    DeletePlaylist(String),
    StartRename(String),
    RenameInput(String),
    ConfirmRename,
    CancelRename,
    ThemeSelected(ThemeId),
    ExternalPaths(Vec<PathBuf>),
    FilesDropped(PathBuf),
    #[cfg(windows)]
    WindowOpened(window::Id),
    WindowClose,
    CursorMoved(Point),
    OpenMenu(MenuTarget),
    CloseMenu,
    Escape,
    PlayNext(usize),
    Reveal(PathBuf),
    LocateTrack(usize),
    TrackLocated {
        index: usize,
        path: Option<PathBuf>,
    },
    SetTab(Tab),
    SetSettingsTab(SettingsTab),
    FavoritesTransfer(FavoritesTransferAction),
    FavoritesExportFinished(Result<Option<PathBuf>, String>),
    FavoritesImportFinished(Result<Option<FavoritesTransfer>, String>),
    Podcast(PodcastMessage),
    Saved(SavedMessage),
    OpenUpdates,
    CloseUpdates,
    CheckForUpdates,
    PollForUpdates,
    UpdateChecked(Result<Option<crate::update::Offer>, String>),
    InstallUpdate,
    #[cfg(windows)]
    UpdatePrepared(Result<crate::update_windows::PreparedUpdate, String>),
}

// ------------------------------------------------------------
// Struct: State
// Purpose: The running player: queue, audio, sidebar, and podcasts.
// ------------------------------------------------------------
pub struct State {
    pub(crate) server: server::Connection,
    pub(crate) audio: AudioHandle,
    pub(crate) queue: Queue,
    pub(crate) folders: folders::FolderBrowser,
    pub(crate) playlists: Vec<PlaylistEntry>,
    pub(crate) playlist_name: String,
    pub(crate) rename_target: Option<String>,
    pub(crate) rename_text: String,
    pub(crate) theme_id: ThemeId,
    pub(crate) volume: f32,
    pub(crate) skip_back_secs: u32,
    pub(crate) skip_forward_secs: u32,
    pub(crate) position: Duration,
    pub(crate) seek_drag: Option<f32>,
    pub(crate) cover: Option<image::Handle>,
    pub(crate) status: String,
    pub(crate) tab: Tab,
    pub(crate) settings_tab: SettingsTab,
    pub(crate) favorites_transfer_busy: bool,
    pub(crate) favorites_transfer_status: Option<String>,
    /// Last favorite feed. A search preview does not replace it.
    pub(crate) saved_show: String,
    pub(crate) cursor: Point,
    pub(crate) menu: Option<MenuState>,
    pub(crate) podcasts: PodcastState,
    pub(crate) saved: saved::SavedState,
    /// Decoded show artwork, keyed by image URL.
    pub(crate) artwork: HashMap<String, image::Handle>,
    /// Audio URL of the episode whose playhead we are recording.
    pub(crate) resume_url: Option<String>,
    pub(crate) resume_duration: Duration,
    resume_hold: Option<Duration>,
    resume_hold_since: Instant,
    listening_saved_at: Instant,
    seen_generation: u64,
    /// Snapshot generation already on screen when playback was requested.
    /// A decoder length from that generation still belongs to the previous track.
    duration_generation: u64,
    end_armed: bool,
    pub(crate) updater: Updater,
}

// ------------------------------------------------------------
// Function: launch
// Purpose: Opens the window. `startup_paths` come from the
//          command line ("Open with") and replace the saved queue.
// ------------------------------------------------------------
pub fn launch(startup_paths: Vec<PathBuf>) -> iced::Result {
    let _ = STARTUP.set(startup_paths);
    iced::application(boot, update, view)
        .title(title)
        .subscription(subscription)
        .theme(theme)
        .window(window_settings())
        .run()
}

fn title(_state: &State) -> String {
    format!("{} {}", config::APP_NAME, config::VERSION)
}

fn theme(state: &State) -> Theme {
    theme::iced_theme(state.theme_id)
}

fn window_settings() -> window::Settings {
    window::Settings {
        size: Size::new(1040.0, 700.0),
        min_size: Some(Size::new(780.0, 520.0)),
        icon: window_icon(),
        ..Default::default()
    }
}

fn window_icon() -> Option<window::Icon> {
    // Windows rejects the full-size PNG. 32px is the title-bar size.
    let pixels = crate::system::icon_pixels(32)?;
    icon::from_rgba(pixels, 32, 32).ok()
}

fn boot() -> (State, Task<Message>) {
    let mut settings = Settings::load();
    let credential_warning = crate::settings::credentials::restore(&mut settings).err();
    let startup = STARTUP.get().cloned().unwrap_or_default();
    let mut state = State::from_settings(&settings);
    state.podcasts.credential_warning = credential_warning;
    state.load_update_session(startup.is_empty());
    let mut tasks = Vec::new();
    if let Some(url) = state
        .podcasts
        .selected_show()
        .and_then(|show| show.image_url.clone())
    {
        tasks.push(state.request_artwork(url));
    }
    if state.tab == Tab::Podcasts {
        tasks.push(state.refresh_open_show());
    }
    tasks.push(state.restore_music(startup, &settings));
    if crate::podcast::credentials(&settings.podcast_index_key, &settings.podcast_index_secret)
        .is_some()
    {
        tasks.push(state.podcast(PodcastMessage::CheckKey));
    }
    tasks.push(state.check_for_updates(false));
    tasks.push(state.server_message(ServerMessage::Poll));
    let task = if tasks.is_empty() {
        Task::none()
    } else {
        Task::batch(tasks)
    };
    (state, task)
}

fn view(state: &State) -> Element<'_, Message> {
    ui::view(state)
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        Message::Server(message) => state.server_message(message),
        Message::Tick => state.on_tick(),
        Message::TogglePlay => state.toggle_play(),
        Message::Next => state.skip_next(false),
        Message::Previous => state.skip_previous(),
        Message::SeekChanged(value) => {
            state.seek_drag = Some(value);
            Task::none()
        }
        Message::SeekReleased => state.release_seek(),
        Message::SkipBack => state.seek_by(-(state.skip_back_secs as f32)),
        Message::SkipForward => state.seek_by(state.skip_forward_secs as f32),
        Message::SkipBackChanged(amount) => {
            state.skip_back_secs = amount.0.clamp(1, config::MAX_SKIP_SECS);
            state.persist();
            Task::none()
        }
        Message::SkipForwardChanged(amount) => {
            state.skip_forward_secs = amount.0.clamp(1, config::MAX_SKIP_SECS);
            state.persist();
            Task::none()
        }
        Message::VolumeChanged(value) => {
            state.volume = value.clamp(0.0, config::MAX_VOLUME);
            state.audio.set_volume(state.volume);
            Task::none()
        }
        Message::VolumeReleased => {
            state.persist();
            Task::none()
        }
        Message::VolumeBy(delta) => {
            state.volume = (state.volume + delta).clamp(0.0, config::MAX_VOLUME);
            state.audio.set_volume(state.volume);
            state.persist();
            Task::none()
        }
        Message::ToggleShuffle => {
            state.queue.set_shuffle(!state.queue.shuffle_enabled());
            state.persist();
            Task::none()
        }
        Message::CycleRepeat => {
            state.queue.cycle_repeat();
            state.persist();
            Task::none()
        }
        Message::PlayIndex(index) => {
            state.menu = None;
            if state.queue.select_display(index) {
                state.start_current()
            } else {
                Task::none()
            }
        }
        Message::RemoveIndex(index) => state.remove_index(index),
        Message::ClearQueue => state.clear_music_queue(),
        Message::AddFiles => crate::tasks::pick_audio(crate::tasks::Picker::Files),
        Message::AddFolder => crate::tasks::pick_audio(crate::tasks::Picker::QueueFolder),
        Message::PathsPicked(Some(paths)) => {
            state.import_music(paths, LoadMode::Append { interrupt: false })
        }
        Message::PathsPicked(None) => Task::none(),
        Message::Folder(message) => state.folder_message(message),
        Message::PlaylistNameChanged(name) => {
            state.playlist_name = name;
            Task::none()
        }
        Message::SavePlaylist => {
            state.save_playlist();
            Task::none()
        }
        Message::LoadPlaylist(name) => {
            state.menu = None;
            state.load_playlist(name)
        }
        Message::DeletePlaylist(name) => {
            state.menu = None;
            state.delete_playlist(name);
            Task::none()
        }
        Message::StartRename(name) => {
            state.menu = None;
            state.rename_text = name.clone();
            state.rename_target = Some(name);
            Task::none()
        }
        Message::RenameInput(text) => {
            state.rename_text = text;
            Task::none()
        }
        Message::ConfirmRename => {
            state.confirm_rename();
            Task::none()
        }
        Message::CancelRename => {
            state.rename_target = None;
            Task::none()
        }
        Message::ThemeSelected(theme_id) => {
            state.theme_id = theme_id;
            state.persist();
            Task::none()
        }
        Message::ExternalPaths(paths) => {
            state.import_music(paths, LoadMode::Append { interrupt: true })
        }
        Message::FilesDropped(path) => {
            state.import_music(vec![path], LoadMode::Append { interrupt: false })
        }
        #[cfg(windows)]
        Message::WindowOpened(id) => {
            crate::acknowledge_update();
            window::run(id, crate::system::apply_shell_icons).discard()
        }
        Message::WindowClose => {
            state.sync_listening_memory();
            state.flush_listening();
            state.persist();
            Task::none()
        }
        Message::CursorMoved(position) => {
            // Drawing the drag label only. The row under the pointer
            // reports the coordinates that arm the drag.
            state.cursor = position;
            Task::none()
        }
        Message::OpenMenu(target) => {
            state.open_menu(target);
            Task::none()
        }
        Message::CloseMenu => {
            state.menu = None;
            Task::none()
        }
        Message::Escape => {
            if state.updater.dialog_open {
                state.updater.dialog_open = false;
                return Task::none();
            }
            if state.server.dialog_open() {
                return state.server_message(ServerMessage::Later);
            }
            if state.saved.dialog.take().is_some() {
                return Task::none();
            }
            if state.menu.take().is_none() {
                state.rename_target = None;
            }
            Task::none()
        }
        Message::PlayNext(index) => {
            state.play_next_row(index);
            Task::none()
        }
        Message::Reveal(path) => {
            state.reveal(path);
            Task::none()
        }
        Message::LocateTrack(index) => {
            state.menu = None;
            State::locate_track(index)
        }
        Message::TrackLocated { index, path } => match path {
            Some(path) => state.relocate(index, path),
            None => Task::none(),
        },
        Message::SetTab(tab) => {
            state.menu = None;
            let open_podcasts = state.tab != tab && tab == Tab::Podcasts;
            state.tab = tab;
            state.persist();
            if open_podcasts {
                state.refresh_open_show()
            } else {
                Task::none()
            }
        }
        Message::SetSettingsTab(tab) => {
            state.open_settings(tab);
            Task::none()
        }
        Message::FavoritesTransfer(action) => state.transfer_favorites(action),
        Message::FavoritesExportFinished(result) => {
            state.finish_favorites_export(result);
            Task::none()
        }
        Message::FavoritesImportFinished(result) => {
            state.finish_favorites_import(result);
            Task::none()
        }
        Message::Podcast(message) => state.podcast(message),
        Message::Saved(message) => state.handle_saved(message),
        Message::OpenUpdates => {
            state.updater.dialog_open = true;
            Task::none()
        }
        Message::CloseUpdates => {
            state.updater.dialog_open = false;
            Task::none()
        }
        Message::CheckForUpdates => state.check_for_updates(true),
        Message::PollForUpdates => state.check_for_updates(false),
        Message::UpdateChecked(result) => {
            state.updater.finish_check(result);
            Task::none()
        }
        Message::InstallUpdate => state.install_update(),
        #[cfg(windows)]
        Message::UpdatePrepared(result) => state.finish_update_build(result),
    }
}

fn subscription(_state: &State) -> Subscription<Message> {
    Subscription::batch([
        iced::time::every(config::TICK).map(|_| Message::Tick),
        iced::time::every(Duration::from_secs(30)).map(|_| Message::PollForUpdates),
        iced::time::every(Duration::from_secs(10)).map(|_| Message::Server(ServerMessage::Poll)),
        iced::event::listen_with(crate::tasks::shortcuts_and_drops),
        crate::tasks::ipc_subscription(),
    ])
}

// ------------------------------------------------------------
// Function: restore_podcasts
// Purpose: Loads saved shows and reopens the last favorite.
//          An unknown feed falls back to the first favorite.
// ------------------------------------------------------------
fn restore_podcasts(settings: &Settings) -> PodcastState {
    let mut podcasts =
        PodcastState::load(&settings.podcast_index_key, &settings.podcast_index_secret);
    if podcasts.is_favorite(&settings.selected_show) {
        podcasts.selected = Some(settings.selected_show.clone());
    }
    podcasts
}

impl State {
    fn from_settings(settings: &Settings) -> Self {
        let mut queue = Queue::new();
        queue.set_shuffle(settings.shuffle);
        queue.set_repeat(settings.repeat);
        let podcasts = restore_podcasts(settings);
        let saved_show = podcasts
            .selected
            .clone()
            .filter(|feed| podcasts.is_favorite(feed))
            .unwrap_or_default();
        Self {
            server: server::Connection::load(),
            audio: AudioHandle::start(settings.volume),
            queue,
            folders: folders::FolderBrowser::from_settings(settings),
            playlists: library::list(&config::playlist_dir()).unwrap_or_default(),
            playlist_name: String::new(),
            rename_target: None,
            rename_text: String::new(),
            theme_id: settings.theme,
            volume: settings.volume.clamp(0.0, config::MAX_VOLUME),
            skip_back_secs: settings.skip_back_secs,
            skip_forward_secs: settings.skip_forward_secs,
            position: Duration::ZERO,
            seek_drag: None,
            cover: None,
            status: podcasts.collection_error.clone().unwrap_or_default(),
            tab: settings.tab,
            settings_tab: SettingsTab::default(),
            favorites_transfer_busy: false,
            favorites_transfer_status: None,
            saved_show,
            cursor: Point::ORIGIN,
            menu: None,
            podcasts,
            saved: saved::SavedState::default(),
            artwork: HashMap::new(),
            resume_url: None,
            resume_duration: Duration::ZERO,
            resume_hold: None,
            resume_hold_since: Instant::now(),
            listening_saved_at: Instant::now(),
            seen_generation: 0,
            duration_generation: 0,
            end_armed: false,
            updater: Updater::default(),
        }
    }

    fn write_session(&self) -> std::io::Result<()> {
        let (queue, queue_index) = self
            .folders
            .restoring_queue
            .clone()
            .unwrap_or_else(|| self.queue.persistable_paths());
        let settings = Settings {
            theme: self.theme_id,
            volume: self.volume,
            shuffle: self.queue.shuffle_enabled(),
            repeat: self.queue.repeat_mode(),
            queue,
            queue_index,
            music_folders: self
                .folders
                .roots
                .iter()
                .map(|root| root.path.clone())
                .collect(),
            browse_folders: self.folders.show_browser,
            podcast_index_key: String::new(),
            podcast_index_secret: String::new(),
            skip_back_secs: self.skip_back_secs,
            skip_forward_secs: self.skip_forward_secs,
            tab: self.tab,
            selected_show: self.saved_show.clone(),
        };
        let session = if self.podcasts.credential_warning
            == Some(crate::settings::credentials::Warning::MigrationPending)
        {
            settings.save_pending()
        } else {
            settings.save()
        };
        session
            .and(crate::podcast::save_listening(&self.podcasts.listening))
            .and(crate::podcast::save_panes(&self.podcasts.panes))
    }

    pub(crate) fn persist(&self) {
        let _ = self.write_session();
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.persist();
    }
}
