# Product specification

Nightjar helps maintainers triage dependency risks in public GitHub repositories. The user supplies a repository HTTPS URL and optionally a full 40-hex commit SHA. The default branch head is resolved once per scan.

MVP inputs are repository-owned Cargo.lock v3/v4 and package-lock.json v2/v3, including nested projects. Matching initially covers identifiable crates.io and public npm occurrences. Local, alternative registry, Git and ambiguous origins remain inventory evidence with coverage limitations. Matching uses free, pinned intelligence. See [detection methodology](DETECTION_METHODOLOGY.md).

## Report contract

Each report identifies the canonical repository, immutable commit, lockfile path and blob identity, scanner version, and intelligence snapshot. Findings identify the package version and origin, evidence and provenance, paths when derivable, coverage limitations, and remediation with a source and known constraints. Severity follows published evidence. Confidence follows evidence quality. Mark unknown values explicitly.

Heuristic detection is deferred and reported as not evaluated, never as zero findings. Reactivation requires an independently reviewed, family-separated held-out corpus and a candidate meeting every [heuristic gate](QUALITY_GATES.md#fixtures-and-correctness).

| Scan state | Meaning |
| --- | --- |
| Complete | Supported in-scope inputs and configured intelligence were processed |
| Partial | Some usable inputs were processed and identifiable coverage gaps remain |
| Unsupported | Inspection establishes there is no supported input within scope |
| Failed | An error prevented reliable results or a trustworthy coverage decision |

A complete scan with zero matches makes a claim about configured data and supported inputs at that revision. Observed dependency presence leaves runtime reachability unknown. Reports distinguish vulnerability matches, published malware matches, suspicious signals and maintenance signals. Unknown fixes and unresolved edges remain explicit.

## Differentiator under test

Measure whether maintainers can trace each finding back to the exact commit, occurrence, affected version, source record, and dependency path when it can be recovered. [Quality gates](QUALITY_GATES.md) defines comparative evaluation.

MVP excludes private repository access, accounts, paid intelligence, mandatory AI, and additional ecosystems and formats. Public branding uses “Nightjar dependency scanner”. Check package namespaces before publishing. [Existing project with the same name](https://github.com/b3n3d1ck/nightjar)

[Knowledge index](INDEX.md)
