//! OurVideo file interchange and loopback alpha baker.
mod numbers;
use numbers::parse_json;
pub use ourvideo_core::*;
use serde_json::{Value as V, json};
use std::{fs, io::Write, path::Path, sync::OnceLock};

mod archive;
mod baker;
mod lottie;
mod otio;
pub use archive::{
    export_ecproj, export_ectemplate, export_ectemplate_with_poster, import_ecproj,
    import_ectemplate,
};
pub use baker::*;
pub use lottie::*;
pub use otio::*;

fn error(msg: impl ToString) -> OurVideoError {
    OurVideoError::Interchange(msg.to_string())
}

fn atomic(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let tmp = path.with_file_name(format!(".ourvideo-{}.tmp", generate_random_hex_token(12)));
    let mut file = fs::File::create_new(&tmp)?;
    let result = (|| {
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub(crate) fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}

// Only the keywords used by the bundled, frozen schema. The typed decoder also
// checks Rust numeric widths, enums, and the concrete text/shape definitions.
fn validate_node(v: &V, s: &V, root: &V) -> Result<()> {
    if let Some(r) = s["$ref"].as_str() {
        return validate_node(v, root.pointer(&r[1..]).ok_or_else(|| error(r))?, root);
    }
    let matches = |t: &V| match t.as_str() {
        Some("object") => v.is_object(),
        Some("array") => v.is_array(),
        Some("boolean") => v.is_boolean(),
        Some("number") => v.is_number(),
        Some("integer") => v.is_u64() || v.is_i64(),
        Some("string") => v.is_string(),
        Some("null") => v.is_null(),
        _ => false,
    };
    if (s.get("type").is_some() && !matches(&s["type"]) && !array(&s["type"]).iter().any(matches))
        || s.get("const").is_some_and(|c| c != v)
        || s.get("enum").is_some_and(|e| !array(e).contains(v))
        || v.as_f64().is_some_and(|n| {
            s["minimum"].as_f64().is_some_and(|x| n < x)
                || s["maximum"].as_f64().is_some_and(|x| n > x)
        })
        || v.as_str()
            .is_some_and(|t| t.len() < (s["minLength"].as_u64().unwrap_or(0) as usize))
    {
        return Err(error("scene schema constraint failed"));
    }
    if let Some(map) = v.as_object() {
        for k in array(&s["required"]).iter().filter_map(V::as_str) {
            if !map.contains_key(k) {
                return Err(error(format!("missing {k}")));
            }
        }
        for (k, x) in map {
            if let Some(spec) = s["properties"]
                .get(k)
                .or_else(|| s.get("additionalProperties").filter(|a| a.is_object()))
            {
                validate_node(x, spec, root).map_err(|e| error(format!("{k}: {e}")))?;
            }
        }
    }
    if let Some(a) = v.as_array() {
        if s["minItems"].as_u64().is_some_and(|n| n > a.len() as u64)
            || s["maxItems"].as_u64().is_some_and(|n| n < a.len() as u64)
        {
            return Err(error("invalid vector length"));
        }
        if let Some(items) = s.get("items") {
            for x in a {
                validate_node(x, items, root)?;
            }
        }
    }
    Ok(())
}

fn validate_json(v: &V) -> Result<()> {
    static SCHEMA: OnceLock<V> = OnceLock::new();
    let s = SCHEMA.get_or_init(|| {
        serde_json::from_str(include_str!("../../../contracts/scene.ir.schema.json"))
            .expect("bundled schema")
    });
    validate_node(v, s, s)
}
fn checked(scene: &SceneIr) -> Result<V> {
    scene.validate()?;
    let v = serde_json::to_value(scene)?;
    validate_json(&v)?;
    Ok(v)
}
fn decode_scene(v: V) -> Result<SceneIr> {
    validate_json(&v)?;
    let scene: SceneIr = serde_json::from_value(v)?;
    scene.validate()?;
    Ok(scene)
}
pub fn save_ovproj(scene: &SceneIr, path: impl AsRef<Path>) -> Result<()> {
    checked(scene)?;
    atomic(path.as_ref(), |f| {
        serde_json::to_writer_pretty(f, scene)?;
        Ok(())
    })
}
pub fn load_ovproj(path: impl AsRef<Path>) -> Result<SceneIr> {
    decode_scene(parse_json(&fs::read(path)?)?)
}

/// Half-open composition-frame window for the original bake. Keep this window
/// across repeated trims so the handles cannot grow with every edit.
pub fn trim_window(layer: &Layer) -> std::ops::Range<i64> {
    layer.in_frame.saturating_sub(layer.handle_before.into())
        ..layer.out_frame.saturating_add(layer.handle_after.into())
}
pub fn can_trim_without_rebake(layer: &Layer, start: i64, end: i64) -> bool {
    let bounds = trim_window(layer);
    start < end && start >= bounds.start && end <= bounds.end
}
