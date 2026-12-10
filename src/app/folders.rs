use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use iced::Task;

use super::{LoadMode, Message, State};
use crate::library::{self, FolderNode, FolderOrder, Track, path_key};
use crate::settings::Settings;

#[derive(Debug, Clone)]
pub enum FolderMessage {
    ShowQueue,
    ShowFolders,
    AddRoot,
    PickedRoot(Option<PathBuf>),
    Toggle(PathBuf),
    ExpandAll,
    CollapseAll,
    Add {
        folder: Option<PathBuf>,
        order: FolderOrder,
    },
    Remove {
        folder: Option<PathBuf>,
    },
    AddFile(PathBuf),
    RemoveFile(PathBuf),
    PlayFile(PathBuf),
    Refresh,
    Forget(PathBuf),
    Scanned(ScanResult),
    Classified(Result<ClassifiedImport, String>),
    Loaded(Result<Prepared, String>),
}

pub struct FolderRoot {
    pub path: PathBuf,
    pub tree: Option<Arc<FolderNode>>,
    pub scanning: bool,
    revision: u64,
}

type SavedQueue = (Vec<PathBuf>, Option<usize>);

#[derive(Default)]
pub struct FolderBrowser {
    pub(crate) counts: crate::ui::FolderCounts,
    pub show_browser: bool,
    pub expanded: HashSet<PathBuf>,
    pub roots: Vec<FolderRoot>,
    pub(super) restoring_queue: Option<SavedQueue>,
    revision: u64,
    // Serialize queue edits while metadata reads run off the UI thread.
    jobs: VecDeque<QueueJob>,
    reading: bool,
    // Only the active import owns these scan revisions; refreshes may supersede them.
    import_scans: HashMap<PathBuf, Scan>,
}

impl FolderBrowser {
    pub(super) fn editing_queue(&self) -> bool {
        self.reading || !self.jobs.is_empty()
    }

    pub(super) fn from_settings(settings: &Settings) -> Self {
        let mut browser = Self {
            show_browser: settings.browse_folders,
            ..Self::default()
        };
        for path in &settings.music_folders {
            browser.remember(path);
        }
        browser
    }

    fn remember(&mut self, path: &Path) -> usize {
        let key = path_key(path);
        if let Some(index) = self
            .roots
            .iter()
            .position(|root| path_key(&root.path) == key)
        {
            return index;
        }
        self.roots.push(FolderRoot {
            path: path.to_owned(),
            tree: None,
            scanning: false,
            revision: 0,
        });
        self.roots.len() - 1
    }

    fn start_scan(&mut self, path: &Path) -> Scan {
        let index = self.remember(path);
        self.revision += 1;
        let root = &mut self.roots[index];
        root.scanning = true;
        root.revision = self.revision;
        Scan {
            path: root.path.clone(),
            revision: root.revision,
        }
    }

    fn accept_scan(&mut self, result: ScanResult) {
        // A forgotten or refreshed root may have an older scan still in flight.
        if let Some(root) = self
            .roots
            .iter_mut()
            .find(|r| r.revision == result.scan.revision)
        {
            root.tree = result.tree;
            root.scanning = false;
        }
    }

    fn import_scan(&mut self, path: &Path) -> Scan {
        let key = path_key(path);
        if let Some(scan) = self.import_scans.get(&key) {
            return scan.clone();
        }
        let scan = self.start_scan(path);
        self.import_scans.insert(key, scan.clone());
        scan
    }

    fn root_paths(&self) -> Vec<PathBuf> {
        self.roots.iter().map(|root| root.path.clone()).collect()
    }
}

#[derive(Debug, Clone)]
struct Scan {
    path: PathBuf,
    revision: u64,
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    scan: Scan,
    tree: Option<Arc<FolderNode>>,
}

impl Scan {
    fn run(self) -> ScanResult {
        let tree = library::scan_folder(&self.path).ok().map(Arc::new);
        ScanResult { scan: self, tree }
    }

    fn task(self) -> Task<Message> {
        Task::perform(
            async move {
                let failed = ScanResult {
                    scan: self.clone(),
                    tree: None,
                };
                tokio::task::spawn_blocking(move || self.run())
                    .await
                    .unwrap_or(failed)
            },
            |result| Message::Folder(FolderMessage::Scanned(result)),
        )
    }
}

enum QueueJob {
    Import {
        paths: Vec<PathBuf>,
        mode: LoadMode,
        fallback: Option<SavedQueue>,
    },
    Read(ReadJob),
    Remove {
        paths: Vec<PathBuf>,
        folder: bool,
    },
    Clear,
}

#[derive(Debug, Clone)]
enum Input<F> {
    File(PathBuf),
    Folder(F),
}

#[derive(Debug, Clone)]
pub struct ClassifiedImport {
    inputs: Vec<Input<PathBuf>>,
    mode: LoadMode,
    fallback: Option<SavedQueue>,
}

impl ClassifiedImport {
    fn new(
        paths: Vec<PathBuf>,
        known_roots: HashSet<PathBuf>,
        mode: LoadMode,
        fallback: Option<SavedQueue>,
    ) -> Self {
        let mut inputs = Vec::new();
        let mut folders = HashSet::new();
        for path in paths {
            let key = path_key(&path);
            if known_roots.contains(&key) || path.is_dir() {
                if folders.insert(key) {
                    inputs.push(Input::Folder(path));
                }
            } else if crate::config::is_audio(&path) {
                inputs.push(Input::File(path));
            }
        }
        Self {
            inputs,
            mode,
            fallback,
        }
    }
}

enum ReadJob {
    Files(Vec<PathBuf>, Finish),
    Import {
        inputs: Vec<Input<Scan>>,
        mode: LoadMode,
        fallback: Option<SavedQueue>,
    },
    Folders {
        trees: Vec<Arc<FolderNode>>,
        folder: Option<PathBuf>,
        order: FolderOrder,
    },
}

#[derive(Debug, Clone)]
enum Finish {
    Load(LoadMode),
    FolderAppend {
        interrupt: bool,
        explicit_files: HashSet<PathBuf>,
    },
    PlayFile,
}

#[derive(Debug, Clone)]
pub struct Prepared {
    scans: Vec<ScanResult>,
    tracks: Vec<Track>,
    finish: Finish,
    first_path: Option<PathBuf>,
    already_queued: usize,
    unavailable: usize,
}

impl ReadJob {
    fn uses_queue_paths(&self) -> bool {
        matches!(
            self,
            Self::Folders { .. }
                | Self::Files(_, Finish::FolderAppend { .. })
                | Self::Import {
                    mode: LoadMode::Append { .. },
                    ..
                }
        )
    }

    fn run(self, queued: HashSet<PathBuf>) -> Prepared {
        let mut scans = Vec::new();
        let (paths, finish) = match self {
            Self::Files(paths, finish @ Finish::Load(_)) => (expand_saved_paths(paths), finish),
            Self::Files(paths, finish) => (paths, finish),
            Self::Folders {
                trees,
                folder,
                order,
            } => {
                let nodes: Vec<_> = trees
                    .iter()
                    .filter_map(|tree| match &folder {
                        None => Some(tree.as_ref()),
                        Some(path) => tree.find(path),
                    })
                    .collect();
                (
                    library::folder_batch(&nodes, order),
                    Finish::FolderAppend {
                        interrupt: false,
                        explicit_files: HashSet::new(),
                    },
                )
            }
            Self::Import {
                inputs,
                mode,
                fallback,
            } => {
                let mut paths = Vec::new();
                let mut seen = HashSet::new();
                let mut explicit_files = HashSet::new();
                for input in inputs {
                    match input {
                        Input::File(path) => {
                            let key = path_key(&path);
                            explicit_files.insert(key.clone());
                            if seen.insert(key) {
                                paths.push(path);
                            }
                        }
                        Input::Folder(scan) => {
                            let result = scan.run();
                            if let Some(tree) = &result.tree {
                                paths.extend(
                                    library::folder_batch(&[tree], FolderOrder::InOrder)
                                        .into_iter()
                                        .filter(|p| seen.insert(path_key(p))),
                                );
                            }
                            scans.push(result);
                        }
                    }
                }
                if paths.is_empty()
                    && let Some((saved, index)) = fallback
                {
                    (
                        expand_saved_paths(saved),
                        Finish::Load(LoadMode::Restore { index }),
                    )
                } else {
                    let finish = match mode {
                        LoadMode::Append { interrupt } if !scans.is_empty() => {
                            Finish::FolderAppend {
                                interrupt,
                                explicit_files,
                            }
                        }
                        other => Finish::Load(other),
                    };
                    (paths, finish)
                }
            }
        };
        let mut already_queued = 0;
        let mut unavailable = 0;
        let mut first_path = None;
        let choose_first = matches!(
            finish,
            Finish::FolderAppend {
                interrupt: true,
                ..
            }
        );
        let mut tracks = Vec::new();
        for path in paths {
            let folder_file = match &finish {
                Finish::FolderAppend { explicit_files, .. } => {
                    explicit_files.is_empty() || !explicit_files.contains(&path_key(&path))
                }
                _ => false,
            };
            if folder_file && queued.contains(&path_key(&path)) {
                if choose_first && first_path.is_none() && path.is_file() {
                    first_path = Some(path);
                }
                already_queued += 1;
                continue;
            }
            let track = Track::load(&path);
            if track.missing && (folder_file || matches!(finish, Finish::PlayFile)) {
                unavailable += 1;
                continue;
            }
            if choose_first && first_path.is_none() && !track.missing {
                first_path = Some(path);
            }
            tracks.push(track);
        }
        Prepared {
            scans,
            tracks,
            finish,
            first_path,
            already_queued,
            unavailable,
        }
    }
}

// Playlists can contain directories or repeated files. Restore their original
// order, including missing audio files that can be relocated from the queue.
fn expand_saved_paths(inputs: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for path in inputs {
        if path.is_dir() {
            if let Ok(tree) = library::scan_folder(&path) {
                paths.extend(library::folder_batch(&[&tree], FolderOrder::InOrder));
            }
        } else if crate::config::is_audio(&path) {
            paths.push(path);
        }
    }
    paths
}

impl State {
    pub(super) fn restore_music(
        &mut self,
        startup: Vec<PathBuf>,
        settings: &Settings,
    ) -> Task<Message> {
        let saved = (settings.queue.clone(), settings.queue_index);
        let load = if !startup.is_empty() {
            self.folders.restoring_queue = Some(saved.clone());
            self.import_with_fallback(startup, LoadMode::ReplaceAndPlay, Some(saved))
        } else if !saved.0.is_empty() {
            self.folders.restoring_queue = Some(saved.clone());
            self.load_music_files(saved.0, LoadMode::Restore { index: saved.1 })
        } else if self.updater.resume.is_some() {
            self.finish_load(Vec::new(), LoadMode::Restore { index: None })
        } else {
            Task::none()
        };
        let paths = self
            .folders
            .roots
            .iter()
            .filter(|r| !r.scanning)
            .map(|r| r.path.clone())
            .collect();
        Task::batch([load, self.refresh_roots(paths)])
    }

    fn refresh_roots(&mut self, paths: Vec<PathBuf>) -> Task<Message> {
        Task::batch(
            paths
                .iter()
                .map(|path| self.folders.start_scan(path).task())
                .collect::<Vec<_>>(),
        )
    }

    pub(super) fn import_music(&mut self, paths: Vec<PathBuf>, mode: LoadMode) -> Task<Message> {
        self.import_with_fallback(paths, mode, None)
    }

    fn import_with_fallback(
        &mut self,
        paths: Vec<PathBuf>,
        mode: LoadMode,
        fallback: Option<SavedQueue>,
    ) -> Task<Message> {
        self.enqueue_music_job(QueueJob::Import {
            paths,
            mode,
            fallback,
        })
    }

    fn classify_import(
        &mut self,
        paths: Vec<PathBuf>,
        mode: LoadMode,
        fallback: Option<SavedQueue>,
    ) -> Task<Message> {
        // Reserve known roots immediately. Boot can refresh the remaining roots
        // once, and a later Forget or Refresh takes precedence over this import.
        let requested: HashSet<_> = paths.iter().map(|path| path_key(path)).collect();
        for root in self.folders.root_paths() {
            if requested.contains(&path_key(&root)) {
                self.folders.import_scan(&root);
            }
        }
        let known_roots = self.folders.import_scans.keys().cloned().collect();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || {
                    ClassifiedImport::new(paths, known_roots, mode, fallback)
                })
                .await
                .map_err(|error| error.to_string())
            },
            |result| Message::Folder(FolderMessage::Classified(result)),
        )
    }

    fn load_classified(&mut self, import: ClassifiedImport) -> Task<Message> {
        let mut inputs = Vec::new();
        let previous_roots = self.folders.roots.len();
        for input in import.inputs {
            inputs.push(match input {
                Input::File(path) => Input::File(path),
                Input::Folder(path) => Input::Folder(self.folders.import_scan(&path)),
            });
        }
        if self.folders.roots.len() != previous_roots {
            self.persist();
        }
        self.read_music(ReadJob::Import {
            inputs,
            mode: import.mode,
            fallback: import.fallback,
        })
    }

    pub(crate) fn load_music_files(
        &mut self,
        paths: Vec<PathBuf>,
        mode: LoadMode,
    ) -> Task<Message> {
        self.enqueue_music_job(QueueJob::Read(ReadJob::Files(paths, Finish::Load(mode))))
    }

    pub(super) fn clear_music_queue(&mut self) -> Task<Message> {
        self.menu = None;
        self.enqueue_music_job(QueueJob::Clear)
    }

    pub(super) fn folder_message(&mut self, message: FolderMessage) -> Task<Message> {
        use FolderMessage::*;
        match message {
            Scanned(result) => self.folders.accept_scan(result),
            Classified(Ok(import)) => return self.load_classified(import),
            Classified(Err(error)) | Loaded(Err(error)) => return self.fail_music_job(error),
            Loaded(Ok(result)) => {
                self.folders.reading = false;
                self.folders.import_scans.clear();
                self.folders.restoring_queue = None;
                let applied = self.apply_prepared(result);
                return Task::batch([applied, self.run_music_jobs()]);
            }
            ShowFolders | ShowQueue => {
                self.menu = None;
                self.folders.show_browser = matches!(message, ShowFolders);
                self.persist();
            }
            AddRoot => return crate::tasks::pick_audio(crate::tasks::Picker::BrowseFolder),
            PickedRoot(Some(path)) => {
                let scan = self.folders.start_scan(&path);
                self.folders.expanded.insert(scan.path.clone());
                self.persist();
                return scan.task();
            }
            PickedRoot(None) => {}
            Toggle(path) => {
                if !self.folders.expanded.remove(&path) {
                    self.folders.expanded.insert(path);
                }
            }
            ExpandAll => {
                for tree in self
                    .folders
                    .roots
                    .iter()
                    .filter_map(|root| root.tree.as_deref())
                {
                    expand_tree(tree, &mut self.folders.expanded);
                }
            }
            CollapseAll => self.folders.expanded.clear(),
            Refresh => {
                self.menu = None;
                return self.refresh_roots(self.folders.root_paths());
            }
            Forget(path) => {
                self.menu = None;
                let key = path_key(&path);
                self.folders.roots.retain(|r| path_key(&r.path) != key);
                self.folders.expanded.remove(&path);
                self.persist();
            }
            Add { folder, order } => {
                self.menu = None;
                let trees = self
                    .folders
                    .roots
                    .iter()
                    .filter(|r| {
                        folder.as_ref().is_none_or(|f| {
                            library::is_in_folder(f, &r.path) || path_key(f) == path_key(&r.path)
                        })
                    })
                    .filter_map(|r| r.tree.clone())
                    .collect();
                return self.enqueue_music_job(QueueJob::Read(ReadJob::Folders {
                    trees,
                    folder,
                    order,
                }));
            }
            Remove { folder } => {
                self.menu = None;
                let paths = folder
                    .map(|p| vec![p])
                    .unwrap_or_else(|| self.folders.root_paths());
                return self.enqueue_music_job(QueueJob::Remove {
                    paths,
                    folder: true,
                });
            }
            RemoveFile(path) => {
                self.menu = None;
                return self.enqueue_music_job(QueueJob::Remove {
                    paths: vec![path],
                    folder: false,
                });
            }
            AddFile(path) => {
                self.menu = None;
                return self.enqueue_music_job(QueueJob::Read(ReadJob::Files(
                    vec![path],
                    Finish::FolderAppend {
                        interrupt: false,
                        explicit_files: HashSet::new(),
                    },
                )));
            }
            PlayFile(path) => {
                self.menu = None;
                return self.enqueue_music_job(QueueJob::Read(ReadJob::Files(
                    vec![path],
                    Finish::PlayFile,
                )));
            }
        }
        Task::none()
    }

    fn enqueue_music_job(&mut self, job: QueueJob) -> Task<Message> {
        self.folders.jobs.push_back(job);
        self.run_music_jobs()
    }

    fn fail_music_job(&mut self, error: String) -> Task<Message> {
        self.folders.reading = false;
        for (_, scan) in std::mem::take(&mut self.folders.import_scans) {
            self.folders.accept_scan(ScanResult { scan, tree: None });
        }
        // Even if metadata reading itself failed, retain every saved row and
        // its selected index for subsequent saves and queue operations.
        let restore = if let Some((paths, index)) = self.folders.restoring_queue.take() {
            let tracks = paths.iter().map(|path| Track::from_path(path)).collect();
            self.finish_load(tracks, LoadMode::Restore { index })
        } else {
            Task::none()
        };
        self.status = format!("Could not load music: {error}");
        Task::batch([restore, self.run_music_jobs()])
    }

    fn read_music(&mut self, read: ReadJob) -> Task<Message> {
        let queued = if read.uses_queue_paths() {
            self.status = "Adding music to the queue…".into();
            self.queue
                .tracks()
                .iter()
                .filter(|track| !track.path.as_os_str().is_empty())
                .map(|track| path_key(&track.path))
                .collect()
        } else {
            HashSet::new()
        };
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || read.run(queued))
                    .await
                    .map_err(|error| error.to_string())
            },
            |result| Message::Folder(FolderMessage::Loaded(result)),
        )
    }

    fn run_music_jobs(&mut self) -> Task<Message> {
        let mut effects = Vec::new();
        while !self.folders.reading {
            let Some(job) = self.folders.jobs.pop_front() else {
                break;
            };
            match job {
                QueueJob::Import {
                    paths,
                    mode,
                    fallback,
                } => {
                    self.folders.reading = true;
                    effects.push(self.classify_import(paths, mode, fallback));
                }
                QueueJob::Read(read) => {
                    self.folders.reading = true;
                    effects.push(self.read_music(read));
                }
                QueueJob::Remove { paths, folder } => {
                    effects.push(self.remove_queued_paths(&paths, folder))
                }
                QueueJob::Clear => {
                    self.queue.clear();
                    self.stop_playback();
                    self.cover = None;
                    self.persist();
                }
            }
        }
        Task::batch(effects)
    }

    fn apply_prepared(&mut self, result: Prepared) -> Task<Message> {
        for scan in result.scans {
            self.folders.accept_scan(scan);
        }
        let mut tracks = result.tracks;
        match result.finish {
            Finish::Load(mode) => self.finish_load(tracks, mode),
            Finish::FolderAppend {
                interrupt,
                explicit_files,
            } => self.append_folder_tracks(
                tracks,
                interrupt,
                result.first_path.as_deref(),
                result.already_queued,
                result.unavailable,
                &explicit_files,
            ),
            Finish::PlayFile => match tracks.pop() {
                Some(track) => self.play_folder_file(track),
                None => {
                    self.status =
                        "This file is unavailable. Refresh folders to update the list.".into();
                    Task::none()
                }
            },
        }
    }
}

fn expand_tree(node: &FolderNode, expanded: &mut HashSet<PathBuf>) {
    expanded.insert(node.path.clone());
    for child in &node.children {
        expand_tree(child, expanded);
    }
}

#[cfg(test)]
mod tests;
