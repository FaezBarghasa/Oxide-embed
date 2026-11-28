use oxide_core::error::Result;
use oxide_core::id::FileId;
use oxide_db::{ProjectStore, SurrealProjectStore};
use oxide_parser::Language;
use oxide_parser::ast_diff::AstDiffEngine;
use oxide_parser::languages::get_extractor;
use std::path::Path;

pub async fn handle_diff(
    project_dir: &Path,
    target: Option<String>,
    as_json: bool,
) -> Result<()> {
    let db_path = oxide_core::resolve_db_path(project_dir)?;
    let store = SurrealProjectStore::open(&db_path).await?;

    let target_path = target.unwrap_or_else(|| "src/lib.rs".to_string());
    let full_path = project_dir.join(&target_path);

    if !full_path.exists() {
        println!("File not found: {}", full_path.display());
        return Ok(());
    }

    let content = std::fs::read_to_string(&full_path)?;
    let lang = Language::from_path(&full_path).unwrap_or(Language::Rust);
    let fid = FileId::from_relative_path(&target_path);

    let new_symbols = if let Some(ext) = get_extractor(lang) {
        ext.extract_symbols(&fid, &content)
    } else {
        Vec::new()
    };

    let old_symbols = store.get_file_symbols(&target_path).await.unwrap_or_default();

    let report = AstDiffEngine::diff_symbols(&target_path, &old_symbols, &new_symbols);

    if as_json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("{}", report.summary_markdown);
    }

    Ok(())
}
