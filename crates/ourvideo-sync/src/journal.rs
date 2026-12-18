use ourvideo_core::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    path::Path,
    time::SystemTime,
};

// The journal is append-only except for an incomplete crash tail. Rebuild on
// restart, undo/redo, replacement or writes from another engine. Always check
// the stamp under the exclusive file lock, before accepting a new batch ID.
#[derive(Default)]
pub(crate) struct BatchIndex {
    stamp: Option<(u64, SystemTime, Option<SystemTime>)>,
    ids: HashSet<String>,
}

fn stamp(meta: fs::Metadata) -> Option<(u64, SystemTime, Option<SystemTime>)> {
    Some((meta.len(), meta.modified().ok()?, meta.created().ok()))
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Record {
    pub receipt: BatchReceipt,
    pub before: SceneIr,
    pub after: SceneIr,
}

pub(crate) fn lookup(path: &Path, id: &str) -> Result<Record> {
    let mut file = File::open(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => OurVideoError::NotFound(format!("batch {id}")),
        _ => err.into(),
    })?;
    file.lock_shared()?;
    let mut found = None;
    scan(&mut file, |receipt, bytes| {
        if receipt.batch_id == id {
            found = Some(serde_json::from_slice(bytes)?);
        }
        Ok(())
    })?;
    found.ok_or_else(|| OurVideoError::NotFound(format!("batch {id}")))
}

// A crash may leave the final record without its commit delimiter.
fn scan(file: &mut File, mut visit: impl FnMut(BatchReceipt, &[u8]) -> Result<()>) -> Result<()> {
    #[derive(Deserialize)]
    struct Header {
        receipt: BatchReceipt,
    }
    let mut reader = BufReader::new(file);
    let mut bytes = Vec::new();
    while reader.read_until(b'\n', &mut bytes)? != 0 {
        if bytes.last() != Some(&b'\n') {
            break;
        }
        let header: Header = serde_json::from_slice(&bytes)?;
        visit(header.receipt, &bytes)?;
        bytes.clear();
    }
    Ok(())
}

pub(crate) fn append(
    path: &Path,
    receipt: &BatchReceipt,
    before: &SceneIr,
    after: &SceneIr,
    mut initial: Option<&mut BatchIndex>,
) -> Result<()> {
    #[derive(Serialize)]
    struct Entry<'a> {
        receipt: &'a BatchReceipt,
        before: &'a SceneIr,
        after: &'a SceneIr,
    }
    let mut row = serde_json::to_vec(&Entry {
        receipt,
        before,
        after,
    })?;
    row.push(b'\n');
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut file = File::options()
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .open(path)?;
    file.lock()?;
    if let Some(index) = initial.as_deref_mut() {
        let current = stamp(file.metadata()?);
        if current.is_none() || index.stamp != current {
            index.stamp = None;
            index.ids.clear();
            scan(&mut file, |r, _| {
                index.ids.insert(r.batch_id);
                Ok(())
            })?;
            index.stamp = current;
        }
        if index.ids.contains(&receipt.batch_id) {
            return Err(OurVideoError::InvalidScene("duplicate batch id".into()));
        }
    }
    let mut end = file.seek(SeekFrom::End(0))?;
    // Only discard an incomplete tail, never overwrite committed lines.
    if end > 0 {
        use std::io::Read;
        let mut block = [0u8; 8192];
        let len = end;
        while end > 0 {
            let count = end.min(block.len() as u64) as usize;
            end -= count as u64;
            file.seek(SeekFrom::Start(end))?;
            file.read_exact(&mut block[..count])?;
            if let Some(i) = block[..count].iter().rposition(|&b| b == b'\n') {
                end += i as u64 + 1;
                break;
            }
        }
        if end < len {
            file.set_len(end)?;
        }
    }
    file.seek(SeekFrom::Start(end))?;
    if let Err(e) = file.write_all(&row).and_then(|_| file.sync_data()) {
        file.set_len(end)?;
        return Err(e.into());
    }
    if let Some(index) = initial {
        index.ids.insert(receipt.batch_id.clone());
        // Windows may defer updating last-write time until the handle closes.
        // A concurrent append after unlock invalidates this stamp by length.
        drop(file);
        index.stamp = fs::metadata(path).ok().and_then(stamp)
            .filter(|s| s.0 == end + row.len() as u64);
    }
    Ok(())
}
