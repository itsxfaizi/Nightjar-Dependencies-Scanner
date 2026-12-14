# M03 successor baseline

This directory is a durable, repository-contained M03 successor fixture. It is
not the historical OSV details response. The historical original bytes are
unavailable; the historical SHA-256 and PASS are preserved in the R02/M03
records, but this baseline is a different immutable advisory revision and is
not claimed to reproduce them.

## Provenance

- Advisory: `GHSA-p6mc-m468-83gw` / `CVE-2020-8203`
- Source: GitHub Advisory Database commit `95c688698ee6767a611e157d7329d11f3e0a1f4b`
- Path: `advisories/github-reviewed/2020/07/GHSA-p6mc-m468-83gw/GHSA-p6mc-m468-83gw.json`
- Retrieved: 2026-12-11
- SHA-256: `3c0edf5556b7771a7bba4ec53f05abf701299c1916be6907b1b6671f88c51ed5` (5,192 bytes)
- Modified: `2025-08-12T21:43:38Z`; published `2020-07-15T19:15:48Z`; schema `1.4.0`
- License: CC-BY-4.0 (see `NOTICE`)

## Historical vs successor

- Historical OSV details: SHA-256 `776af84b6a0ec10872e0ccc26308f3febba55d4e31c5e024de6ad0180aa7b96d`, modified `2025-08-12T21:56:17.174859Z`; original bytes unavailable.
- Successor file: SHA-256 `3c0edf5556b7771a7bba4ec53f05abf701299c1916be6907b1b6671f88c51ed5`; this fixture.
- Both carry the same lodash range (`3.7.0` introduced, `4.17.19` fixed) and the same historical finding tuple. The successor is not a byte-for-byte historical reproduction.

## Lockfiles and comparator

- `lower/package-lock.json`: lodash `4.17.18` (affected).
- `boundary/package-lock.json`: lodash `4.17.19` (fixed/unaffected).
- `comparator.json`: OSV-Scanner v2.7.1 output over the same advisory and lockfiles. Its `source.path` is the relative fixture path after publication scrub; the result tuples are unchanged and the match is not path-dependent.
- `cache/osv-scalibr/npm/all.zip`: sole member `GHSA-p6mc-m468-83gw.json`, byte-identical to the loose file.

## Verification

```sh
python3 scripts/m03_successor_verify.py
cargo test --offline --locked -p nightjar-scanner --test m03_successor_baseline
```

The test derives the expected lodash range from the advisory JSON, requires the
`4.17.18` finding with fixed `4.17.19`, requires no finding at `4.17.19`, and
asserts Nightjar and the OSV-Scanner comparator agree on the exact tuple.
