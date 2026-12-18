use crate::{
    history::{Change, History},
    mutation::Mutation,
    *,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq)]
pub struct SyncConfig {
    pub journal_path: PathBuf,
    pub checkpoint_dir: PathBuf,
    /// Maximum undo depth. Zero disables in-memory history, keeping durable batches.
    pub max_history: usize,
    pub max_checkpoints: usize,
    pub debounce: Duration,
}
impl SyncConfig {
    /// Use a separate directory for each project.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        Self {
            journal_path: dir.join("transactions.jsonl"),
            checkpoint_dir: dir.join("checkpoints"),
            max_history: 512,
            max_checkpoints: 5,
            debounce: Duration::from_millis(150),
        }
    }
}
impl Default for SyncConfig {
    fn default() -> Self {
        let base = std::env::var_os("OURVIDEO_CACHE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../_cache"));
        Self::new(base.join("sync"))
    }
}

pub struct SyncEngine {
    pub(crate) scene: Arc<SceneIr>,
    pub(crate) config: SyncConfig,
    pub(crate) history: History,
    journal_index: journal::BatchIndex,
    pub(crate) scheduler: BakeScheduler,
    pub(crate) swaps: OnceLock<hotswap::SwapIndex>,
}
pub(crate) fn advance(scene: &mut SceneIr, origin: CommandOrigin) -> Result<()> {
    scene.mutation_epoch = scene
        .mutation_epoch
        .checked_add(1)
        .ok_or_else(|| OurVideoError::InvalidScene("epoch exhausted".into()))?;
    scene.last_origin = origin;
    Ok(())
}

impl SyncEngine {
    pub fn new(scene: SceneIr, mut config: SyncConfig) -> Result<Self> {
        scene.validate()?;
        let default_config = SyncConfig::default();
        if config.checkpoint_dir == default_config.checkpoint_dir
            || config.journal_path == default_config.journal_path
        {
            let project = hmac_proof("ourvideo", "project", &scene.project_id, "");
            let scoped = SyncConfig::new(
                default_config
                    .checkpoint_dir
                    .parent()
                    .unwrap()
                    .join(project),
            );
            if config.checkpoint_dir == default_config.checkpoint_dir {
                config.checkpoint_dir = scoped.checkpoint_dir;
            }
            if config.journal_path == default_config.journal_path {
                config.journal_path = scoped.journal_path;
            }
        }
        Ok(Self {
            scene: Arc::new(scene),
            scheduler: BakeScheduler::new(config.debounce),
            swaps: OnceLock::new(),
            config,
            history: History::default(),
            journal_index: journal::BatchIndex::default(),
        })
    }
    pub fn config(&self) -> &SyncConfig {
        &self.config
    }
    pub fn scene(&self) -> &SceneIr {
        &self.scene
    }
    pub fn snapshot(&self) -> Arc<SceneIr> {
        self.scene.clone()
    }
    pub fn mutation_epoch(&self) -> u64 {
        self.scene.mutation_epoch
    }
    pub fn last_origin(&self) -> CommandOrigin {
        self.scene.last_origin
    }
    pub fn should_ignore_echo(&self, origin: CommandOrigin, epoch: u64) -> bool {
        epoch < self.mutation_epoch()
            || (epoch == self.mutation_epoch() && origin == self.last_origin())
    }
    pub fn drain_due_bakes(&mut self, now: Instant) -> Vec<BakeJob> {
        self.scheduler.drain_due(now)
    }
    pub fn apply_command(
        &mut self,
        origin: CommandOrigin,
        op: CommandOp,
    ) -> Result<MutationReceipt> {
        let r = self.commit(
            origin,
            CommandBatch {
                batch_id: String::new(),
                label: "Edit".into(),
                atomic: true,
                ops: vec![op],
            },
            false,
        )?;
        Ok(MutationReceipt {
            epoch: r.post_epoch,
            origin,
            applied: r.applied_ops > 0,
            skipped_human_locks: r.skipped_human_locks,
            dirty_generator_layers: r.dirty_generator_layers,
        })
    }
    pub fn apply_batch(
        &mut self,
        origin: CommandOrigin,
        batch: CommandBatch,
    ) -> Result<BatchReceipt> {
        if !batch.atomic || batch.batch_id.trim().is_empty() {
            return Err(OurVideoError::InvalidScene(
                "atomic batch and batchId required".into(),
            ));
        }
        self.commit(origin, batch, true)
    }
    fn commit(
        &mut self,
        origin: CommandOrigin,
        batch: CommandBatch,
        persist: bool,
    ) -> Result<BatchReceipt> {
        let mut next = (*self.scene).clone();
        let drag = !persist
            && origin == CommandOrigin::Gui
            && matches!(
                batch.ops.as_slice(),
                [CommandOp::SetScalarProperty { .. } | CommandOp::SetVec2Property { .. }]
            );
        let mut edits = Mutation::new(origin, batch.ops.len() > 1);
        let mut applied_ops = 0;
        for op in batch.ops {
            if edits.apply(&mut next, op)? {
                applied_ops += 1
            }
        }
        next.validate()?;
        if applied_ops > 0 {
            advance(&mut next, origin)?;
        }
        let receipt = BatchReceipt {
            batch_id: batch.batch_id,
            label: batch.label,
            pre_epoch: self.mutation_epoch(),
            post_epoch: next.mutation_epoch,
            origin,
            applied_ops,
            skipped_human_locks: edits.skipped,
            dirty_generator_layers: edits.dirty.into_iter().collect(),
            rolled_back: false,
        };
        if persist {
            journal::append(
                &self.config.journal_path,
                &receipt,
                &self.scene,
                &next,
                Some(&mut self.journal_index),
            )?;
        }
        if applied_ops > 0 {
            let after = Arc::new(next);
            self.record_edit(Change {
                label: receipt.label.clone(),
                batch: persist.then(|| receipt.clone()),
                before: self.scene.clone(),
                after: after.clone(),
            });
            if drag {
                self.replace_scene(after);
            } else {
                self.install(after);
            }
        }
        Ok(receipt)
    }
    pub(crate) fn install(&mut self, next: Arc<SceneIr>) {
        self.scheduler.reconcile(&self.scene, &next, Instant::now());
        self.replace_scene(next);
    }
    pub(crate) fn replace_scene(&mut self, next: Arc<SceneIr>) {
        self.swaps.take();
        self.scene = next;
    }

    /// Commit one validated GUI edit, retaining pending bakes for unchanged generators.
    pub fn edit_gui_scene<F>(&mut self, mutate: F) -> Result<u64>
    where
        F: FnOnce(&mut SceneIr) -> Result<()>,
    {
        let mut next = (*self.scene).clone();
        mutate(&mut next)?;
        next.validate()?;
        next.mutation_epoch = self.mutation_epoch();
        advance(&mut next, MutationOrigin::Gui)?;
        let after = Arc::new(next);
        self.record_edit(Change {
            label: "GUI Scene Edit".into(),
            batch: None,
            before: self.scene.clone(),
            after: after.clone(),
        });
        self.install(after);
        Ok(self.mutation_epoch())
    }

    /// Validated GUI-only non-generator layer edit (switches, keyframe drags, lock toggles)
    /// preserving undo history, monotonic epoch, and pending bake queue without removing/re-adding layers.
    pub fn edit_gui_layer(
        &mut self,
        cid: &str,
        id: &str,
        edit: impl FnOnce(&mut Layer),
    ) -> Result<()> {
        let mut next = (*self.scene).clone();
        let comp = next
            .compositions
            .get_mut(cid)
            .ok_or_else(|| OurVideoError::NotFound(format!("comp {cid}")))?;
        let index = comp.layers.iter().position(|l| l.id == id)
            .ok_or_else(|| OurVideoError::NotFound(format!("layer {id}")))?;
        let layer = &mut comp.layers[index];
        let prev = &self.scene.compositions[cid].layers[index];
        edit(layer);
        if layer.id != prev.id {
            return Err(OurVideoError::InvalidScene(
                "edit_gui_layer cannot rename layer id".into(),
            ));
        }
        if layer.smart_precomp != prev.smart_precomp || layer.text_spec != prev.text_spec {
            return Err(OurVideoError::InvalidScene(
                "edit_gui_layer is restricted to non-generator edits".into(),
            ));
        }
        layer.transform.anchor.sort_keyframes();
        layer.transform.position.sort_keyframes();
        layer.transform.scale.sort_keyframes();
        layer.transform.rotation.sort_keyframes();
        layer.transform.opacity.sort_keyframes();
        if layer == prev {
            return Ok(());
        }
        next.validate()?;
        advance(&mut next, CommandOrigin::Gui)?;
        let after = Arc::new(next);
        self.record_edit(Change {
            label: "GUI Layer Edit".into(),
            batch: None,
            before: self.scene.clone(),
            after: after.clone(),
        });
        // Identity and generator inputs were checked above. Pending jobs stay valid.
        self.replace_scene(after);
        Ok(())
    }
}
