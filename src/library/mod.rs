// ------------------------------------------------------------
// Module: library
// Purpose: Track metadata, playlist files, and folder scanning.
// ------------------------------------------------------------

mod folders;
mod playlist;
mod track;

pub use folders::{FolderNode, FolderOrder, folder_batch, is_in_folder, path_key, scan_folder};
pub use playlist::{PlaylistEntry, delete, list, load, rename, replace_path, sanitize_name, save};
pub use track::Track;
