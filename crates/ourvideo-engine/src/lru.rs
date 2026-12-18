use std::{collections::HashMap, hash::Hash};

struct Entry<K, V> {
    older: Option<K>,
    newer: Option<K>,
    value: V,
}

/// Keys double as links so removing either end never shifts other entries.
pub(crate) struct Lru<K, V> {
    entries: HashMap<K, Entry<K, V>>,
    oldest: Option<K>,
    newest: Option<K>,
}
impl<K, V> Default for Lru<K, V> {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            oldest: None,
            newest: None,
        }
    }
}
impl<K: Copy + Eq + Hash, V> Lru<K, V> {
    pub fn keys(&self) -> impl Iterator<Item = K> + '_ {
        self.entries.keys().copied()
    }
    pub fn remove(&mut self, key: K) -> Option<V> {
        let Entry {
            older,
            newer,
            value,
        } = self.entries.remove(&key)?;
        if let Some(k) = older {
            self.entries.get_mut(&k).unwrap().newer = newer;
        } else {
            self.oldest = newer;
        }
        if let Some(k) = newer {
            self.entries.get_mut(&k).unwrap().older = older;
        } else {
            self.newest = older;
        }
        Some(value)
    }
    pub fn pop(&mut self) -> Option<(K, V)> {
        let k = self.oldest?;
        Some((k, self.remove(k)?))
    }
    pub fn push(&mut self, key: K, value: V) {
        debug_assert!(!self.entries.contains_key(&key));
        if let Some(k) = self.newest {
            self.entries.get_mut(&k).unwrap().newer = Some(key);
        } else {
            self.oldest = Some(key);
        }
        self.entries.insert(
            key,
            Entry {
                older: self.newest,
                newer: None,
                value,
            },
        );
        self.newest = Some(key);
    }
}
