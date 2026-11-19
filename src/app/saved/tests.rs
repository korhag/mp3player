use std::time::Duration;

use iced::widget::text_editor;

use crate::app::{PodcastMessage, State};
use crate::config;
use crate::podcast::{Collection, Episode, EpisodeKey, Item, NoteTarget, Show};
use crate::settings::Settings;

use super::{ClipField, Dialog, SavedMessage, SavedSection};

const FEED: &str = "https://example.com/podcast.xml";
const AUDIO: &str = "https://example.com/episode.mp3";

#[test]
fn saves_preview_episode_notes_clip_and_list_through_messages() {
    config::with_test_data(|_| {
        let mut state = State::from_settings(&Settings::default());
        let mut preview = Show {
            feed_url: FEED.to_string(),
            title: "A show from search".to_string(),
            author: String::new(),
            image_url: None,
            description: String::new(),
            episodes: Vec::new(),
        };
        state.podcasts.results.push(preview.clone());
        let _ = state.podcast(PodcastMessage::OpenShow(FEED.to_string()));
        preview.episodes.push(Episode {
            guid: "ep-1".to_string(),
            title: "An episode from search".to_string(),
            audio_url: AUDIO.to_string(),
            duration_secs: 90,
            published_secs: None,
            local_path: None,
        });
        let _ = state.podcast(PodcastMessage::FeedFinished {
            feed_url: FEED.to_string(),
            result: Ok(preview),
        });
        let key = EpisodeKey::new(FEED, "ep-1");
        let _ = state.handle_saved(SavedMessage::ToggleEpisode(key.clone()));
        assert!(state.podcasts.collection.favorites.is_empty());
        let _ = state.handle_saved(SavedMessage::NewNote(NoteTarget::Episode(key.clone())));
        if let Some(Dialog::Note { text, .. }) = &mut state.saved.dialog {
            *text = text_editor::Content::with_text("A note on the whole episode.");
        }
        let _ = state.handle_saved(SavedMessage::SaveNote);

        let _ = state.handle_saved(SavedMessage::NewClip(key.clone()));
        for (field, value) in [
            (ClipField::Title, "A useful moment"),
            (ClipField::Start, "0:12.250"),
            (ClipField::End, "0:15"),
        ] {
            let _ = state.handle_saved(SavedMessage::ClipFieldChanged(field, value.to_string()));
        }
        if let Some(Dialog::Clip(draft)) = &mut state.saved.dialog {
            draft.note = text_editor::Content::with_text("The clip note.");
        }
        let _ = state.handle_saved(SavedMessage::SaveClip { export: false });
        let clip = state.podcasts.collection.items.clips[0].clone();
        assert_eq!(clip.range.start_ms, 12_250);
        assert_eq!(clip.range.end_ms, 15_000);

        let items = vec![Item::Episode(key.clone()), Item::Clip(clip.id)];
        let _ = state.handle_saved(SavedMessage::AddToList(items.clone()));
        let _ = state.handle_saved(SavedMessage::ListName("Interviews".to_string()));
        let _ = state.handle_saved(SavedMessage::CreateList);
        let list = state.podcasts.collection.items.lists[0].id;
        let _ = state.handle_saved(SavedMessage::AddToList(vec![Item::Clip(clip.id)]));
        let _ = state.handle_saved(SavedMessage::AddToExistingList(list));
        assert_eq!(
            state.podcasts.collection.items.list(list).unwrap().members,
            items
        );

        let _ = state.handle_saved(SavedMessage::Section(SavedSection::Clips));
        let _ = state.handle_saved(SavedMessage::Search("clip note".to_string()));
        assert_eq!(
            state.saved.visible_items(&state.podcasts.collection),
            vec![Item::Clip(clip.id)]
        );

        state.resume_url = Some(AUDIO.to_string());
        state.position = Duration::from_secs(45);
        state.resume_duration = Duration::from_secs(90);
        let pending = state.handle_saved(SavedMessage::Open(Item::Clip(clip.id)));
        drop(pending);
        assert_eq!(state.podcasts.listening.positions[AUDIO], 45.0);
        assert!(state.resume_url.is_none());
        assert!(state.saved.playback.is_some());
        drop(state);

        let (saved, error) = Collection::load();
        assert!(error.is_none());
        assert_eq!(saved.episode_favorites, vec![key.clone()]);
        assert_eq!(saved.items.episode(&key).unwrap().episode.audio_url, AUDIO);
        assert_eq!(saved.items.notes.len(), 2);
        assert_eq!(saved.items.notes[0].target, NoteTarget::Clip(clip.id));
        assert_eq!(saved.items.notes[1].target, NoteTarget::Episode(key));
    });
}
