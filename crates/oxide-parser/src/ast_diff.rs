use oxide_core::SymbolRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SymbolChangeKind {
    Added,
    Deleted,
    ModifiedSignature {
        old_signature: String,
        new_signature: String,
    },
    ModifiedBody {
        old_lines: usize,
        new_lines: usize,
    },
    Unchanged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolDiff {
    pub symbol_name: String,
    pub symbol_kind: String,
    pub change: SymbolChangeKind,
    pub file_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AstDiffReport {
    pub file_path: String,
    pub total_changes: usize,
    pub diffs: Vec<SymbolDiff>,
    pub summary_markdown: String,
}

pub struct AstDiffEngine;

impl AstDiffEngine {
    /// Compares two sets of extracted AST symbols (e.g. from previous indexed state vs working copy)
    /// to produce a concise, token-lean semantic diff.
    pub fn diff_symbols(
        file_path: &str,
        old_symbols: &[SymbolRecord],
        new_symbols: &[SymbolRecord],
    ) -> AstDiffReport {
        let mut diffs = Vec::new();
        use std::collections::HashMap;

        // Key symbols by unique scoped identifier: kind:qualified_name
        let symbol_key = |s: &SymbolRecord| -> String {
            let qname = s.qualified_name.as_deref().unwrap_or(&s.name);
            format!("{}:{}", s.kind.as_str(), qname)
        };

        let mut old_map: HashMap<String, &SymbolRecord> = HashMap::new();
        for s in old_symbols {
            old_map.insert(symbol_key(s), s);
        }

        let mut new_map: HashMap<String, &SymbolRecord> = HashMap::new();
        for s in new_symbols {
            new_map.insert(symbol_key(s), s);
        }

        // Check added & modified
        for (key, new_sym) in &new_map {
            if let Some(old_sym) = old_map.get(key) {
                let sig_changed = match (&old_sym.signature, &new_sym.signature) {
                    (Some(o), Some(n)) => o != n,
                    (None, None) => false,
                    _ => true,
                };

                let disp_name = new_sym.qualified_name.as_deref().unwrap_or(&new_sym.name);

                if sig_changed {
                    diffs.push(SymbolDiff {
                        symbol_name: disp_name.to_string(),
                        symbol_kind: new_sym.kind.as_str().to_string(),
                        change: SymbolChangeKind::ModifiedSignature {
                            old_signature: old_sym.signature.clone().unwrap_or_default(),
                            new_signature: new_sym.signature.clone().unwrap_or_default(),
                        },
                        file_path: file_path.to_string(),
                    });
                } else if old_sym.fingerprint != new_sym.fingerprint {
                    let old_lines = (old_sym.end_line - old_sym.start_line) + 1;
                    let new_lines = (new_sym.end_line - new_sym.start_line) + 1;
                    diffs.push(SymbolDiff {
                        symbol_name: disp_name.to_string(),
                        symbol_kind: new_sym.kind.as_str().to_string(),
                        change: SymbolChangeKind::ModifiedBody {
                            old_lines,
                            new_lines,
                        },
                        file_path: file_path.to_string(),
                    });
                }
            } else {
                let disp_name = new_sym.qualified_name.as_deref().unwrap_or(&new_sym.name);
                diffs.push(SymbolDiff {
                    symbol_name: disp_name.to_string(),
                    symbol_kind: new_sym.kind.as_str().to_string(),
                    change: SymbolChangeKind::Added,
                    file_path: file_path.to_string(),
                });
            }
        }

        // Check deleted
        for (key, old_sym) in &old_map {
            if !new_map.contains_key(key) {
                let disp_name = old_sym.qualified_name.as_deref().unwrap_or(&old_sym.name);
                diffs.push(SymbolDiff {
                    symbol_name: disp_name.to_string(),
                    symbol_kind: old_sym.kind.as_str().to_string(),
                    change: SymbolChangeKind::Deleted,
                    file_path: file_path.to_string(),
                });
            }
        }

        diffs.sort_by(|a, b| a.symbol_name.cmp(&b.symbol_name));

        let mut md = String::new();
        md.push_str(&format!("### 🌲 AST Semantic Diff: `{}`\n", file_path));
        if diffs.is_empty() {
            md.push_str("_No AST symbol changes detected (identical interface & body)._\n");
        } else {
            md.push_str("| Symbol | Kind | Change Type | Detail |\n");
            md.push_str("|---|---|---|---|\n");
            for d in &diffs {
                let (change_type, detail) = match &d.change {
                    SymbolChangeKind::Added => ("➕ Added", "New symbol introduced".to_string()),
                    SymbolChangeKind::Deleted => ("❌ Deleted", "Symbol removed".to_string()),
                    SymbolChangeKind::ModifiedSignature {
                        old_signature,
                        new_signature,
                    } => (
                        "⚠️ Sig Changed",
                        format!("`{}` ➔ `{}`", old_signature, new_signature),
                    ),
                    SymbolChangeKind::ModifiedBody {
                        old_lines,
                        new_lines,
                    } => {
                        let desc = if old_lines == new_lines {
                            format!(
                                "Body logic rewritten ({} lines, fingerprint updated)",
                                new_lines
                            )
                        } else {
                            format!("Body modified (lines: {} ➔ {})", old_lines, new_lines)
                        };
                        ("✏️ Body Modified", desc)
                    }
                    SymbolChangeKind::Unchanged => ("Unchanged", String::new()),
                };
                md.push_str(&format!(
                    "| `{}` | `{}` | {} | {} |\n",
                    d.symbol_name, d.symbol_kind, change_type, detail
                ));
            }
        }

        AstDiffReport {
            file_path: file_path.to_string(),
            total_changes: diffs.len(),
            diffs,
            summary_markdown: md,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_core::SymbolKind;

    #[test]
    fn test_ast_diff_detection() {
        let file_id = oxide_core::FileId::from_relative_path("src/math.rs");
        let sym_old = SymbolRecord {
            id: oxide_core::SymbolId::new(&file_id, "calculate"),
            file_id: file_id.clone(),
            kind: SymbolKind::Function,
            name: "calculate".into(),
            qualified_name: None,
            start_line: 1,
            end_line: 10,
            signature: Some("fn calculate(x: i32) -> i32".into()),
            doc: None,
            fingerprint: "hash_old".into(),
            is_macro_node: false,
            parent_id: None,
            breadcrumbs: vec![],
            summary: None,
        };

        let sym_new_sig = SymbolRecord {
            id: oxide_core::SymbolId::new(&file_id, "calculate"),
            file_id: file_id.clone(),
            kind: SymbolKind::Function,
            name: "calculate".into(),
            qualified_name: None,
            start_line: 1,
            end_line: 12,
            signature: Some("fn calculate(x: i32, y: i32) -> Result<i32>".into()),
            doc: None,
            fingerprint: "hash_new".into(),
            is_macro_node: false,
            parent_id: None,
            breadcrumbs: vec![],
            summary: None,
        };

        let report = AstDiffEngine::diff_symbols("src/math.rs", &[sym_old], &[sym_new_sig]);
        assert_eq!(report.total_changes, 1);
        assert!(matches!(
            report.diffs[0].change,
            SymbolChangeKind::ModifiedSignature { .. }
        ));
        assert!(report.summary_markdown.contains("Sig Changed"));
    }
}
