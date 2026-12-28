use super::{Progress, client, send};
use crate::library::{FolderOrder, folder_batch, scan_folder};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::Ordering;

pub(super) fn folder(url: &str, folder: &Path, p: &Progress) -> Result<String, String> {
    let tree = scan_folder(folder).map_err(|e| e.to_string())?;
    let files = folder_batch(&[&tree], FolderOrder::InOrder);
    let client = client()?;
    let endpoint = format!("{url}/api/v1/uploads");
    let parent = folder.parent().unwrap_or(folder);
    p.total.store(files.len(), Ordering::Relaxed);
    let mut buffer = vec![0u8; 2 * 1024 * 1024];
    for (index, file) in files.iter().enumerate() {
        let path = file
            .strip_prefix(parent)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .replace('\\', "/");
        let mut handle = std::fs::File::open(file).map_err(|e| e.to_string())?;
        let mut digest = Sha256::new();
        let total = loop {
            if p.cancel.load(Ordering::Relaxed) {
                return Ok("Upload canceled. Select the same folder to resume.".into());
            }
            let n = handle.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break handle.stream_position().map_err(|e| e.to_string())?;
            }
            digest.update(&buffer[..n]);
        };
        if total == 0 {
            continue;
        }
        let hash = format!("{:x}", digest.finalize());
        let start = send(
            client
                .post(&endpoint)
                .json(&json!({"hash":hash,"path":path,"total":total})),
        )?;
        let mut offset = start["offset"].as_u64().ok_or("Missing upload offset")?;
        handle
            .seek(SeekFrom::Start(offset))
            .map_err(|e| e.to_string())?;
        while offset < total {
            if p.cancel.load(Ordering::Relaxed) {
                return Ok("Upload canceled. Select the same folder to resume.".into());
            }
            let n = handle.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                return Err("File changed during upload".into());
            }
            let chunk = reqwest::Url::parse_with_params(
                &endpoint,
                [
                    ("hash", hash.as_str()),
                    ("path", path.as_str()),
                    ("total", &total.to_string()),
                    ("offset", &offset.to_string()),
                ],
            )
            .map_err(|e| e.to_string())?;
            let reply = send(client.put(chunk).body(buffer[..n].to_vec()))?;
            offset += n as u64;
            if reply["offset"].as_u64() != Some(offset) {
                return Err("Incomplete upload. Select this folder to resume.".into());
            }
            p.percent
                .store((offset * 100 / total) as usize, Ordering::Relaxed);
        }
        p.files.store(index + 1, Ordering::Relaxed);
    }
    Ok(format!("{} tracks available on the server.", files.len()))
}
