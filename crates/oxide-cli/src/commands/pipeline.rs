use crate::progress::ProgressBar;
use oxide_core::FileRecord;
use oxide_core::chunk::ChunkRecord;
use oxide_core::error::{OxideError, Result};
use oxide_core::manifest::OxideManifest;
use oxide_core::symbol::{CallEdge, ImportEdge, SymbolRecord};
use oxide_db::{ProjectStore, SurrealProjectStore};
use oxide_ml::{Embedder, UnifiedEmbedder};
use oxide_parser::languages::get_extractor;
use oxide_parser::{Chunker, Language};
use std::sync::atomic::{AtomicUsize, Ordering};

pub struct ParsedWorkspace {
    pub symbols: Vec<SymbolRecord>,
    pub chunks: Vec<ChunkRecord>,
    pub total_symbols: usize,
    pub total_call_edges: usize,
    pub total_import_edges: usize,
}

pub async fn parse_and_store_files(
    files: &[(&FileRecord, &String)],
    chunk_max_tokens: usize,
    store: &SurrealProjectStore,
    mark_stale: bool,
) -> Result<ParsedWorkspace> {
    if files.is_empty() {
        return Ok(ParsedWorkspace {
            symbols: Vec::new(),
            chunks: Vec::new(),
            total_symbols: 0,
            total_call_edges: 0,
            total_import_edges: 0,
        });
    }

    let mut pb = ProgressBar::new("Parsing", files.len());
    let total_files = files.len();

    // Parallel AST extraction & chunking across CPU cores
    let owned_inputs: Vec<(FileRecord, String)> = files
        .iter()
        .map(|(f, c)| ((*f).clone(), (*c).clone()))
        .collect();

    let (parsed_files, all_symbols, all_calls, all_imports, all_chunks) =
        tokio::task::spawn_blocking(move || {
            let chunker = Chunker::new(chunk_max_tokens);
            let workers = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4)
                .clamp(1, 16)
                .min(owned_inputs.len());
            let next_idx = AtomicUsize::new(0);
            struct WorkerOutput {
                files: Vec<FileRecord>,
                symbols: Vec<SymbolRecord>,
                calls: Vec<CallEdge>,
                imports: Vec<ImportEdge>,
                chunks: Vec<ChunkRecord>,
            }
            let mut per_worker: Vec<WorkerOutput> = Vec::with_capacity(workers);

            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(workers);
                for _ in 0..workers {
                    handles.push(s.spawn(|| {
                        let mut f_out = Vec::new();
                        let mut s_out = Vec::new();
                        let mut c_out = Vec::new();
                        let mut i_out = Vec::new();
                        let mut ch_out = Vec::new();

                        loop {
                            let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                            if idx >= owned_inputs.len() {
                                break;
                            }
                            let (file_record, content) = &owned_inputs[idx];
                            let lang = Language::from_path(&file_record.relative_path);
                            let syms = if let Some(extractor) = get_extractor(lang) {
                                let syms = extractor.extract_symbols(&file_record.id, content);
                                let calls =
                                    extractor.extract_call_edges(&file_record.id, content, &syms);
                                let imports =
                                    extractor.extract_import_edges(&file_record.id, content);
                                c_out.extend(calls);
                                i_out.extend(imports);
                                syms
                            } else {
                                Vec::new()
                            };

                            let chunks = chunker.chunk_file(&file_record.id, content, &syms);
                            s_out.extend(syms);
                            ch_out.extend(chunks);
                            f_out.push(file_record.clone());
                        }
                        WorkerOutput {
                            files: f_out,
                            symbols: s_out,
                            calls: c_out,
                            imports: i_out,
                            chunks: ch_out,
                        }
                    }));
                }

                for h in handles {
                    if let Ok(res) = h.join() {
                        per_worker.push(res);
                    }
                }
            });

            let mut files_acc = Vec::with_capacity(owned_inputs.len());
            let mut syms_acc = Vec::new();
            let mut calls_acc = Vec::new();
            let mut imports_acc = Vec::new();
            let mut chunks_acc = Vec::new();
            for w in per_worker {
                files_acc.extend(w.files);
                syms_acc.extend(w.symbols);
                calls_acc.extend(w.calls);
                imports_acc.extend(w.imports);
                chunks_acc.extend(w.chunks);
            }
            (files_acc, syms_acc, calls_acc, imports_acc, chunks_acc)
        })
        .await
        .map_err(|e| OxideError::Other(e.to_string()))?;

    pb.set(total_files);
    pb.finish();

    store.upsert_files_batch(&parsed_files).await?;
    if mark_stale {
        let paths: Vec<String> = parsed_files
            .iter()
            .map(|f| f.relative_path.clone())
            .collect();
        let _ = store.mark_mental_models_stale_for_files(&paths).await;
    }

    store.upsert_symbols_batch(&all_symbols).await?;
    store.upsert_call_edges_batch(&all_calls).await?;
    store.upsert_import_edges_batch(&all_imports).await?;

    Ok(ParsedWorkspace {
        total_symbols: all_symbols.len(),
        total_call_edges: all_calls.len(),
        total_import_edges: all_imports.len(),
        symbols: all_symbols,
        chunks: all_chunks,
    })
}

pub async fn embed_and_store_chunks(
    chunks: &mut [ChunkRecord],
    embedder: &UnifiedEmbedder,
    manifest: &OxideManifest,
    store: &SurrealProjectStore,
    batch_size: usize,
) -> Result<usize> {
    let total = chunks.len();
    if total == 0 {
        return Ok(0);
    }

    let mut pb = ProgressBar::new("Embedding", total);
    let mut active_dim = embedder.dimension();
    let mut pending_write: Option<tokio::task::JoinHandle<Result<()>>> = None;
    let mut total_written = 0usize;
    let mut offset = 0usize;

    while offset < total {
        let end = (offset + batch_size).min(total);
        let texts: Vec<String> = chunks[offset..end].iter().map(|c| c.text.clone()).collect();
        let embeddings = embedder.embed_batch(&texts).await?;

        let new_dim = embedder.dimension();
        if new_dim != active_dim {
            // Runtime OOM fallback changed the embedding dimension mid-run:
            // flush pending writes, migrate DB vector index, and re-embed earlier chunks cleanly.
            if let Some(handle) = pending_write.take() {
                handle
                    .await
                    .map_err(|e| OxideError::Other(e.to_string()))??;
            }
            store.ensure_vector_dimension(new_dim).await?;
            active_dim = new_dim;
            total_written = 0;

            if offset > 0 {
                pb.set(0);
                let mut prev_off = 0usize;
                while prev_off < offset {
                    let prev_end = (prev_off + batch_size).min(offset);
                    let prev_slice = &mut chunks[prev_off..prev_end];
                    let prev_texts: Vec<String> =
                        prev_slice.iter().map(|c| c.text.clone()).collect();
                    let prev_embs = embedder.embed_batch(&prev_texts).await?;
                    let model_name = embedder.name();
                    for (chunk, emb) in prev_slice.iter_mut().zip(prev_embs) {
                        chunk.embedding = Some(emb);
                        chunk.embedding_model = Some(model_name.clone());
                        chunk.embedding_dim = Some(new_dim);
                        chunk.vector_set_id = Some(manifest.embedding.vector_set_id.clone());
                    }
                    store.upsert_chunks_batch(prev_slice).await?;
                    total_written += prev_slice.len();
                    pb.set(total_written);
                    prev_off = prev_end;
                }
            }
        }

        let batch_slice = &mut chunks[offset..end];
        let model_name = embedder.name();
        for (chunk, emb) in batch_slice.iter_mut().zip(embeddings) {
            chunk.embedding = Some(emb);
            chunk.embedding_model = Some(model_name.clone());
            chunk.embedding_dim = Some(active_dim);
            chunk.vector_set_id = Some(manifest.embedding.vector_set_id.clone());
        }

        // Wait for previous DB write before spawning the next one so GPU & DB overlap cleanly
        if let Some(handle) = pending_write.take() {
            handle
                .await
                .map_err(|e| OxideError::Other(e.to_string()))??;
        }
        let batch_owned = batch_slice.to_vec();
        let store_cloned = store.clone();
        pending_write = Some(tokio::spawn(async move {
            store_cloned.upsert_chunks_batch(&batch_owned).await
        }));

        total_written += end - offset;
        pb.set(total_written);
        offset = end;
    }

    if let Some(handle) = pending_write.take() {
        handle
            .await
            .map_err(|e| OxideError::Other(e.to_string()))??;
    }

    pb.finish();
    Ok(total_written)
}
