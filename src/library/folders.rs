use std::cmp::Ordering;
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use rand::seq::SliceRandom;

use crate::config;

const MAX_DEPTH: u32 = 32;

#[derive(Debug, Clone)]
pub struct FolderNode {
    pub path: PathBuf,
    pub files: Vec<PathBuf>,
    pub children: Vec<FolderNode>,
    track_count: usize,
}

impl FolderNode {
    pub fn track_count(&self) -> usize {
        self.track_count
    }

    pub fn find(&self, path: &Path) -> Option<&Self> {
        self.find_by_key(&path_key(path))
    }

    fn find_by_key(&self, target: &Path) -> Option<&Self> {
        let key = path_key(&self.path);
        if key == target {
            Some(self)
        } else if target.starts_with(key) {
            self.children
                .iter()
                .find_map(|child| child.find_by_key(target))
        } else {
            None
        }
    }

    fn visit_file_groups(&self, visit: &mut impl FnMut(&[PathBuf])) {
        if !self.files.is_empty() {
            visit(&self.files);
        }
        for child in &self.children {
            child.visit_file_groups(visit);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderOrder {
    InOrder,
    ShuffleFolders,
    ShuffleTracks,
}

/// Scans filenames only. Track tags and artwork are read when files enter the queue.
pub fn scan_folder(root: &Path) -> io::Result<FolderNode> {
    read_folder(root, 0)
}

fn read_folder(dir: &Path, depth: u32) -> io::Result<FolderNode> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() && depth < MAX_DEPTH {
            dirs.push(path);
        } else if kind.is_file() && config::is_audio(&path) {
            files.push(path);
        }
    }
    files.sort_unstable_by(|a, b| compare_names(a, b));
    dirs.sort_unstable_by(|a, b| compare_names(a, b));
    let children: Vec<_> = dirs
        .iter()
        .filter_map(|child| read_folder(child, depth + 1).ok())
        .collect();
    let track_count = files.len() + children.iter().map(FolderNode::track_count).sum::<usize>();
    Ok(FolderNode {
        path: dir.to_owned(),
        files,
        children,
        track_count,
    })
}

fn compare_names(left: &Path, right: &Path) -> Ordering {
    let a = left.file_name().unwrap_or_default().to_string_lossy();
    let b = right.file_name().unwrap_or_default().to_string_lossy();
    let order = if a.is_ascii() && b.is_ascii() {
        compare_natural(a.as_bytes(), b.as_bytes())
    } else {
        compare_natural(a.to_lowercase().as_bytes(), b.to_lowercase().as_bytes())
    };
    order.then_with(|| left.cmp(right))
}

/// Compares digit runs by magnitude without parsing them into a fixed-size integer.
fn compare_natural(mut a: &[u8], mut b: &[u8]) -> Ordering {
    while let (Some(&first), Some(&second)) = (a.first(), b.first()) {
        if first.is_ascii_digit() && second.is_ascii_digit() {
            let (a_digits, a_rest) =
                a.split_at(a.iter().take_while(|c| c.is_ascii_digit()).count());
            let (b_digits, b_rest) =
                b.split_at(b.iter().take_while(|c| c.is_ascii_digit()).count());
            let a_value = &a_digits[a_digits.iter().take_while(|&&c| c == b'0').count()..];
            let b_value = &b_digits[b_digits.iter().take_while(|&&c| c == b'0').count()..];
            let order = a_value
                .len()
                .cmp(&b_value.len())
                .then_with(|| a_value.cmp(b_value));
            if order != Ordering::Equal {
                return order;
            }
            a = a_rest;
            b = b_rest;
        } else {
            let order = first.to_ascii_lowercase().cmp(&second.to_ascii_lowercase());
            if order != Ordering::Equal {
                return order;
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

/// Produces one batch in selected-root order. A folder group consists of its direct files.
pub fn folder_batch(folders: &[&FolderNode], order: FolderOrder) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for folder in folders {
        folder.visit_file_groups(&mut |files| {
            let group: Vec<_> = files
                .iter()
                .filter(|path| seen.insert(path_key(path)))
                .cloned()
                .collect();
            if !group.is_empty() {
                groups.push(group);
            }
        });
    }
    if order == FolderOrder::ShuffleFolders {
        groups.shuffle(&mut rand::rng());
    }
    let mut paths: Vec<_> = groups.into_iter().flatten().collect();
    if order == FolderOrder::ShuffleTracks {
        paths.shuffle(&mut rand::rng());
    }
    paths
}

/// A lexical key remains usable when a drive is disconnected or a queued file disappears.
pub fn path_key(path: &Path) -> PathBuf {
    if path.as_os_str().is_empty() {
        return PathBuf::new();
    }
    let absolute = if path.is_absolute() {
        std::borrow::Cow::Borrowed(path)
    } else {
        std::borrow::Cow::Owned(std::path::absolute(path).unwrap_or_else(|_| path.to_owned()))
    };
    let mut key = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                key.pop();
            }
            #[cfg(windows)]
            Component::Prefix(prefix) => push_prefix(&mut key, prefix),
            _ => key.push(component.as_os_str()),
        }
    }
    #[cfg(windows)]
    {
        if let Some(text) = key.to_str() {
            return PathBuf::from(text.to_lowercase());
        }
        key.as_mut_os_string().make_ascii_lowercase();
    }
    key
}

#[cfg(windows)]
fn push_prefix(key: &mut PathBuf, prefix: std::path::PrefixComponent<'_>) {
    use std::path::Prefix;
    match prefix.kind() {
        Prefix::VerbatimDisk(drive) => key.push(format!("{}:", char::from(drive))),
        Prefix::VerbatimUNC(server, share) => {
            let mut unc = std::ffi::OsString::from(r"\\");
            unc.push(server);
            unc.push(r"\");
            unc.push(share);
            key.push(unc);
        }
        _ => key.push(prefix.as_os_str()),
    }
}

pub fn is_in_folder(path: &Path, folder: &Path) -> bool {
    if path.as_os_str().is_empty() || folder.as_os_str().is_empty() {
        return false;
    }
    let folder = path_key(folder);
    let path = path_key(path);
    path != folder && path.starts_with(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_files(root: &Path, names: &[&str]) {
        for name in names {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, []).unwrap();
        }
    }

    #[test]
    fn real_folders_keep_discs_and_numbered_tracks_together() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let names = [
            "intro.mp3",
            "Disc 2/2 song.FLAC",
            "Disc 2/10 song.ogg",
            "disc 10/track1.wav",
        ];
        write_files(root, &names);
        write_files(root, &["Disc 2/cover.jpg", "notes.txt"]);
        fs::create_dir(root.join("Empty")).unwrap();

        let tree = scan_folder(root).unwrap();
        assert_eq!(tree.track_count(), 4);
        assert_eq!(tree.find(&root.join("Empty")).unwrap().track_count(), 0);
        let disc = tree.find(&root.join("Disc 2")).unwrap();
        assert_eq!(disc.track_count(), 2);
        let expected: Vec<_> = names.iter().map(|name| root.join(name)).collect();
        assert_eq!(folder_batch(&[&tree, disc], FolderOrder::InOrder), expected);
        assert!(tree.find(&root.join("Disc")).is_none());
        assert!(scan_folder(&root.join("Unplugged")).is_err());
    }

    #[test]
    fn shuffle_folders_keeps_each_disc_in_order_and_both_shuffles_keep_every_track_once() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write_files(root, &["A/1.mp3", "A/2.mp3", "B/1.mp3", "B/2.mp3"]);
        let tree = scan_folder(root).unwrap();
        let a = tree.find(&root.join("A")).unwrap();
        let b = tree.find(&root.join("B")).unwrap();
        assert_eq!(folder_batch(&[b, a], FolderOrder::InOrder)[0], b.files[0]);
        let grouped = folder_batch(&[&tree, b], FolderOrder::ShuffleFolders);
        assert!(
            grouped == [a.files.clone(), b.files.clone()].concat()
                || grouped == [b.files.clone(), a.files.clone()].concat()
        );
        let mut shuffled = folder_batch(&[&tree, b], FolderOrder::ShuffleTracks);
        shuffled.sort();
        assert_eq!(shuffled, [a.files.clone(), b.files.clone()].concat());
    }

    #[test]
    fn membership_uses_whole_components_even_for_missing_files() {
        let album = Path::new("Music/Album");
        assert!(is_in_folder(
            Path::new("Music/Disc/../Album/one.mp3"),
            album
        ));
        assert!(!is_in_folder(Path::new("Music/Albums/one.mp3"), album));
        assert!(!is_in_folder(album, album));
        assert!(!is_in_folder(Path::new(""), album));
        assert!(!is_in_folder(album, Path::new("")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_dialog_and_shell_paths_have_the_same_key() {
        for (shell, dialog) in [
            (r"C:\Music\Album", r"\\?\C:\MUSIC\album"),
            (r"\\Server\Music\Album", r"\\?\UNC\SERVER\Music\album"),
        ] {
            assert_eq!(path_key(Path::new(shell)), path_key(Path::new(dialog)));
        }
    }

    #[cfg(unix)]
    #[test]
    fn skips_file_symlinks_and_directory_loops() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write_files(root, &["disc/song.mp3"]);
        symlink(root, root.join("disc/loop")).unwrap();
        symlink(root.join("disc/song.mp3"), root.join("alias.mp3")).unwrap();
        let tree = scan_folder(root).unwrap();
        assert_eq!(tree.track_count(), 1);
        assert_eq!(tree.children.len(), 1);
        assert!(tree.children[0].children.is_empty());
    }
}
