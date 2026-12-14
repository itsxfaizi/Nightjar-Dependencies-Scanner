# Threat model

Assets include the service's outbound network, resource budgets, integrity of findings, source provenance, and availability. Threat actors can control inputs, repository content, upstream prose and request volume. Boundaries separate browser from API, API from GitHub and intelligence origins, untrusted bytes from parsers, and reports from consumers. External content and metadata are untrusted even when transported over HTTPS.

| STRIDE | Abuse case | Control and synthetic verification |
| --- | --- | --- |
| Spoofing | User input or upstream metadata points outside GitHub | Fixed destination, no redirects, typed URL segments. Mock malformed hosts, authorities and redirect responses |
| Tampering | Ref changes during a scan, paths are forged, origin is spoofed | Resolve once, verify object identity, treat paths as data, preserve registry origin. Test inconsistent IDs, paths, entry modes and registry evidence |
| Repudiation | Report lacks a traceable source for a finding | Record commit, lockfile/hash, scanner version and snapshot evidence. Validate trace back to fixture sources |
| Information disclosure | Malformed upstream bodies or repository metadata enter logs or HTML | Minimize and redact logs, render strings as text, validate output links, render no raw advisory HTML. Use inert sentinel strings |
| Denial of service | Huge responses, deep documents, retry storms, cycles and excessive requests | Stream caps, bounded parser depth and work, capped concurrency, deadlines and path traversal. Use bounded synthetic fixtures and mocks |
| Elevation of privilege | Repository code, links or hooks influence process behavior | No checkout or code execution, no package installation, no remote payload fetching. Verify allowlisted reads and no filesystem materialization |

Separate ingestion from parser trust. CI fixtures may be generated only from trusted, synthetic inputs. A missing or stale upstream feed, ambiguous origin or unresolved edge must surface as limited coverage. Public deployment also requires ingress limits and an abuse smoke test (M09). [Ingress budget](ARCHITECTURE.md#initial-limits-and-outcomes)

[Knowledge index](INDEX.md)
