use serde::{Deserialize, Serialize};
use std::{fmt, path::Path};

use crate::policy::FileAction;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum SandboxMode {
    ReadOnly,
    WorkspaceWrite,
    Permissive,
}

impl fmt::Display for SandboxMode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            SandboxMode::ReadOnly => "read-only",
            SandboxMode::WorkspaceWrite => "workspace-write",
            SandboxMode::Permissive => "permissive",
        };
        formatter.write_str(value)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuardrailsConfig {
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default = "default_sandbox")]
    pub sandbox: SandboxMode,
    #[serde(default)]
    pub allow_network: bool,
    #[serde(default = "default_require_approval")]
    pub require_approval_for_writes: bool,
    #[serde(default = "default_max_file_read_bytes")]
    pub max_file_read_bytes: u64,
}

impl Default for GuardrailsConfig {
    fn default() -> Self {
        Self {
            enabled: default_enabled(),
            sandbox: default_sandbox(),
            allow_network: false,
            require_approval_for_writes: default_require_approval(),
            max_file_read_bytes: default_max_file_read_bytes(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuardrailDecision {
    pub allowed: bool,
    pub action: String,
    pub target: String,
    pub sandbox: SandboxMode,
    pub reason: String,
}

impl GuardrailDecision {
    pub fn allow(
        action: impl Into<String>,
        target: impl Into<String>,
        sandbox: SandboxMode,
    ) -> Self {
        Self {
            allowed: true,
            action: action.into(),
            target: target.into(),
            sandbox,
            reason: "allowed by Radix guardrails".to_string(),
        }
    }

    pub fn deny(
        action: impl Into<String>,
        target: impl Into<String>,
        sandbox: SandboxMode,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            allowed: false,
            action: action.into(),
            target: target.into(),
            sandbox,
            reason: reason.into(),
        }
    }
}

pub fn file_action_label(action: FileAction) -> &'static str {
    match action {
        FileAction::Read => "file.read",
        FileAction::Write => "file.write",
        FileAction::Delete => "file.delete",
    }
}

pub fn inside_any_root(path: &Path, roots: &[std::path::PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

pub fn network_decision(config: &GuardrailsConfig, endpoint: &str) -> GuardrailDecision {
    if !config.enabled || config.allow_network || is_local_endpoint(endpoint) {
        return GuardrailDecision::allow("network.http", endpoint, config.sandbox);
    }

    GuardrailDecision::deny(
        "network.http",
        endpoint,
        config.sandbox,
        "network access is disabled except local endpoints",
    )
}

pub fn is_local_endpoint(endpoint: &str) -> bool {
    endpoint.contains("localhost")
        || endpoint.contains("127.0.0.1")
        || endpoint.contains("[::1]")
        || endpoint.starts_with("http://0.0.0.0")
}

fn default_enabled() -> bool {
    true
}

fn default_sandbox() -> SandboxMode {
    SandboxMode::WorkspaceWrite
}

fn default_require_approval() -> bool {
    true
}

fn default_max_file_read_bytes() -> u64 {
    1_048_576
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_guardrails_are_local_and_workspace_limited() {
        let guardrails = GuardrailsConfig::default();

        assert!(guardrails.enabled);
        assert_eq!(guardrails.sandbox, SandboxMode::WorkspaceWrite);
        assert!(!guardrails.allow_network);
        assert!(guardrails.require_approval_for_writes);
    }

    #[test]
    fn network_guardrail_allows_localhost_but_blocks_remote_by_default() {
        let guardrails = GuardrailsConfig::default();

        assert!(network_decision(&guardrails, "http://localhost:11434").allowed);
        assert!(!network_decision(&guardrails, "https://api.example.com").allowed);
    }
}
