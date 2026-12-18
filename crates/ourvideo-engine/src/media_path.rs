use crate::*;

/// Resolve relative inputs against the configured roots in order. An explicitly
/// empty allowlist disables file inputs, including the default cache and temp.
fn roots() -> Vec<PathBuf> {
    match std::env::var_os("OURVIDEO_MEDIA_ROOTS") {
        Some(value) => std::env::split_paths(&value).collect(),
        None => {
            let mut roots = Vec::new();
            if let Some(root) = std::env::var_os("OURVIDEO_ROOT") {
                roots.push(PathBuf::from(root));
            }
            if let Ok(cwd) = std::env::current_dir() {
                roots.push(cwd);
            }
            roots.push(cache_dir());
            roots.push(std::env::temp_dir());
            roots
        }
    }
}

pub(crate) fn resolve(path: &Path) -> Result<PathBuf> {
    let resolved = within(path, &roots())?;
    std::fs::metadata(&resolved)?;
    Ok(resolved)
}

pub(crate) fn destination(path: &Path) -> Result<PathBuf> {
    // Exports retain their working-directory-relative semantics and may
    // target a new file. confine_path resolves the deepest existing parent.
    if path.as_os_str().is_empty() || is_unc_path(path) {
        return Err(OurVideoError::PathViolation(format!(
            "invalid export path: {}",
            path.display()
        )));
    }
    within(&std::path::absolute(path)?, &roots())
}

fn within(path: &Path, roots: &[PathBuf]) -> Result<PathBuf> {
    let rejected =
        || OurVideoError::PathViolation(format!("media path rejected: {}", path.display()));
    if is_unc_path(path) || path.as_os_str().is_empty() {
        return Err(rejected());
    }
    let mut missing = None;
    for root in roots {
        if root.as_os_str().is_empty() || is_unc_path(root) {
            continue;
        }
        if let Ok(resolved) = confine_path(root, path) {
            if resolved.exists() {
                return Ok(resolved);
            }
            missing.get_or_insert(resolved);
        }
    }
    missing.ok_or_else(rejected)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_files_inside_allowed_roots() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let roots = [root.clone()];
        for path in [
            r"\\host\share\test.cube",
            "//host/share/test.png",
            r"\\?\UNC\host\share\test.wav",
            "../ourvideo-core/Cargo.toml",
        ] {
            assert!(matches!(
                within(Path::new(path), &roots),
                Err(OurVideoError::PathViolation(_))
            ));
        }
        let file = root.join("Cargo.toml");
        assert!(within(&file, &[]).is_err());
        assert!(within(&file, &[root.join("src")]).is_err());
        assert_eq!(
            within(Path::new("Cargo.toml"), &roots).unwrap(),
            file.canonicalize().unwrap()
        );
    }
}
