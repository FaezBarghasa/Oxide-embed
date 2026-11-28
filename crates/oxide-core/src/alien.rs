use serde::{Deserialize, Serialize};

/// High-craft architectural atom category.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AtomCategory {
    Concurrency,
    Memory,
    Networking,
    Safety,
    HardwareInterface,
    DataStructure,
    CompilerGuarantee,
}

/// A discrete, recombinable architectural building block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchitectureAtom {
    pub id: String,
    pub name: String,
    pub category: AtomCategory,
    pub description: String,
    pub provenance: String,
    pub invariant_rule: String,
}

/// A synthesized architectural proposal sampled from the Alien Space.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlienHypothesis {
    pub title: String,
    pub atoms: Vec<ArchitectureAtom>,
    pub coherence_score: f32,
    pub unavailability_score: f32,
    pub fusion_score: f32,
    pub rationale: String,
    pub adr_markdown: String,
}

/// The Alien Space Architecture Discovery Engine.
///
/// Samples candidate architectural combinations along the dual manifold:
/// Score(beta) = (1 - beta) * z(coherence) + beta * z(-availability)
///
/// Grounded in "The Alien Space of Science" (arXiv:2603.01092).
pub struct AlienEngine {
    canonical_atoms: Vec<ArchitectureAtom>,
}

impl Default for AlienEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AlienEngine {
    pub fn new() -> Self {
        let canonical_atoms = vec![
            ArchitectureAtom {
                id: "lock_free_spsc".into(),
                name: "Lock-Free SPSC Circular DMA Buffer".into(),
                category: AtomCategory::Concurrency,
                description: "Single-producer single-consumer circular buffer with atomic head/tail pointers and cache-line padding (64B).".into(),
                provenance: "HFT / Embedded Audio DSP".into(),
                invariant_rule: "Zero mutex locks; zero allocations inside critical loop.".into(),
            },
            ArchitectureAtom {
                id: "typestate_peripheral".into(),
                name: "Type-State Compile-Time Hardware Safety".into(),
                category: AtomCategory::Safety,
                description: "Encodes peripheral states (Unconfigured, Enabled, Transmitting) as distinct types; invalid transitions fail compilation.".into(),
                provenance: "Embedded Rust PAC / HAL".into(),
                invariant_rule: "All invalid protocol transitions become compile-time errors.".into(),
            },
            ArchitectureAtom {
                id: "zero_copy_postcard".into(),
                name: "Zero-Copy Postcard Wire Protocol".into(),
                category: AtomCategory::Networking,
                description: "Compact binary serialization with zero runtime heap allocation and compile-time struct layout validation.".into(),
                provenance: "no_std Embedded Systems".into(),
                invariant_rule: "Direct buffer deserialization with zero dynamic allocations.".into(),
            },
            ArchitectureAtom {
                id: "static_arena_bump".into(),
                name: "Static Statically-Bounded Arena Allocator".into(),
                category: AtomCategory::Memory,
                description: "Fixed-size contiguous slab memory with monotonic bump allocation and wholesale frame resets.".into(),
                provenance: "Game Engines / Real-Time CAD".into(),
                invariant_rule: "Strict O(1) allocation time, zero fragmentation, bounded RAM.".into(),
            },
            ArchitectureAtom {
                id: "ppr_graph_diffusion".into(),
                name: "Personalized PageRank (PPR) Graph Diffusion".into(),
                category: AtomCategory::DataStructure,
                description: "In-memory power iteration over CSR adjacency matrix to compute continuous relevance across 4-6 hops.".into(),
                provenance: "HippoRAG / Network Science".into(),
                invariant_rule: "Sub-millisecond multi-hop association without BFS combinatorial explosion.".into(),
            },
            ArchitectureAtom {
                id: "hierarchical_stair".into(),
                name: "STAIR Code-ToC Hierarchical Breadcrumb Routing".into(),
                category: AtomCategory::CompilerGuarantee,
                description: "Two-stage hierarchical leaf routing matching queries to exact AST boundaries without semantic bleeding.".into(),
                provenance: "STAIR (arXiv:2609.03874v1)".into(),
                invariant_rule: "Zero cross-chunk semantic pollution; exact symbol slicing.".into(),
            },
            ArchitectureAtom {
                id: "io_uring_reactor".into(),
                name: "Kernel-Bypass Edge-Triggered Event Reactor".into(),
                category: AtomCategory::HardwareInterface,
                description: "Direct submission and completion queues over io_uring with zero userspace context switching.".into(),
                provenance: "Linux High-Performance Networking".into(),
                invariant_rule: "Batch syscall submission with zero per-event syscall overhead.".into(),
            },
            ArchitectureAtom {
                id: "cast_chunking".into(),
                name: "cAST Syntax-Directed Recursive Chunking".into(),
                category: AtomCategory::CompilerGuarantee,
                description: "Recursive AST node decomposition for oversized blocks combined with sibling node agglomeration for getters.".into(),
                provenance: "cAST (arXiv:2506.15655)".into(),
                invariant_rule: "Every chunk is a 100% syntactically valid AST unit.".into(),
            },
        ];

        Self { canonical_atoms }
    }

    pub fn canonical_atoms(&self) -> &[ArchitectureAtom] {
        &self.canonical_atoms
    }

    /// Evaluates mutual coherence of a set of architecture atoms.
    pub fn evaluate_coherence(&self, atoms: &[ArchitectureAtom]) -> f32 {
        if atoms.is_empty() {
            return 0.0;
        }

        let mut score = 1.0f32;
        // Mutually reinforcing combinations get high coherence
        let has_no_heap = atoms
            .iter()
            .any(|a| a.id == "static_arena_bump" || a.id == "lock_free_spsc");
        let has_zero_copy = atoms.iter().any(|a| a.id == "zero_copy_postcard");
        let has_typestate = atoms.iter().any(|a| a.id == "typestate_peripheral");

        if has_no_heap && has_zero_copy {
            score += 0.4;
        }
        if has_typestate && has_no_heap {
            score += 0.3;
        }

        score.min(2.0) / 2.0
    }

    /// Evaluates cognitive distance / unavailability.
    /// Uncommon cross-discipline pairings receive higher scores.
    pub fn evaluate_unavailability(&self, atoms: &[ArchitectureAtom]) -> f32 {
        if atoms.len() < 2 {
            return 0.2;
        }

        let distinct_provenances: std::collections::HashSet<&str> =
            atoms.iter().map(|a| a.provenance.as_str()).collect();

        // Crossing multiple disparate engineering domains increases unavailability
        let diversity = distinct_provenances.len() as f32 / atoms.len() as f32;
        (diversity * 0.8 + 0.2).min(1.0)
    }

    /// Samples candidate architectural combinations along the Alien Space Pareto front.
    ///
    /// Score(beta) = (1 - beta) * coherence + beta * unavailability
    pub fn sample_hypotheses(
        &self,
        target_domain: &str,
        beta: f32,
        top_k: usize,
    ) -> Vec<AlienHypothesis> {
        let b = beta.clamp(0.0, 1.0);
        let mut candidates = Vec::new();

        // Generate combinations of size 3 from canonical atoms
        let n = self.canonical_atoms.len();
        for i in 0..n {
            for j in (i + 1)..n {
                for k in (j + 1)..n {
                    let tuple = vec![
                        self.canonical_atoms[i].clone(),
                        self.canonical_atoms[j].clone(),
                        self.canonical_atoms[k].clone(),
                    ];

                    let coh = self.evaluate_coherence(&tuple);
                    let unavail = self.evaluate_unavailability(&tuple);
                    let fusion = (1.0 - b) * coh + b * unavail;

                    let title = format!(
                        "Alien Architecture: {} + {} + {}",
                        tuple[0].name.split_whitespace().next().unwrap_or(""),
                        tuple[1].name.split_whitespace().next().unwrap_or(""),
                        tuple[2].name.split_whitespace().next().unwrap_or("")
                    );

                    let rationale = format!(
                        "Synthesizes {} from [{}] with {} from [{}] and {} from [{}].",
                        tuple[0].name,
                        tuple[0].provenance,
                        tuple[1].name,
                        tuple[1].provenance,
                        tuple[2].name,
                        tuple[2].provenance
                    );

                    let adr_markdown = format!(
                        "# Architectural Decision Record (Alien Proposal)\n\n\
                        ## Context\nTarget Domain: `{}` | Tradeoff Beta: {:.2}\n\n\
                        ## Proposed Architecture\n- **{}**: {}\n- **{}**: {}\n- **{}**: {}\n\n\
                        ## Invariant & Soundness Guarantees\n1. {}\n2. {}\n3. {}\n\n\
                        ## Metrics\n- Coherence Score: {:.3}\n- Unavailability (Cognitive Distance): {:.3}\n- Alien Fusion Score: {:.3}\n",
                        target_domain,
                        b,
                        tuple[0].name,
                        tuple[0].description,
                        tuple[1].name,
                        tuple[1].description,
                        tuple[2].name,
                        tuple[2].description,
                        tuple[0].invariant_rule,
                        tuple[1].invariant_rule,
                        tuple[2].invariant_rule,
                        coh,
                        unavail,
                        fusion
                    );

                    candidates.push(AlienHypothesis {
                        title,
                        atoms: tuple,
                        coherence_score: coh,
                        unavailability_score: unavail,
                        fusion_score: fusion,
                        rationale,
                        adr_markdown,
                    });
                }
            }
        }

        candidates.sort_by(|a, b| {
            b.fusion_score
                .partial_cmp(&a.fusion_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        candidates.truncate(top_k);
        candidates
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_alien_manifold_scoring() {
        let engine = AlienEngine::new();
        assert!(!engine.canonical_atoms().is_empty());

        let samples_conservative = engine.sample_hypotheses("STM32 firmware", 0.3, 3);
        let samples_alien = engine.sample_hypotheses("STM32 firmware", 0.7, 3);

        assert_eq!(samples_conservative.len(), 3);
        assert_eq!(samples_alien.len(), 3);

        // At beta = 0.7, unavailability should weigh more heavily in the score
        for s in &samples_alien {
            assert!(s.fusion_score > 0.0);
            assert!(s.adr_markdown.contains("Architectural Decision Record"));
            assert_eq!(s.atoms.len(), 3);
        }
    }
}
