import type {
	Coverage,
	CoverageStatus,
	Finding,
	Graph,
	GraphPath,
} from "../../api/report-fields.ts";
import type { ScanReport } from "../../api/scan-contract.ts";

export type FindingEntry = { finding: Finding; coverage: Coverage };

export function summarizeReport(report: ScanReport) {
	const counts: Record<CoverageStatus, number> = {
		queried: 0,
		skipped: 0,
		incomplete: 0,
		failed: 0,
	};
	const packages =
		report.intelligence.status === "available"
			? report.intelligence.result.packages
			: [];
	const findings: FindingEntry[] = [];
	let malware = 0;
	for (const coverage of packages) {
		counts[coverage.status]++;
		for (const finding of coverage.findings) {
			findings.push({ finding, coverage });
			if (finding.category === "published_malware") malware++;
		}
	}
	const gaps = packages.length - counts.queried;
	return {
		counts,
		gaps,
		packages,
		findings,
		malware,
		vulnerabilities: findings.length - malware,
		completeCoverage:
			report.status === "complete" &&
			report.ingestion.status === "complete" &&
			report.intelligence.status === "available" &&
			!report.intelligence.result.input_incomplete &&
			gaps === 0 &&
			report.graph?.complete === true,
	};
}

export type ReportSummary = ReturnType<typeof summarizeReport>;

export function indexPaths(graph: Graph | null): Map<string, GraphPath[]> {
	const byAdvisory = new Map<string, GraphPath[]>();
	if (!graph) return byAdvisory;
	const idsByNode = new Map(
		graph.affected.map((entry) => [entry.node, entry.advisory_ids]),
	);
	for (const path of graph.paths) {
		for (const id of idsByNode.get(path.node) ?? []) {
			const paths = byAdvisory.get(id);
			if (paths) paths.push(path);
			else byAdvisory.set(id, [path]);
		}
	}
	return byAdvisory;
}

export function pathsFor(
	graph: Graph,
	candidates: GraphPath[],
	coverage: Coverage,
): GraphPath[] {
	const keys = new Set(
		coverage.locations.map((location) =>
			JSON.stringify([location.lockfile, location.package_id]),
		),
	);
	const seen = new Set<string>();
	return candidates.filter((path) => {
		const node = graph.nodes[path.node];
		const query = coverage.query;
		const key = path.nodes.join(">");
		if (
			!node ||
			!query ||
			query.name !== node.package.name ||
			query.version !== node.package.version ||
			!keys.has(JSON.stringify([node.lockfile, node.package.id])) ||
			seen.has(key)
		)
			return false;
		seen.add(key);
		return true;
	});
}
