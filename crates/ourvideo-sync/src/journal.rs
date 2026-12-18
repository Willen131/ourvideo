use ourvideo_core::*;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Seek, SeekFrom, Write},
    path::Path,
};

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
    find(&mut file, id)?.ok_or_else(|| OurVideoError::NotFound(format!("batch {id}")))
}

// A crash may leave the final record without its commit delimiter.
fn find(file: &mut File, id: &str) -> Result<Option<Record>> {
    #[derive(Deserialize)]
    struct Header {
        receipt: BatchReceipt,
    }
    let mut reader = BufReader::new(file);
    let mut bytes = Vec::new();
    let mut found = None;
    while reader.read_until(b'\n', &mut bytes)? != 0 {
        if bytes.last() != Some(&b'\n') {
            break;
        }
        let header: Header = serde_json::from_slice(&bytes)?;
        if header.receipt.batch_id == id {
            found = Some(serde_json::from_slice(&bytes)?);
        }
        bytes.clear();
    }
    Ok(found)
}

pub(crate) fn append(
    path: &Path,
    receipt: &BatchReceipt,
    before: &SceneIr,
    after: &SceneIr,
    initial: bool,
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
    if initial && find(&mut file, &receipt.batch_id)?.is_some() {
        return Err(OurVideoError::InvalidScene("duplicate batch id".into()));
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
    Ok(())
}
