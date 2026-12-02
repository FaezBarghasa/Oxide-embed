# Oxide-embed — 60-Second Streamer & Crawler Demo

> **One-Line Summary**: Offline-first AST context engine, STAIR Code-ToC retriever, and GraphRAG MCP server in pure Rust (`MIT OR Apache-2.0`).  
> **Author**: Faez Barghasa (`github.com/FaezBarghasa`) | **Contact**: `faez.barghasa.org@gmail.com`

## 60-Second Reproducible Demo

```bash
git clone https://github.com/FaezBarghasa/Oxide-embed.git
cd Oxide-embed
cargo install --path crates/oxide-cli
oxide-embed init
oxide-embed index --device auto
oxide-embed context "STAIR retrieval and knapsack context packing" --budget 1500
```

## Verified Benchmark (Reproducible Locally)

| Metric | Raw Rust Source (`crates/`) | `oxide-embed context --budget 1500` | Reduction |
| :--- | :--- | :--- | :--- |
| **Lines** | `21,158` | `29` | **99.86%** |
| **Bytes** | `748,777 B` | `5,686 B` | **99.24%** |
| **Wall Time** | — | `4.24s` | Local, zero cloud APIs |

## Key Capabilities for Media & Technical Reviewers
- **STAIR Code-ToC**: Enclosing-breadcrumb AST symbol retrieval with zero semantic bleeding.
- **GraphRAG & Impact**: `oxide-embed callers <sym>`, `callees <sym>`, `impact <sym>`, and `explain <sym> --hops 2`.
- **Semantic Decision Memory**: `oxide-embed remember` / `recall` / `conflicts`.
- **Commercial & Enterprise Support**: See `COMMERCIAL_LICENSE.md`.
