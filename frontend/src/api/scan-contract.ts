import {
	arrayOf,
	type Coverage,
	type Graph,
	type Issue,
	isCount,
	isCoverage,
	isGraph,
	isHash,
	isIssue,
	isRecord,
} from "./report-fields.ts";

export { isRecord } from "./report-fields.ts";

export type ScanRequest = { repository: string; commit?: string };
export type ReportStatus = "complete" | "partial" | "unsupported" | "failed";
type Entries<K extends string> = Record<K, unknown[]>;

export type Lockfile = {
	path: string;
	blob: string;
	parsed: Entries<"packages" | "manifests"> & {
		issues: Issue[];
		ecosystem: string;
		status: string;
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
				packages: Coverage[];
				input_incomplete: boolean;
			};
	  };

export type ScanReport = {
	schema_version: 1;
	scanner_version: string;
	status: ReportStatus;
	ingestion: Entries<"files"> & {
		issues: Issue[];
		repository: string;
		commit: string;
		tree: string;
		status: ReportStatus;
		omitted_issues: number;
	};
	lockfiles: Lockfile[];
	intelligence: Intelligence;
	graph: Graph | null;
	heuristics: string;
	severity: string;
	confidence: string;
	runtime_reachability: string;
};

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

function hasArrays<K extends string>(
	object: Record<string, unknown>,
	keys: readonly K[],
): object is Record<string, unknown> & Entries<K> {
	return keys.every((key) => Array.isArray(object[key]));
}

function isWireLockfileVersion(value: unknown, status: string): boolean {
	if (value === null || isCount(value)) return true;

	// Rust keeps the original u64 even for unsupported lockfiles. JSON.parse
	// can round u64::MAX to 2**64; the report view only exposes parse status.
	return (
		status === "unsupported" &&
		typeof value === "number" &&
		Number.isInteger(value) &&
		value > Number.MAX_SAFE_INTEGER &&
		value <= 2 ** 64
	);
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
		isWireLockfileVersion(parsed.version, parsed.status) &&
		isCount(parsed.omitted_issues) &&
		hasArrays(parsed, ["packages", "manifests"]) &&
		arrayOf(parsed.issues, isIssue)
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
		isHash(value.evidence_sha256) &&
		isRecord(result) &&
		typeof result.provider === "string" &&
		typeof result.input_incomplete === "boolean" &&
		arrayOf(result.packages, isCoverage)
	);
}

// Decode the fields consumed by the report. Unrendered payloads stay opaque.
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
		Array.isArray(ingestion.files) &&
		arrayOf(ingestion.issues, isIssue) &&
		Array.isArray(value.lockfiles) &&
		value.lockfiles.every(isLockfile) &&
		isIntelligence(value.intelligence) &&
		(graph === null || isGraph(graph)) &&
		typeof value.heuristics === "string" &&
		typeof value.severity === "string" &&
		typeof value.confidence === "string" &&
		typeof value.runtime_reachability === "string"
	);
}
