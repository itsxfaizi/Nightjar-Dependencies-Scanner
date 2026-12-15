import type {
	AffectedBy,
	Graph,
	GraphPath,
	RecordEvidence,
} from "../../api/report-fields";
import { Disclosure, Meta, Paged, Panel } from "./ReportParts";
import {
	type FindingEntry,
	pathsFor,
	type ReportSummary,
} from "./report-model";

function affectedText(match: AffectedBy) {
	if (match.kind === "listed_version")
		return `Listed version: ${match.version}`;
	const parts = [match.range_type, `introduced ${match.introduced}`];
	if (match.boundary)
		parts.push(
			`${match.boundary.kind === "fixed" ? "fixed" : "last affected"} ${match.boundary.version}`,
		);
	if (match.limit) parts.push(`limit ${match.limit}`);
	return parts.join(" · ");
}

function Evidence({ record }: { record: RecordEvidence }) {
	return (
		<div className="record-evidence">
			<strong>
				{record.id} · modified {record.modified}
				{record.aliases.length > 0 && ` · aliases ${record.aliases.join(", ")}`}
			</strong>
			{record.published && <span>Published {record.published}</span>}
			<code className="small">SHA-256 {record.sha256}</code>
			{record.affected_by.length > 0 && (
				<Paged
					label="Affected rules"
					items={record.affected_by}
					render={affectedText}
					list
				/>
			)}
		</div>
	);
}

function DependencyPath({ graph, path }: { graph: Graph; path: GraphPath }) {
	const nodes = path.nodes.map((index) => graph.nodes[index]);
	const shared = nodes[0]?.lockfile;
	const lockfile =
		shared && nodes.every((node) => node?.lockfile === shared) ? shared : null;
	const labels = nodes.map((node) => {
		if (!node) return "Unrecorded node";
		const pkg = node.package;
		const label = pkg.id
			? `${pkg.name || pkg.id}@${pkg.version || "unknown version"}`
			: "root";
		return lockfile ? label : `${label} (${node.lockfile})`;
	});
	return (
		<div className="path">
			{lockfile && <span className="path-lockfile">{lockfile}</span>}
			<ol
				aria-label={
					lockfile ? `Dependency path in ${lockfile}` : "Dependency path"
				}
				className="path-list"
			>
				{labels.map((label, index) => (
					<li className="path-step" key={path.nodes[index]}>
						{index > 0 && (
							<span className="path-sep" aria-hidden="true">
								→
							</span>
						)}
						<span className="path-hop">{label}</span>
					</li>
				))}
			</ol>
		</div>
	);
}

function FindingCard({
	entry,
	graph,
	candidates,
}: {
	entry: FindingEntry;
	graph: Graph | null;
	candidates: GraphPath[];
}) {
	const { finding, coverage } = entry;
	const malware = finding.category === "published_malware";
	const heading = coverage.query?.name
		? `${coverage.query.name}@${coverage.query.version || "unknown version"}`
		: finding.id;
	return (
		<article className="finding">
			<div className="finding-head">
				<h4>{heading}</h4>
				<span className={`badge ${malware ? "malware" : "vulnerability"}`}>
					{malware ? "Published malware" : "Vulnerability"}
				</span>
			</div>
			{finding.fixed_versions.length > 0 && (
				<div className="fixed-versions">
					<span className="fixed-label">Fixed in</span>
					<code className="fixed-versions-list">
						{finding.fixed_versions.join(", ")}
					</code>
					<span className="fixed-note small muted">
						from advisory metadata; not a verified upgrade
					</span>
				</div>
			)}
			<Meta
				rows={[
					...(finding.fixed_versions.length === 0
						? ([
								[
									"Recorded fixed versions",
									"No fixed versions recorded",
									"meta-muted",
								],
							] as [string, string, string][])
						: []),
					["Advisory ID", <code key="advisory">{finding.id}</code>],
					...(finding.aliases.length
						? ([["Aliases", finding.aliases.join(", ")]] as [string, string][])
						: []),
					["Occurrences", coverage.locations.length || "Not recorded"],
					["Records", finding.records.length],
				]}
			/>
			{coverage.locations.length > 0 && (
				<Disclosure
					label={`Affected occurrences (${coverage.locations.length})`}
				>
					{() => (
						<Paged
							label="Occurrences"
							items={coverage.locations}
							list
							render={(item) => `${item.lockfile} · ${item.package_id}`}
						/>
					)}
				</Disclosure>
			)}
			{finding.records.length > 0 && (
				<Disclosure label={`Source records (${finding.records.length})`}>
					{() => (
						<Paged
							label="Source records"
							items={finding.records}
							list
							render={(record) => <Evidence record={record} />}
						/>
					)}
				</Disclosure>
			)}
			{graph && candidates.length > 0 ? (
				<Disclosure label="Dependency paths">
					{() => {
						const paths = pathsFor(graph, candidates, coverage);
						return paths.length > 0 ? (
							<Paged
								label="Dependency paths"
								items={paths}
								render={(path) => <DependencyPath graph={graph} path={path} />}
							/>
						) : (
							<p className="small muted">
								No dependency path recovered for this finding.
							</p>
						);
					}}
				</Disclosure>
			) : (
				<p className="small muted">
					No dependency path recovered for this finding.
				</p>
			)}
		</article>
	);
}

export function Findings({
	summary,
	graph,
	paths,
}: {
	summary: ReportSummary;
	graph: Graph | null;
	paths: Map<string, GraphPath[]>;
}) {
	if (summary.findings.length === 0) {
		return summary.completeCoverage ? (
			<Panel title="No matching advisories" wide>
				<p>
					No matching advisory records were returned for the configured
					intelligence and supported in-scope inputs at this revision.
				</p>
				<p className="small muted">
					This claim is limited to configured data and supported inputs. Runtime
					reachability is unknown and heuristics are not evaluated.
				</p>
			</Panel>
		) : (
			<Panel title="No findings recorded" wide />
		);
	}
	return (
		<Panel title={`Findings (${summary.findings.length})`} wide>
			<div className="findings">
				<Paged
					label="Findings"
					items={summary.findings}
					render={(entry) => (
						<FindingCard
							entry={entry}
							graph={graph}
							candidates={paths.get(entry.finding.id) ?? []}
						/>
					)}
				/>
			</div>
		</Panel>
	);
}
