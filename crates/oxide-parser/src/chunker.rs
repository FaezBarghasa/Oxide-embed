use crate::outline::OutlineGenerator;
use chrono::Utc;
use oxide_core::id::{ChunkId, FileId, bytes_to_hex};
use oxide_core::{ChunkKind, ChunkRecord, SymbolRecord};
use sha2::{Digest, Sha256};

pub struct Chunker {
    chunk_max_tokens: usize,
}

impl Chunker {
    pub fn new(chunk_max_tokens: usize) -> Self {
        Self { chunk_max_tokens }
    }

    pub fn chunk_max_tokens(&self) -> usize {
        self.chunk_max_tokens
    }

    pub fn chunk_file(
        &self,
        file_id: &FileId,
        content: &str,
        symbols: &[SymbolRecord],
    ) -> Vec<ChunkRecord> {
        self.chunk_file_cast(file_id, content, symbols, self.chunk_max_tokens, 35)
    }

    /// cAST: Structural Chunking via Abstract Syntax Tree (arXiv:2506.15655).
    ///
    /// Recursively breaks down oversized AST nodes into cohesive syntactic sub-blocks
    /// and agglomerates undersized sibling nodes under size constraints to optimize
    /// retrieval entropy and guarantee syntactically valid chunks.
    pub fn chunk_file_cast(
        &self,
        file_id: &FileId,
        content: &str,
        symbols: &[SymbolRecord],
        max_chunk_tokens: usize,
        min_chunk_tokens: usize,
    ) -> Vec<ChunkRecord> {
        let mut chunks = Vec::new();
        let content_lines: Vec<&str> = content.lines().collect();
        let now = Utc::now();

        // 1. File Outline Chunk
        if !symbols.is_empty() {
            let outline = OutlineGenerator::generate_outline(symbols);
            let mut hasher = Sha256::new();
            hasher.update(outline.as_bytes());
            let hash = bytes_to_hex(&hasher.finalize());

            let chunk_id = ChunkId::new(file_id, None, ChunkKind::FileOutline.as_str(), &hash);
            chunks.push(ChunkRecord {
                id: chunk_id,
                file_id: file_id.clone(),
                symbol_id: None,
                kind: ChunkKind::FileOutline,
                text: outline.clone(),
                outline: Some(outline),
                content_hash: hash,
                start_line: 1,
                end_line: content_lines.len().max(1),
                embedding: None,
                embedding_model: None,
                embedding_dim: None,
                vector_set_id: None,
                updated_at: now,
            });
        }

        // 2. Process Symbols with cAST Decomposition & Agglomeration
        let mut pending_small_symbols: Vec<(&SymbolRecord, String, usize, usize)> = Vec::new();

        let flush_small_symbols =
            |pending: &mut Vec<(&SymbolRecord, String, usize, usize)>,
             chunks: &mut Vec<ChunkRecord>| {
                if pending.is_empty() {
                    return;
                }
                let (first_sym, _, start_line, _) = match pending.first() {
                    Some(f) => *f,
                    None => return,
                };
                let end_line = pending.last().map(|p| p.3).unwrap_or(start_line);
                let combined_text: String = pending
                    .iter()
                    .map(|(_, text, _, _)| text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");

                let mut hasher = Sha256::new();
                hasher.update(combined_text.as_bytes());
                let hash = bytes_to_hex(&hasher.finalize());

                let first_sym_id = &first_sym.id;
                let chunk_id = ChunkId::new(
                    file_id,
                    Some(first_sym_id),
                    ChunkKind::SymbolChunk.as_str(),
                    &hash,
                );

                chunks.push(ChunkRecord {
                    id: chunk_id,
                    file_id: file_id.clone(),
                    symbol_id: Some(first_sym_id.clone()),
                    kind: ChunkKind::SymbolChunk,
                    text: combined_text,
                    outline: Some(format!("Agglomerated {} small symbols", pending.len())),
                    content_hash: hash,
                    start_line,
                    end_line,
                    embedding: None,
                    embedding_model: None,
                    embedding_dim: None,
                    vector_set_id: None,
                    updated_at: now,
                });
                pending.clear();
            };

        for sym in symbols {
            if sym.start_line > 0
                && sym.end_line >= sym.start_line
                && sym.start_line <= content_lines.len()
            {
                let start_idx = sym.start_line - 1;
                let end_idx = sym.end_line.min(content_lines.len());
                let symbol_text = content_lines[start_idx..end_idx].join("\n");
                let approx_tokens = symbol_text.len() / 4;

                // Case A: Undersized leaf node -> buffer for sibling agglomeration
                if approx_tokens < min_chunk_tokens && sym.end_line - sym.start_line < 6 {
                    pending_small_symbols.push((sym, symbol_text, sym.start_line, sym.end_line));
                    let current_buffered: usize = pending_small_symbols
                        .iter()
                        .map(|(_, t, _, _)| t.len() / 4)
                        .sum();
                    if current_buffered >= max_chunk_tokens / 2 {
                        flush_small_symbols(&mut pending_small_symbols, &mut chunks);
                    }
                    continue;
                }

                // Flush any small symbols before handling a normal or large symbol
                flush_small_symbols(&mut pending_small_symbols, &mut chunks);

                // Case B: Oversized AST Node -> Syntactic sub-block decomposition
                if approx_tokens > max_chunk_tokens && (end_idx - start_idx) > 30 {
                    let target_lines = (max_chunk_tokens * 3 / 4).clamp(20, 60);
                    let mut current_line = start_idx;
                    let mut part_idx = 1;

                    while current_line < end_idx {
                        let next_line = find_syntactic_boundary(
                            &content_lines,
                            current_line,
                            end_idx,
                            target_lines,
                        );
                        let sub_block = content_lines[current_line..next_line].join("\n");
                        let sub_text = format!(
                            "// [cAST Part {} in {}]\n{}",
                            part_idx,
                            sym.signature.as_deref().unwrap_or(&sym.name),
                            sub_block
                        );

                        let mut hasher = Sha256::new();
                        hasher.update(sub_text.as_bytes());
                        let hash = bytes_to_hex(&hasher.finalize());

                        let chunk_id = ChunkId::new(
                            file_id,
                            Some(&sym.id),
                            &format!("{}_{}", ChunkKind::SymbolChunk.as_str(), part_idx),
                            &hash,
                        );

                        chunks.push(ChunkRecord {
                            id: chunk_id,
                            file_id: file_id.clone(),
                            symbol_id: Some(sym.id.clone()),
                            kind: ChunkKind::SymbolChunk,
                            text: sub_text,
                            outline: sym.signature.clone(),
                            content_hash: hash,
                            start_line: current_line + 1,
                            end_line: next_line,
                            embedding: None,
                            embedding_model: None,
                            embedding_dim: None,
                            vector_set_id: None,
                            updated_at: now,
                        });

                        current_line = next_line;
                        part_idx += 1;
                    }
                } else {
                    // Case C: Standard self-contained symbol chunk
                    let mut hasher = Sha256::new();
                    hasher.update(symbol_text.as_bytes());
                    let hash = bytes_to_hex(&hasher.finalize());

                    let chunk_id = ChunkId::new(
                        file_id,
                        Some(&sym.id),
                        ChunkKind::SymbolChunk.as_str(),
                        &hash,
                    );

                    chunks.push(ChunkRecord {
                        id: chunk_id,
                        file_id: file_id.clone(),
                        symbol_id: Some(sym.id.clone()),
                        kind: ChunkKind::SymbolChunk,
                        text: symbol_text,
                        outline: sym.signature.clone(),
                        content_hash: hash,
                        start_line: sym.start_line,
                        end_line: sym.end_line,
                        embedding: None,
                        embedding_model: None,
                        embedding_dim: None,
                        vector_set_id: None,
                        updated_at: now,
                    });
                }
            }
        }

        // Flush any remaining small symbols
        flush_small_symbols(&mut pending_small_symbols, &mut chunks);

        // 3. Fallback file summary if no symbols extracted
        if chunks.is_empty() && !content.trim().is_empty() {
            let mut hasher = Sha256::new();
            hasher.update(content.as_bytes());
            let hash = bytes_to_hex(&hasher.finalize());

            let chunk_id = ChunkId::new(file_id, None, ChunkKind::FileSummary.as_str(), &hash);
            chunks.push(ChunkRecord {
                id: chunk_id,
                file_id: file_id.clone(),
                symbol_id: None,
                kind: ChunkKind::FileSummary,
                text: content.to_string(),
                outline: None,
                content_hash: hash,
                start_line: 1,
                end_line: content_lines.len().max(1),
                embedding: None,
                embedding_model: None,
                embedding_dim: None,
                vector_set_id: None,
                updated_at: now,
            });
        }

        chunks
    }
}

/// Identifies clean syntactic boundaries (blank lines, statement terminators `;` / `}`,
/// or statement keywords at base indentation) to prevent cutting through the middle of expressions.
fn find_syntactic_boundary(
    lines: &[&str],
    start: usize,
    end: usize,
    target_lines: usize,
) -> usize {
    if end <= start + target_lines {
        return end;
    }

    let min_split = start + (target_lines / 2).max(10);
    let max_split = (start + target_lines + (target_lines / 2)).min(end);

    let mut best_split = (start + target_lines).min(end);
    let mut best_score = 0;

    for i in min_split..max_split {
        if i >= lines.len() {
            break;
        }
        let line = lines[i].trim_end();
        let trimmed = line.trim_start();

        // 1. Blank line followed by code: optimal boundary
        if trimmed.is_empty() && i + 1 < end {
            let next_trimmed = lines[i + 1].trim_start();
            if !next_trimmed.is_empty() {
                best_split = i + 1;
                best_score = 100;
                break;
            }
        }

        // 2. Statement terminator (`;` or `}`)
        let indent = line.len() - trimmed.len();
        if trimmed.ends_with(';') || trimmed.ends_with('}') {
            let score = 50 + (16usize.saturating_sub(indent));
            if score > best_score {
                best_score = score;
                best_split = i + 1;
            }
        }

        // 3. Statement starters at base indentation
        if i + 1 < end {
            let next_trimmed = lines[i + 1].trim_start();
            if next_trimmed.starts_with("let ")
                || next_trimmed.starts_with("match ")
                || next_trimmed.starts_with("if ")
                || next_trimmed.starts_with("for ")
                || next_trimmed.starts_with("while ")
                || next_trimmed.starts_with("loop ")
                || next_trimmed.starts_with("pub ")
                || next_trimmed.starts_with("fn ")
                || next_trimmed.starts_with("return ")
            {
                let score = 60 + (16usize.saturating_sub(indent));
                if score > best_score {
                    best_score = score;
                    best_split = i + 1;
                }
            }
        }
    }

    best_split
}
