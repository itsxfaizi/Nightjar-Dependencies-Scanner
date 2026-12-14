# Security

Nightjar is a self-hosted scanner. It does not execute scanned code. This
document covers Nightjar itself, not the security of the repositories or
packages it inspects.

## Reporting status

GitHub private vulnerability reporting is **not enabled yet** in this publication
candidate. Do not open a public issue or pull request for a vulnerability.

Before publication, the repository owner must enable private vulnerability
reporting in GitHub repository settings and use the Security advisories reporting
flow. Until that is enabled, use the contact channel supplied by the repository
owner; this candidate does not publish an email address or claim a reporting
channel is active.

## Supported scope

Report vulnerabilities in:

- the Nightjar scanner library and Axum service;
- GitHub ingestion, lockfile parsing, advisory/malware matching, report assembly,
  and the triage console;
- the published container image and its documented runtime configuration.

Do not report vulnerabilities in third-party packages, scanned repositories, or
fixture data as Nightjar vulnerabilities. Include the affected version, image
digest or source commit, platform, and a minimal reproduction.

## Reporting steps

1. Enable or use GitHub private vulnerability reporting if available.
2. Prefer the private advisory/reporting flow over a public issue.
3. Include impact, reproduction steps, and whether the issue requires host access.
4. Do not include secrets, tokens, or customer data in a report.
5. Allow coordinated disclosure time before public details are published.

Response times are not yet published. The owner will acknowledge reports and
coordinate a fix and disclosure statement.

## Security properties

- Scanned code is never executed, built, or installed by Nightjar.
- Requests and scans are bounded; coverage failures are explicit.
- Partial, unsupported, and failed reports are not presented as clean.
- The service uses unauthenticated upstream requests and may be rate-limited.
- The static console is dependency-free and served with a restrictive CSP.

See `README.md` for limits and `SELF_HOSTING.md` for deployment and rollback.
