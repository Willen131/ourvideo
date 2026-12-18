use crate::{
    engine::advance,
    mutation::{ProtectedAssets, invalid, layer_positions, protected},
    *,
};
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::{collections::HashMap, sync::Arc};

pub(crate) struct SwapIndex {
    positions: HashMap<String, HashMap<String, usize>>,
    owners: ProtectedAssets,
}

type Swap = (String, String, HotSwapMedia);
#[derive(Clone)]
pub struct HotSwapMailbox {
    tx: Sender<Swap>,
    rx: Receiver<Swap>,
}
impl Default for HotSwapMailbox {
    fn default() -> Self {
        Self::new()
    }
}
impl HotSwapMailbox {
    pub fn new() -> Self {
        let (tx, rx) = unbounded();
        Self { tx, rx }
    }
    pub fn enqueue(
        &self,
        comp_id: impl Into<String>,
        layer_id: impl Into<String>,
        media: HotSwapMedia,
    ) -> Result<()> {
        self.tx
            .send((comp_id.into(), layer_id.into(), media))
            .map_err(|_| OurVideoError::Baker("mailbox closed".into()))
    }
    /// Only process the backlog present at the start of this frame.
    pub fn apply_at_frame_boundary(&self, engine: &mut SyncEngine) -> Vec<Result<MutationReceipt>> {
        self.rx
            .try_iter()
            .take(self.rx.len())
            .map(|(c, l, m)| engine.hot_swap_layer_media(&c, &l, m))
            .collect()
    }
}
impl SyncEngine {
    pub(crate) fn validate_hot_swap(
        &self,
        cid: &str,
        id: &str,
        media: &HotSwapMedia,
    ) -> Result<usize> {
        let epoch = self.mutation_epoch();
        if let Some(expected) = media.expected_epoch {
            if expected != epoch {
                return Err(OurVideoError::EpochConflict {
                    expected,
                    actual: epoch,
                });
            }
        }
        let asset = &media.asset;
        if asset.id.is_empty()
            || media.content_hash.is_empty()
            || asset
                .content_hash
                .as_ref()
                .is_some_and(|h| h != &media.content_hash)
        {
            return Err(invalid("inconsistent baked media"));
        }
        let comp = self
            .scene
            .compositions
            .get(cid)
            .ok_or_else(|| OurVideoError::NotFound(cid.into()))?;
        let index = self.swaps.get_or_init(|| SwapIndex {
            positions: self.scene.compositions.iter()
                .map(|(cid, comp)| (cid.clone(), layer_positions(comp)))
                .collect(),
            owners: ProtectedAssets::from_scene(&self.scene),
        });
        let position = *index.positions[cid].get(id)
            .ok_or_else(|| OurVideoError::NotFound(id.into()))?;
        let layer = &comp.layers[position];
        if layer.locked
            || layer.is_property_human_locked("asset_id")
            || layer.is_property_human_locked("smart_precomp.baked_asset_id")
        {
            return Err(OurVideoError::HumanLocked {
                layer_id: id.into(),
                property_path: if layer.is_property_human_locked("smart_precomp.baked_asset_id") {
                    "smart_precomp.baked_asset_id".into()
                } else {
                    "asset_id".into()
                },
            });
        }
        let hash = debounce::hash(layer)
            .filter(|h| !h.is_empty())
            .ok_or_else(|| invalid("hot swap requires a generator with a content hash"))?;
        if hash != media.content_hash {
            return Err(OurVideoError::Baker("obsolete bake".into()));
        }
        if self.scene.assets.contains_key(&asset.id)
            && let Some((owner, path)) = index.owners.protected_asset_ref(&asset.id, Some((cid, id)))
        {
            return Err(OurVideoError::HumanLocked {
                layer_id: owner.into(),
                property_path: path.into(),
            });
        }
        if epoch == u64::MAX {
            return Err(invalid("epoch exhausted"));
        }
        Ok(position)
    }

    pub fn hot_swap_layer_media(
        &mut self,
        cid: &str,
        id: &str,
        media: HotSwapMedia,
    ) -> Result<MutationReceipt> {
        // The scene may have changed since the TCP request was queued.
        let position = self.validate_hot_swap(cid, id, &media)?;
        let mut asset = media.asset;
        let scene = Arc::make_mut(&mut self.scene);
        let layer = &mut scene.compositions.get_mut(cid).unwrap().layers[position];
        if protected(layer) {
            // Editing a protected owner's references invalidates the reverse index.
            self.swaps.take();
        }
        layer.asset_id = Some(asset.id.clone());
        layer.handle_before = media.handle_before;
        layer.handle_after = media.handle_after;
        if let Some(spec) = &mut layer.smart_precomp {
            spec.baked_asset_id = Some(asset.id.clone());
            spec.handle_before = media.handle_before;
            spec.handle_after = media.handle_after;
        }
        asset.content_hash = Some(media.content_hash);
        asset.handle_before = media.handle_before;
        asset.handle_after = media.handle_after;
        scene.assets.insert(asset.id.clone(), asset);
        advance(scene, MutationOrigin::Baker)?;
        self.scheduler.cancel(cid, id);
        Ok(MutationReceipt {
            epoch: scene.mutation_epoch,
            origin: scene.last_origin,
            applied: true,
            skipped_human_locks: vec![],
            dirty_generator_layers: vec![],
        })
    }
}
