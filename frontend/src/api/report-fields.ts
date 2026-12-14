export type Coordinate = { ecosystem: string; name: string; version: string };
export type Occurrence = { lockfile: string; package_id: string };
export type AdvisoryRef = { id: string; modified: string };
export type AffectedBy =
	| { kind: "listed_version"; version: string }
	| {
			kind: "range";
			range_type: string;
			introduced: string;
			boundary: { kind: "fixed" | "last_affected"; version: string } | null;
			limit: string | null;
	  };
export type RecordEvidence = AdvisoryRef & {
	published: string | null;
	aliases: string[];
	sha256: string;
	affected_by: AffectedBy[];
};
export type Finding = {
	category: "vulnerability" | "published_malware";
	id: string;
	aliases: string[];
	records: RecordEvidence[];
	fixed_versions: string[];
};
export type CoverageStatus = "queried" | "skipped" | "incomplete" | "failed";
export type Issue = {
	kind: string;
	path?: string | null;
	subject?: string | null;
	detail?: unknown;
};
export type Coverage = {
	status: CoverageStatus;
	query: Coordinate | null;
	package: Coordinate | null;
	locations: Occurrence[];
	skip_reason: string | null;
	problems: Issue[];
	withdrawn: AdvisoryRef[];
	findings: Finding[];
};
export type GraphNode = {
	index: number;
	lockfile: string;
	package: { id: string; name: string | null; version: string | null };
};
export type GraphPath = { node: number; root: number; nodes: number[] };
export type Graph = {
	nodes: GraphNode[];
	edges: unknown[];
	roots: unknown[];
	affected: { node: number; advisory_ids: string[] }[];
	paths: GraphPath[];
	issues: string[];
	complete: boolean;
};

export function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}
export function isCount(value: unknown): value is number {
	return typeof value === "number" && Number.isSafeInteger(value) && value >= 0;
}
function text(value: unknown): value is string {
	return typeof value === "string";
}
function nullableText(value: unknown): value is string | null {
	return value === null || text(value);
}
export function arrayOf<T>(
	value: unknown,
	check: (item: unknown) => item is T,
): value is T[] {
	return Array.isArray(value) && value.every(check);
}
export function isHash(value: unknown): value is string {
	return text(value) && value.length === 64 && !/[^0-9a-f]/.test(value);
}
export function isIssue(value: unknown): value is Issue {
	return (
		isRecord(value) &&
		text(value.kind) &&
		(value.path === undefined || nullableText(value.path)) &&
		(value.subject === undefined || nullableText(value.subject))
	);
}
function isCoordinate(value: unknown): value is Coordinate {
	return (
		isRecord(value) &&
		text(value.ecosystem) &&
		text(value.name) &&
		text(value.version)
	);
}
function isOccurrence(value: unknown): value is Occurrence {
	return isRecord(value) && text(value.lockfile) && text(value.package_id);
}
function isAdvisoryRef(value: unknown): value is AdvisoryRef {
	return isRecord(value) && text(value.id) && text(value.modified);
}
function isAffectedBy(value: unknown): value is AffectedBy {
	if (!isRecord(value)) return false;
	if (value.kind === "listed_version") return text(value.version);
	if (value.kind !== "range") return false;
	const { boundary } = value;
	return (
		text(value.range_type) &&
		text(value.introduced) &&
		nullableText(value.limit) &&
		(boundary === null ||
			(isRecord(boundary) &&
				text(boundary.version) &&
				(boundary.kind === "fixed" || boundary.kind === "last_affected")))
	);
}
function isEvidence(value: unknown): value is RecordEvidence {
	return (
		isRecord(value) &&
		text(value.id) &&
		text(value.modified) &&
		nullableText(value.published) &&
		arrayOf(value.aliases, text) &&
		isHash(value.sha256) &&
		arrayOf(value.affected_by, isAffectedBy)
	);
}
function isFinding(value: unknown): value is Finding {
	return (
		isRecord(value) &&
		(value.category === "vulnerability" ||
			value.category === "published_malware") &&
		text(value.id) &&
		arrayOf(value.aliases, text) &&
		arrayOf(value.records, isEvidence) &&
		arrayOf(value.fixed_versions, text)
	);
}
export function isCoverage(value: unknown): value is Coverage {
	if (!isRecord(value)) return false;
	const { status } = value;
	return (
		(status === "queried" ||
			status === "skipped" ||
			status === "incomplete" ||
			status === "failed") &&
		(value.query === null || isCoordinate(value.query)) &&
		(value.package === null || isCoordinate(value.package)) &&
		nullableText(value.skip_reason) &&
		arrayOf(value.locations, isOccurrence) &&
		arrayOf(value.problems, isIssue) &&
		arrayOf(value.withdrawn, isAdvisoryRef) &&
		arrayOf(value.findings, isFinding)
	);
}

export function isGraph(value: unknown): value is Graph {
	if (
		!isRecord(value) ||
		!Array.isArray(value.nodes) ||
		typeof value.complete !== "boolean"
	)
		return false;
	const count = value.nodes.length;
	function isNodeRef(index: unknown): index is number {
		return isCount(index) && index < count;
	}
	return (
		Array.isArray(value.edges) &&
		Array.isArray(value.roots) &&
		arrayOf(value.issues, text) &&
		value.nodes.every(
			(node: unknown, index: number) =>
				isRecord(node) &&
				node.index === index &&
				text(node.lockfile) &&
				isRecord(node.package) &&
				text(node.package.id) &&
				nullableText(node.package.name) &&
				nullableText(node.package.version),
		) &&
		Array.isArray(value.affected) &&
		value.affected.every(
			(entry: unknown) =>
				isRecord(entry) &&
				isNodeRef(entry.node) &&
				arrayOf(entry.advisory_ids, text),
		) &&
		Array.isArray(value.paths) &&
		value.paths.every(
			(path: unknown) =>
				isRecord(path) &&
				isNodeRef(path.node) &&
				isNodeRef(path.root) &&
				arrayOf(path.nodes, isNodeRef) &&
				path.nodes[0] === path.root &&
				path.nodes.at(-1) === path.node,
		)
	);
}
