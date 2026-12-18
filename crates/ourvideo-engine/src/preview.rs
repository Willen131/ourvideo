use crate::lru::Lru;
use crate::*;

#[derive(Default)]
struct Frames {
    entries: Lru<u64, Arc<FrameBuffer>>,
    bytes: usize,
}
/// One byte budget across all frame numbers. Contention is a cache miss.
pub(crate) struct Preview {
    frames: Mutex<Frames>,
    limit: usize,
}
impl Preview {
    pub(crate) fn bytes(&self) -> usize {
        self.frames.lock().bytes
    }
    pub fn new(limit: usize) -> Self {
        Self {
            frames: Mutex::default(),
            limit,
        }
    }
    pub fn get(&self, key: u64) -> Option<Arc<FrameBuffer>> {
        let mut cache = self.frames.try_lock()?;
        let f = cache.entries.remove(key)?;
        cache.entries.push(key, f.clone());
        Some(f)
    }
    pub fn put(&self, key: u64, f: Arc<FrameBuffer>) {
        let size = f.rgba8.capacity();
        if size > self.limit {
            return;
        }
        let Some(mut cache) = self.frames.try_lock() else {
            return;
        };
        if let Some(old) = cache.entries.remove(key) {
            cache.bytes -= old.rgba8.capacity();
        }
        while cache.bytes > self.limit - size {
            cache.bytes -= cache.entries.pop().unwrap().1.rgba8.capacity();
        }
        cache.bytes += size;
        cache.entries.push(key, f);
    }
    pub fn store_copy(&self, key: u64, f: &FrameBuffer) {
        let size = f.rgba8.len();
        if size > self.limit {
            return;
        }
        // Recycle the oldest allocation when the ring is full. Readers
        // holding that frame keep their immutable snapshot.
        let spare = self.frames.try_lock().and_then(|mut cache| {
            if cache.bytes <= self.limit - size {
                return None;
            }
            let (_, old) = cache.entries.pop()?;
            cache.bytes -= old.rgba8.capacity();
            (old.rgba8.capacity() == size).then_some(old)
        });
        if let Some(mut spare) = spare {
            if let Some(dst) = Arc::get_mut(&mut spare) {
                dst.width = f.width;
                dst.height = f.height;
                dst.alpha_mode = f.alpha_mode;
                dst.rgba8.clone_from(&f.rgba8);
                self.put(key, spare);
                return;
            }
        }
        self.put(key, Arc::new(f.clone()));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_lru_and_concurrent_reads() {
        let ring = Preview::new(8);
        let f = Arc::new(FrameBuffer::new_empty(1, 1));
        ring.put(1, f.clone());
        ring.put(2, f.clone());
        assert!(ring.get(1).is_some());
        ring.put(3, f.clone());
        assert!(ring.get(2).is_none());
        ring.put(4, Arc::new(FrameBuffer::new_empty(2, 2)));
        assert!(ring.get(4).is_none());
        std::thread::scope(|scope| {
            for t in 0..4 {
                let (r, f) = (&ring, &f);
                scope.spawn(move || {
                    for _ in 0..500 {
                        r.put(t, f.clone());
                        if let Some(v) = r.get(t) {
                            assert!(Arc::ptr_eq(&v, f))
                        }
                    }
                });
            }
        });
    }
}
