# Public differential reproducibility

This document defines the acquisition/generation recipe for the external
differentials. Default CI does not execute them: they require controlled corpora
and, for M02/M04, hash-verified public lockfiles. M03 successor verification runs
by default because the durable fixture is in the repository.

## M02/M04 corrected shared corpus

Expected layout:

```
<root>/cargo/Cargo.toml
<root>/cargo/crates/local/Cargo.toml
<root>/cargo/Cargo.lock
<root>/cargo/metadata.json
<root>/npm/package-lock.json
<root>/npm/metadata.json
<root>/ripgrep.lock
<root>/npm-public.json
```

Pinned hashes:

| File | SHA-256 |
| --- | --- |
| `npm/package-lock.json` | `c45641cffc6ea80dd247958a2f8ab0bbee3a074a5f823cefc53915bcbed3ca92` |
| `npm/metadata.json` | `8219e64f27b088f17b5d1aaf04c21ffc3d8c4a9c7bd03a37903e0b5f7c6ee5a9` |
| `ripgrep.lock` | `4216c9689e2f80812a51abde30731dbbf5f36d404fda3945bb50f10973336361` |
| `npm-public.json` | `a6939d16fbbfd2705a4885cfccbf509f4853b57876d0dd2399fac52124d1646d` |

Generation:

1. Create the synthetic Cargo workspace with workspace version `0.3.0`, members
   `fixture-app` and `fixture-lib`, and a `renamed` path dependency under
   `crates/local/Cargo.toml` (the reproduction script puts it in the root
   manifest; the verifier accepts either).
2. Run `cargo generate-lockfile --offline` in the workspace, then:
   `cargo metadata --locked --offline --format-version 1 > cargo/metadata.json`.
3. Use the checked-in `npm/package-lock.json` (hash above) and produce
   `npm/metadata.json` with `scripts/generate_m02_npm_metadata.mjs`. The script
   pins Node v22.20.0, npm 11.21.3, and @npmcli/arborist 9.9.4. It emits
   2-space pretty JSON with no trailing newline; entries follow the lockfile's
   `packages` key order and edges follow `dependencies`, then
   `optionalDependencies`, then `peerDependencies`. The corrected metadata is
   the one whose SHA-256 is listed above; the historical failed metadata hashes
   `5092d2936e2f66ec506e2036649dec7e009a329538ac37ab15b6cd06d04e157d`.
4. Acquire the pinned public `ripgrep.lock` and `npm-public.json` from the sources
   in `docs/research/SOURCES.md` and verify the hashes above before use.

Run the complete acquisition/generation/test recipe from an empty directory:

```bash
./scripts/reproduce_m02_m04.sh /path/to/empty-corpus
```

The script writes the Cargo/npm fixtures, regenerates the exact metadata, checks
`c45641cf...` and `8219e64f...`, downloads and hash-checks the public locks, and
runs the ignored M02 (2/2) and M04 (1/1) tests. It requires Node v22.20.0,
Arborist 9.9.4, cargo, npm, and curl.

Verify with:

```bash
NIGHTJAR_M02_CORPUS=/path/to/corpus \
  python3 scripts/verify_m02_m04_corpus.py
```

The verifier checks layout, the four hashes, the Cargo workspace version, and
the `renamed` dependency (root or member manifest). The M02/M04 tests then
compare package identities, targets, and edges; expected results remain 2/2
M02 and 1/1 M04.

## M05 offline comparator

Required layout:

```
<root>/affected/package-lock.json
<root>/prior/package-lock.json
<root>/comparator.json
<root>/cache/osv-scalibr/npm/all.zip
```

The cache zip must contain exactly one member,
`MAL-2025-48401.json`, SHA-256
`9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6`.

Pinned inputs:

| File | SHA-256 |
| --- | --- |
| `affected/package-lock.json` | `bb9639793cfe640b409179d29709e8735fee153739acfd48d41e077de4daaf1d` |
| `prior/package-lock.json` | `c66dcb307687c463363ad5eb79b47b87634a8a6b5a36170964b149cf60e5fc23` |
| `comparator.json` | `a129849b4da084962c0687e68470d5372e248bc0b344f8583d8da48ca7e82d31` |
| MAL cache member | `9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6` |
| OSV-Scanner v2.7.1 | `fb7dab19a8bd9bbe5c3189f09d4b7ee1820c9553a23bac202648a56efd2f6ee8` |

Generate the comparator with the pinned OSV-Scanner and offline cache:

```sh
OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY=<root>/cache <osv> scan source --offline \
  --format=json \
  --lockfile <root>/affected/package-lock.json \
  --lockfile <root>/prior/package-lock.json \
  > <root>/comparator.json
```

OSV exits 1 when it finds the MAL; that is its findings status, not a failure.
The comparator must contain exactly one tuple:

```
(supplychain-firewall-benchmark-hello, 1.10.2, MAL-2025-48401)
```

and must not contain `1.10.1`.

Verify with actual execution, full canonical JSON comparison, and the Nightjar
differential:

```bash
NIGHTJAR_M05_CORPUS=/path/to/corpus \
  python3 scripts/verify_m05_corpus.py \
  --osv /path/to/osv-scanner_2.7.1_linux_amd64 \
  --run-cargo-test
```

The verifier checks the MAL fixture and sole ZIP member, both lockfile hashes,
the OSV executable hash, runs OSV offline, compares the **complete canonical**
OSV JSON to `comparator.json` (not selected fields), checks the exact tuple and
absence of `1.10.1`, and runs the ignored Nightjar M05 test (1/1).

**Path-independent canonicalization (v1 `m05-path-v1`).** The only
environment-dependent field is `results[].source.path`. The verifier replaces
it with the corpus-relative path `affected/package-lock.json` or
`prior/package-lock.json`; a historical absolute path such as
`<old-root>/affected/package-lock.json` is mapped to the same relative path.
No other field changes: findings, advisory metadata, versions, occurrence
evidence, security fields, and `experimental_config` remain semantic. Canonical
bytes are UTF-8 JSON with sorted keys and compact separators
(`separators=(",", ":")`) after that normalization; canonical SHA-256 is the
SHA-256 of those bytes. The raw comparator file hash remains the historical
`a129849b...`; the verifier prints both raw and canonical hashes and rejects a
changed raw hash. Current canonical hash:
`4cf066a59c11928884da64cac29fe1f031022d4da17b345c32c35022e1d7513b`.
Do not regenerate expected findings from Nightjar output.

Two-directory regression:

```bash
python3 scripts/verify_m05_corpus.py \
  --root /path/to/corpus \
  --osv /path/to/osv-scanner_2.7.1_linux_amd64 \
  --two-directory --run-cargo-test
```

It copies the corpus to two different absolute directories, runs the full check
and Nightjar differential in each, and requires identical canonical bytes and
SHA-256. Expected: both directories pass, canonical hashes equal, Nightjar
1/1 in both.

Negative tests must reject all of the following:

```bash
python3 scripts/verify_m05_corpus.py \
  --root /path/to/corpus \
  --osv /path/to/osv-scanner_2.7.1_linux_amd64 \
  --self-test
```

The self-test rejects an invalid lockfile, modified lockfile metadata (vulnerable
version `1.10.2` changed to `1.10.1`), a modified non-path comparator field
(`experimental_config`), a hand-written tuple-only comparator, and an incorrect
comparator executable. A comparator is accepted only when a fresh OSV execution
canonically reproduces it; tuple equality alone is insufficient.

The ignored test then compares Nightjar's exact tuple to the comparator and the
pinned MAL hash. Expected result: 1/1.

## M03 successor

The durable fixture is under
`crates/nightjar-scanner/tests/fixtures/m03-successor/`. `scripts/m03_successor_verify.py`
checks the advisory, ZIP member, comparator, and lockfile hashes and runs by
default. Historical M03 bytes are unavailable; the historical SHA assertion is
preserved but is not the successor gate. Do not replace the historical result
without owner authorization.

## CI behavior

Default CI:

- runs `m03_successor_verify.py`;
- prints `SKIP M02/M04 external metadata differentials (not executed)` and
  `SKIP M05 offline comparator (not executed)`.

Frozen CI (`RUN_FROZEN_DIFFERENCES=1`) requires all three corpus env vars, runs
both corpus verifiers, then the M02/M04/M05 tests. A missing corpus exits `2`
with `SKIP`; a frozen run treats nonzero as failure. External comparisons are
reported as skipped when not executed; they are not claimed as passed.
