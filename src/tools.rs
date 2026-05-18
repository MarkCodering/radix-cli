use crate::policy::{FileAction, PolicyEngine};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Arc};

pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Clone)]
pub struct FileTools {
    policy: Arc<dyn PolicyEngine>,
}

impl FileTools {
    pub fn new(policy: Arc<dyn PolicyEngine>) -> Self {
        Self { policy }
    }

    pub fn read(&self, path: PathBuf) -> Result<String> {
        let path = self.policy.check_file_access(&path, FileAction::Read)?;
        fs::read_to_string(&path).with_context(|| format!("could not read {}", path.display()))
    }

    pub fn write(&self, path: PathBuf, content: &str) -> Result<PathBuf> {
        let path = self.policy.check_file_access(&path, FileAction::Write)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        fs::write(&path, content).with_context(|| format!("could not write {}", path.display()))?;
        Ok(path)
    }

    pub fn list(&self, root: PathBuf) -> Result<Vec<FileEntry>> {
        let root = self.policy.check_file_access(&root, FileAction::Read)?;
        let mut entries = Vec::new();
        for entry in
            fs::read_dir(&root).with_context(|| format!("could not list {}", root.display()))?
        {
            let entry = entry?;
            let metadata = entry.metadata()?;
            entries.push(FileEntry {
                path: entry.path(),
                is_dir: metadata.is_dir(),
            });
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }

    pub fn search(&self, root: PathBuf, needle: &str) -> Result<Vec<PathBuf>> {
        let root = self.policy.check_file_access(&root, FileAction::Read)?;
        let mut hits = Vec::new();
        search_dir(&root, needle, &mut hits)?;
        Ok(hits)
    }
}

impl Tool for FileTools {
    fn name(&self) -> &'static str {
        "files"
    }

    fn description(&self) -> &'static str {
        "Sandboxed workspace file read, write, list, and search tools"
    }
}

fn search_dir(root: &PathBuf, needle: &str, hits: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(root).with_context(|| format!("could not list {}", root.display()))? {
        let entry = entry?;
        let path = entry.path();
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            search_dir(&path, needle, hits)?;
        } else if metadata.is_file() {
            let content = fs::read_to_string(&path).unwrap_or_default();
            if content.contains(needle) {
                hits.push(path);
            }
        }
    }
    Ok(())
}
