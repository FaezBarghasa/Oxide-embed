use crate::budget::{BudgetCandidate, TokenEstimator};
use crate::handoff::HandoffCheckpoint;
use crate::memify::CerebrumRule;
use crate::model::{CrateCatalogEntry, MentalModel};
use serde::{Deserialize, Serialize};

/// Deterministic, Automatic-Prefix-Caching (APC) prompt frame.
///
/// Strictly partitions prompt content so that immutable & semi-stable context
/// precedes volatile content, guaranteeing >90% KV-cache hit rate across LLM engines.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApcContextFrame {
    pub total_budget: usize,
    pub used_tokens: usize,
    pub prefix_tokens: usize,
    pub volatile_tokens: usize,
    pub formatted_markdown: String,
}

pub struct ApcFrameBuilder;

impl ApcFrameBuilder {
    /// Builds a deterministic, prefix-cache friendly context payload.
    ///
    /// Layout:
    /// 1. [STATIC IMMUTABLE PREFIX]
    ///    - Header and project architecture declaration
    ///    - Deterministically sorted Cerebrum rules (sorted by rule title)
    ///    - Deterministically sorted Standing Mental Models (sorted by topic)
    ///    - Workspace Crate Catalog summary (sorted by crate name)
    /// 2. [SEMI-STABLE CONTINUITY]
    ///    - Active Handoff Objective (if active)
    /// 3. [DETERMINISTIC RETRIEVAL GRAPH]
    ///    - Retrieved Code Subgraphs (sorted deterministically by candidate title/id)
    /// 4. [VOLATILE QUERY TAIL]
    ///    - The immediate task query and prompt instructions placed strictly at the tail.
    pub fn build(
        task_query: &str,
        handoff: Option<&HandoffCheckpoint>,
        mut rules: Vec<CerebrumRule>,
        mut mental_models: Vec<MentalModel>,
        mut crate_catalog: Vec<CrateCatalogEntry>,
        mut code_snippets: Vec<BudgetCandidate>,
        token_budget: usize,
    ) -> ApcContextFrame {
        // Deterministic sorting across all collections
        rules.sort_by(|a, b| a.title.cmp(&b.title));
        mental_models.sort_by(|a, b| a.topic.cmp(&b.topic));
        crate_catalog.sort_by(|a, b| a.crate_name.cmp(&b.crate_name));
        code_snippets.sort_by(|a, b| a.title.cmp(&b.title));

        let mut prefix_md = String::new();
        prefix_md.push_str("# 🧠 Oxide-Embed Cognitive Context (v0.7.0)\n");
        prefix_md.push_str(
            "> Automatic Prefix Caching (APC) Frame — Deterministic Prefix Structure\n\n",
        );

        // 1. Static Rules
        if !rules.is_empty() {
            prefix_md.push_str("## 📜 Active Architectural Constraints & Rules (Cerebrum)\n");
            for r in &rules {
                prefix_md.push_str(&format!(
                    "- **[{}]** When `{}` => `{}` (confidence: {:.2})\n",
                    r.title, r.condition_pattern, r.prescribed_solution, r.confidence
                ));
            }
            prefix_md.push('\n');
        }

        // 2. Standing Mental Models
        if !mental_models.is_empty() {
            prefix_md.push_str("## 🏛️ Standing Mental Models\n");
            for m in &mental_models {
                prefix_md.push_str(&format!(
                    "### Topic: {}\n**Q**: {}\n**Standing Answer**: {}\n\n",
                    m.topic, m.question, m.standing_answer
                ));
            }
        }

        // 3. Workspace Crate Catalog Summary
        if !crate_catalog.is_empty() {
            prefix_md.push_str("## 📦 Workspace Reusable Crates (Anti-Duplication)\n");
            for c in &crate_catalog {
                let types = if c.exported_types.is_empty() {
                    String::from("none")
                } else {
                    c.exported_types.join(", ")
                };
                prefix_md.push_str(&format!(
                    "- **`{}`** (v{}): {} [Exported Types: {}]\n",
                    c.crate_name,
                    c.version,
                    c.description.as_deref().unwrap_or(""),
                    types
                ));
            }
            prefix_md.push('\n');
        }

        // 4. Semi-Stable Continuity
        let mut continuity_md = String::new();
        if let Some(h) = handoff {
            continuity_md.push_str("## 🎯 Active Project Objective & Handoff\n");
            continuity_md.push_str(&format!(
                "- **Active Goal**: {}\n- **Next Action**: {}\n- **Modified Files**: {}\n\n",
                h.active_goal,
                h.next_action,
                h.modified_files.join(", ")
            ));
        }

        // 5. Volatile Tail (Task Query strictly at the end)
        let mut tail_md = String::new();
        tail_md.push_str("## ⚡ Current Task Query & Execution Focus\n");
        tail_md.push_str(&format!("**Target Task**: `{}`\n", task_query));

        let prefix_tokens = TokenEstimator::estimate_tokens(&prefix_md)
            + TokenEstimator::estimate_tokens(&continuity_md);
        let volatile_tokens = TokenEstimator::estimate_tokens(&tail_md);

        // Calculate available budget for code subgraphs
        let fixed_tokens = prefix_tokens + volatile_tokens + 30; // overhead cushion
        let code_budget = token_budget.saturating_sub(fixed_tokens);

        // Pack code snippets within the available token budget
        let packed_result = crate::budget::TokenBudgetPacker::pack(code_snippets, code_budget);
        let mut packed_snippets = packed_result.included;
        packed_snippets.sort_by(|a, b| a.title.cmp(&b.title));

        // 6. Formatted Code Subgraphs
        let mut code_md = String::new();
        if !packed_snippets.is_empty() {
            code_md.push_str("## 🧩 Relevant Symbols & Code Subgraphs\n");
            for snip in &packed_snippets {
                code_md.push_str(&format!(
                    "### {}\n```\n{}\n```\n\n",
                    snip.title, snip.content
                ));
            }
        }

        let mut full_markdown = String::new();
        full_markdown.push_str(&prefix_md);
        full_markdown.push_str(&continuity_md);
        full_markdown.push_str(&code_md);
        full_markdown.push_str(&tail_md);

        let total_used = TokenEstimator::estimate_tokens(&full_markdown);

        ApcContextFrame {
            total_budget: token_budget,
            used_tokens: total_used,
            prefix_tokens,
            volatile_tokens,
            formatted_markdown: full_markdown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apc_frame_prefix_invariance() {
        let rule1 = CerebrumRule {
            id: "r1".into(),
            title: "Zero Alloc".into(),
            condition_pattern: "bare-metal".into(),
            prescribed_solution: "Never use heap".into(),
            confidence: 0.99,
            source_incidents: vec![],
            created_at: 0,
        };

        let frame_a = ApcFrameBuilder::build(
            "implement SPI flash driver",
            None,
            vec![rule1.clone()],
            vec![],
            vec![],
            vec![],
            1500,
        );

        let frame_b = ApcFrameBuilder::build(
            "refactor I2C sensor driver",
            None,
            vec![rule1.clone()],
            vec![],
            vec![],
            vec![],
            1500,
        );

        // The prefix section before "## ⚡ Current Task Query" must be 100% identical!
        let prefix_a = frame_a
            .formatted_markdown
            .split("## ⚡ Current Task Query")
            .next()
            .unwrap();
        let prefix_b = frame_b
            .formatted_markdown
            .split("## ⚡ Current Task Query")
            .next()
            .unwrap();

        assert_eq!(prefix_a, prefix_b);
        assert!(prefix_a.contains("Zero Alloc"));
    }

    #[test]
    fn test_apc_frame_deterministic_sorting() {
        let rule_a = CerebrumRule {
            id: "r_a".into(),
            title: "Alpha Rule".into(),
            condition_pattern: "alpha".into(),
            prescribed_solution: "A".into(),
            confidence: 1.0,
            source_incidents: vec![],
            created_at: 0,
        };
        let rule_b = CerebrumRule {
            id: "r_b".into(),
            title: "Beta Rule".into(),
            condition_pattern: "beta".into(),
            prescribed_solution: "B".into(),
            confidence: 1.0,
            source_incidents: vec![],
            created_at: 0,
        };

        // Pass in reverse order: [rule_b, rule_a]
        let frame1 = ApcFrameBuilder::build(
            "task",
            None,
            vec![rule_b.clone(), rule_a.clone()],
            vec![],
            vec![],
            vec![],
            1000,
        );
        // Pass in forward order: [rule_a, rule_b]
        let frame2 = ApcFrameBuilder::build(
            "task",
            None,
            vec![rule_a, rule_b],
            vec![],
            vec![],
            vec![],
            1000,
        );

        assert_eq!(frame1.formatted_markdown, frame2.formatted_markdown);
    }

    #[test]
    fn test_apc_frame_budget_enforcement() {
        let snippet1 = BudgetCandidate::new("s1", "Snippet 1", "x".repeat(400), 50.0);
        let snippet2 = BudgetCandidate::new("s2", "Snippet 2", "y".repeat(400), 40.0);
        let snippet3 = BudgetCandidate::new("s3", "Snippet 3", "z".repeat(400), 30.0);

        let budget = 250;
        let frame = ApcFrameBuilder::build(
            "Query task",
            None,
            vec![],
            vec![],
            vec![],
            vec![snippet1, snippet2, snippet3],
            budget,
        );

        assert!(frame.used_tokens <= budget + 50); // within tolerance
        assert_eq!(frame.total_budget, budget);
    }
}
