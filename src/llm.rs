use anyhow::{Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};

#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn generate(&self, prompt: &str) -> Result<String>;
}

#[derive(Debug, Clone)]
pub struct OllamaProvider {
    endpoint: String,
    model: String,
    client: reqwest::Client,
}

impl OllamaProvider {
    pub fn new(endpoint: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
            model: model.into(),
            client: reqwest::Client::new(),
        }
    }
}

#[derive(Debug, Serialize)]
struct GenerateRequest<'a> {
    model: &'a str,
    prompt: &'a str,
    stream: bool,
}

#[derive(Debug, Deserialize)]
struct GenerateResponse {
    response: String,
}

#[async_trait]
impl LlmProvider for OllamaProvider {
    async fn generate(&self, prompt: &str) -> Result<String> {
        let url = format!("{}/api/generate", self.endpoint.trim_end_matches('/'));
        let response = self
            .client
            .post(url)
            .json(&GenerateRequest {
                model: &self.model,
                prompt,
                stream: false,
            })
            .send()
            .await
            .context("could not reach local Ollama endpoint")?
            .error_for_status()
            .context("Ollama returned an error")?
            .json::<GenerateResponse>()
            .await
            .context("could not parse Ollama response")?;
        Ok(response.response)
    }
}

#[derive(Debug, Clone)]
pub struct DeterministicProvider;

#[async_trait]
impl LlmProvider for DeterministicProvider {
    async fn generate(&self, prompt: &str) -> Result<String> {
        Ok(format!(
            "Radix local reasoning draft:\n1. Clarify the goal.\n2. Inspect local memory and workspace policy.\n3. Execute only approved local steps.\n4. Persist a concise summary.\n\nPrompt digest: {}",
            prompt.lines().next().unwrap_or("no prompt")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deterministic_provider_returns_reasoning_text() {
        let output = DeterministicProvider.generate("Goal: test").await.unwrap();
        assert!(output.contains("Radix local reasoning draft"));
    }
}
