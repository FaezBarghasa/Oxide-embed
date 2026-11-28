use oxide_core::alien::{AlienEngine, ProjectContextProfile};
use oxide_core::error::Result;
use oxide_db::{ProjectStore, SurrealProjectStore};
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

    // Inspect real project files and Cargo.toml
    let cargo_path = project_dir.join("Cargo.toml");
    let mut detected_deps = Vec::new();
    let mut is_no_std = false;
    let mut uses_async = false;

    if cargo_path.exists()
        && let Ok(cargo_content) = std::fs::read_to_string(&cargo_path)
    {
        if cargo_content.contains("no_std") {
            is_no_std = true;
        }
        if cargo_content.contains("tokio")
            || cargo_content.contains("embassy")
            || cargo_content.contains("async-std")
        {
            uses_async = true;
        }
        for line in cargo_content.lines() {
            let trimmed = line.trim();
            if trimmed.contains('=')
                && !trimmed.starts_with('#')
                && !trimmed.starts_with('[')
                && let Some(dep_name) = trimmed.split('=').next()
            {
                let dep = dep_name.trim().trim_matches('"');
                if !dep.is_empty() && dep.len() < 30 {
                    detected_deps.push(dep.to_string());
                }
            }
        }
    }

    // Also check src/lib.rs and src/main.rs for #![no_std]
    let lib_rs = project_dir.join("src/lib.rs");
    let main_rs = project_dir.join("src/main.rs");
    if let Ok(src) = std::fs::read_to_string(&lib_rs).or_else(|_| std::fs::read_to_string(&main_rs))
        && src.contains("#![no_std]")
    {
        is_no_std = true;
    }

    // Inspect registered workspace crates from store if initialized
    let mut candidate_crate_catalog = Vec::new();
    if let Ok(db_path) = oxide_core::resolve_db_path(project_dir)
        && let Ok(store) = SurrealProjectStore::open(&db_path).await
        && let Ok(catalog) = store.list_crate_catalog().await
    {
        for c in catalog {
            candidate_crate_catalog.push(format!(
                "`{}`: {}",
                c.crate_name,
                c.description.unwrap_or_default()
            ));
        }
    }

    let profile = ProjectContextProfile {
        project_name: proj_name.to_string(),
        is_no_std,
        uses_async,
        detected_dependencies: detected_deps,
        candidate_crate_catalog,
        anti_patterns: Vec::new(),
    };

    println!(
        "🛸 Sampling Grounded Alien Space of Architecture Discovery for `{}`",
        proj_name
    );
    println!(
        "> Beta Tradeoff: {:.2} (Coherence: {:.2} | Unavailability: {:.2}) | Candidates: {}\n",
        beta,
        1.0 - beta,
        beta,
        top_k
    );

    let hypotheses = engine.sample_hypotheses_with_profile(&profile, beta, top_k);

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
