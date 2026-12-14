# M6 production frontend verification

**Local gates PASS · 2026-12-14 (Asia/Karachi)**

Legacy baseline `a48df38`. React starting point `32329b7`. Tested the actual
loopback Axum binaries in Chrome 159.0.8154.58 with Node 24.24.0. The final
binary was rebuilt from a source export after two CSS corrections. Its
SHA-256 is `86a2caf2f947aa446f8e09224cfc61a24ddad9c7fc407559241442552a0be515`.

## Functional parity and intentional differences

Both binaries received five identical fixture responses through browser request interception. The
checks covered all four report states, clean versus uncertain zero, skips and
queries, withdrawn records, tracked fixes, advisory evidence and unknowns.
Both versions used the same five keyboard stops and focused the invalid field
and completed report. Held requests timed out at 36,037 ms (legacy) and
36,031 ms (React) with retry available. Final React JavaScript matched the
timeout-tested JavaScript byte for byte.

The production browser regression covered invalid inputs, loading, browser-side
cancellation, duplicate prevention, stale-response rejection, HTTP retry,
hostile strings rendered as text, multiple affected occurrences, evidence and
path disclosures, and keyboard pagination. React intentionally rejects query,
fragment and clone-suffix URLs earlier, adds cancellation, paginates coverage
and findings, and binds paths to the affected occurrence and version. Legacy
could show another version's path when findings shared an advisory ID.

## Visual review and correction

**94/100, reviewer rubric.** Typography 19/20, spacing and alignment 19/20,
hierarchy 19/20, mask visibility 18/20, responsive layout 19/20. Compared with
the M1 captures and the approved reference board. Captured landing, loading,
findings, and error at 1440 × 960 and 390 × 844 in light and dark. The supplied
mask and its theme treatment were preserved.

The desktop introduction had drifted from the legacy centered alignment and
528 px form width. Mobile had lost the baseline compact header, typography,
and form spacing. Restored those baseline CSS rules. The desktop form and title
rectangles then matched the legacy measurements exactly: `[768,105,528,338]`
and `[144,166,580,91]` (x, y, width, height in CSS pixels).

## Accessibility

- [axe-core 4.14.1](https://github.com/dequelabs/axe-core) reported zero violations
  across 17 page snapshots checked against WCAG 2.0–2.2 A/AA rules. Used the
  standalone integrity-verified npm tarball as a local test instrument. No
  package or lockfile dependency was added.
- The gradient contrast rule required review. Sampling the flagged text ranges
  against rendered backgrounds in four desktop states per theme found minima
  of 7.13:1 dark and 6.70:1 light. Sampled input borders were at least 3.22:1
  against the adjacent colors. Focus indicators were visible in both themes.
- Keyboard tests verified labels, invalid-field focus, cancellation focus,
  result focus, disclosure, and pager focus. The Chrome accessibility tree
  exposed the loading text in a polite status region. Reduced motion disabled
  spinner animation.
- Chrome's native default zoom was set to 200% and 400%, yielding effective
  layouts of 640 and 320 CSS px from a 1280 CSS px window. A separate 320 CSS px
  mobile check also showed zero page-level horizontal overflow. The data table
  can scroll within its labelled region. [WCAG reflow guidance](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html)
- Manual screen-reader speech and braille were not tested. These are separate
  from keyboard, visual, axe, and accessibility-tree results.

## Performance

Three runs per cell. Initial render is navigation to form presence plus two
animation frames. Report time is local fixture response to two animation frames.
The direct comparison used the same browser, fixtures and loopback conditions.

| Measure | Legacy | Final React |
| --- | ---: | ---: |
| Initial render | 88–118 ms | 118–139 ms |
| Same 1,000-entry fixture | 3,623–4,009 ms, 190,771 report elements | 88–123 ms, 460 report elements |
| 25,000 entries, 11.48 MB fixture | No M1 measurement | 553–620 ms through browser interception, 460 initial elements, 27–44 ms next page |
| Live-asset Axum harness, 25,000 entries | No M1 measurement | 306–389 ms, 460 elements, 27–37 ms next page |

The high legacy element count includes paths repeated for the fixture's shared
advisory ID. The M4 standalone harness measured 253–307 ms for 25,000 entries.
A back-to-back rerun of that harness on M5 and this candidate yielded 293–356
and 313–356 ms respectively, both at 460 elements. Only CSS changed between
these candidates. React's actual startup is slower than legacy and serves more
JavaScript. The isolated correction did not show substantial further growth in
the paired measurements.

After forced collection, repeated React large reports used 13.47–13.48 MB of
JS heap. Replacing the last one with a small report returned it to 1.98 MB
(initial small report 1.74 MB). This is a three-run retention check, not a
long-duration memory profile.

| Bundle | Legacy raw / gzip / Brotli | Final React raw / gzip / Brotli |
| --- | ---: | ---: |
| JS | 32,781 / 8,794 / 7,702 B | 248,214 / 76,433 / 66,073 B |
| CSS | 18,808 / 4,436 / 3,764 B | 15,299 / 4,233 / 3,645 B |

Compressed sizes are local estimates using Node zlib. Axum served identity
encoding in the measurement.

## Evidence and open gates

Executed `npm --prefix frontend run lint`, `npm --prefix frontend run typecheck`,
`node --test frontend/tests/*.test.mjs`, `python3 scripts/ui_regression.py`,
`npm --prefix frontend run build`, locked offline Cargo release build, and
`NIGHTJAR_SERVICE_BINARY=<final-binary> ./scripts/frontend_service_smoke.sh`.
The chat's `nightjar-m6` evidence folder contains the CDP harness, screenshots,
axe and contrast output, timing logs, zoom/readiness records, and SHA-256 sums.

No demonstrated frontend release blocker remains. Manual assistive-technology
review and remote CI remain open. Prebuilt image distribution remains blocked
and the M5 image was not rebuilt here. No push or publication. Usage counters
were not exposed.
