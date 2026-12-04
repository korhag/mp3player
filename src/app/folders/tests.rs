use std::fs;
use std::path::{Path, PathBuf};

use iced::Task;
use iced::futures::StreamExt;
use iced_runtime::{Action, task};

use crate::app::{FolderMessage, Message, State, update};
use crate::config;
use crate::library::{self, FolderOrder};
use crate::settings::Settings;

// Drive the same Iced messages, blocking-pool reads and follow-up tasks as the window.
fn finish(state: &mut State, initial: Task<Message>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut tasks = vec![initial];
        while let Some(task) = tasks.pop() {
            let Some(mut stream) = task::into_stream(task) else {
                continue;
            };
            while let Some(action) = stream.next().await {
                if let Action::Output(message) = action {
                    tasks.push(update(state, message));
                }
            }
        }
    });
}

fn dispatch(state: &mut State, message: Message) {
    let task = update(state, message);
    finish(state, task);
}

fn add(folder: Option<PathBuf>) -> Message {
    Message::Folder(FolderMessage::Add {
        folder,
        order: FolderOrder::InOrder,
    })
}

fn queued(state: &State) -> Vec<PathBuf> {
    state
        .queue
        .tracks()
        .iter()
        .map(|track| track.path.clone())
        .collect()
}

fn song(dir: &Path, name: &str) -> PathBuf {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join(name);
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..800 {
        wav.write_sample(0_i16).unwrap();
    }
    wav.finalize().unwrap();
    path
}

#[test]
fn nested_adds_and_removals_apply_in_click_order_and_save_in_display_order() {
    config::with_test_data(|data| {
        let root = data.join("Music");
        let disc = root.join("Disc 2");
        let later = song(&disc, "Track 10.wav");
        let earlier = song(&disc, "Track 2.wav");
        let other = song(&root.join("Disc 20"), "Track 1.wav");
        let mut state = State::from_settings(&Settings::default());
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::PickedRoot(Some(root.clone()))),
        );
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::PickedRoot(Some(disc.clone()))),
        );
        assert!(state.queue.is_empty());

        // Issue all three commands before the first metadata read completes.
        let first = update(&mut state, add(Some(disc.clone())));
        let second = update(&mut state, add(None));
        let third = update(
            &mut state,
            Message::Folder(FolderMessage::Remove {
                folder: Some(disc.clone()),
            }),
        );
        finish(&mut state, Task::batch([first, second, third]));
        assert_eq!(queued(&state), [other.clone()]);
        dispatch(&mut state, add(None));
        let expected = vec![other, earlier.clone(), later];
        assert_eq!(queued(&state), expected);
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::PlayFile(earlier.clone())),
        );
        assert_eq!(state.queue.current().unwrap().path, earlier);
        assert_eq!(queued(&state), expected);

        state.playlist_name = "Tonight".into();
        dispatch(&mut state, Message::SavePlaylist);
        assert_eq!(
            library::load(&config::playlist_dir(), "Tonight").unwrap(),
            expected
        );
        dispatch(&mut state, Message::Folder(FolderMessage::Forget(disc)));
        assert_eq!(queued(&state), expected);
        dispatch(&mut state, Message::ClearQueue);
        drop(state);
        let saved = Settings::load();
        assert_eq!(saved.music_folders, [root]);
        assert!(saved.queue.is_empty());
        let mut reopened = State::from_settings(&saved);
        let restore = reopened.restore_music(Vec::new(), &saved);
        finish(&mut reopened, restore);
        assert_eq!(
            reopened.folders.roots[0]
                .tree
                .as_ref()
                .unwrap()
                .track_count(),
            3
        );
        assert!(reopened.queue.is_empty());
    });
}

#[test]
fn pick_drop_and_open_remember_directories_and_keep_loose_files_independent() {
    config::with_test_data(|data| {
        let one = data.join("One");
        let two = data.join("Two");
        let three = data.join("Three");
        let a = song(&one, "a.wav");
        let b = song(&two, "b.wav");
        let c = song(&three, "c.wav");
        let loose = song(&data.join("Loose"), "d.wav");
        let mut state = State::from_settings(&Settings::default());
        let pick = update(&mut state, Message::PathsPicked(Some(vec![one.clone()])));
        let drop_folder = update(&mut state, Message::FilesDropped(two.clone()));
        let open = update(
            &mut state,
            Message::ExternalPaths(vec![three.clone(), loose.clone()]),
        );
        finish(&mut state, Task::batch([pick, drop_folder, open]));
        assert_eq!(queued(&state), [a, b, c.clone(), loose]);
        assert_eq!(state.queue.current().unwrap().path, c);
        assert_eq!(state.folders.root_paths(), [one.clone(), two, three]);
        let next = song(&data.join("Loose"), "e.wav");
        dispatch(
            &mut state,
            Message::ExternalPaths(vec![one.clone(), next.clone()]),
        );
        assert_eq!(state.queue.current().unwrap().path, one.join("a.wav"));
        assert_eq!(queued(&state).last(), Some(&next));
        assert_eq!(state.queue.len(), 5);
        dispatch(
            &mut state,
            Message::ExternalPaths(vec![one.clone(), next.clone()]),
        );
        assert_eq!(state.queue.current().unwrap().path, one.join("a.wav"));
        assert_eq!(
            queued(&state).iter().filter(|path| *path == &next).count(),
            2
        );
        assert_eq!(state.queue.len(), 6);
    });
}

#[test]
fn offline_roots_can_be_refreshed_and_still_remove_matching_queue_rows() {
    config::with_test_data(|data| {
        let root = data.join("USB");
        let path = song(&root, "Song.wav");
        let mut state = State::from_settings(&Settings::default());
        dispatch(&mut state, Message::FilesDropped(root.clone()));
        let disconnected = data.join("Disconnected");
        fs::rename(&root, &disconnected).unwrap();
        dispatch(&mut state, Message::ClearQueue);
        dispatch(&mut state, add(Some(root.clone())));
        assert!(state.queue.is_empty());
        assert!(state.status.to_lowercase().contains("unavailable"));
        dispatch(&mut state, Message::Folder(FolderMessage::Refresh));
        assert!(state.folders.roots[0].tree.is_none());
        state
            .queue
            .push_many(vec![library::Track::from_path(&path)]);
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::Remove {
                folder: Some(root.clone()),
            }),
        );
        assert!(state.queue.is_empty());
        fs::rename(&disconnected, &root).unwrap();
        dispatch(&mut state, Message::Folder(FolderMessage::Refresh));
        assert_eq!(
            state.folders.roots[0].tree.as_ref().unwrap().track_count(),
            1
        );
    });
}

#[test]
fn empty_startup_folder_restores_the_previous_queue_and_its_duplicate_rows() {
    config::with_test_data(|data| {
        let empty = data.join("Empty");
        fs::create_dir(&empty).unwrap();
        let file = song(&data.join("Old music"), "01.wav");
        let saved = Settings {
            queue: vec![file.clone(), file],
            queue_index: Some(1),
            ..Settings::default()
        };
        let mut state = State::from_settings(&saved);
        let restore = state.restore_music(vec![empty.clone()], &saved);
        state.persist();
        assert_eq!(Settings::load().queue, saved.queue);
        finish(&mut state, restore);
        assert_eq!(queued(&state), saved.queue);
        assert_eq!(state.queue.current_display_index(), Some(1));
        assert_eq!(state.folders.root_paths(), [empty]);
    });
}

#[test]
fn a_failed_startup_scan_preserves_the_queue_and_a_newer_refresh() {
    config::with_test_data(|data| {
        let root = data.join("Music");
        let file = song(&root, "01.wav");
        let saved = Settings {
            queue: vec![file.clone(), file],
            queue_index: Some(1),
            music_folders: vec![root.clone()],
            ..Settings::default()
        };
        let mut state = State::from_settings(&saved);
        let interrupted = state.restore_music(vec![root], &saved);
        assert!(state.folders.roots[0].scanning);
        let refresh = update(&mut state, Message::Folder(FolderMessage::Refresh));
        drop(interrupted);
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::Classified(Err("read interrupted".into()))),
        );
        assert!(state.folders.roots[0].scanning);
        assert_eq!(queued(&state), saved.queue);
        assert_eq!(state.queue.current_display_index(), saved.queue_index);
        finish(&mut state, refresh);
        assert!(!state.folders.roots[0].scanning);
        assert_eq!(
            state.folders.roots[0].tree.as_ref().unwrap().track_count(),
            1
        );
        assert_eq!(Settings::load().queue, saved.queue);
    });
}

#[test]
fn folder_browser_actions_fit_the_minimum_window() {
    config::with_test_data(|data| {
        let root = data.join("Music");
        let file = song(&root, "01.wav");
        song(&root.join("Album"), "01.wav");
        let mut state = State::from_settings(&Settings::default());
        dispatch(&mut state, Message::Folder(FolderMessage::ShowFolders));
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::PickedRoot(Some(root.clone()))),
        );
        state
            .queue
            .push_many(vec![library::Track::from_path(&file)]);
        crate::ui::folders_view_qa(&mut state, &root);
        state.theme_id = crate::theme::ThemeId::CatppuccinLatte;
        crate::ui::folders_view_qa(&mut state, &root);
    });
}

#[test]
fn folder_controls_change_the_queue_and_expand_nested_folders() {
    config::with_test_data(|data| {
        let root = data.join("Music");
        let album = root.join("Album");
        let disc = album.join("Disc");
        let first = song(&root, "01.wav");
        let second = song(&album, "02.wav");
        let third = song(&disc, "03.wav");
        let other_root = data.join("Other music");
        let fourth = song(&other_root, "04.wav");
        let outside = song(&data.join("Loose"), "outside.wav");
        let mut state = State::from_settings(&Settings::default());
        dispatch(&mut state, Message::Folder(FolderMessage::ShowFolders));
        dispatch(
            &mut state,
            Message::Folder(FolderMessage::PickedRoot(Some(root.clone()))),
        );
        let scan = update(
            &mut state,
            Message::Folder(FolderMessage::PickedRoot(Some(other_root.clone()))),
        );
        assert!(crate::ui::folders_view_click(&state, "Add all to queue", false).is_empty());
        finish(&mut state, scan);
        state
            .queue
            .push_many(vec![library::Track::from_path(&outside)]);

        let click = |state: &mut State, label: &str, dot: bool| {
            let mut messages = crate::ui::folders_view_click(state, label, dot);
            assert_eq!(messages.len(), 1, "Clicking {label}: {messages:?}");
            dispatch(state, messages.remove(0));
        };

        click(&mut state, "Collapse all", false);
        assert!(state.folders.expanded.is_empty());
        click(&mut state, "Music", false);
        assert!(state.folders.expanded.contains(&root));
        assert!(!state.folders.expanded.contains(&album));
        assert!(!state.folders.expanded.contains(&disc));
        click(&mut state, "Expand all", false);
        for path in [&root, &album, &disc, &other_root] {
            assert!(state.folders.expanded.contains(path));
        }

        assert!(matches!(
            crate::ui::folders_view_click(&state, "Music", true).as_slice(),
            [Message::Folder(FolderMessage::Add { folder: Some(path), order: FolderOrder::InOrder })] if path == &root
        ));
        click(&mut state, "01.wav", true);
        assert_eq!(queued(&state), [outside.clone(), first.clone()]);
        assert!(matches!(
            crate::ui::folders_view_click(&state, "Music", true).as_slice(),
            [Message::Folder(FolderMessage::Add { folder: Some(path), order: FolderOrder::InOrder })] if path == &root
        ));
        click(&mut state, "Music", true);
        assert_eq!(
            queued(&state),
            [
                outside.clone(),
                first.clone(),
                second.clone(),
                third.clone()
            ]
        );
        assert!(matches!(
            crate::ui::folders_view_click(&state, "01.wav", true).as_slice(),
            [Message::Folder(FolderMessage::RemoveFile(path))] if path == &first
        ));
        click(&mut state, "01.wav", true);
        assert!(!queued(&state).contains(&first));
        click(&mut state, "01.wav", true);
        state
            .queue
            .push_many(vec![library::Track::from_path(&first)]);
        assert!(matches!(
            crate::ui::folders_view_click(&state, "Music", true).as_slice(),
            [Message::Folder(FolderMessage::Remove { folder: Some(path) })] if path == &root
        ));
        click(&mut state, "Music", true);
        assert_eq!(queued(&state), [outside.clone()]);

        click(&mut state, "Add all to queue", false);
        assert_eq!(
            queued(&state),
            [outside.clone(), first, second, third, fourth]
        );
        assert!(crate::ui::folders_view_click(&state, "Add all to queue", false).is_empty());
        click(&mut state, "Remove all from queue", false);
        assert_eq!(queued(&state), [outside]);
        assert!(crate::ui::folders_view_click(&state, "Remove all from queue", false).is_empty());
    });
}
