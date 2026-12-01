use std::cell::{Ref, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Weak};

use crate::app::State;
use crate::library::{FolderNode, path_key};
use crate::queue::Queue;

#[derive(Default)]
pub(crate) struct FolderCounts(RefCell<Counts>);

#[derive(Default)]
pub(super) struct Counts {
    revision: Option<u64>,
    trees: Vec<Option<Weak<FolderNode>>>,
    pub files: HashSet<PathBuf>,
    // Includes missing files, so unplugged music can still be removed from the queue.
    pub queued_folders: HashSet<PathBuf>,
    // Per scan, count only files that still appear in this particular root.
    pub available: Vec<HashMap<PathBuf, usize>>,
}

impl FolderCounts {
    pub(super) fn get(&self, state: &State) -> Ref<'_, Counts> {
        self.for_trees(
            &state.queue,
            state.folders.roots.iter().map(|root| root.tree.as_ref()),
        )
    }

    fn for_trees<'a>(
        &self,
        queue: &Queue,
        trees: impl ExactSizeIterator<Item = Option<&'a Arc<FolderNode>>> + Clone,
    ) -> Ref<'_, Counts> {
        let mut counts = self.0.borrow_mut();
        let queue_changed = counts.revision != Some(queue.revision());
        let trees_changed = counts.trees.len() != trees.len()
            || counts
                .trees
                .iter()
                .zip(trees.clone())
                .any(|(old, current)| old.as_ref().map(Weak::as_ptr) != current.map(Arc::as_ptr));
        if queue_changed {
            counts.files = queue
                .tracks()
                .iter()
                .filter(|track| !track.path.as_os_str().is_empty())
                .map(|track| path_key(&track.path))
                .collect();
            counts.queued_folders = counts
                .files
                .iter()
                .flat_map(|key| key.ancestors().skip(1))
                .map(|dir| dir.to_owned())
                .collect();
            counts.revision = Some(queue.revision());
        }
        if queue_changed || trees_changed {
            counts.trees = trees.clone().map(|tree| tree.map(Arc::downgrade)).collect();
            counts.available = trees
                .map(|tree| {
                    let mut available = HashMap::new();
                    if let Some(tree) = tree {
                        count_available(tree, &counts, &mut available);
                    }
                    available
                })
                .collect();
        }
        drop(counts);
        self.0.borrow()
    }
}

fn count_available(
    node: &FolderNode,
    counts: &Counts,
    available: &mut HashMap<PathBuf, usize>,
) -> usize {
    if !counts.queued_folders.contains(&path_key(&node.path)) {
        return 0;
    }
    let direct = node
        .files
        .iter()
        .filter(|path| counts.files.contains(&path_key(path)))
        .count();
    let nested: usize = node
        .children
        .iter()
        .map(|child| count_available(child, counts, available))
        .sum();
    let total = direct + nested;
    available.insert(node.path.clone(), total);
    total
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::{Track, scan_folder};

    #[test]
    fn counts_follow_refreshed_files_and_queue_edits() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let first = root.join("01.wav");
        let second = root.join("02.wav");
        for path in [&first, &second] {
            std::fs::write(path, []).unwrap();
        }
        let mut tree = Arc::new(scan_folder(root).unwrap());
        let mut queue = Queue::new();
        queue.push_many(vec![Track::from_path(&first), Track::from_path(&first)]);
        let cache = FolderCounts::default();
        assert_eq!(
            cache.for_trees(&queue, [Some(&tree)].into_iter()).available[0][root],
            1
        );

        std::fs::remove_file(&first).unwrap();
        tree = Arc::new(scan_folder(root).unwrap());
        {
            let counts = cache.for_trees(&queue, [Some(&tree)].into_iter());
            assert_eq!(counts.available[0][root], 0);
            assert!(counts.queued_folders.contains(&path_key(root)));
        }
        queue.push_many(vec![Track::from_path(&second)]);
        assert_eq!(
            cache.for_trees(&queue, [Some(&tree)].into_iter()).available[0][root],
            1
        );
        queue.clear();
        let counts = cache.for_trees(&queue, [Some(&tree)].into_iter());
        assert!(counts.available[0].is_empty());
        assert!(counts.queued_folders.is_empty());
    }
}
