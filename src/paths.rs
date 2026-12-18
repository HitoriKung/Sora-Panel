//! Every path that comes from a customer goes through here. Windows has many ways to spell
//! one file (8.3 names, `a.php.`, `a.php::$DATA`, junctions), so names are checked first and
//! the canonical result must still sit inside the root.
use crate::error::{bad, E};
use std::path::{Component, Path, PathBuf};

const RESERVED: &[&str] = &["con", "prn", "aux", "nul", "conin$", "conout$", "clock$"];

pub fn valid_name(n: &str) -> bool {
    if n.is_empty() || n.len() > 200 || n == "." || n == ".." || n.chars().any(|c| (c as u32) < 32 || c == '/' || c == '\\') {
        return false;
    }
    cfg!(unix) || portable(n)
}
/// Not one of the names that mean something special to Windows. Account names always have to pass,
/// so that an account can move between servers.
pub fn portable(n: &str) -> bool {
    if n.ends_with('.') || n.ends_with(' ') {
        return false;
    }
    if n.chars().any(|c| "<>:\"|?*".contains(c)) {
        return false;
    }
    let stem = n.split('.').next().unwrap_or("").trim_end().to_lowercase();
    if RESERVED.contains(&stem.as_str()) {
        return false;
    }
    // com1..com9, lpt1..lpt9 and their superscript variants
    if let Some(rest) = stem.strip_prefix("com").or(stem.strip_prefix("lpt")) {
        if rest.chars().count() == 1 && rest.chars().all(|c| c.is_numeric()) {
            return false;
        }
    }
    true
}

/// Turn a user supplied path into a clean relative one, or refuse it.
pub fn clean(p: &str) -> Result<PathBuf, E> {
    let mut out = PathBuf::new();
    for part in p.split(['/', '\\']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if !valid_name(part) {
            return Err(bad(format!("Invalid path segment: {part}")));
        }
        out.push(part);
    }
    Ok(out)
}

/// Strip the `\\?\` prefix canonicalize() adds; PHP and other tools do not understand it.
pub fn plain(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(r) if !r.starts_with("UNC\\") => PathBuf::from(r),
        _ => p.to_path_buf(),
    }
}

/// Resolve an existing path inside `root`.
pub fn existing(root: &Path, rel: &str) -> Result<PathBuf, E> {
    let root = root.canonicalize().map_err(|_| bad("Folder does not exist"))?;
    let full = root.join(clean(rel)?).canonicalize().map_err(|_| crate::error::not_found("File or folder not found"))?;
    if !full.starts_with(&root) {
        return Err(bad("Path is outside of the account folder"));
    }
    Ok(plain(&full))
}

/// Resolve a path that may not exist yet: its nearest existing ancestor must be inside `root`.
pub fn target(root: &Path, rel: &str) -> Result<PathBuf, E> {
    let root = root.canonicalize().map_err(|_| bad("Folder does not exist"))?;
    let want = root.join(clean(rel)?);
    let mut base = want.clone();
    let mut tail: Vec<std::ffi::OsString> = vec![];
    let canon = loop {
        // symlink_metadata also sees dangling links, which must not be created through
        if std::fs::symlink_metadata(&base).is_ok() {
            break base.canonicalize().map_err(|_| bad("Path is not accessible"))?;
        }
        match (base.file_name().map(|s| s.to_owned()), base.parent().map(|p| p.to_path_buf())) {
            (Some(n), Some(p)) => {
                tail.push(n);
                base = p;
            }
            _ => return Err(bad("Invalid path")),
        }
    };
    if !canon.starts_with(&root) {
        return Err(bad("Path is outside of the account folder"));
    }
    let mut full = canon;
    for t in tail.into_iter().rev() {
        full.push(t);
    }
    Ok(plain(&full))
}

/// Path relative to root with forward slashes, for showing in the UI.
pub fn rel(root: &Path, full: &Path) -> String {
    let root = root.canonicalize().map(|r| plain(&r)).unwrap_or(root.to_path_buf());
    full.strip_prefix(&root)
        .map(|p| {
            p.components()
                .filter_map(|c| if let Component::Normal(s) = c { Some(s.to_string_lossy().to_string()) } else { None })
                .collect::<Vec<_>>()
                .join("/")
        })
        .unwrap_or_default()
}

pub fn dir_size(p: &Path) -> u64 {
    walkdir::WalkDir::new(p)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refuses_tricks() {
        for p in ["../x", "a/../../b", "..\\x", "a\0b", "a\nb"] {
            assert!(clean(p).is_err(), "{p} should be refused");
        }
    }
    #[test]
    #[cfg(windows)]
    fn refuses_windows_tricks() {
        for p in ["../x", "a/../../b", "..\\x", "C:\\Windows", "a.php::$DATA", "a.php.", "a.php ", "nul", "NUL.txt", "com1", "a\0b", "lpt9.log"] {
            assert!(clean(p).is_err(), "{p} should be refused");
        }
        for p in ["", "/", "a/b.php", ".htaccess", "/a//b/", "ภาษาไทย.txt", "common.txt", "company"] {
            assert!(clean(p).is_ok(), "{p} should be fine");
        }
    }
    #[test]
    fn target_stays_inside() {
        let d = std::env::temp_dir().join(format!("sora-t-{}", rand::random::<u32>()));
        std::fs::create_dir_all(d.join("a")).unwrap();
        assert!(target(&d, "a/new/file.txt").unwrap().ends_with("a/new/file.txt"));
        assert!(existing(&d, "a").is_ok());
        assert!(existing(&d, "missing").is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
