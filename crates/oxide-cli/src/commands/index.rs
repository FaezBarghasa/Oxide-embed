use crate::commands::pipeline::{embed_and_store_chunks, parse_and_store_files};
use oxide_core::error::{OxideError, Result};
use oxide_core::{OxideConfig, OxideManifest};
use oxide_db::{ProjectStore, SurrealProjectStore};
use oxide_ml::device::{device_name, optimal_batch_size};
use oxide_ml::{Embedder, UnifiedEmbedder};
use oxide_parser::{AnatomyScanner, DocLinker, ProjectWalker};
use std::path::Path;
use std::time::Instant;

pub async fn handle_index(
    project_root: &Path,
    name_override: Option<String>,
    force: bool,
    device_override: Option<&str>,
    batch_size_override: Option<usize>,
) -> Result<()> {
    let oxide_dir = crate::commands::init::ensure_initialized(project_root, name_override)?;

    let manifest = OxideManifest::load_from_dir(&oxide_dir)?;
    let config = OxideConfig::load_from_dir(&oxide_dir)?;
    let db_path = manifest.db_path(&oxide_dir);
    let store = SurrealProjectStore::open(&db_path).await?;

    let start_time = Instant::now();
    println!(
        "Indexing & Cognifying project '{}'...",
        manifest.project_name
    );

    let device_pref = device_override.unwrap_or(&config.embedding.device);
    let embedder = UnifiedEmbedder::new_offline_with_device(device_pref);
    let dev = embedder.device();
    let dev_label = device_name(dev);

    // Ensure database vector index matches the active embedder's dimension
    store.ensure_vector_dimension(embedder.dimension()).await?;

    // Auto-calculate maximum optimal batch size for device if not explicitly overridden
    let batch_size = batch_size_override
        .unwrap_or_else(|| optimal_batch_size(dev))
        .max(1);

    println!(
        "Hardware accelerator active: {} | Batch size: {}",
        dev_label, batch_size
    );

    let walker = ProjectWalker::new(
        project_root,
        manifest.project_id.clone(),
        config.index.max_file_kb,
        config.index.ignore.clone(),
    );

    let files = tokio::task::spawn_blocking(move || walker.walk())
        .await
        .map_err(|e| OxideError::Other(e.to_string()))??;
    println!("Found {} indexable files", files.len());

    let model_migrated = manifest.embedding.dimension != embedder.dimension()
        || manifest.embedding.model != embedder.name();
    let force = force || model_migrated;
    if model_migrated {
        println!(
            "Embedding model change detected ({} [{}] -> {} [{} dims]). Re-indexing all project vectors...",
            manifest.embedding.model,
            manifest.embedding.dimension,
            embedder.name(),
            embedder.dimension()
        );
    }

    // Fetch existing files hash map from DB if not force
    let mut existing_hashes = std::collections::HashMap::new();
    if !force {
        let sql = "SELECT id, content_hash FROM file;";
        if let Ok(mut res) = store.db().query(sql).await {
            let raw_rows: Vec<serde_json::Value> = res.take(0).unwrap_or_default();
            for r in raw_rows {
                let id_str = match r.get("id") {
                    Some(serde_json::Value::String(s)) => {
                        s.strip_prefix("file:").unwrap_or(s).to_string()
                    }
                    Some(val) => val.to_string(),
                    None => continue,
                };
                if let Some(h) = r.get("content_hash").and_then(|v| v.as_str()) {
                    existing_hashes.insert(id_str, h.to_string());
                }
            }
        }
    }

    let active_files: Vec<(&oxide_core::FileRecord, &String)> = files
        .iter()
        .filter(|(file_record, _)| {
            force
                || !existing_hashes
                    .get(&file_record.id.0)
                    .is_some_and(|prev_hash| file_record.content_hash.as_ref() == Some(prev_hash))
        })
        .map(|(f, c)| (f, c))
        .collect();

    let mut parsed =
        parse_and_store_files(&active_files, config.index.chunk_max_tokens, &store, true).await?;
    let total_symbols = parsed.total_symbols;
    let total_call_edges = parsed.total_call_edges;
    let total_import_edges = parsed.total_import_edges;
    let all_project_symbols = std::mem::take(&mut parsed.symbols);

    let total_chunks = embed_and_store_chunks(
        &mut parsed.chunks,
        &embedder,
        &manifest,
        &store,
        batch_size,
    )
    .await?;

    // 2. Second Pass: ECL Pipeline (Doc Section Extraction and Doc-to-Symbol Linking)
    let mut total_doc_sections = 0;
    let mut total_doc_references = 0;
    println!("Extracting documentation sections and linking to knowledge graph...");
    let mut all_sections = Vec::new();
    let mut all_doc_refs = Vec::new();

    for (file_record, content) in &files {
        let is_markdown = file_record.relative_path.ends_with(".md")
            || file_record.relative_path.ends_with(".markdown")
            || file_record.relative_path.ends_with(".rst");

        if is_markdown {
            let sections = DocLinker::extract_doc_sections(&file_record.relative_path, content);
            for section in sections {
                let edges = DocLinker::link_sections_to_symbols(
                    std::slice::from_ref(&section),
                    &all_project_symbols,
                );
                all_doc_refs.extend(edges);
                all_sections.push(section);
            }
        }
    }

    // Batched doc section embedding
    if !all_sections.is_empty() {
        for section_batch in all_sections.chunks_mut(batch_size) {
            let texts: Vec<String> = section_batch.iter().map(|s| s.content.clone()).collect();
            if let Ok(embeddings) = embedder.embed_batch(&texts).await {
                for (section, emb) in section_batch.iter_mut().zip(embeddings) {
                    section.embedding = Some(emb);
                    store.upsert_doc_section(section).await?;
                    total_doc_sections += 1;
                }
            } else {
                for section in section_batch {
                    store.upsert_doc_section(section).await?;
                    total_doc_sections += 1;
                }
            }
        }
    }

    for edge in &all_doc_refs {
        let _ = store.upsert_doc_reference(edge).await;
        total_doc_references += 1;
    }

    // 3. Build & Save Anatomy Index
    let anatomy_index = AnatomyScanner::scan_project(project_root, None)?;
    let anatomy_path = oxide_dir.join("anatomy_index.json");
    if let Ok(json) = serde_json::to_string_pretty(&anatomy_index) {
        let _ = std::fs::write(anatomy_path, json);
    }

    let elapsed = start_time.elapsed();
    let total_embedded = total_chunks + total_doc_sections;
    let throughput = if elapsed.as_secs_f32() > 0.0 {
        total_embedded as f32 / elapsed.as_secs_f32()
    } else {
        total_embedded as f32
    };

    println!("Indexing completed in {:.2?}", elapsed);
    println!("  Accelerator:            {}", dev_label);
    println!("  Throughput:             {:.1} vectors/sec", throughput);
    println!("  Files indexed:          {}", files.len());
    println!("  Symbols extracted:      {}", total_symbols);
    println!("  Chunks indexed:         {}", total_chunks);
    println!("  Call edges created:     {}", total_call_edges);
    println!("  Import edges created:   {}", total_import_edges);
    println!("  Doc sections linked:    {}", total_doc_sections);
    println!("  Doc references created: {}", total_doc_references);

    if model_migrated {
        let mut updated_manifest = manifest;
        updated_manifest.embedding.model = embedder.name().to_string();
        updated_manifest.embedding.dimension = embedder.dimension();
        let _ = updated_manifest.save_to_dir(&oxide_dir);
    }

    Ok(())
}
