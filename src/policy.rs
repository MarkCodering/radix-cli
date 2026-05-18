use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum FileAction {
    Read,
    Write,
    Delete,
}

pub trait PolicyEngine: Send + Sync {
    fn check_file_access(&self, path: &Path, action: FileAction) -> Result<PathBuf>;
}

#[derive(Debug, Clone)]
pub struct WorkspacePolicy {
    roots: Vec<PathBuf>,
}

impl WorkspacePolicy {
    pub fn new(roots: Vec<PathBuf>) -> Result<Self> {
        let mut canonical_roots = Vec::new();
        for root in roots {
            if root.exists() {
                canonical_roots.push(
                    root.canonicalize()
                        .with_context(|| format!("could not canonicalize {}", root.display()))?,
                );
            }
        }
        Ok(Self {
            roots: canonical_roots,
        })
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    fn normalize_candidate(path: &Path) -> Result<PathBuf> {
        if path.exists() {
            return path
                .canonicalize()
                .with_context(|| format!("could not canonicalize {}", path.display()));
        }

        let parent = path
            .parent()
            .context("path does not have a parent directory")?;
        let canonical_parent = parent
            .canonicalize()
            .with_context(|| format!("could not canonicalize {}", parent.display()))?;
        let file_name = path.file_name().context("path does not have a file name")?;
        Ok(canonical_parent.join(file_name))
    }

    fn reject_traversal(path: &Path) -> Result<()> {
        if path
            .components()
            .any(|component| matches!(component, Component::ParentDir))
        {
            bail!("path traversal is not allowed: {}", path.display());
        }
        Ok(())
    }
}

impl PolicyEngine for WorkspacePolicy {
    fn check_file_access(&self, path: &Path, action: FileAction) -> Result<PathBuf> {
        Self::reject_traversal(path)?;
        if matches!(action, FileAction::Delete) {
            bail!("destructive file actions require explicit approval");
        }

        let candidate = Self::normalize_candidate(path)?;
        if self.roots.iter().any(|root| candidate.starts_with(root)) {
            return Ok(candidate);
        }

        bail!(
            "path {} is outside configured Radix workspaces",
            path.display()
        );
    }
}

pub fn ensure_workspace(root: &Path) -> Result<PathBuf> {
    fs::create_dir_all(root).with_context(|| format!("could not create {}", root.display()))?;
    root.canonicalize()
        .with_context(|| format!("could not canonicalize {}", root.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_blocks_paths_outside_workspace() {
        let workspace = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let policy = WorkspacePolicy::new(vec![workspace.path().to_path_buf()]).unwrap();

        assert!(policy
            .check_file_access(&workspace.path().join("allowed.txt"), FileAction::Write)
            .is_ok());
        assert!(policy
            .check_file_access(&outside.path().join("blocked.txt"), FileAction::Write)
            .is_err());
    }

    #[test]
    fn policy_blocks_traversal() {
        let workspace = tempfile::tempdir().unwrap();
        let policy = WorkspacePolicy::new(vec![workspace.path().to_path_buf()]).unwrap();

        assert!(policy
            .check_file_access(&workspace.path().join("../blocked.txt"), FileAction::Read)
            .is_err());
    }
}
