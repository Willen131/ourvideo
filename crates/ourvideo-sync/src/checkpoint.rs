use crate::{OurVideoError, Result, SceneIr, SyncEngine};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};

fn list(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    if !dir.try_exists()? {
        return Ok(paths);
    }
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("autosave-")
            && name.ends_with(".ovproj.ckpt")
            && item.file_type()?.is_file()
        {
            paths.push(item.path());
        }
    }
    paths.sort_unstable();
    paths.reverse();
    Ok(paths)
}

impl SyncEngine {
    pub fn save_checkpoint(&self) -> Result<PathBuf> {
        let dir = &self.config.checkpoint_dir;
        fs::create_dir_all(dir)?;
        let id = uuid::Uuid::new_v4();
        let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S%9f");
        let target = dir.join(format!(
            "autosave-{:020}-{stamp}-{id}.ovproj.ckpt",
            self.mutation_epoch()
        ));
        let tmp = dir.join(format!(".{id}.tmp"));
        let mut file = File::create_new(&tmp)?;
        let result = (|| -> Result<()> {
            file.write_all(&serde_json::to_vec(self.scene())?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, &target)?;
            #[cfg(unix)]
            File::open(dir)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result?;
        for path in list(dir)?
            .into_iter()
            .skip(self.config.max_checkpoints.max(1))
        {
            fs::remove_file(path)?;
        }
        Ok(target)
    }
    pub fn recover_latest_checkpoint(dir: &Path) -> Result<Option<SceneIr>> {
        recover_latest_checkpoint(dir)
    }
}

pub fn recover_latest_checkpoint(dir: &Path) -> Result<Option<SceneIr>> {
    let mut corrupt = false;
    for path in list(dir)? {
        if let Ok(scene) = serde_json::from_slice::<SceneIr>(&fs::read(path)?) {
            if scene.validate().is_ok() {
                return Ok(Some(scene));
            }
        }
        corrupt = true;
    }
    if corrupt {
        return Err(OurVideoError::InvalidScene("no valid checkpoints".into()));
    }
    Ok(None)
}
