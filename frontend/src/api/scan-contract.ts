export type ScanRequest = { repository: string; commit?: string };
export type ReportStatus = "complete" | "partial" | "unsupported" | "failed";
type Entries<K extends string> = Record<K, unknown[]>;

type Lockfile = {
	path: string;
	blob: string;
	parsed: Entries<"packages" | "manifests" | "issues"> & {
		ecosystem: string;
		status: string;
		version: number | null;
		omitted_issues: number;
	};
};

type Intelligence =
	| { status: "unavailable" }
	| {
			status: "available";
			snapshot: string;
			snapshot_provenance: string;
			evidence_sha256: string;
			result: {
				provider: string;
				packages: unknown[];
				input_incomplete: boolean;
			};
	  };

export type ScanReport = {
	schema_version: 1;
	scanner_version: string;
	status: ReportStatus;
	ingestion: Entries<"files" | "issues"> & {
		repository: string;
		commit: string;
		tree: string;
		status: ReportStatus;
		omitted_issues: number;
	};
	lockfiles: Lockfile[];
	intelligence: Intelligence;
	graph:
		| (Entries<
				"nodes" | "edges" | "roots" | "affected" | "paths" | "issues"
		  > & {
				complete: boolean;
		  })
		| null;
	heuristics: string;
	severity: string;
	confidence: string;
	runtime_reachability: string;
};

export function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === "object" && value !== null && !Array.isArray(value);
}

export function isCommit(value: unknown): value is string {
	return (
		typeof value === "string" &&
		value.length === 40 &&
		/^[0-9a-f]+$/i.test(value)
	);
}

// Mirrors RepoRequest::parse. Trim and trailing slash handling belong to the form.
export function isRepository(value: unknown): value is string {
	if (typeof value !== "string" || !value.startsWith("https://")) return false;
	const [host, owner, name, ...rest] = value.slice(8).split("/");
	return (
		host?.toLowerCase() === "github.com" &&
		owner !== undefined &&
		owner.length >= 1 &&
		owner.length <= 39 &&
		!/[^a-z0-9-]/i.test(owner) &&
		!owner.startsWith("-") &&
		!owner.endsWith("-") &&
		name !== undefined &&
		name.length >= 1 &&
		name.length <= 100 &&
		!/[^a-z0-9._-]/i.test(name) &&
		name !== "." &&
		name !== ".." &&
		!name.toLowerCase().endsWith(".git") &&
		rest.length === 0
	);
}

function isStatus(value: unknown): value is ReportStatus {
	return (
		value === "complete" ||
		value === "partial" ||
		value === "unsupported" ||
		value === "failed"
	);
}

function isCount(value: unknown): value is number {
	return typeof value === "number" && Number.isInteger(value) && value >= 0;
}

function hasArrays<K extends string>(
	object: Record<string, unknown>,
	keys: readonly K[],
): object is Record<string, unknown> & Entries<K> {
	return keys.every((key) => Array.isArray(object[key]));
}

function isLockfile(value: unknown): value is Lockfile {
	if (
		!isRecord(value) ||
		typeof value.path !== "string" ||
		!isCommit(value.blob)
	)
		return false;
	const { parsed } = value;
	return (
		isRecord(parsed) &&
		typeof parsed.ecosystem === "string" &&
		typeof parsed.status === "string" &&
		(parsed.version === null || isCount(parsed.version)) &&
		isCount(parsed.omitted_issues) &&
		hasArrays(parsed, ["packages", "manifests", "issues"])
	);
}

function isIntelligence(value: unknown): value is Intelligence {
	if (!isRecord(value)) return false;
	if (value.status === "unavailable") return true;
	const { result } = value;
	return (
		value.status === "available" &&
		typeof value.snapshot === "string" &&
		typeof value.snapshot_provenance === "string" &&
		typeof value.evidence_sha256 === "string" &&
		value.evidence_sha256.length === 64 &&
		!/[^0-9a-f]/.test(value.evidence_sha256) &&
		isRecord(result) &&
		typeof result.provider === "string" &&
		typeof result.input_incomplete === "boolean" &&
		Array.isArray(result.packages)
	);
}

// Report internals consumed by the next milestone stay opaque until their own decoders exist.
export function isScanReport(value: unknown): value is ScanReport {
	if (!isRecord(value) || value.schema_version !== 1 || !isStatus(value.status))
		return false;
	const { ingestion, graph } = value;
	return (
		typeof value.scanner_version === "string" &&
		isRecord(ingestion) &&
		isRepository(ingestion.repository) &&
		isCommit(ingestion.commit) &&
		isCommit(ingestion.tree) &&
		isStatus(ingestion.status) &&
		isCount(ingestion.omitted_issues) &&
		hasArrays(ingestion, ["files", "issues"]) &&
		Array.isArray(value.lockfiles) &&
		value.lockfiles.every(isLockfile) &&
		isIntelligence(value.intelligence) &&
		(graph === null ||
			(isRecord(graph) &&
				typeof graph.complete === "boolean" &&
				hasArrays(graph, [
					"nodes",
					"edges",
					"roots",
					"affected",
					"paths",
					"issues",
				]))) &&
		typeof value.heuristics === "string" &&
		typeof value.severity === "string" &&
		typeof value.confidence === "string" &&
		typeof value.runtime_reachability === "string"
	);
}
