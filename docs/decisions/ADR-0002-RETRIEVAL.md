# ADR 0002 · Deterministic retrieval baseline

**Accepted for M00.** Use ripgrep and exact file reads. Graphify has an optional development-only path after source is representative and a paired benchmark justifies the cost. The workspace initially contains only the harness and documents, so indexing now would measure a different task from code navigation.

Use a content fingerprint and revision to verify any future index, and fall back immediately when the graph is absent, stale or disagrees with source. Keep graph output and package tooling out of runtime and ignore local graph outputs. [Benchmark protocol](../QUALITY_GATES.md#retrieval-benchmark) · [Knowledge index](../INDEX.md)
