use crate::*;
use std::collections::{HashMap, HashSet};

pub(crate) type Indices = HashMap<String, Index>;
pub(crate) struct Index {
    pub parents: Vec<Option<usize>>,
    pub mattes: Vec<Option<usize>>,
    tree: Option<Box<Intervals>>,
}

struct Intervals {
    split: i64,
    by_start: Vec<usize>,
    by_end: Vec<usize>,
    left: Option<Box<Self>>,
    right: Option<Box<Self>>,
}
impl Intervals {
    // Each interval lives at one node. At most half the starts can fall in
    // either subtree, even with many equal starts.
    fn build(layers: &[Layer], sorted: Vec<usize>) -> Option<Box<Self>> {
        let split = layers[*sorted.get(sorted.len() / 2)?].in_frame;
        let (mut left, mut right, mut by_start) = (Vec::new(), Vec::new(), Vec::new());
        for i in sorted {
            let l = &layers[i];
            if l.out_frame <= split {
                left.push(i);
            } else if l.in_frame > split {
                right.push(i);
            } else {
                by_start.push(i);
            }
        }
        let mut by_end = by_start.clone();
        by_end.sort_unstable_by_key(|&i| std::cmp::Reverse(layers[i].out_frame));
        Some(Box::new(Self {
            split,
            by_start,
            by_end,
            left: Self::build(layers, left),
            right: Self::build(layers, right),
        }))
    }
    fn query(&self, layers: &[Layer], f: i64, out: &mut Vec<usize>) {
        if f < self.split {
            out.extend(
                self.by_start
                    .iter()
                    .copied()
                    .take_while(|&i| layers[i].in_frame <= f),
            );
            if let Some(next) = &self.left {
                next.query(layers, f, out);
            }
        } else {
            out.extend(
                self.by_end
                    .iter()
                    .copied()
                    .take_while(|&i| layers[i].out_frame > f),
            );
            if let Some(next) = &self.right {
                next.query(layers, f, out);
            }
        }
    }
}

pub(crate) fn ids(c: &Composition) -> HashMap<&str, usize> {
    let mut ids = HashMap::with_capacity(c.layers.len());
    for (i, l) in c.layers.iter().enumerate() {
        ids.entry(l.id.as_str()).or_insert(i);
    }
    ids
}
impl Index {
    fn new(c: &Composition) -> Result<Self> {
        let ids = ids(c);
        let solo = c.layers.iter().any(|l| l.solo);
        let mut sources = HashSet::new();
        let mut parents = Vec::with_capacity(c.layers.len());
        let mut mattes = Vec::with_capacity(c.layers.len());
        for l in &c.layers {
            parents.push(l.parent_id.as_deref().and_then(|id| ids.get(id).copied()));
            let matte = l
                .track_matte
                .as_ref()
                .filter(|m| m.mode != TrackMatteMode::None)
                .and_then(|m| m.matte_layer_id.as_deref());
            if let Some(id) = matte {
                sources.insert(id);
            }
            mattes.push(matte.and_then(|id| ids.get(id).copied()));
        }
        let mut visible = Vec::new();
        for (i, l) in c.layers.iter().enumerate() {
            // Include suppressed and disabled sources in cycle validation.
            let mut j = i;
            for hop in 1..=32 {
                let Some(next) = mattes[j] else { break };
                if next == i || hop == 32 {
                    return Err(err("matte cycle or nesting limit"));
                }
                j = next;
            }
            if l.enabled
                && l.in_frame < l.out_frame
                && (!solo || l.solo)
                && !sources.contains(l.id.as_str())
                && l.kind != LayerKind::Null
            {
                visible.push(i);
            }
        }
        visible.sort_by_key(|&i| c.layers[i].in_frame);
        Ok(Self {
            parents,
            mattes,
            tree: Intervals::build(&c.layers, visible),
        })
    }
    pub fn active(&self, c: &Composition, frame: i64) -> Vec<usize> {
        let mut hits = Vec::new();
        if let Some(tree) = &self.tree {
            tree.query(&c.layers, frame, &mut hits);
        }
        // Restore stacking order in linear time with a fixed-width radix sort.
        if !hits.is_sorted() {
            let mut tmp = vec![0; hits.len()];
            for shift in (0..usize::BITS - c.layers.len().leading_zeros()).step_by(8) {
                let digit = |i: usize| (i >> shift) & 255;
                let mut counts = [0usize; 256];
                for &i in &hits {
                    counts[digit(i)] += 1;
                }
                let mut start = 0;
                for n in &mut counts {
                    let size = *n;
                    *n = start;
                    start += size;
                }
                for &i in &hits {
                    let pos = &mut counts[digit(i)];
                    tmp[*pos] = i;
                    *pos += 1;
                }
                std::mem::swap(&mut hits, &mut tmp);
            }
        }
        hits
    }
}

fn visit<'a>(
    scene: &'a SceneIr,
    id: &'a str,
    stack: &mut Vec<&'a str>,
    indices: &mut Indices,
    heights: &mut HashMap<&'a str, usize>,
) -> Result<usize> {
    if stack.contains(&id) || stack.len() >= 32 {
        return Err(err("precomp cycle or nesting limit"));
    }
    if let Some(&height) = heights.get(id) {
        if stack.len() + height > 32 {
            return Err(err("precomp cycle or nesting limit"));
        }
        return Ok(height);
    }
    stack.push(id);
    let c = &scene.compositions[id];
    indices.insert(id.to_owned(), Index::new(c)?);
    let mut height = 1;
    for layer in &c.layers {
        if layer.kind == LayerKind::Precomp {
            if let Some(child) = layer
                .precomp_id
                .as_deref()
                .filter(|id| scene.compositions.contains_key(*id))
            {
                height = height.max(1 + visit(scene, child, stack, indices, heights)?);
            }
        }
    }
    stack.pop();
    heights.insert(id, height);
    Ok(height)
}
impl RenderEngine {
    pub(crate) fn indices(&self, scene: &SceneIr, id: &str, key: u64) -> Result<Arc<Indices>> {
        let mut cached = self.indices.lock();
        if let Some((k, v)) = &*cached {
            if key == *k {
                return Ok(v.clone());
            }
        }
        let mut indices = Indices::new();
        visit(
            scene,
            id,
            &mut Vec::new(),
            &mut indices,
            &mut HashMap::new(),
        )?;
        let indices = Arc::new(indices);
        *cached = Some((key, indices.clone()));
        Ok(indices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn interval_query_preserves_order_and_half_open_ranges() {
        let mut scene = SceneIr::new_default("index");
        let c = scene.active_comp_mut().unwrap();
        c.layers = (0..600)
            .map(|i| {
                let mut l = Layer::new_solid(i.to_string(), "layer", [1.; 4], 100, 2, 2);
                l.in_frame = i * 77 % 89 - 14;
                l.out_frame = l.in_frame + i % 27;
                l.enabled = i % 7 != 0;
                l
            })
            .collect();
        let index = Index::new(c).unwrap();
        for f in -20..110 {
            let expected: Vec<_> = c
                .layers
                .iter()
                .enumerate()
                .filter_map(|(i, l)| l.is_active_at_frame(f).then_some(i))
                .collect();
            assert_eq!(index.active(c, f), expected);
        }
    }
}
