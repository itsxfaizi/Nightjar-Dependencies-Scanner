# ADR 0003 · Native dependency adjacency

Use ordered occurrence indexes and adjacency lists for M04. The required operations are bounded shortest-path search, cycle-safe traversal, and retention of unresolved edge evidence. Native collections support those operations directly and keep serialized node identity independent of an external graph representation.

Petgraph provides broader graph algorithms and mutable graph storage. Add it if measured future requirements need those capabilities. M04 needs a fixed graph built once from immutable parser output. [Architecture](../ARCHITECTURE.md) · [Graph contract](../ARCHITECTURE.md#m04-dependency-graph)
