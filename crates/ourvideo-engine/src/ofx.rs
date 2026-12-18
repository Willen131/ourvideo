use crate::*;
use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_void};
type H = *mut c_void;
#[repr(C)]
struct Desc {
    name: [u8; 128],
    label: [u8; 128],
    kind: i32,
    default: [f64; 4],
    min: [f64; 4],
    max: [f64; 4],
}
#[repr(C)]
struct Info {
    abi: u32,
    id: [u8; 128],
    label: [u8; 128],
    major: u32,
    minor: u32,
    count: u32,
    params: [Desc; 64],
}
#[repr(C)]
struct Value {
    name: [u8; 128],
    kind: i32,
    v: [f64; 4],
}
#[repr(C)]
struct Image {
    w: u32,
    h: u32,
    stride: u32,
    data: *mut f32,
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct OfxParamInfo {
    pub name: String,
    pub label: String,
    pub param_type: i32,
    pub default_val: [f64; 4],
    pub min_val: [f64; 4],
    pub max_val: [f64; 4],
}
#[derive(Clone, Debug, serde::Serialize)]
pub struct OfxPluginInfo {
    pub plugin_id: String,
    pub label: String,
    pub major_version: u32,
    pub minor_version: u32,
    pub params: Vec<OfxParamInfo>,
}
/// Only load trusted native filters. The host checks ABI and buffers, but DLLs run in-process.
pub struct OfxHostBridge {
    host: H,
    plugins: BTreeMap<String, (H, OfxPluginInfo, PathBuf)>,
    destroy: unsafe extern "C" fn(H),
    unload: unsafe extern "C" fn(H, H) -> i32,
    load: unsafe extern "C" fn(H, *const c_char, u32, *mut H, *mut Info) -> i32,
    render: unsafe extern "C" fn(H, H, f64, *const Value, u32, *const Image, *mut Image) -> i32,
    error: unsafe extern "C" fn(H) -> *const c_char,
    library: Library,
}
// The host serializes all actions. No image pointers survive a render call.
unsafe impl Send for OfxHostBridge {}
fn string(a: &[u8]) -> Result<String> {
    CStr::from_bytes_until_nul(a)
        .ok()
        .and_then(|s| s.to_str().ok())
        .map(String::from)
        .ok_or_else(|| err("invalid OFX name"))
}
impl OfxHostBridge {
    pub fn new(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        let bad = |e: libloading::Error| err(e.to_string());
        unsafe {
            let lib = Library::new(path).map_err(bad)?;
            let create = *lib
                .get::<unsafe extern "C" fn() -> H>(b"ov_ofx_host_create")
                .map_err(bad)?;
            let mut b = Self {
                destroy: *lib.get(b"ov_ofx_host_destroy").map_err(bad)?,
                unload: *lib.get(b"ov_ofx_unload_plugin").map_err(bad)?,
                load: *lib.get(b"ov_ofx_load_plugin").map_err(bad)?,
                render: *lib.get(b"ov_ofx_render_frame").map_err(bad)?,
                error: *lib.get(b"ov_ofx_last_error").map_err(bad)?,
                host: std::ptr::null_mut(),
                plugins: BTreeMap::new(),
                library: lib,
            };
            b.host = create();
            if b.host.is_null() {
                return Err(err("OFX host creation failed"));
            }
            Ok(b)
        }
    }
    fn check(&self, code: i32) -> Result<()> {
        if code == 0 {
            return Ok(());
        }
        let p = unsafe { (self.error)(self.host) };
        let message = if p.is_null() {
            "OpenFX failure".into()
        } else {
            unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
        };
        Err(OurVideoError::OpenFx { code, message })
    }
    fn unload_existing(&mut self, id: &str) -> Result<()> {
        if let Some(&(handle, _, _)) = self.plugins.get(id) {
            self.check(unsafe { (self.unload)(self.host, handle) })?;
            self.plugins.remove(id);
        }
        Ok(())
    }
    pub fn load_plugin(&mut self, path: &Path) -> Result<OfxPluginInfo> {
        let path = path.canonicalize()?;
        let c = CString::new(path.to_str().ok_or_else(|| err("OFX path encoding"))?)
            .map_err(|_| err("OFX path"))?;
        let mut h = std::ptr::null_mut();
        let mut i: Info = unsafe { std::mem::zeroed() };
        if let Some(id) = self
            .plugins
            .iter()
            .find_map(|(id, (_, _, file))| (file == &path).then(|| id.clone()))
        {
            self.unload_existing(&id)?;
        }
        // Another filename can expose the same plugin ID. Probe without
        // setHost/ActionLoad so the previous ActionUnload always happens first.
        if !self.plugins.is_empty() {
            type Probe = unsafe extern "C" fn(*const c_char, u32, *mut Info) -> i32;
            let probe = unsafe { self.library.get::<Probe>(b"ov_ofx_probe_plugin") }
                .map_err(|e| err(e.to_string()))?;
            self.check(unsafe { probe(c.as_ptr(), 0, &mut i) })?;
            self.unload_existing(&string(&i.id)?)?;
        }
        self.check(unsafe { (self.load)(self.host, c.as_ptr(), 0, &mut h, &mut i) })?;
        let info = (|| {
            if h.is_null() || i.abi != 1 || i.count > 64 {
                return Err(err("OFX descriptor bounds"));
            }
            Ok(OfxPluginInfo {
                plugin_id: string(&i.id)?,
                label: string(&i.label)?,
                major_version: i.major,
                minor_version: i.minor,
                params: i.params[..i.count as usize]
                    .iter()
                    .map(|d| {
                        Ok(OfxParamInfo {
                            name: string(&d.name)?,
                            label: string(&d.label)?,
                            param_type: d.kind,
                            default_val: d.default,
                            min_val: d.min,
                            max_val: d.max,
                        })
                    })
                    .collect::<Result<_>>()?,
            })
        })()
        .inspect_err(|_| unsafe {
            (self.unload)(self.host, h);
        })?;
        self.plugins
            .insert(info.plugin_id.clone(), (h, info.clone(), path));
        Ok(info)
    }
    pub fn render_frame(
        &mut self,
        id: &str,
        time: f64,
        params: &BTreeMap<String, serde_json::Value>,
        src: &FrameBuffer,
    ) -> Result<FrameBuffer> {
        let (h, info, _) = self
            .plugins
            .get(id)
            .ok_or_else(|| OurVideoError::NotFound(id.into()))?;
        let (w, hgt) = (src.width, src.height);
        if !time.is_finite()
            || src.alpha_mode != AlphaMode::Premultiplied
            || src.rgba8.len() != bytes(w, hgt)?
            || params.len() > 64
        {
            return Err(err("invalid OFX input"));
        }
        let mut values = Vec::new();
        for (k, v) in params {
            let d = info
                .params
                .iter()
                .find(|d| &d.name == k)
                .ok_or_else(|| err(format!("unknown OFX parameter {k}")))?;
            let mut a = Value {
                name: [0; 128],
                kind: d.param_type,
                v: d.default_val,
            };
            a.name[..k.len()].copy_from_slice(k.as_bytes());
            if d.param_type == 3 {
                for j in 0..4 {
                    a.v[j] = v[j].as_f64().ok_or_else(|| err("expected RGBA"))?
                }
            } else {
                a.v[0] = v
                    .as_f64()
                    .or_else(|| v.as_bool().map(|b| u8::from(b) as f64))
                    .ok_or_else(|| err("expected numeric OFX parameter"))?
            }
            values.push(a)
        }
        let mut input = src.to_rgba32f_premult();
        let mut output = vec![0.; input.len()];
        let view = |data| Image {
            w,
            h: hgt,
            stride: w * 4,
            data,
        };
        self.check(unsafe {
            (self.render)(
                self.host,
                *h,
                time,
                values.as_ptr(),
                values.len() as u32,
                &view(input.as_mut_ptr()),
                &mut view(output.as_mut_ptr()),
            )
        })?;
        if !output.iter().all(|x| x.is_finite()) {
            return Err(err("non-finite OFX output"));
        }
        Ok(FrameBuffer::from_rgba32f_premult(w, hgt, &output))
    }
}
impl Drop for OfxHostBridge {
    fn drop(&mut self) {
        unsafe {
            for (h, _, _) in self.plugins.values() {
                (self.unload)(self.host, *h);
            }
            (self.destroy)(self.host)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reload_by_path_and_id_keeps_filter_active() {
        let root = cache_dir().join("ofx");
        let path = root.join("ov_film_grain.ofx");
        let mut b = OfxHostBridge::new(&root.join("ourvideo_ofx_bridge.dll")).unwrap();
        let id = b.load_plugin(&path).unwrap().plugin_id;
        let src = FrameBuffer::from_solid(8, 8, [0.5, 0.5, 0.5, 1.]);
        let render = |b: &mut OfxHostBridge| {
            b.render_frame(&id, 0., &BTreeMap::new(), &src)
                .unwrap()
                .rgba8
        };
        let expected = render(&mut b);
        assert_ne!(expected, src.rgba8);
        b.load_plugin(&path).unwrap();
        assert_eq!(render(&mut b), expected);
        // The bridge rejects overlapping ActionLoad calls for one ID, even
        // when the same filter is loaded from a different DLL.
        let alias = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("reload-{}.ofx", generate_random_hex_token(8)));
        std::fs::copy(&path, &alias).unwrap();
        b.load_plugin(&alias).unwrap();
        assert_eq!(b.plugins.len(), 1);
        assert_eq!(render(&mut b), expected);
        drop(b);
        std::fs::remove_file(alias).unwrap();
    }
    #[test]
    fn bad_handles_alias_and_stride() {
        let root = cache_dir().join("ofx");
        let mut b = OfxHostBridge::new(&root.join("ourvideo_ofx_bridge.dll")).unwrap();
        let info = b.load_plugin(&root.join("ov_film_grain.ofx")).unwrap();
        let h = b.plugins[&info.plugin_id].0;
        let mut f = [0f32; 16];
        let mut g = [0f32; 16];
        let src = Image {
            w: 2,
            h: 2,
            stride: 8,
            data: f.as_mut_ptr(),
        };
        let mut dst = Image {
            w: 2,
            h: 2,
            stride: 8,
            data: f.as_mut_ptr(),
        };
        let run = |h, dst: &mut Image| unsafe {
            (b.render)(b.host, h, 0., std::ptr::null(), 0, &src, dst)
        };
        assert_eq!(run(h, &mut dst), -6);
        dst.data = g.as_mut_ptr();
        dst.stride = 7;
        assert_eq!(run(h, &mut dst), -6);
        dst.stride = 8;
        assert_eq!(run(std::ptr::null_mut(), &mut dst), -1);
        assert_eq!(run(std::ptr::dangling_mut::<u8>().cast(), &mut dst), -2);
        assert_eq!(run(h, &mut dst), 0);
    }
}
