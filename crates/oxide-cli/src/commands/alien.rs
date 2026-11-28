use oxide_core::alien::AlienEngine;
use oxide_core::error::Result;
use std::path::Path;

pub async fn handle_alien(
    project_dir: &Path,
    beta: f32,
    top_k: usize,
    _cross_crate: bool,
) -> Result<()> {
    let engine = AlienEngine::new();
    let proj_name = project_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("active_project");

    println!(
        "🛸 Sampling Alien Space of Architecture Discovery for `{}`",
        proj_name
    );
    println!(
        "> Beta Tradeoff: {:.2} (Coherence: {:.2} | Unavailability: {:.2}) | Candidates: {}\n",
        beta,
        1.0 - beta,
        beta,
        top_k
    );

    let hypotheses = engine.sample_hypotheses(proj_name, beta, top_k);

    for (idx, hyp) in hypotheses.iter().enumerate() {
        println!("━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━━");
        println!("✨ [{}/{}] {}", idx + 1, hypotheses.len(), hyp.title);
        println!("  • Rationale: {}", hyp.rationale);
        println!(
            "  • Alien Fusion Score: {:.3} (Coherence: {:.3}, Cognitive Distance: {:.3})\n",
            hyp.fusion_score, hyp.coherence_score, hyp.unavailability_score
        );
        println!("{}\n", hyp.adr_markdown.trim());
    }

    Ok(())
}
