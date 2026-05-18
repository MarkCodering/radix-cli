use crate::guardrails::GuardrailsConfig;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub data_dir: PathBuf,
    pub daemon: DaemonConfig,
    pub ollama: OllamaConfig,
    #[serde(default)]
    pub guardrails: GuardrailsConfig,
    pub workspaces: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonConfig {
    pub bind: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OllamaConfig {
    pub endpoint: String,
    pub model: String,
}

impl AppConfig {
    pub fn load_or_create() -> Result<Self> {
        let path = Self::default_config_path()?;
        if path.exists() {
            return Self::load_from(&path);
        }

        let config = Self::default()?;
        config.ensure_dirs()?;
        config.save_to(&path)?;
        Ok(config)
    }

    pub fn default() -> Result<Self> {
        let radix_home = Self::radix_home()?;
        Ok(Self {
            data_dir: radix_home,
            daemon: DaemonConfig {
                bind: "127.0.0.1:7878".to_string(),
            },
            ollama: OllamaConfig {
                endpoint: "http://localhost:11434".to_string(),
                model: "llama3.1".to_string(),
            },
            guardrails: GuardrailsConfig::default(),
            workspaces: vec![std::env::current_dir().context("could not read current directory")?],
        })
    }

    pub fn default_config_path() -> Result<PathBuf> {
        Ok(Self::radix_home()?.join("config.toml"))
    }

    fn radix_home() -> Result<PathBuf> {
        if let Ok(path) = std::env::var("RADIX_HOME") {
            return Ok(PathBuf::from(path));
        }
        let home = dirs::home_dir().context("could not find home directory")?;
        Ok(home.join(".radix"))
    }

    pub fn memory_db_path(&self) -> PathBuf {
        self.data_dir.join("memory.sqlite")
    }

    pub fn events_dir(&self) -> PathBuf {
        self.data_dir.join("events")
    }

    pub fn ensure_dirs(&self) -> Result<()> {
        fs::create_dir_all(&self.data_dir)
            .with_context(|| format!("could not create {}", self.data_dir.display()))?;
        fs::create_dir_all(self.events_dir())
            .with_context(|| format!("could not create {}", self.events_dir().display()))?;
        Ok(())
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("could not read {}", path.display()))?;
        let config: Self =
            toml::from_str(&raw).with_context(|| format!("could not parse {}", path.display()))?;
        config.ensure_dirs()?;
        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::default_config_path()?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("could not create {}", parent.display()))?;
        }
        let raw = toml::to_string_pretty(self).context("could not serialize config")?;
        fs::write(path, raw).with_context(|| format!("could not write {}", path.display()))?;
        Ok(())
    }
}
