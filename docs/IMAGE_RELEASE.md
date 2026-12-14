# Image-release acceptance

**Status:** BLOCKED for prebuilt image publication.

The source-only candidate is not blocked by these items. This document covers
only publication of a prebuilt container image.

## Actual runtime inventory

Source: `gcr.io/distroless/cc-debian13:nonroot@sha256:c1d567fe26771fdc8e105374fd74518b8c0b0835854e50002155f8bf0c5b3136`.

| Component | Actual version / identity |
| --- | --- |
| Runtime base | Distroless `cc-debian13:nonroot`, Debian 13.8, Apache-2.0 |
| CA package | Debian `ca-certificates` 20250419+deb13u1 (trixie), not Bookworm `20250419~deb12u2` |
| glibc | Debian `glibc` 2.41-12+deb13u6 |
| TLS/runtime crypto | Debian `libssl3t64` 3.5.10-1~deb13u1 from source `openssl` 3.5.10-1~deb13u1 |
| GCC runtime support | `gcc-14-base`, `libgcc-s1`, `libgomp1`, `libstdc++6` 14.2.0-19 from source `gcc-14` |
| Build toolchain | `rust:1.100.1-bookworm`; build-time gcc-12 12.2.0-14+deb12u1, not in runtime |
| Rust std | statically linked into the application; toolchain source/notices pinned |

The Bookworm `ca-certificates` 20250419~deb12u2 package and the Mozilla tip are
not this runtime. Do not substitute either for the actual trixie package.
The finding's Bookworm wording is superseded by the actual cc-debian13 digest;
the exact CA source is the trixie `20250419+deb13u1` package, not the Mozilla
tip. If a future publication changes the base to Bookworm, repeat this inventory
and use the Bookworm `20250419~deb12u2` source.

## Acceptance matrix

| Requirement | Evidence | Status | Blocker |
| --- | --- | --- | --- |
| Exact Bookworm/trixie CA source, not Mozilla tip | Actual runtime is trixie `ca-certificates` 20250419+deb13u1; source URL recorded; Bookworm ~deb12u2 and Mozilla tip excluded | Identified | Full original CA license texts (GPL-2.0-or-later packaging, MPL-2.0 certificate data) and corresponding-source delivery are not present/verified |
| Original applicable CA license texts | `THIRD_PARTY_NOTICES.md` identifies the package, licenses, source and recipient directions | Partial | Full texts and delivery record missing |
| Rust 1.100.1 standard-library notices | Runtime section records the pinned toolchain, dual MIT/Apache license, static linkage and source URL | Partial | Full Rust std notices/source delivery not verified |
| Actual runtime package inventory | Table above from the pinned runtime digest | PASS | — |
| Exact GCC 14 source-package identity | `gcc-14-base`, `libgcc-s1`, `libgomp1`, `libstdc++6` 14.2.0-19 from `gcc-14` 14.2.0-19 | Identified | GCC Runtime Library Exception and corresponding-source delivery not present/verified |
| Exact glibc source-package identity | `glibc` 2.41-12+deb13u6 | Identified | LGPL-2.1-or-later text, written offer and corresponding-source delivery not present/verified |
| Exact OpenSSL source-package identity | `libssl3t64` 3.5.10-1~deb13u1 from `openssl` 3.5.10-1~deb13u1 | Identified | OpenSSL 3.0 license/notice and corresponding-source delivery not present/verified |
| Applicable license texts and corresponding-source delivery | Third-party crate texts are in `container/licenses/third-party`; runtime CA/OpenSSL/glibc/GCC full texts and offers are not | BLOCKED | Owner/legal/source-delivery action required |
| Recipient instructions | Runtime section lists Debian/Mozilla/Distroless/Rust/glibc/GCC directions | Partial | Complete only after full texts/offers are delivered |
| r-efi 7.2.0 license evidence | Exact upstream AUTHORS contains MIT/Apache/LGPL permission text and COPYRIGHT; MIT elected; original AUTHORS retained; no LICENSE fabricated | PASS | — |
| Owner copyright/year | Not asserted | BLOCKED | Owner action |
| GitHub private vulnerability reporting | Not enabled | BLOCKED | Repository owner action |
| Final image rebuild/smoke | Not run in this candidate | BLOCKED | Rebuild, deployment/shutdown smoke and digest pinning after legal/source-delivery gate |

## Image blockers

1. Full CA/OpenSSL/glibc/GCC license/exception texts plus written
   offers/corresponding-source delivery are not verified or delivered.
2. Full Rust 1.100.1 standard-library notices/source delivery are not verified.
3. Owner copyright/year and GitHub private vulnerability reporting are pending.
4. Final rebuild/smoke/digest pinning has not been run; the pre-existing image
   digest does not include this candidate's source/license changes.

## Source-only release

`SOURCE_RELEASE.md` is the separate acceptance gate. The source-only candidate
does not require the image items above and must not be described as a published
image. No image publication, tag, push, commit or deployment is performed by
this document.
