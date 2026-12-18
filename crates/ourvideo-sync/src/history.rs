use crate::{engine::advance, *};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[derive(Clone)]
pub(crate) struct Change {
    pub label: String,
    pub batch: Option<BatchReceipt>,
    pub before: Arc<SceneIr>,
    pub after: Arc<SceneIr>,
}
#[derive(Default)]
pub(crate) struct History {
    pub undo: VecDeque<Change>,
    pub redo: VecDeque<Change>,
}

impl SyncEngine {
    pub(crate) fn record_edit(&mut self, change: Change) {
        self.history.redo.clear();
        self.push_history(change, false);
    }
    fn push_history(&mut self, change: Change, redo: bool) {
        let limit = self.config.max_history;
        if limit == 0 {
            return;
        }
        let stack = if redo {
            &mut self.history.redo
        } else {
            &mut self.history.undo
        };
        if stack.len() == limit {
            stack.pop_front();
        }
        stack.push_back(change);
    }
    pub fn undo(&mut self) -> Result<UndoResult> {
        self.move_history(false)
    }
    pub fn redo(&mut self) -> Result<UndoResult> {
        self.move_history(true)
    }
    fn move_history(&mut self, redo: bool) -> Result<UndoResult> {
        let stack = if redo {
            &self.history.redo
        } else {
            &self.history.undo
        };
        let change = stack
            .back()
            .cloned()
            .ok_or_else(|| OurVideoError::NotFound("empty history".into()))?;
        self.restore(&change, redo)?;
        if redo {
            self.history.redo.pop_back();
        } else {
            self.history.undo.pop_back();
        }
        let label = change.label.clone();
        self.push_history(change, !redo);
        Ok(self.undo_result(label))
    }
    fn undo_result(&self, label: String) -> UndoResult {
        UndoResult {
            epoch: self.mutation_epoch(),
            label,
            remaining_undo: self.history.undo.len(),
            remaining_redo: self.history.redo.len(),
        }
    }
    fn restore(&mut self, change: &Change, redo: bool) -> Result<()> {
        let mut state = if redo {
            (*change.after).clone()
        } else {
            (*change.before).clone()
        };
        // A completed bake is not an editing operation. Keep it when undoing
        // an unrelated change, but never carry it across a generator revision.
        let expected = if redo { &change.before } else { &change.after };
        for (cid, comp) in &mut state.compositions {
            let Some(live) = self.scene.compositions.get(cid) else {
                continue;
            };
            let layers: HashMap<_, _> = live.layers.iter().map(|l| (&l.id, l)).collect();
            for target in &mut comp.layers {
                let Some(&current) = layers.get(&target.id) else {
                    continue;
                };
                let Some(id) = current.asset_id.as_ref() else {
                    continue;
                };
                let Some(asset) = self.scene.assets.get(id) else {
                    continue;
                };
                if asset.content_hash.is_none()
                    || expected.assets.get(id) != state.assets.get(id)
                    || debounce::hash(current) != debounce::hash(target)
                {
                    continue;
                }
                target.asset_id = Some(id.clone());
                target.handle_before = current.handle_before;
                target.handle_after = current.handle_after;
                if let (Some(new), Some(old)) = (&mut target.smart_precomp, &current.smart_precomp)
                {
                    new.baked_asset_id = old.baked_asset_id.clone();
                    new.handle_before = old.handle_before;
                    new.handle_after = old.handle_after;
                }
                state.assets.insert(id.clone(), asset.clone());
            }
        }
        state.mutation_epoch = self.mutation_epoch();
        advance(&mut state, MutationOrigin::System)?;
        state.validate()?;
        if let Some(mut receipt) = change.batch.clone() {
            receipt.rolled_back = !redo;
            journal::append(
                &self.config.journal_path,
                &receipt,
                &change.before,
                &change.after,
                false,
            )?;
        }
        self.install(Arc::new(state));
        Ok(())
    }
    fn record(&self, id: &str) -> Result<journal::Record> {
        let record = journal::lookup(&self.config.journal_path, id)?;
        if record.before.project_id != self.scene.project_id
            || record.after.project_id != self.scene.project_id
        {
            return Err(OurVideoError::InvalidScene(
                "batch belongs to another project".into(),
            ));
        }
        Ok(record)
    }
    /// Inspect durable batch status without changing the live scene.
    pub fn recover_batch(&self, id: &str) -> Result<BatchReceipt> {
        Ok(self.record(id)?.receipt)
    }
    pub fn rollback_batch(&mut self, id: &str) -> Result<UndoResult> {
        let record = self.record(id)?;
        let receipt = record.receipt;
        if receipt.rolled_back || receipt.applied_ops == 0 {
            return Ok(self.undo_result(receipt.label));
        }
        if self
            .history
            .undo
            .back()
            .and_then(|c| c.batch.as_ref())
            .is_some_and(|r| r.batch_id == id)
        {
            return self.undo();
        }
        // Recovery after restart is only safe at the recorded post-image.
        let mut after = record.after;
        // A redo restores the same document at a newer system epoch.
        after.mutation_epoch = self.mutation_epoch();
        after.last_origin = self.last_origin();
        if *self.scene != after
            || self.mutation_epoch() < receipt.post_epoch
            || !self.history.undo.is_empty()
        {
            return Err(OurVideoError::EpochConflict {
                expected: receipt.post_epoch,
                actual: self.mutation_epoch(),
            });
        }
        let change = Change {
            label: receipt.label.clone(),
            before: Arc::new(record.before),
            after: Arc::new(SceneIr {
                last_origin: receipt.origin,
                mutation_epoch: receipt.post_epoch,
                ..after
            }),
            batch: Some(receipt),
        };
        self.restore(&change, false)?;
        let label = change.label.clone();
        self.push_history(change, true);
        Ok(self.undo_result(label))
    }
}
