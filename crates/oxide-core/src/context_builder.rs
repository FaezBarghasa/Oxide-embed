use crate::budget::{BudgetCandidate, TokenBudgetPacker, TokenEstimator};
use crate::handoff::HandoffCheckpoint;
use crate::memify::CerebrumRule;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SynthesizedContext {
    pub task_query: String,
    pub total_budget: usize,
    pub used_tokens: usize,
    pub active_handoff: Option<HandoffCheckpoint>,
    pub cerebrum_rules: Vec<String>,
    pub packed_snippets: Vec<BudgetCandidate>,
    pub formatted_markdown: String,
}

pub struct ContextSynthesizer;

impl ContextSynthesizer {
    /// Assemble multi-layer cognitive context tailored to a task and fitted to an exact token budget.
    pub fn build(
        task_query: &str,
        handoff: Option<HandoffCheckpoint>,
        rules: Vec<CerebrumRule>,
        graph_candidates: Vec<BudgetCandidate>,
        token_budget: usize,
    ) -> SynthesizedContext {
        let applied_rules = rules
            .iter()
            .map(|r| {
                format!(
                    "- **[Rule: {}]** When `{}` => `{}` (confidence: {:.2})",
                    r.title, r.condition_pattern, r.prescribed_solution, r.confidence
                )
            })
            .collect();

        let apc_frame = crate::apc_frame::ApcFrameBuilder::build(
            task_query,
            handoff.as_ref(),
            rules,
            Vec::new(),
            Vec::new(),
            graph_candidates.clone(),
            token_budget,
        );

        SynthesizedContext {
            task_query: task_query.to_string(),
            total_budget: apc_frame.total_budget,
            used_tokens: apc_frame.used_tokens,
            active_handoff: handoff,
            cerebrum_rules: applied_rules,
            packed_snippets: graph_candidates,
            formatted_markdown: apc_frame.formatted_markdown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_context_synthesizer_building() {
        let handoff = HandoffCheckpoint::new(
            "session_1",
            "Implement SPI Flash driver",
            "Run probe-rs test",
        );

        let rules = vec![CerebrumRule {
            id: "rule_1".into(),
            title: "SPI Safety".into(),
            condition_pattern: "bare-metal SPI".into(),
            prescribed_solution: "Never use unwrap in bare-metal SPI handlers".into(),
            confidence: 0.95,
            source_incidents: vec![],
            created_at: 0,
        }];

        let candidates = vec![BudgetCandidate::new(
            "sym_1",
            "fn init_spi",
            "pub fn init_spi() -> Result<()> { Ok(()) }",
            50.0,
        )];

        let ctx =
            ContextSynthesizer::build("configure SPI", Some(handoff), rules, candidates, 1000);

        assert!(ctx.formatted_markdown.contains("Active Project Objective"));
        assert!(
            ctx.formatted_markdown
                .contains("Implement SPI Flash driver")
        );
        assert!(ctx.formatted_markdown.contains("Never use unwrap"));
        assert!(ctx.formatted_markdown.contains("fn init_spi"));
        assert!(ctx.used_tokens <= 1000);
    }
}
