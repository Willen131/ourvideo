use super::*;
use std::{
    collections::HashSet,
    io::{Cursor, Read},
    path::PathBuf,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
const JSON_LIMIT: u64 = 16 << 20;
const ARCHIVE_LIMIT: u64 = 256 << 20;

pub(crate) struct Archive {
    zip: ZipArchive<fs::File>,
    remaining: u64,
}

impl Archive {
    fn extract(&mut self, name: &str, limit: u64, out: &mut impl Write) -> Result<()> {
        safe_name(name)?;
        let entry = self.zip.by_name(name).map_err(error)?;
        let limit = limit.min(self.remaining);
        // ZIP sizes are untrusted. Count actual output, including repeated references.
        let written = std::io::copy(&mut entry.take(limit + 1), out)?;
        if written > limit {
            return Err(error("zip entry exceeds size cap"));
        }
        self.remaining -= written;
        Ok(())
    }
}

pub(crate) fn member(zip: &mut ZipWriter<&mut fs::File>, name: &str, data: &[u8]) -> Result<()> {
    zip.start_file(
        name,
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
    )
    .map_err(error)?;
    zip.write_all(data)?;
    Ok(())
}
fn safe_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.contains(['\\', ':', '\0'])
        || name.starts_with('/')
        || name
            .split('/')
            .any(|p| p == ".." || p.ends_with(['.', ' ']))
    {
        return Err(OurVideoError::PathViolation(name.into()));
    }
    confine_path(Path::new("."), Path::new(name))?;
    Ok(())
}
pub(crate) fn open_zip(path: &Path) -> Result<Archive> {
    let mut z = ZipArchive::new(fs::File::open(path)?).map_err(error)?;
    let mut names = HashSet::new();
    if z.len() > 10000 {
        return Err(error("too many ZIP members"));
    }
    for i in 0..z.len() {
        let entry = z.by_index(i).map_err(error)?;
        safe_name(entry.name())?;
        if entry.is_symlink() || !names.insert(entry.name().to_lowercase()) {
            return Err(error("invalid ZIP member"));
        }
    }
    Ok(Archive {
        zip: z,
        remaining: ARCHIVE_LIMIT,
    })
}
pub(crate) fn read_json(z: &mut Archive, name: &str) -> Result<V> {
    let mut data = Vec::new();
    z.extract(name, JSON_LIMIT, &mut data)?;
    parse_json(&data)
}
pub fn export_ecproj(scene: &SceneIr, path: impl AsRef<Path>) -> Result<()> {
    save_ovproj(scene, path)
}
pub fn import_ecproj(path: impl AsRef<Path>) -> Result<SceneIr> {
    let path = path.as_ref();
    let mut magic = [0; 2];
    fs::File::open(path)?.read_exact(&mut magic)?;
    if magic == *b"PK" {
        return import_ectemplate(path);
    }
    let mut data: V = parse_json(&fs::read(path)?)?;
    if data.get("scene").is_some() {
        data = data["scene"].take()
    }
    decode_scene(data)
}
pub fn export_ectemplate(scene: &SceneIr, path: impl AsRef<Path>) -> Result<()> {
    export_ectemplate_with_poster(scene, path, None)
}
pub fn export_ectemplate_with_poster(
    scene: &SceneIr,
    path: impl AsRef<Path>,
    poster: Option<&[u8]>,
) -> Result<()> {
    checked(scene)?;
    let mut png = Cursor::new(Vec::new());
    if poster.is_none() {
        let comp = scene.active_comp()?;
        let color = comp.background_rgba.map(|c| (c * 255.).round() as u8);
        let h = (180. * comp.height as f64 / comp.width as f64).clamp(1., 720.) as u32;
        image::RgbaImage::from_pixel(180, h, image::Rgba(color))
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(error)?;
    }
    atomic(path.as_ref(), |f| {
        let mut z = ZipWriter::new(f);
        let mut project = scene.clone();
        let mut media = json!({});
        for (i, (id, asset)) in project.assets.iter_mut().enumerate() {
            let src = Path::new(&asset.path);
            let ext = extension(src);
            let dest = format!("media/{i}.{ext}");
            let mut input = fs::File::open(src)?;
            z.start_file(
                &dest,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .map_err(error)?;
            std::io::copy(&mut input, &mut z)?;
            media[id] = json!(dest);
            asset.path = dest;
        }
        member(&mut z, "project.ecproj", &serde_json::to_vec(&project)?)?;
        member(
            &mut z,
            "controls.json",
            &serde_json::to_vec(&scene.essential_controls)?,
        )?;
        member(&mut z, "poster.png", poster.unwrap_or(png.get_ref()))?;
        member(
            &mut z,
            "manifest.json",
            &serde_json::to_vec(
                &json!({"version":1,"project":"project.ecproj","controls":"controls.json","media":media,"poster":"poster.png"}),
            )?,
        )?;
        z.finish().map_err(error)?;
        Ok(())
    })
}
fn extension(path: &Path) -> &str {
    path.extension()
        .and_then(|s| s.to_str())
        .filter(|s| s.len() <= 12 && !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or("bin")
}
pub(crate) fn cache_root() -> PathBuf {
    std::env::var_os("OURVIDEO_CACHE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../_cache"))
}
pub fn import_ectemplate(path: impl AsRef<Path>) -> Result<SceneIr> {
    let mut z = open_zip(path.as_ref())?;
    let m = read_json(&mut z, "manifest.json")?;
    for field in ["project", "controls", "poster"] {
        if let Some(n) = m[field].as_str() {
            safe_name(n)?;
        }
    }
    let mut scene = decode_scene(read_json(
        &mut z,
        m["project"].as_str().unwrap_or("project.ecproj"),
    )?)?;
    if let Some(name) = m["controls"].as_str() {
        scene.essential_controls = serde_json::from_value(read_json(&mut z, name)?)?
    }
    for a in scene.assets.values() {
        safe_name(&a.path)?;
    }
    checked(&scene)?;
    if scene.assets.is_empty() {
        return Ok(scene);
    }
    let root = cache_root().join("templates");
    fs::create_dir_all(&root)?;
    let dir = root.join(generate_random_hex_token(16));
    fs::create_dir(&dir)?;
    let result = (|| {
        for (i, a) in scene.assets.values_mut().enumerate() {
            let dest = confine_path(
                &dir,
                Path::new(&format!("{i}.{}", extension(Path::new(&a.path)))),
            )?;
            z.extract(&a.path, ARCHIVE_LIMIT, &mut fs::File::create_new(&dest)?)?;
            a.path = dest.to_string_lossy().into_owned();
        }
        Ok(scene)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(dir);
    }
    result
}

#[test]
fn extraction_budget_counts_repeated_members() {
    let path = cache_root().join(generate_random_hex_token(16));
    fs::create_dir_all(cache_root()).unwrap();
    {
        let mut file = fs::File::create_new(&path).unwrap();
        let mut zip = ZipWriter::new(&mut file);
        member(&mut zip, "media.bin", b"abc").unwrap();
        zip.finish().unwrap();
    }
    let mut archive = open_zip(&path).unwrap();
    archive.remaining = 6;
    for _ in 0..2 {
        archive.extract("media.bin", 3, &mut std::io::sink()).unwrap();
    }
    let mut output = Vec::new();
    assert!(matches!(
        archive.extract("media.bin", 3, &mut output),
        Err(OurVideoError::Interchange(message)) if message == "zip entry exceeds size cap"
    ));
    assert_eq!(output, b"a");
    drop(archive);
    fs::remove_file(path).unwrap();
}
