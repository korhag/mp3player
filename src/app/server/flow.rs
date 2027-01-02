//! Preview and commit share one pipeline for manual and automatic sync.
//! Nothing is sent to the commit endpoint until the exact request is on disk.
#[cfg(test)]
mod tests;
use super::{
    Message, ServerMessage, State, client,
    music::Music,
    run, send,
    sync::{self, Flight, Mode, Preview, Receipt, Request},
    write,
};
use iced::{Task, widget::image};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Debug)]
pub struct Prepared {
    pub request: Request,
    pub preview: Preview,
    pub automatic: bool,
    music: Music,
    qr: Option<Vec<u8>>,
}

#[derive(Debug)]
pub enum Outcome {
    Stale,
    Applied(Receipt),
}

pub(super) struct Review {
    pub prepared: Arc<Prepared>,
    pub decisions: BTreeMap<String, String>,
    pub confirm: bool,
    pub all: bool,
}

impl Review {
    pub fn choose(&mut self, id: &str, choice: &str) {
        let conflicts = &self.prepared.preview.conflicts;
        let Some(current) = conflicts.iter().find(|c| c.id == id) else {
            return;
        };
        if !matches!(choice, "local" | "server" | "both") || (choice == "both" && !current.both) {
            return;
        }
        self.decisions.insert(id.into(), choice.into());
        if self.all {
            for c in conflicts
                .iter()
                .filter(|c| c.kind == current.kind && (choice != "both" || c.both))
            {
                self.decisions
                    .entry(c.id.clone())
                    .or_insert_with(|| choice.into());
            }
            self.all = false;
        }
    }

    pub fn ready(&self) -> bool {
        self.prepared.automatic
            || self
                .prepared
                .preview
                .conflicts
                .iter()
                .all(|c| c.both || self.decisions.contains_key(&c.id))
    }

    fn flight(mut self) -> Flight {
        let Prepared {
            request,
            preview,
            automatic,
            music,
            ..
        } = self.prepared.as_ref();
        if !automatic {
            for c in preview.conflicts.iter().filter(|c| c.both) {
                self.decisions
                    .entry(c.id.clone())
                    .or_insert_with(|| "both".into());
            }
        }
        Flight {
            commit: sync::Commit {
                request: request.clone(),
                token: preview.token.clone(),
                decisions: self.decisions,
                confirm_removals: self.confirm,
            },
            library: preview.library.clone(),
            local_removals: preview
                .removals
                .iter()
                .filter(|r| r.target == "local")
                .map(|r| r.key.clone())
                .collect(),
            music: music.clone(),
        }
    }
}

fn send_commit(url: String, flight: Flight) -> Task<Message> {
    run(
        move || {
            let res = client()?
                .post(format!("{url}/api/v1/sync/commit"))
                .header("x-soundkeep", "1")
                .json(&flight.commit)
                .send()
                .map_err(|_| "Server unavailable. Changes are still pending.")?;
            if res.status().as_u16() == 409 {
                return Ok(Arc::new(Outcome::Stale));
            }
            if !res.status().is_success() {
                return Err(format!(
                    "Server returned {}. Changes are still pending.",
                    res.status()
                ));
            }
            let receipt = res
                .json()
                .map_err(|_| "Incomplete response. Changes are still pending.")?;
            Ok(Arc::new(Outcome::Applied(receipt)))
        },
        ServerMessage::Applied,
    )
}

impl State {
    pub(super) fn prepare_sync(&mut self, mode: Mode, automatic: bool) -> Task<Message> {
        let s = &mut self.server;
        if !s.enabled()
            || s.busy
            || s.review.is_some()
            || s.restoring.is_some()
            || (automatic
                && (s.saved.paused
                    || self.saved.dialog.is_some()
                    || (s.saved.first_review && s.saved.flight.is_none())))
            || self.podcasts.collection_error.is_some()
        {
            return Task::none();
        }
        let url = s.saved.url.clone();
        if let Some(flight) = s.saved.flight.clone() {
            s.status = "Retrying the previous sync…".into();
            s.busy = true;
            return send_commit(url, flight);
        }
        let mut now = sync::portable(&self.podcasts.collection, &self.podcasts.listening);
        let removed = self
            .podcasts
            .collection
            .sync_removals
            .get(&url)
            .cloned()
            .unwrap_or_default();
        s.pending_local = now
            .iter()
            .filter(|(k, v)| s.saved.rows.get(*k) != Some(*v))
            .count()
            + removed.len();
        let mut saved = s.saved.clone();
        let needs_qr = s.qr.is_none();
        s.busy = true;
        s.status = "Checking for changes…".into();
        run(
            move || {
                if mode == Mode::Sync {
                    saved.music.prepare(&url, &saved.rows, &mut now)?;
                }
                let request = Request::new(mode, &saved, now, &removed)?;
                let c = client()?;
                let response = send(c.post(format!("{url}/api/v1/sync/preview")).json(&request))?;
                let preview: Preview = serde_json::from_value(response)
                    .map_err(|_| "Invalid preview. Nothing was changed.")?;
                if preview.token.is_empty()
                    || preview.library.is_empty()
                    || preview.rev < saved.rev
                    || saved
                        .library
                        .as_ref()
                        .is_some_and(|id| *id != preview.library)
                    || preview
                        .removals
                        .iter()
                        .any(|r| !matches!(r.target.as_str(), "local" | "server"))
                {
                    return Err("The server library changed. Reconnect to review it.".into());
                }
                let qr = if needs_qr {
                    c.get(format!("{url}/api/v1/install.png"))
                        .send()
                        .ok()
                        .filter(|r| r.status().is_success())
                        .and_then(|r| r.bytes().ok())
                        .map(|b| b.to_vec())
                } else {
                    None
                };
                Ok(Arc::new(Prepared {
                    request,
                    preview,
                    automatic,
                    music: saved.music,
                    qr,
                }))
            },
            ServerMessage::Prepared,
        )
    }

    pub(super) fn show_preview(&mut self, result: Result<Arc<Prepared>, String>) -> Task<Message> {
        let s = &mut self.server;
        s.busy = false;
        let prepared = match result {
            Err(e) => {
                s.connected = false;
                s.status = e;
                return Task::none();
            }
            Ok(p) => p,
        };
        s.connected = true;
        if let Some(qr) = &prepared.qr {
            s.qr = Some(image::Handle::from_bytes(qr.clone()));
        }
        let p = &prepared.preview;
        let request = &prepared.request;
        s.pending_local = request.pending_count(&s.saved);
        s.saved.pending = p.conflicts.len() + p.removals.len();
        if prepared.automatic
            && p.added + p.updated == 0
            && (s.saved.pending > 0
                || (p.rev == s.saved.rev
                    && s.pending_local == 0
                    && s.saved.library.is_some()
                    && s.saved.music == prepared.music))
        {
            s.status = if s.saved.pending > 0 {
                "Review pending. Open Sync Now to decide.".into()
            } else {
                "Up to date".into()
            };
            return Task::none();
        }
        s.status = format!(
            "{} to add · {} to update · {} to review",
            p.added, p.updated, s.saved.pending
        );
        let batch = request.batch.clone();
        let automatic = prepared.automatic;
        let announce = automatic && p.metadata && p.added + p.updated > 0;
        s.review = Some(Review {
            prepared,
            decisions: BTreeMap::new(),
            confirm: false,
            all: false,
        });
        if automatic {
            // A short non-blocking preview. A stale timer can never commit
            // a newer manual review because it carries the original batch ID.
            return Task::perform(
                async move {
                    if announce {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                    }
                    batch
                },
                |id| Message::Server(ServerMessage::Commit(id)),
            );
        }
        Task::none()
    }

    pub(super) fn commit_sync(&mut self, batch: &str) -> Task<Message> {
        let Some(review) = self.server.review.as_ref() else {
            return Task::none();
        };
        let req = &review.prepared.request;
        if req.batch != batch || !review.ready() {
            return Task::none();
        }
        if req.stale(
            &self.server.saved,
            &sync::portable(&self.podcasts.collection, &self.podcasts.listening),
        ) {
            let (mode, auto) = (req.mode, review.prepared.automatic);
            self.server.review = None;
            return self.prepare_sync(mode, auto);
        }
        let review = self.server.review.take().unwrap();
        let p = &review.prepared.preview;
        if (p.metadata
            || !review.decisions.is_empty()
            || review.confirm
            || (!review.prepared.automatic && !p.conflicts.is_empty()))
            && let Err(e) = self.backup_metadata()
        {
            self.server.status = e;
            return Task::none();
        }
        let s = &mut self.server;
        let flight = review.flight();
        let mut saved = s.saved.clone();
        saved.flight = Some(flight.clone());
        if let Err(e) = write(&saved) {
            s.status = format!("Could not save pending changes. {e}");
            return Task::none();
        }
        s.saved = saved;
        s.busy = true;
        s.status = "Applying changes…".into();
        send_commit(s.saved.url.clone(), flight)
    }

    pub(super) fn finish_sync(&mut self, result: Result<Arc<Outcome>, String>) -> Task<Message> {
        self.server.busy = false;
        let result = match result {
            Ok(out) => out,
            Err(e) => {
                self.server.connected = false;
                self.server.status = e;
                return Task::none();
            }
        };
        let Some(flight) = &self.server.saved.flight else {
            return Task::none();
        };
        let mode = flight.commit.request.mode;
        let Outcome::Applied(receipt) = result.as_ref() else {
            // A stale preview never applied. Discard only the rejected batch,
            // then read a fresh preview without reusing the old choices.
            let mut snapshot = self.server.saved.clone();
            snapshot.flight = None;
            if let Err(e) = write(&snapshot) {
                self.server.status = e.to_string();
                return Task::none();
            }
            let manual = !flight.commit.decisions.is_empty()
                || flight.commit.confirm_removals
                || mode != Mode::Sync
                || snapshot.paused;
            self.server.saved = snapshot;
            return self.prepare_sync(mode, !manual);
        };
        let result = sync::merged(
            &self.podcasts.collection,
            &self.podcasts.listening,
            &self.server.saved,
            receipt,
        )
        .and_then(|(collection, listening, mut next)| {
            self.replace_metadata(collection, listening)?;
            if mode == Mode::Sync && next.pending == 0 {
                next.last_sync = Some(
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64,
                );
            }
            next.first_review = false;
            write(&next).map_err(|e| e.to_string())?;
            self.server.saved = next;
            Ok(())
        });
        if let Err(e) = result {
            self.server.status = e;
            return Task::none();
        }
        let s = &mut self.server;
        s.connected = true;
        s.status = if s.saved.pending > 0 {
            "Review pending. Open Sync Now to decide.".into()
        } else {
            "Up to date".into()
        };
        if receipt.added + receipt.updated + receipt.removed > 0
            || s.summary.is_empty()
            || mode != Mode::Sync
        {
            s.summary = format!(
                "{} added · {} updated · {} removed · {} pending",
                receipt.added, receipt.updated, receipt.removed, s.saved.pending
            );
        }
        s.pending_local = sync::portable(&self.podcasts.collection, &self.podcasts.listening)
            .iter()
            .filter(|(k, v)| s.saved.rows.get(*k) != Some(*v))
            .count()
            + self
                .podcasts
                .collection
                .sync_removals
                .get(&s.saved.url)
                .map_or(0, |r| r.len());
        if mode != Mode::Sync {
            return self.prepare_sync(Mode::Sync, true);
        }
        Task::none()
    }
}
