import { type Ref, useMemo } from "react";
import type { ScanReport } from "../../api/scan-contract";
import { ReportCoverage } from "./Coverage";
import { Findings } from "./Findings";
import { ReportOverview, ReportProvenance } from "./ReportOverview";
import { indexPaths, summarizeReport } from "./report-model";

export function ReportView({
	report,
	titleRef,
}: {
	report: ScanReport;
	titleRef: Ref<HTMLHeadingElement>;
}) {
	const summary = useMemo(() => summarizeReport(report), [report]);
	const paths = useMemo(() => indexPaths(report.graph), [report.graph]);
	return (
		<section id="results" className="results" aria-labelledby="results-title">
			<h2 id="results-title" tabIndex={-1} ref={titleRef}>
				Scan result
			</h2>
			<div id="report">
				<ReportOverview report={report} summary={summary} />
				<div className="report-stack">
					<Findings summary={summary} graph={report.graph} paths={paths} />
					<ReportProvenance report={report} />
					<ReportCoverage report={report} summary={summary} />
				</div>
			</div>
		</section>
	);
}
