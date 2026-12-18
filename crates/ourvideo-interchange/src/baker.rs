use super::*;
use crate::archive::cache_root;
use parking_lot::Mutex;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, LazyLock, Weak},
    time::Duration,
};

#[derive(Default)]
struct Lru {
    links: HashMap<String, (Option<String>, Option<String>, u64)>,
    oldest: Option<String>,
    newest: Option<String>,
    bytes: u64,
}
impl Lru {
    fn remove(&mut self, key: &str) -> Option<u64> {
        let (prev, next, size) = self.links.remove(key)?;
        if let Some(p) = &prev {
            self.links.get_mut(p)?.1 = next.clone()
        } else {
            self.oldest = next.clone()
        }
        if let Some(n) = &next {
            self.links.get_mut(n)?.0 = prev.clone()
        } else {
            self.newest = prev.clone()
        }
        self.bytes -= size;
        Some(size)
    }
    fn touch(&mut self, key: String, size: u64) {
        if self.newest.as_ref() == Some(&key) && self.links[&key].2 == size {
            return;
        }
        self.remove(&key);
        if let Some(p) = &self.newest {
            self.links.get_mut(p).unwrap().1 = Some(key.clone())
        } else {
            self.oldest = Some(key.clone())
        }
        self.links
            .insert(key.clone(), (self.newest.replace(key), None, size));
        self.bytes += size;
    }
}
// The client owns response descriptors only. Frame directories are owned and
// byte-accounted by the server; dangling descriptors are treated as misses.
struct Cache {
    dir: PathBuf,
    max: u64,
    lru: Lru,
}
impl Cache {
    fn open(dir: PathBuf, max: u64) -> Result<Self> {
        let mut cache = Self {
            dir,
            max,
            lru: Lru::default(),
        };
        let files = match fs::read_dir(&cache.dir) {
            Ok(files) => files,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(cache),
            Err(e) => return Err(e.into()),
        };
        // Reconstruct order once on startup. Eviction always follows the head link.
        let mut records = vec![];
        for entry in files {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.len() == 64 && name.bytes().all(|b| b.is_ascii_hexdigit())
                && entry.file_type()?.is_file()
            {
                let meta = entry.metadata()?;
                if meta.len() == 0 || meta.len() > max {
                    fs::remove_file(entry.path())?;
                } else {
                    records.push((meta.modified().ok(), name, meta.len()));
                }
            }
        }
        records.sort_unstable();
        for (_, name, len) in records {
            cache.trim(max - len)?;
            cache.lru.touch(name, len);
        }
        Ok(cache)
    }
    fn evict(&mut self, key: &str) -> Result<()> {
        if let Err(e) = fs::remove_file(self.dir.join(key))
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.into());
        }
        self.lru.remove(key);
        Ok(())
    }
    fn trim(&mut self, limit: u64) -> Result<()> {
        while self.lru.bytes > limit {
            let key = self.lru.oldest.clone().expect("nonempty LRU");
            self.evict(&key)?;
        }
        Ok(())
    }
    fn get(&mut self, key: &str) -> Result<Option<BakeResponse>> {
        let Some(&(_, _, size)) = self.lru.links.get(key) else {
            return Ok(None);
        };
        let path = self.dir.join(key);
        let response = match fs::read(&path) {
            Ok(bytes) if bytes.len() as u64 == size => {
                serde_json::from_slice::<BakeResponse>(&bytes).ok()
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => None,
        };
        let Some(mut r) = response.filter(|r| {
            Path::new(&r.manifest_path).is_file() && Path::new(&r.frame_dir).is_dir()
        }) else {
            self.evict(key)?;
            return Ok(None);
        };
        self.lru.touch(key.into(), size);
        if let Ok(file) = fs::File::options().write(true).open(path) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
        r.cache_hit = true;
        Ok(Some(r))
    }
    fn put(&mut self, key: String, r: &BakeResponse) -> Result<()> {
        let bytes = serde_json::to_vec(r)?;
        let size = bytes.len() as u64;
        if self.lru.links.contains_key(&key) {
            self.evict(&key)?;
        }
        if size > self.max {
            return Ok(());
        }
        self.trim(self.max - size)?;
        fs::create_dir_all(&self.dir)?;
        atomic(&self.dir.join(&key), |f| Ok(f.write_all(&bytes)?))?;
        self.lru.touch(key, size);
        Ok(())
    }
}
// Clients using the same directory must share a single byte counter and LRU.
type SharedCache = Arc<Mutex<Cache>>;
static CACHES: LazyLock<Mutex<HashMap<PathBuf, Weak<Mutex<Cache>>>>> =
    LazyLock::new(Mutex::default);

fn shared_cache(dir: PathBuf, max: u64) -> Result<SharedCache> {
    let mut caches = CACHES.lock();
    if let Some(cache) = caches.get(&dir).and_then(Weak::upgrade) {
        let mut state = cache.lock();
        state.trim(max)?;
        state.max = max;
        drop(state);
        return Ok(cache);
    }
    let cache = Arc::new(Mutex::new(Cache::open(dir.clone(), max)?));
    caches.insert(dir, Arc::downgrade(&cache));
    Ok(cache)
}

pub struct BakerClient {
    base: String,
    agent: ureq::Agent,
    cache: Result<SharedCache>,
}
impl Drop for BakerClient {
    fn drop(&mut self) {
        if let Ok(cache) = &self.cache {
            let mut caches = CACHES.lock();
            if Arc::strong_count(cache) == 1 {
                caches.remove(&cache.lock().dir);
            }
        }
    }
}
impl Default for BakerClient {
    fn default() -> Self {
        Self::new(
            std::env::var("OURVIDEO_BAKER_PORT")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(DEFAULT_BAKER_PORT),
        )
    }
}
impl BakerClient {
    pub fn new(port: u16) -> Self {
        let max = std::env::var("OURVIDEO_BAKER_MAX_CACHE_BYTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(2u64 << 30);
        Self {
            base: format!("http://127.0.0.1:{port}/v1/"),
            agent: ureq::AgentBuilder::new()
                .redirects(0)
                .timeout_connect(Duration::from_secs(3))
                .timeout_read(Duration::from_secs(600))
                .build(),
            cache: shared_cache(
                cache_root().join("baker-client").join(port.to_string()),
                max,
            ),
        }
    }
    fn cache(&self) -> Result<parking_lot::MutexGuard<'_, Cache>> {
        Ok(self.cache.as_ref().map_err(error)?.lock())
    }
    fn call<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        endpoint: &str,
        data: Option<V>,
    ) -> Result<T> {
        let req = self
            .agent
            .request(method, &format!("{}{endpoint}", self.base));
        let res = match data {
            Some(v) => req.send_json(v),
            None => req.call(),
        }
        .map_err(|e| {
            OurVideoError::Baker(match e {
                ureq::Error::Status(code, r) => {
                    format!("{code} {}", r.into_string().unwrap_or_default())
                }
                e => e.to_string(),
            })
        })?;
        Ok(res.into_json()?)
    }
    pub fn health(&self) -> Result<V> {
        self.call("GET", "health", None)
    }
    pub fn registry(&self) -> Result<V> {
        self.call("GET", "registry", None)
    }
    pub fn prewarm(&self) -> Result<V> {
        self.call("POST", "prewarm", None)
    }
    pub fn shutdown(&self) -> Result<V> {
        self.call("POST", "shutdown", None)
    }
    pub fn evict_cache(&self) -> Result<V> {
        self.cache()?.trim(0)?;
        self.call("DELETE", "cache", None)
    }
    pub fn bake(&self, request: impl std::borrow::Borrow<BakeRequest>) -> Result<BakeResponse> {
        let request = request.borrow();
        let data = serde_json::to_value(request)?;
        let key = hex::encode(Sha256::digest(serde_json::to_vec(&data)?));
        if request.source_path.is_none()
            && let Some(r) = self.cache()?.get(&key)?
        {
            return Ok(r);
        }
        let r: BakeResponse = self.call("POST", "bake", Some(data))?;
        if !r.ok
            || r.alpha_mode != "premultiplied"
            || r.handle_before != request.handle_before
            || r.handle_after != request.handle_after
            || i64::from(r.total_frames) - i64::from(r.handle_before) - i64::from(r.handle_after)
                != request.duration_frames
        {
            return Err(OurVideoError::Baker("invalid response".into()));
        }
        if request.source_path.is_none() {
            self.cache()?.put(key, &r)?
        }
        Ok(r)
    }
}

#[test]
fn lru_recency() {
    let mut l = Lru::default();
    for k in ["a", "b", "c", "a"] {
        l.touch(k.into(), 5)
    }
    assert_eq!(l.oldest.as_deref(), Some("b"));
    assert_eq!(l.bytes, 15);
    for k in ["b", "c", "a"] {
        assert_eq!(l.remove(k), Some(5))
    }
    assert_eq!(l.bytes, 0);
    assert!(l.oldest.is_none() && l.newest.is_none());
}

#[test]
fn descriptor_cache_enforces_capacity_and_discards_stale_entries() -> Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(generate_random_hex_token(12));
    fs::create_dir(&dir)?;
    let manifest = dir.join("manifest.json");
    fs::write(&manifest, "{}")?;
    let mut response: BakeResponse = serde_json::from_value(json!({
        "ok":true, "contentHash":"hash", "cacheHit":false, "alphaMode":"premultiplied",
        "format":"png_premult_seq", "totalFrames":1, "handleBefore":0, "handleAfter":0,
        "width":1, "height":1, "manifestPath":manifest, "frameDir":dir, "renderMs":0.0
    }))?;
    let size = serde_json::to_vec(&response)?.len() as u64;
    let [a, b, c] = ["a", "b", "c"].map(|k| k.repeat(64));
    let first = shared_cache(dir.clone(), size * 2)?;
    let second = shared_cache(dir.clone(), size * 2)?;
    first.lock().put(a.clone(), &response)?;
    second.lock().put(b.clone(), &response)?;
    assert!(first.lock().get(&a)?.unwrap().cache_hit);
    second.lock().put(c.clone(), &response)?;
    assert!(!dir.join(&b).exists());
    assert_eq!(first.lock().lru.bytes, size * 2);
    drop((first, second));
    let mut cache = Cache::open(dir.clone(), size)?;
    assert_eq!(cache.lru.bytes, size);
    let key = cache.lru.oldest.clone().unwrap();
    fs::remove_file(manifest)?;
    assert!(cache.get(&key)?.is_none());
    assert!(!dir.join(key).exists());
    assert_eq!(cache.lru.bytes, 0);
    response.content_hash.push('x');
    cache.put(a.clone(), &response)?;
    assert!(!dir.join(a).exists());
    fs::remove_dir(dir)?;
    Ok(())
}
