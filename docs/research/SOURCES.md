# Primary source register

Reviewed 2026-12-09. Repository links pin revisions. SHA-256 values for live endpoints identify bytes observed during review. The live responses are referenced here and were not vendored. Their contents can change. Check per-record and third-party terms before copying material.

## Schemas, records and comparators

| Source | License | Verified evidence and limit |
| --- | --- | --- |
| [OSV schema at 55b2125](https://github.com/ossf/osv-schema/blob/55b2125a1ad8d0fbf636057952b302ecc40ef3b9/docs/schema.md) | Apache-2.0 | Discrete versions and supported ranges contribute to affected versions. Range endpoint semantics, withdrawals and aliases are defined. Source records can still omit or misstate information. |
| [OSV sample GHSA-p6mc-m468-83gw](https://api.osv.dev/v1/vulns/GHSA-p6mc-m468-83gw) | Original GHSA under CC-BY-4.0 | Alias CVE-2020-8203. Lodash introduced 3.7.0 and fixed 4.17.19. Read the affected entry for the specific package. SHA-256 `a0ed80d486cf363f586b0f031e983c68a136f1f58d1a6e2cc3253dc11319dc75`. |
| [OpenSSF malicious packages at 2a305d4](https://github.com/ossf/malicious-packages/blob/2a305d40697e3ca24fa843ac17d6a30e1fbc242d/README.md) | Apache-2.0 | OSV metadata includes reports on typosquats with varying evidence. Use the report's actual version scope and attribution. |
| [OpenSSF sample MAL-2025-48401](https://github.com/ossf/malicious-packages/blob/2a305d40697e3ca24fa843ac17d6a30e1fbc242d/osv/malicious/npm/supplychain-firewall-benchmark-hello/MAL-2025-48401.json) | Apache-2.0 repository terms | Metadata specifies one npm release, 1.10.2. Raw SHA-256 `9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6`. No package payload is needed. |
| [RustSec advisory database at 94bf588](https://github.com/rustsec/advisory-db/blob/94bf588e60c2b4779286058de56a44d65725d6ec/README.md) | CC0-1.0 by default, CC-BY-4.0 for GH imports | Security data for crates.io is exported to OSV and imported into GHSA. Preserve original advisory attribution and treat imports as shared evidence. |
| [GitHub Advisory Database at 11c80c6](https://github.com/github/advisory-database/tree/11c80c63b2667458d0ac185389cd838be92a4fe1) | CC-BY-4.0 | Publishes OSV records and imports upstream sources including RustSec. Per-record review status and original references matter. |
| [OSV-Scanner source command at 58594be](https://github.com/google/osv-scanner/blob/58594be069a2bf3eba57b595d04495917967bb1a/cmd/osv-scanner/scan/source/command.go) | Apache-2.0 | Explicit lockfile inputs reach the scanner. This establishes input wiring. Parser and matcher correctness remain fixture checks. |
| [Cargo Audit at d180e66](https://github.com/rustsec/rustsec/blob/d180e667cab425eab8e252d3b203b822dac964c7/cargo-audit/README.md) | MIT OR Apache-2.0 | Checks Cargo.lock against RustSec. Comparator overlaps with Nightjar on crates.io advisory coverage. |
| [deps.dev API schema at 8151369](https://github.com/google/deps.dev/tree/8151369c7f65d58830ad526fadf24f2bcd4c6f15) · [API v3](https://docs.deps.dev/api/v3/) | Apache-2.0 for source, separate terms for API data | Version metadata and advisory IDs can inform triage. Do not reconstruct lockfile graphs or treat upstream OSV references as independent evidence. |

## Lockfiles and package identity

| Source | License | Verified evidence and limit |
| --- | --- | --- |
| [PURL specification at df21d20](https://github.com/package-url/purl-spec/tree/df21d206934757db4615b4887f83754cc3287459) · [Cargo vectors](https://github.com/package-url/purl-spec/blob/df21d206934757db4615b4887f83754cc3287459/tests/types/cargo-test.json) | MIT repository terms | Ecosystem-specific type rules. Keep lockfile origin evidence independent of coordinate formatting. |
| [Cargo resolver at 3aa504d](https://github.com/rust-lang/cargo/blob/3aa504d00c1072004342af39811b852710553a5d/src/doc/src/reference/resolver.md) · [Cargo v4 fixture](https://github.com/rust-lang/cargo/blob/3aa504d00c1072004342af39811b852710553a5d/tests/testsuite/cargo_add/locked_unchanged/in/Cargo.lock) | MIT OR Apache-2.0 | Fixture contains source, checksum and dependency information. Limited fixture coverage. Lock data can reflect multiple features or platforms. |
| [npm lockfile spec at 6233734](https://github.com/npm/cli/blob/6233734922ff4b9877212ced0b611edaf422efed/docs/lib/content/configuring-npm/package-lock-json.md) · [OSV-Scanner v3 fixture at 58594be](https://github.com/google/osv-scanner/blob/58594be069a2bf3eba57b595d04495917967bb1a/cmd/osv-scanner/scan/source/testdata/locks-scalibr/npm-local/package-lock.json) | npm Artistic-2.0, fixture repository Apache-2.0 | npm packages entries are keyed by install locations. The sample contains workspace, file and registry entries. One fixture does not establish all alias or origin behavior. |

| Live metadata reviewed | SHA-256 | Evidence and terms |
| --- | --- | --- |
| [npm lodash 4.17.21](https://registry.npmjs.org/lodash/4.17.21) | `49938fac33dc7eccdadce7f837a054cc4ae2c6bb965ee547065bf3146b7414b8` | Name, version and integrity, package declares MIT. |
| [crates.io serde 1.0.219](https://crates.io/api/v1/crates/serde/1.0.219) | `c36f027b0e0622be691d563d34939e580b01adfdf3c5d1da163b453364fa7e6e` | Version and checksum, package declares MIT OR Apache-2.0. |
| [deps.dev npm lodash 4.17.21](https://api.deps.dev/v3/systems/npm/packages/lodash/versions/4.17.21) | `e841d6332a8c12e6781a05cf6867bdfe1997872ca7195f5b4586d1d93948ffa6` | Version key, license and advisory IDs. API data subject to service and upstream terms. |

Package licenses above apply to original packages. Use API metadata as evidence and verify data terms before redistribution.

## M02 parser evidence

- [Cargo lockfile encoding](https://github.com/rust-lang/cargo/blob/3aa504d00c1072004342af39811b852710553a5d/src/resolver/encode.rs), MIT OR Apache-2.0. Dependency selectors omit version and source when unneeded for disambiguation. Path packages omit source. [Cargo manifest specification](https://doc.rust-lang.org/cargo/reference/manifest.html) defines declaration and workspace context.
- [npm lockfile specification](https://docs.npmjs.com/cli/v11/configuring-npm/package-lock-json/) explains location keys, symbolic links, bundled package flags, and the configured-registry meaning of npmjs URLs. The pinned npm source and fixture above provide revisioned format evidence. [npm PURL vectors at df21d20](https://github.com/package-url/purl-spec/blob/df21d206934757db4615b4887f83754cc3287459/tests/types/npm-test.json) show scoped packages use an encoded at-sign.
- [OSV-Scalibr package-lock parser at 367ac685cebc](https://github.com/google/osv-scalibr/blob/367ac685cebc/extractor/filesystem/language/javascript/packagelockjson/packagelockjson.go), Apache-2.0. This comparator skips root and link rows and deduplicates packages by name/version. Its registry inference is looser than Nightjar occurrence semantics. [RustSec cargo-lock parser at d180e66](https://github.com/rustsec/rustsec/blob/d180e667cab425eab8e252d3b203b822dac964c7/cargo-lock/src/lockfile.rs), MIT OR Apache-2.0, separates TOML extraction from dependency-tree work.
- [ripgrep Cargo.lock](https://raw.githubusercontent.com/BurntSushi/ripgrep/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f/Cargo.lock), repository Unlicense OR MIT. SHA-256 `4216c9689e2f80812a51abde30731dbbf5f36d404fda3945bb50f10973336361`. Cargo v4 has 64 records, 54 crates.io and 10 source-less local records.
- [npm CLI package-lock.json](https://raw.githubusercontent.com/npm/cli/6233734922ff4b9877212ced0b611edaf422efed/package-lock.json), npm CLI Artistic-2.0 with separate dependency terms. SHA-256 `a6939d16fbbfd2705a4885cfccbf509f4853b57876d0dd2399fac52124d1646d`. npm v3 has 1,202 location records including 16 workspace links without their own versions. The observed lock metadata has 775 installed non-link records without resolved URLs, including 191 bundled records.

## M03 advisory evidence

- [OSV 1.9.3 schema](https://ossf.github.io/osv-schema/#evaluation) documents explicit-version union, ranked events, inclusive last-affected boundaries, limit gating, aliases and withdrawals. The [querybatch API](https://google.github.io/osv.dev/post-v1-querybatch/) returns per-item compact references and cursors. The [details API](https://google.github.io/osv.dev/get-v1-vulns/) returns the full record.
- [GHSA-p6mc-m468-83gw](https://api.osv.dev/v1/vulns/GHSA-p6mc-m468-83gw) comparison snapshot SHA-256 `776af84b6a0ec10872e0ccc26308f3febba55d4e31c5e024de6ad0180aa7b96d`, modified `2025-08-12T21:56:17.174859Z`. Original GHSA is CC-BY-4.0. The M03 download hash differs from the prior M00 API response snapshot. The exact same M03 bytes were used for both matchers. The lodash affected range remains introduced 3.7.0 and fixed 4.17.19.
- Successor baseline: GitHub Advisory Database commit `95c688698ee6767a611e157d7329d11f3e0a1f4b`, file SHA-256 `3c0edf5556b7771a7bba4ec53f05abf701299c1916be6907b1b6671f88c51ed5`, modified `2025-08-12T21:43:38Z`, CC-BY-4.0. Durable fixture: `crates/nightjar-scanner/tests/fixtures/m03-successor/` with `BASELINE.json`, `README.md`, `NOTICE`, advisory, lockfiles, comparator and sole-member ZIP. It preserves the lodash range and finding tuple but is not a historical byte reproduction.
- [OSV-Scanner v2.7.1](https://github.com/google/osv-scanner/releases/tag/v2.7.1), Apache-2.0, commit `02f96a40691c2d155fdda799af436e111231e365`. Verified Linux amd64 release SHA-256 `fb7dab19a8bd9bbe5c3189f09d4b7ee1820c9553a23bac202648a56efd2f6ee8`. Its [offline database layout](https://raw.githubusercontent.com/google/osv-scanner/02f96a40691c2d155fdda799af436e111231e365/docs/offline-mode.md) enabled a one-record equivalent-intelligence test. Shared data does not provide independent corroboration.
- [npm omission option](https://docs.npmjs.com/using-npm/config/#omit-lockfile-registry-resolved) describes intentional omission. The [pinned npm CLI config](https://github.com/npm/cli/blob/6233734922ff4b9877212ced0b611edaf422efed/.npmrc) does not set it. Of 775 installed records with no resolved URL, all 775 lack integrity and 191 bear the bundle flag. Another 95 bundled records do have resolved URLs. Neither absent URLs nor complete name/version metadata establishes registry provenance.

## GitHub REST ingestion

[Git trees reference](https://docs.github.com/en/rest/git/trees?apiVersion=2022-11-28) (docs CC-BY-4.0), observed HTML SHA-256 `fb072e3be2b0a5ffad02a2c63018898cf637b280214355ede1c93ba37cf2106a`. Recursive responses include blob IDs, modes, sizes and truncation. The [commits API](https://docs.github.com/en/rest/commits/commits#get-a-commit) and [blobs API](https://docs.github.com/en/rest/git/blobs#get-a-blob) define SHA-pinned object retrieval. Service limits and actual behavior are M01 verification targets.

## Development tooling

- [Codex 0.172.0 schema](https://raw.githubusercontent.com/openai/codex/rust-v0.172.0/codex-rs/core/config.schema.json), Apache-2.0, SHA-256 `52fb96b1ff79a51bf9ce31695a4a22d4e80f57591d91bad5747b657f4e612bac`. The released schema defines the spawned-thread cap and limits max_depth to V1. [Agent documentation](https://learn.chatgpt.com/docs/agent-configuration/subagents) and [skill discovery](https://learn.chatgpt.com/docs/build-skills) describe the directory conventions. Client trust can affect loading.
- [Rust Book ownership](https://doc.rust-lang.org/book/ch04-00-understanding-ownership.html) and [Cargo resolver pinned above](#lockfiles-and-package-identity) inform library ownership and package identity. Scanner build and dependency versions are future implementation choices.
- Reviewed capability references confirm Tokio integration, explicit redirect policy, and static-file output for a single deployment. Next.js server-only features are outside this design. These references document candidate capabilities. Choose and test package versions at their first implementation milestone. [Axum 0.8.9](https://docs.rs/axum/0.8.9/axum/) · [Reqwest 0.13.5](https://docs.rs/reqwest/0.13.5/reqwest/redirect/) · [Tower HTTP 0.7.1](https://docs.rs/tower-http/0.7.1/tower_http/services/struct.ServeDir.html) · [Next.js static exports](https://nextjs.org/docs/app/guides/static-exports)

[Knowledge index](../INDEX.md)

## M04 graph evidence

[Cargo workspace specification](https://doc.rust-lang.org/cargo/reference/workspaces.html) establishes a shared root lockfile and distinguishes a root package from a virtual workspace. Source-less Cargo records also include path dependencies. Supplied manifest evidence is needed to identify workspace roots. [Cargo metadata](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html) describes resolved package IDs, aliases and target conditions used by the controlled metadata comparison.

[npm folders](https://docs.npmjs.com/cli/v11/configuring-npm/folders/) and the pinned npm lockfile specification above describe occurrence locations and workspace links. M04 consumes M02 resolved targets without repeating package resolution. Existing controlled Cargo metadata and npm Arborist inventories provide independent expected edge locations. Their M02 fixture and scratch provenance applies to the M04 comparison.

## M05 malware evidence

The pinned [OpenSSF MAL-2025-48401 record](https://github.com/ossf/malicious-packages/blob/2a305d40697e3ca24fa843ac17d6a30e1fbc242d/osv/malicious/npm/supplychain-firewall-benchmark-hello/MAL-2025-48401.json) is Apache-2.0 repository metadata and identifies only npm `supplychain-firewall-benchmark-hello@1.10.2` in its `affected.versions` list. The raw 1,643-byte JSON is frozen in `crates/nightjar-scanner/tests/fixtures/m05/` with SHA-256 `9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6`. It contains no executable payload. Its source description and credits are publisher assertions, not independent Nightjar verification. A bounded live OSV query on 2026-12-10 returned the same MAL ID and modified timestamp; the offline fixture, not the live response, controls routine tests. [OSV evaluation schema](https://ossf.github.io/osv-schema/#evaluation) governs version evidence and withdrawals.
