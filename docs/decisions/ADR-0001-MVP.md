# ADR 0001 · MVP stack and scan boundary

**Accepted for M00.** Choose stable Rust with Axum/Tokio for async HTTP and orchestration, Serde for structured inputs, and Reqwest for bounded GitHub and intelligence requests. A separate Rust library boundary keeps the same deterministic scanner usable from CLI and web. Use Petgraph once a dependency graph needs traversal and TypeScript/Tailwind with static Next.js output when the UI lands. Static output supports one deployed service and adds Node at build time.

One hosted process and bounded local fixtures fit the first milestones. Broker, database, account system, live resolution, and additional package formats have no MVP dependency. Select crate versions and verify the application toolchain when the milestone first needs them. Prefer typed errors and borrowed inputs where they simplify ownership. Verify the scanner library contract independently of the network.

Limit ingestion to GitHub Git objects and scope matching to supported public-registry evidence. [Architecture](../ARCHITECTURE.md) · [Product specification](../PRODUCT_SPEC.md) · [Knowledge index](../INDEX.md)
