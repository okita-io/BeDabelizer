//! Where an agent may read and write. Every path an agent names goes through here.

use std::path::{Component, Path, PathBuf};

/// Folders the agent may use. Paths are resolved first (`..` removed, symlinks followed),
/// so a link or a `..` cannot lead out of a root.
#[derive(Debug, Clone)]
pub struct Roots {
    roots: Vec<PathBuf>,
    unrestricted: bool,
    cwd: PathBuf,
}

impl Roots {
    /// `roots` are made absolute and canonical. With no roots the current folder is used.
    pub fn new(roots: &[PathBuf], unrestricted: bool) -> Result<Self, String> {
        let cwd = std::env::current_dir().map_err(|err| err.to_string())?;
        let mut canonical = Vec::new();
        let given: Vec<PathBuf> = if roots.is_empty() {
            vec![cwd.clone()]
        } else {
            roots.to_vec()
        };
        for root in given {
            let absolute = if root.is_absolute() {
                root.clone()
            } else {
                cwd.join(&root)
            };
            canonical.push(
                absolute
                    .canonicalize()
                    .map_err(|err| format!("root {}: {err}", root.display()))?,
            );
        }
        Ok(Self {
            roots: canonical,
            unrestricted,
            cwd,
        })
    }

    #[must_use]
    pub fn describe(&self) -> Vec<String> {
        if self.unrestricted {
            return vec!["(any path)".to_owned()];
        }
        self.roots
            .iter()
            .map(|root| root.display().to_string())
            .collect()
    }

    /// The absolute, symlink-free form of `raw`, if it lies inside a root.
    pub fn resolve(&self, raw: &str) -> Result<PathBuf, String> {
        if raw.trim().is_empty() {
            return Err("a path is required".to_owned());
        }
        let path = Path::new(raw);
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.cwd.join(path)
        };
        let normal = normalize(&absolute);
        if self.unrestricted {
            return Ok(normal);
        }
        // Follow symlinks in the part that exists, and keep the part that does not yet.
        let mut existing = normal.clone();
        let mut tail = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name().map(ToOwned::to_owned) else {
                break;
            };
            tail.push(name);
            if !existing.pop() {
                break;
            }
        }
        let mut resolved = existing
            .canonicalize()
            .map_err(|err| format!("{}: {err}", normal.display()))?;
        for name in tail.into_iter().rev() {
            resolved.push(name);
        }
        if self.roots.iter().any(|root| resolved.starts_with(root)) {
            Ok(resolved)
        } else {
            Err(format!(
                "{} is outside the folders this server may use ({}). Start the server with --root to allow another folder.",
                raw,
                self.describe().join(", ")
            ))
        }
    }
}

/// Drop `.` and resolve `..` by text, without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bdmcp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn paths_inside_a_root_resolve_and_new_files_are_allowed() {
        let root = scratch("inside");
        let roots = Roots::new(std::slice::from_ref(&root), false).unwrap();
        std::fs::write(root.join("a.png"), b"x").unwrap();
        assert_eq!(
            roots.resolve(root.join("a.png").to_str().unwrap()).unwrap(),
            root.join("a.png")
        );
        // An output folder that does not exist yet is fine while its parent is inside.
        assert_eq!(
            roots
                .resolve(root.join("out/new/b.png").to_str().unwrap())
                .unwrap(),
            root.join("out/new/b.png")
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dot_dot_and_absolute_paths_cannot_leave_the_root() {
        let root = scratch("escape");
        let outside = scratch("outside");
        let roots = Roots::new(std::slice::from_ref(&root), false).unwrap();
        let up = format!(
            "{}/../{}",
            root.display(),
            outside.file_name().unwrap().to_str().unwrap()
        );
        assert!(roots.resolve(&up).is_err());
        assert!(roots.resolve(outside.to_str().unwrap()).is_err());
        assert!(roots.resolve("/etc/hosts").is_err());
        let err = roots.resolve("").unwrap_err();
        assert!(err.contains("required"));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_root_cannot_lead_outside() {
        let root = scratch("link-in");
        let outside = scratch("link-out");
        std::fs::write(outside.join("secret.png"), b"x").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("door")).unwrap();
        let roots = Roots::new(std::slice::from_ref(&root), false).unwrap();
        let err = roots
            .resolve(root.join("door/secret.png").to_str().unwrap())
            .unwrap_err();
        assert!(err.contains("outside"), "{err}");
        // A link that points at something inside the root is fine.
        std::fs::create_dir_all(root.join("real")).unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("alias")).unwrap();
        assert!(
            roots
                .resolve(root.join("alias/x.png").to_str().unwrap())
                .is_ok()
        );
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn unrestricted_mode_allows_any_path_but_still_normalizes() {
        let roots = Roots::new(&[], true).unwrap();
        // An absolute path in this platform's own form, so nothing but the `..` changes.
        let (given, want) = if cfg!(windows) {
            (r"C:\tmp\a\..\b.png", r"C:\tmp\b.png")
        } else {
            ("/tmp/a/../b.png", "/tmp/b.png")
        };
        assert_eq!(roots.resolve(given).unwrap(), PathBuf::from(want));
        assert_eq!(roots.describe(), vec!["(any path)".to_owned()]);
    }
}
