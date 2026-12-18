use crate::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakeJob {
    pub comp_id: String,
    pub layer_id: String,
    pub content_hash: String,
}
#[derive(Debug)]
pub struct BakeScheduler {
    delay: Duration,
    jobs: BTreeMap<(String, String), (Instant, BakeJob)>,
}
pub(crate) fn hash(layer: &Layer) -> Option<String> {
    if let Some(spec) = &layer.smart_precomp {
        return Some(spec.content_hash.clone());
    }
    // Native TextSpec has no contentHash field. Keep its fingerprint in the bake job.
    layer.text_spec.as_ref().map(|text| {
        hmac_proof(
            "ourvideo",
            "text",
            "",
            &serde_json::to_string(text).expect("serializable text"),
        )
    })
}
impl BakeScheduler {
    pub fn new(delay: Duration) -> Self {
        Self {
            delay,
            jobs: BTreeMap::new(),
        }
    }
    pub fn schedule(&mut self, job: BakeJob, now: Instant) {
        self.jobs
            .insert((job.comp_id.clone(), job.layer_id.clone()), (now, job));
    }
    pub fn drain_due(&mut self, now: Instant) -> Vec<BakeJob> {
        self.jobs
            .extract_if(.., |_, (at, _)| {
                now.checked_duration_since(*at)
                    .is_some_and(|d| d >= self.delay)
            })
            .map(|(_, (_, job))| job)
            .collect()
    }
    pub(crate) fn cancel(&mut self, cid: &str, id: &str) {
        self.jobs.remove(&(cid.into(), id.into()));
    }
    pub(crate) fn reconcile(&mut self, old: &SceneIr, new: &SceneIr, now: Instant) {
        if !self.jobs.is_empty() {
            let live: HashSet<_> = new.compositions.iter()
                .flat_map(|(cid, comp)| comp.layers.iter().map(move |l| (cid, &l.id)))
                .collect();
            self.jobs.retain(|(cid, id), _| live.contains(&(cid, id)));
        }
        for (cid, comp) in &new.compositions {
            let previous: HashMap<_, _> = old
                .compositions
                .get(cid)
                .into_iter()
                .flat_map(|c| &c.layers)
                .map(|l| (&l.id, l))
                .collect();
            for layer in &comp.layers {
                let before = previous.get(&layer.id);
                if before.is_some_and(|l| {
                    l.smart_precomp == layer.smart_precomp && l.text_spec == layer.text_spec
                }) {
                    continue;
                }
                if let Some(content_hash) = hash(layer) {
                    if before.and_then(|l| hash(l)).as_ref() != Some(&content_hash) {
                        self.schedule(
                            BakeJob {
                                comp_id: cid.clone(),
                                layer_id: layer.id.clone(),
                                content_hash,
                            },
                            now,
                        );
                    }
                } else {
                    self.cancel(cid, &layer.id);
                }
            }
        }
    }
}
