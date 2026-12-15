import { type Coverage, type Issue, isRecord } from "../../api/report-fields";
import type { ScanReport } from "../../api/scan-contract";
import { Disclosure, Meta, Paged, Panel } from "./ReportParts";
import {
	COVERAGE_STATUS_LABELS,
	GRAPH_ISSUE_EXPLANATIONS,
	SKIP_REASON_LABELS,
} from "./report-labels";
import type { ReportSummary } from "./report-model";

const PROVIDER_LABELS: Record<string, string> = {
	timeout: "provider timed out",
	malformed: "provider response was malformed",
	response_too_large: "provider response exceeded its byte limit",
	unavailable: "provider unavailable",
	not_found: "advisory record not found",
	budget: "provider request budget exhausted",
	redirect: "provider redirected the request",
};

function labelFor(
	labels: Record<string, string>,
	key: string,
	fallback: string,
): string {
	return Object.hasOwn(labels, key) ? (labels[key] ?? fallback) : fallback;
}

function providerError(value: unknown): string {
	if (!isRecord(value) || typeof value.kind !== "string")
		return "unknown provider error";
	if (value.kind === "rate_limited") {
		const delay = value.retry_after_seconds ?? value.detail;
		return typeof delay === "number"
			? `provider rate limited (retry after ${delay}s)`
			: "provider rate limited";
	}
	return labelFor(PROVIDER_LABELS, value.kind, value.kind);
}

function problemText({ kind, detail }: Issue): string {
	const subject = typeof detail === "string" ? detail : "unrecorded";
	switch (kind) {
		case "query":
			return `provider query failed: ${providerError(detail)}`;
		case "record": {
			const record = isRecord(detail) ? detail : {};
			return `advisory record ${typeof record.id === "string" ? record.id : "unknown"} failed: ${providerError(record.error)}`;
		}
		case "revision_mismatch":
			return `revision mismatch for ${subject}`;
		case "unevaluable_record":
			return `unevaluable advisory record ${subject}`;
		case "alias_disagreement":
			return `alias disagreement for ${subject}`;
		case "evaluation_limit":
			return "evaluation limit reached";
		default:
			return typeof detail === "string" ? `${kind}: ${subject}` : kind;
	}
}

function issueText({ kind, subject, path, detail }: Issue): string {
	const item = subject ? ` · ${subject}` : "";
	const location = path ? ` (${path})` : "";
	const reason =
		kind === "request" && isRecord(detail) && typeof detail.kind === "string"
			? ` · ${detail.kind}`
			: "";
	return `${kind}${item}${location}${reason}`;
}

function CoverageEntry({ entry }: { entry: Coverage }) {
	const skipped = entry.status === "skipped";
	const identity = entry.package ?? (skipped ? null : entry.query);
	const ecosystem = identity?.ecosystem || "not recorded";
	const item = identity
		? `${identity.name || "unknown package"}${identity.version ? `@${identity.version}` : ""}`
		: "Unavailable";
	const query = skipped
		? "Not sent"
		: entry.query
			? `${entry.query.ecosystem}:${entry.query.name}@${entry.query.version || "unknown"}`
			: "Not recorded";
	return (
		<article className="coverage-entry">
			<div className="coverage-head">
				<strong>{item}</strong>
				<span className={`badge badge-${entry.status}`}>
					{COVERAGE_STATUS_LABELS[entry.status]}
				</span>
			</div>
			<Meta
				rows={[
					[
						"Package",
						!skipped && !entry.package && entry.query
							? `${item} (from query)`
							: item,
					],
					["Ecosystem", ecosystem],
					["Query", query, skipped || !entry.query ? "meta-muted" : undefined],
					[
						"Skip reason",
						entry.skip_reason
							? labelFor(
									SKIP_REASON_LABELS,
									entry.skip_reason,
									`skip reason ${entry.skip_reason}`,
								)
							: "Not applicable",
						entry.skip_reason ? "meta-warn" : "meta-muted",
					],
					[
						"Problems",
						entry.problems.length ? (
							<Paged
								key="problems"
								label="Problems"
								items={entry.problems}
								list
								render={problemText}
							/>
						) : (
							"None"
						),
					],
					[
						"Withdrawn advisories",
						entry.withdrawn.length ? (
							<Paged
								key="withdrawn"
								label="Withdrawn advisories"
								items={entry.withdrawn}
								list
								render={(ref) =>
									`${ref.id} (modified ${ref.modified || "unknown"})`
								}
							/>
						) : (
							"None"
						),
					],
					[
						"Affected locations",
						entry.locations.length ? (
							<Paged
								key="locations"
								label="Affected locations"
								items={entry.locations}
								list
								render={(item) => `${item.lockfile} · ${item.package_id}`}
							/>
						) : (
							"Not recorded"
						),
					],
					["Findings", entry.findings.length || "None"],
				]}
			/>
		</article>
	);
}

function AdvisoryCoverage({
	report,
	summary,
}: {
	report: ScanReport;
	summary: ReportSummary;
}) {
	const { counts, packages, gaps } = summary;
	return (
		<section className="panel panel-wide" aria-labelledby="advisory-coverage">
			<h3 id="advisory-coverage" tabIndex={-1}>
				Advisory coverage
			</h3>
			{report.intelligence.status === "unavailable" ? (
				<p className="banner-note">
					Advisory intelligence was unavailable. Coverage is not evaluated, and
					zero findings must not be read as a clean result.
				</p>
			) : (
				<>
					<p className="coverage-summary">
						{packages.length} coverage{" "}
						{packages.length === 1 ? "entry" : "entries"}: {counts.queried}{" "}
						queried, {counts.skipped} skipped, {counts.incomplete} incomplete,{" "}
						{counts.failed} failed.
						{gaps
							? ` ${gaps} gap${gaps === 1 ? "" : "s"} require review.`
							: packages.length
								? " All entries were queried."
								: ""}
					</p>
					{packages.length > 0 ? (
						<Disclosure
							label={`Coverage entries (${packages.length})`}
							initiallyOpen={packages.length <= 20}
						>
							{() => (
								<div className="coverage-entries">
									<Paged
										label="Coverage entries"
										items={packages}
										render={(entry) => <CoverageEntry entry={entry} />}
									/>
								</div>
							)}
						</Disclosure>
					) : (
						<p className="muted">No advisory coverage entries were recorded.</p>
					)}
				</>
			)}
		</section>
	);
}

function LockfileCoverage({
	lockfiles,
}: {
	lockfiles: ScanReport["lockfiles"];
}) {
	const headings = ["Lockfile / blob", "Parse status", "Packages", "Issues"];
	return (
		<Panel title={`Lockfiles (${lockfiles.length})`} wide>
			{lockfiles.length > 0 ? (
				<section
					className="table-scroll"
					// biome-ignore lint/a11y/noNoninteractiveTabindex: Scrollable table must be reachable by keyboard in all target browsers.
					tabIndex={0}
					aria-label="Retained lockfiles and parse coverage"
				>
					<table className="lockfile-table">
						<caption>Retained lockfiles and parse coverage</caption>
						<thead>
							<tr>
								{headings.map((heading) => (
									<th scope="col" key={heading}>
										{heading}
									</th>
								))}
							</tr>
						</thead>
						<tbody>
							{lockfiles.map(({ path, blob, parsed }) => (
								<tr key={path}>
									<td className="lockfile-cell">
										<code>{path}</code>
										<div className="small muted">
											blob <code>{blob}</code>
										</div>
									</td>
									<td>{parsed.status}</td>
									<td>{parsed.packages.length}</td>
									<td>
										{parsed.issues.length ? (
											<Paged
												label="Parse issues"
												items={parsed.issues}
												list
												render={issueText}
											/>
										) : (
											"None recorded"
										)}
										{parsed.omitted_issues > 0 && (
											<p className="small muted">
												{parsed.omitted_issues} parse issue(s) omitted by the
												report limit.
											</p>
										)}
									</td>
								</tr>
							))}
						</tbody>
					</table>
				</section>
			) : (
				<p className="muted">No lockfiles retained.</p>
			)}
		</Panel>
	);
}

export function ReportCoverage({
	report,
	summary,
}: {
	report: ScanReport;
	summary: ReportSummary;
}) {
	const { graph, ingestion, intelligence } = report;
	return (
		<div className="grid report-coverage">
			<AdvisoryCoverage report={report} summary={summary} />
			<LockfileCoverage lockfiles={report.lockfiles} />
			<Panel title="Intelligence">
				{intelligence.status === "available" ? (
					<Meta
						rows={[
							["Provider", intelligence.result.provider],
							["Snapshot", intelligence.snapshot],
							["Snapshot provenance", intelligence.snapshot_provenance],
							[
								"Input incomplete",
								intelligence.result.input_incomplete ? "yes" : "no",
							],
							[
								"Evidence SHA-256",
								<code key="evidence">{intelligence.evidence_sha256}</code>,
							],
						]}
					/>
				) : (
					<p className="banner-note">
						Advisory intelligence was unavailable. No conclusion about
						vulnerabilities can be drawn.
					</p>
				)}
			</Panel>
			<section className="panel" aria-labelledby="graph-paths">
				<h3 id="graph-paths" tabIndex={-1}>
					Graph and paths
				</h3>
				<Meta
					rows={[
						[
							"Graph complete",
							graph ? (graph.complete ? "yes" : "no") : "not available",
						],
						["Graph issues", graph?.issues.length ?? "Not recorded"],
						["Paths", graph?.paths.length ?? "Not recorded"],
					]}
				/>
				{graph &&
					(graph.issues.length > 0 ? (
						<Paged
							label="Graph issues"
							items={graph.issues}
							list
							render={(issue) =>
								`${issue} — ${labelFor(GRAPH_ISSUE_EXPLANATIONS, issue, "graph coverage may be incomplete")}`
							}
						/>
					) : (
						<p className="muted">None recorded.</p>
					))}
				<p className="small muted">
					Paths describe declared dependency relationships. Runtime activation
					remains unknown.
				</p>
			</section>
			<Panel title="Ingestion issues">
				{ingestion.issues.length > 0 ? (
					<Paged
						label="Ingestion issues"
						items={ingestion.issues}
						list
						render={issueText}
					/>
				) : (
					<p className="muted">None recorded.</p>
				)}
				<p className="small muted">
					{ingestion.omitted_issues > 0
						? `${ingestion.omitted_issues} ingestion issue(s) omitted by the report limit.`
						: "No ingestion issues were omitted."}
				</p>
			</Panel>
		</div>
	);
}
