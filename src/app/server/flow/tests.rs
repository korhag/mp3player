use super::*;
use crate::{
    config,
    podcast::{Collection, FavoriteItem, Listening},
    settings::Settings,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
use sync::Snapshot;

fn fixture() -> Collection {
    let mut library = Collection::default();
    let show=serde_json::from_value(json!({"title":"Sound design","author":"Test","feed_url":"https://feed.test/shows","episodes":[{"guid":"a","title":"Mix","audio_url":"https://feed.test/audio","duration_secs":90,"local_path":"private/track.mp3"}]})).unwrap();
    library.favorites.push(show);
    library.groups.push(FavoriteItem::Group {
        id: None,
        name: "Audio".into(),
        collapsed: false,
        shows: vec!["https://feed.test/shows".into()],
    });
    let show = library.favorites[0].clone();
    let key = library.remember_episode(&show, show.episodes[0].clone());
    let clip = uuid::Uuid::new_v4();
    library.items.clips.push(serde_json::from_value(json!({"id":clip,"title":"Opening","range":{"start_ms":1000,"end_ms":5000},"episode":key,"modified_ms":1})).unwrap());
    library.items.notes.push(serde_json::from_value(json!({"id":uuid::Uuid::new_v4(),"text":"Intro","target":{"kind":"clip","id":clip},"modified_ms":1})).unwrap());
    library
}

fn request(mode: Mode, saved: &Snapshot, c: &Collection) -> Request {
    let mut listening = Listening::default();
    listening
        .positions
        .insert("https://feed.test/audio".into(), 4.0);
    Request::new(
        mode,
        saved,
        sync::portable(c, &listening),
        &c.sync_removals.get(&saved.url).cloned().unwrap_or_default(),
    )
    .unwrap()
}

fn review(request: Request, preview: Preview) -> Review {
    Review {
        prepared: Arc::new(Prepared {
            request,
            preview,
            automatic: false,
            music: Music::default(),
            qr: None,
        }),
        decisions: BTreeMap::new(),
        all: false,
        confirm: false,
    }
}

fn preview() -> Preview {
    Preview {
        token: "token".into(),
        library: "isolated".into(),
        rev: 0,
        added: 0,
        updated: 0,
        metadata: true,
        conflicts: vec![],
        removals: vec![],
    }
}

#[test]
fn pending_deletions_are_explicit_scoped_and_survive_restart() {
    config::with_test_data(|_| {
        let mut state = State::from_settings(&Settings::default());
        state.podcasts.collection = fixture();
        state.server.saved.url = "https://private.test.ts.net".into();
        let saved = &mut state.server.saved;
        saved.rows = sync::portable(&state.podcasts.collection, &Listening::default());
        let clip = state.podcasts.collection.items.clips[0].id;
        let _ = state.handle_saved(crate::app::SavedMessage::Delete(
            crate::app::DeleteSaved::Clip(clip),
        ));
        let _ = state.handle_saved(crate::app::SavedMessage::ConfirmDelete);
        let loaded = Collection::load().0;
        let changes = request(Mode::Sync, &state.server.saved, &loaded).changes;
        let removed: Vec<_> = changes.iter().filter(|row| row.value.is_null()).collect();
        assert_eq!(removed.len(), 2);
        assert!(removed.iter().any(|r| r.key.starts_with("note:")));
        assert!(removed.iter().any(|r| r.key.starts_with("clip:")));
        assert!(
            request(Mode::Sync, &Snapshot::default(), &loaded)
                .changes
                .iter()
                .all(|r| !r.value.is_null())
        );
    });
}

#[test]
fn desktop_group_review_is_readable_at_minimum_window_size() {
    config::with_test_data(|_| {
        let mut state = State::from_settings(&Settings::default());
        state.tab = crate::app::Tab::Settings;
        state.settings_tab = crate::app::SettingsTab::Server;
        state.server.saved.url = "https://private.test.ts.net".into();
        state.server.input = state.server.saved.url.clone();
        let mut p = preview();
        p.conflicts.push(sync::Conflict {
            id: "group:https://feed.test/shows".into(),
            kind: "group".into(),
            title: "Sound design".into(),
            local: "Audio".into(),
            server: "Music".into(),
            both: false,
        });
        state.server.review = Some(review(
            request(Mode::Sync, &state.server.saved, &fixture()),
            p,
        ));
        crate::ui::server_review_qa(&state);
    });
}

#[test]
fn review_limits_apply_all_and_defaults_to_both_for_notes() {
    let mut p = preview();
    for (kind, id) in [
        ("group", "old"),
        ("group", "a"),
        ("group", "b"),
        ("note", "n"),
    ] {
        p.conflicts.push(sync::Conflict {
            id: id.into(),
            kind: kind.into(),
            title: "Mix".into(),
            local: "Art".into(),
            server: "Music".into(),
            both: kind == "note",
        });
    }
    let mut r = review(request(Mode::Sync, &Snapshot::default(), &fixture()), p);
    assert!(!r.ready());
    r.choose("old", "local");
    r.all = true;
    r.choose("a", "server");
    assert!(r.ready());
    let d = r.flight().commit.decisions;
    assert_eq!(d["old"], "local");
    assert_eq!(d["b"], "server");
    assert_eq!(d["n"], "both");
}

#[test]
fn unconfirmed_or_empty_responses_do_not_delete_data_and_new_edits_survive() {
    let mut saved = Snapshot::default();
    let mut library = fixture();
    saved.rows = sync::portable(&library, &Listening::default());
    let req = request(Mode::Sync, &saved, &library);
    let batch = req.batch.clone();
    saved.flight = Some(review(req, preview()).flight());
    let mut reply = json!({"batch":batch,"library":"isolated","rev":1,"accepted":[],"changes":[{"key":"fav:https://feed.test/shows","value":null}],"added":0,"updated":1,"removed":0,"pending":0});
    assert!(serde_json::from_value::<Receipt>(json!({})).is_err());
    assert!(
        sync::merged(
            &library,
            &Listening::default(),
            &saved,
            &serde_json::from_value(reply.clone()).unwrap()
        )
        .is_err()
    );
    let note = &mut library.items.notes[0];
    let mut remote = note.clone();
    remote.text = "edited on phone".into();
    note.text = "edited while syncing".into();
    reply["changes"] = json!([{"key":format!("note:{}",note.id),"value":remote}]);
    let (merged, _, ack) = sync::merged(
        &library,
        &Listening::default(),
        &saved,
        &serde_json::from_value(reply).unwrap(),
    )
    .unwrap();
    assert_eq!(merged.items.notes[0].text, "edited while syncing");
    assert!(merged.favorites[0].episodes[0].local_path.is_some());
    assert_eq!(ack.rev, 0);
    assert!(
        request(Mode::Sync, &ack, &merged)
            .changes
            .iter()
            .any(|r| r.key.starts_with("note:"))
    );
}

#[test]
fn importing_a_clip_edit_leaves_the_local_title_pending() {
    let mut c = fixture();
    let mut saved = Snapshot {
        rows: sync::portable(&c, &Listening::default()),
        ..Default::default()
    };
    let mut remote = c.items.clips[0].clone();
    remote.range.end_ms = 7000;
    c.items.clips[0].title = "Edited offline".to_owned();
    let mut combined = remote.clone();
    combined.title = c.items.clips[0].title.clone();
    let key = format!("clip:{}", remote.id);
    let req = request(Mode::Import, &saved, &c);
    let mut reply = json!({"batch":req.batch,"library":"isolated","rev":0,"accepted":[],
        "changes":[{"key":key,"value":combined}],"added":0,"updated":1,"removed":0,"pending":0});
    saved.flight = Some(review(req, preview()).flight());
    assert!(
        sync::merged(
            &c,
            &Listening::default(),
            &saved,
            &serde_json::from_value(reply.clone()).unwrap()
        )
        .is_err()
    );
    reply["baseline"] = json!([{"key":key,"value":remote}]);
    let (updated, _, ack) = sync::merged(
        &c,
        &Listening::default(),
        &saved,
        &serde_json::from_value(reply).unwrap(),
    )
    .unwrap();
    assert_eq!(ack.rows[&key], json!(remote));
    let next = request(Mode::Sync, &ack, &updated);
    let pending = next.changes.iter().find(|row| row.key == key).unwrap();
    assert_eq!(pending.value, json!(combined));
}

#[test]
fn an_already_removed_note_can_be_acknowledged_without_a_new_deletion() {
    let mut c = fixture();
    let mut saved = Snapshot {
        rows: sync::portable(&c, &Listening::default()),
        ..Default::default()
    };
    let key = format!("note:{}", c.items.notes.pop().unwrap().id);
    c.sync_removals
        .entry(saved.url.clone())
        .or_default()
        .insert(key.clone());
    let req = request(Mode::Sync, &saved, &c);
    let mut reply = json!({"batch":req.batch,"library":"isolated","rev":10,"accepted":[key],
        "changes":[],"added":0,"updated":0,"removed":0,"pending":0});
    saved.flight = Some(review(req, preview()).flight());
    let (updated, _, ack) = sync::merged(
        &c,
        &Listening::default(),
        &saved,
        &serde_json::from_value(reply.clone()).unwrap(),
    )
    .unwrap();
    assert!(updated.sync_removals.is_empty());
    assert!(!ack.rows.contains_key(&key));
    assert_eq!(updated.items.clips, c.items.clips);
    reply["removed"] = json!(1);
    assert!(
        sync::merged(
            &c,
            &Listening::default(),
            &saved,
            &serde_json::from_value(reply).unwrap()
        )
        .is_err()
    );
}

#[test]
fn backup_restore_pauses_sync_and_keeps_downloads() {
    config::with_test_data(|_| {
        let mut state = State::from_settings(&Settings::default());
        state.podcasts.collection = fixture();
        state.backup_metadata().unwrap();
        let slot = state.server.backups[0].0;
        state.podcasts.collection = Collection::default();
        state.podcasts.collection_error = Some("Unreadable collection".into());
        state.restore_metadata(slot).unwrap();
        assert!(state.podcasts.collection_error.is_none());
        assert!(state.server.saved.paused);
        assert!(super::super::Connection::load().saved.paused);
        assert_eq!(state.podcasts.collection.items.notes[0].text, "Intro");
        assert!(
            state.podcasts.collection.favorites[0].episodes[0]
                .local_path
                .is_some()
        );
    });
}

// Exercise Rust serialization and response handling against the real SQLite
// store without a network listener or access to the installed library.
fn node(path: &Path, op: &str, body: Value) -> Value {
    let script = r#"
      import { openStore } from './server/store.mjs'
      import { readFileSync } from 'node:fs'
      const store = openStore(process.argv[1])
      const result = store[process.argv[2]](JSON.parse(readFileSync(0,'utf8')))
      store.db.close()
      console.log(JSON.stringify(result))
    "#;
    let mut child = Command::new("node")
        .args(["--input-type=module", "-e", script])
        .arg(path)
        .arg(op)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = serde_json::to_vec(&body).unwrap();
    let text = std::str::from_utf8(&input).unwrap();
    assert!(
        !text.contains("private/track") && !text.contains("local_path") && !text.contains("secret")
    );
    child.stdin.take().unwrap().write_all(&input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
#[ignore = "Requires Node.js with node:sqlite"]
fn desktop_node_sync_contract() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("isolated.sqlite");
    let run = |mode: Mode, saved: &mut Snapshot, c: &mut Collection| {
        let req = request(mode, saved, c);
        if mode != Mode::Sync {
            assert!(req.changes.iter().all(|r| !r.key.starts_with("progress:")));
        }
        let p: Preview = serde_json::from_value(node(&db, "preview", json!(req))).unwrap();
        let mut r = review(req, p);
        for conflict in &r.prepared.preview.conflicts {
            if !conflict.both {
                r.decisions.insert(conflict.id.clone(), "local".into());
            }
        }
        saved.flight = Some(r.flight());
        let persisted: Snapshot =
            serde_json::from_slice(&serde_json::to_vec(saved).unwrap()).unwrap();
        let body = json!(persisted.flight.as_ref().unwrap().commit);
        let result = node(&db, "commit", body.clone());
        assert_eq!(result, node(&db, "commit", body));
        let reply: Receipt = serde_json::from_value(result).unwrap();
        let (out, _, next) = sync::merged(c, &Listening::default(), &persisted, &reply).unwrap();
        *c = out;
        *saved = next;
    };
    let (mut a, mut b) = (fixture(), Collection::default());
    let (mut sa, mut sb) = (Snapshot::default(), Snapshot::default());
    run(Mode::Export, &mut sa, &mut a);
    run(Mode::Import, &mut sb, &mut b);
    assert_eq!(b.items.notes, a.items.notes);
    assert!(b.favorites[0].episodes[0].local_path.is_none());
    run(Mode::Sync, &mut sa, &mut a);
    run(Mode::Sync, &mut sb, &mut b);
    a.items.clips[0].title = "Local title".into();
    b.items.clips[0].range.end_ms = 7000;
    run(Mode::Sync, &mut sb, &mut b);
    run(Mode::Import, &mut sa, &mut a);
    run(Mode::Sync, &mut sa, &mut a);
    run(Mode::Sync, &mut sb, &mut b);
    assert_eq!(a.items.clips, b.items.clips);
    assert_eq!(b.items.clips[0].title, "Local title");
    assert_eq!(a.items.clips[0].range.end_ms, 7000);
    a.items.notes[0].text = "desktop".into();
    b.items.notes[0].text = "phone".into();
    run(Mode::Sync, &mut sa, &mut a);
    run(Mode::Sync, &mut sb, &mut b);
    run(Mode::Sync, &mut sa, &mut a);
    assert_eq!(a.items.notes.len(), 2);
    assert_eq!(a.items.clips.len(), 1);
    assert_eq!(a.favorites.len(), 1);
    assert_eq!(a.groups.len(), 1);
    assert!(
        a.items
            .notes
            .iter()
            .all(|n| n.target == crate::podcast::NoteTarget::Clip(a.items.clips[0].id))
    );
}
