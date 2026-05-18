use crate::{
    config::AppConfig,
    guardrails::network_decision,
    llm::{DeterministicProvider, LlmProvider},
    memory::{EventLog, MemoryStore, SqliteMemoryStore},
    policy::WorkspacePolicy,
};
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum RunStatus {
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentStep {
    pub label: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentRun {
    pub id: String,
    pub goal: String,
    pub status: RunStatus,
    pub steps: Vec<AgentStep>,
    pub summary: String,
    pub created_at: DateTime<Utc>,
}

pub struct AgentEngine<P: LlmProvider> {
    config: AppConfig,
    memory: SqliteMemoryStore,
    events: EventLog,
    provider: Arc<P>,
}

impl<P: LlmProvider> AgentEngine<P> {
    pub fn new(
        config: AppConfig,
        memory: SqliteMemoryStore,
        events: EventLog,
        provider: P,
    ) -> Self {
        Self {
            config,
            memory,
            events,
            provider: Arc::new(provider),
        }
    }

    pub async fn run(&self, goal: &str) -> Result<AgentRun> {
        let run_id = Uuid::new_v4().to_string();
        let mut steps = Vec::new();
        self.memory.record_run(&run_id, goal, "running", None)?;
        self.events.append(&run_id, "goal", &goal)?;

        let policy = WorkspacePolicy::with_guardrails(
            self.config.workspaces.clone(),
            self.config.guardrails.clone(),
        )?;
        steps.push(AgentStep {
            label: "guardrails".to_string(),
            detail: format!(
                "{} workspace root(s) active; {}",
                policy.roots().len(),
                policy.sandbox_summary()
            ),
        });
        self.events
            .append(&run_id, "guardrails", &policy.sandbox_summary())?;

        let memories = self.memory.search_memories(goal, 8)?;
        steps.push(AgentStep {
            label: "memory_retrieval".to_string(),
            detail: format!("retrieved {} relevant memory item(s)", memories.len()),
        });
        self.events.append(&run_id, "memory_retrieval", &memories)?;

        let memory_context = memories
            .iter()
            .map(|entry| format!("- [{}] {}", entry.kind, entry.content))
            .collect::<Vec<_>>()
            .join("\n");
        let plan_prompt = format!(
            "You are Radix, a local-first agent. Goal: {goal}\n\nRelevant memory:\n{memory_context}\n\nProduce a concise plan-act-reflect plan. Do not request cloud services."
        );
        let network = network_decision(&self.config.guardrails, &self.config.ollama.endpoint);
        self.events.append(&run_id, "network_guardrail", &network)?;
        let plan = if network.allowed {
            match self.provider.generate(&plan_prompt).await {
                Ok(plan) => plan,
                Err(error) => {
                    let fallback = DeterministicProvider.generate(&plan_prompt).await?;
                    format!("{fallback}\n\nOllama unavailable: {error}")
                }
            }
        } else {
            let fallback = DeterministicProvider.generate(&plan_prompt).await?;
            format!(
                "{fallback}\n\nLLM endpoint blocked by guardrail: {}",
                network.reason
            )
        };
        steps.push(AgentStep {
            label: "plan".to_string(),
            detail: plan.clone(),
        });
        self.events.append(&run_id, "plan", &plan)?;

        let reflection_prompt = format!(
            "Reflect on this Radix run. Goal: {goal}\nPlan:\n{plan}\nReturn a durable memory summary."
        );
        let summary = if network.allowed {
            match self.provider.generate(&reflection_prompt).await {
                Ok(summary) => summary,
                Err(_) => format!("Radix run completed locally for goal: {goal}"),
            }
        } else {
            format!("Radix run completed under sandbox guardrails for goal: {goal}")
        };
        steps.push(AgentStep {
            label: "reflection".to_string(),
            detail: summary.clone(),
        });
        self.events.append(&run_id, "reflection", &summary)?;
        self.memory
            .add_memory("episodic_run", &summary, Some(&run_id))?;
        self.memory
            .record_run(&run_id, goal, "completed", Some(&summary))?;

        Ok(AgentRun {
            id: run_id,
            goal: goal.to_string(),
            status: RunStatus::Completed,
            steps,
            summary,
            created_at: Utc::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::DeterministicProvider;

    #[tokio::test]
    async fn agent_run_persists_summary_memory() {
        let temp = tempfile::tempdir().unwrap();
        let mut config = AppConfig::default().unwrap();
        config.data_dir = temp.path().join(".radix");
        config.workspaces = vec![temp.path().to_path_buf()];
        config.ensure_dirs().unwrap();

        let memory = SqliteMemoryStore::open(&config.memory_db_path()).unwrap();
        let events = EventLog::new(config.events_dir()).unwrap();
        let engine = AgentEngine::new(config, memory.clone(), events, DeterministicProvider);

        let run = engine.run("remember local-first design").await.unwrap();

        assert_eq!(run.status, RunStatus::Completed);
        assert!(!memory.search_memories("local", 10).unwrap().is_empty());
    }
}
