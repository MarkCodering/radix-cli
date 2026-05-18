use crate::guardrails::{
    file_action_label, inside_any_root, GuardrailDecision, GuardrailsConfig, SandboxMode,
};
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
    fn guardrail_decision(&self, path: &Path, action: FileAction) -> GuardrailDecision;
    fn max_file_read_bytes(&self) -> Option<u64> {
        None
    }
}

#[derive(Debug, Clone)]
pub struct WorkspacePolicy {
    roots: Vec<PathBuf>,
    guardrails: GuardrailsConfig,
}

impl WorkspacePolicy {
    pub fn new(roots: Vec<PathBuf>) -> Result<Self> {
        Self::with_guardrails(roots, GuardrailsConfig::default())
    }

    pub fn with_guardrails(roots: Vec<PathBuf>, guardrails: GuardrailsConfig) -> Result<Self> {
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
            guardrails,
        })
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    pub fn guardrails(&self) -> &GuardrailsConfig {
        &self.guardrails
    }

    pub fn sandbox_summary(&self) -> String {
        format!(
            "enabled={}, sandbox={}, network={}, write_approval={}, max_file_read_bytes={}",
            self.guardrails.enabled,
            self.guardrails.sandbox,
            if self.guardrails.allow_network {
                "allowed"
            } else {
                "local-only"
            },
            self.guardrails.require_approval_for_writes,
            self.guardrails.max_file_read_bytes
        )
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
        let decision = self.guardrail_decision(path, action);
        if !decision.allowed {
            bail!("guardrail blocked {}: {}", decision.action, decision.reason);
        }

        Self::reject_traversal(path)?;
        if matches!(action, FileAction::Delete) && self.guardrails.require_approval_for_writes {
            bail!("destructive file actions require explicit approval");
        }

        let candidate = Self::normalize_candidate(path)?;
        if self.guardrails.sandbox == SandboxMode::Permissive
            || self.roots.iter().any(|root| candidate.starts_with(root))
        {
            return Ok(candidate);
        }

        bail!(
            "path {} is outside configured Radix workspaces",
            path.display()
        );
    }

    fn guardrail_decision(&self, path: &Path, action: FileAction) -> GuardrailDecision {
        let action_label = file_action_label(action);
        let target = path.display().to_string();

        if !self.guardrails.enabled {
            return GuardrailDecision::allow(action_label, target, self.guardrails.sandbox);
        }

        if Self::reject_traversal(path).is_err() {
            return GuardrailDecision::deny(
                action_label,
                target,
                self.guardrails.sandbox,
                "path traversal is not allowed",
            );
        }

        if matches!(action, FileAction::Delete) && self.guardrails.require_approval_for_writes {
            return GuardrailDecision::deny(
                action_label,
                target,
                self.guardrails.sandbox,
                "destructive file actions require explicit approval",
            );
        }

        if self.guardrails.sandbox == SandboxMode::ReadOnly && !matches!(action, FileAction::Read) {
            return GuardrailDecision::deny(
                action_label,
                target,
                self.guardrails.sandbox,
                "read-only sandbox blocks file writes",
            );
        }

        let candidate = match Self::normalize_candidate(path) {
            Ok(candidate) => candidate,
            Err(error) => {
                return GuardrailDecision::deny(
                    action_label,
                    target,
                    self.guardrails.sandbox,
                    error.to_string(),
                )
            }
        };

        if self.guardrails.sandbox != SandboxMode::Permissive
            && !inside_any_root(&candidate, &self.roots)
        {
            return GuardrailDecision::deny(
                action_label,
                target,
                self.guardrails.sandbox,
                "path is outside configured Radix workspaces",
            );
        }

        GuardrailDecision::allow(
            action_label,
            candidate.display().to_string(),
            self.guardrails.sandbox,
        )
    }

    fn max_file_read_bytes(&self) -> Option<u64> {
        if self.guardrails.enabled {
            Some(self.guardrails.max_file_read_bytes)
        } else {
            None
        }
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

    #[test]
    fn read_only_sandbox_blocks_writes() {
        let workspace = tempfile::tempdir().unwrap();
        let policy = WorkspacePolicy::with_guardrails(
            vec![workspace.path().to_path_buf()],
            GuardrailsConfig {
                sandbox: SandboxMode::ReadOnly,
                ..GuardrailsConfig::default()
            },
        )
        .unwrap();

        let decision =
            policy.guardrail_decision(&workspace.path().join("blocked.txt"), FileAction::Write);

        assert!(!decision.allowed);
        assert!(decision.reason.contains("read-only"));
    }

    #[test]
    fn permissive_sandbox_allows_outside_workspace_non_destructive_access() {
        let workspace = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let policy = WorkspacePolicy::with_guardrails(
            vec![workspace.path().to_path_buf()],
            GuardrailsConfig {
                sandbox: SandboxMode::Permissive,
                require_approval_for_writes: false,
                ..GuardrailsConfig::default()
            },
        )
        .unwrap();

        assert!(policy
            .check_file_access(&outside.path().join("allowed.txt"), FileAction::Write)
            .is_ok());
    }
}
