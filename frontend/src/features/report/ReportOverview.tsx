import type { ReportStatus, ScanReport } from "../../api/scan-contract";
import { Meta, Panel } from "./ReportParts";
import type { ReportSummary } from "./report-model";

const STATUS: Record<ReportStatus, string> = {
	complete: "Complete scan",
	partial: "Partial — incomplete coverage",
	unsupported: "Unsupported — no supported inputs",
	failed: "Failed — no trustworthy result",
};

export function ReportOverview({
	report,
	summary,
}: {
	report: ScanReport;
	summary: ReportSummary;
}) {
	const { findings, malware, vulnerabilities, gaps, completeCoverage } =
		summary;
	const categories = [
		malware > 0 && `${malware} published malware`,
		vulnerabilities > 0 &&
			`${vulnerabilities} vulnerabilit${vulnerabilities === 1 ? "y" : "ies"}`,
	]
		.filter(Boolean)
		.join(", ");
	const available = report.intelligence.status === "available";
	let reason = "";
	switch (report.status) {
		case "partial":
			reason = "Partial — incomplete coverage.";
			break;
		case "unsupported":
			reason =
				"No supported lockfile input was processed. Absence of findings is not a clean result.";
			break;
		case "failed":
			reason =
				"The scan failed or coverage cannot be trusted. No clean conclusion is available.";
			break;
		case "complete":
			reason = available
				? "The report is not clean: coverage gaps or graph limitations were detected."
				: "Advisory intelligence was unavailable. No clean conclusion is available.";
			break;
	}
	const coverageLabel = !available
		? "Advisory intelligence unavailable"
		: gaps > 0
			? `${gaps} advisory coverage gap${gaps === 1 ? "" : "s"}`
			: "See advisory coverage";
	return (
		<>
			<p className="report-context">
				<span>
					{report.ingestion.repository.slice("https://github.com/".length)}
				</span>
				{" · "}
				<span>
					Commit <code>{report.ingestion.commit.slice(0, 12)}</code>
				</span>
			</p>
			<div className={`banner ${report.status}`}>
				<p className="banner-label">
					{STATUS[report.status]} · {findings.length} finding
					{findings.length === 1 ? "" : "s"}
					{categories ? ` (${categories})` : ""}
				</p>
				{!completeCoverage && (
					<>
						<p>
							{reason}{" "}
							<a className="banner-link" href="#advisory-coverage">
								{coverageLabel}
							</a>
							{(!report.graph?.complete || report.status === "complete") && (
								<>
									{" "}
									<a className="banner-link" href="#graph-paths">
										See graph and paths
									</a>
								</>
							)}
						</p>
						{findings.length === 0 && (
							<p className="banner-note">
								Vulnerability status remains uncertain because coverage is
								incomplete.
							</p>
						)}
					</>
				)}
			</div>
		</>
	);
}

export function ReportProvenance({ report }: { report: ScanReport }) {
	const { ingestion } = report;
	return (
		<Panel title="What was scanned" wide>
			<Meta
				rows={[
					["Repository", ingestion.repository],
					["Commit", <code key="commit">{ingestion.commit}</code>],
					[
						"Ingestion",
						`${ingestion.status} · tree ${ingestion.tree.slice(0, 12)}`,
					],
					[
						"Explicit unknowns",
						`Heuristics: ${report.heuristics === "not_evaluated" ? "not evaluated" : report.heuristics || "not recorded"} · Severity: ${report.severity || "unknown"} · Confidence: ${report.confidence || "unknown"} · Runtime reachability: ${report.runtime_reachability || "unknown"}`,
					],
				]}
			/>
			<p className="small muted">
				Report status: {report.status} · Scanner version:{" "}
				{report.scanner_version} · Tree <code>{ingestion.tree}</code>
			</p>
		</Panel>
	);
}
