import {
	isRecord,
	isScanReport,
	type ScanReport,
	type ScanRequest,
} from "./scan-contract.ts";

export const SCAN_TIMEOUT_MS = 36_000;
const MAX_RETRY_AFTER_SECONDS = 300;

export type ScanOutcome =
	| { kind: "success"; report: ScanReport }
	| {
			kind: "http";
			status: number;
			error: string | null;
			message: string;
			retryAfter: number | null;
	  }
	| { kind: "malformed" | "network" | "timeout" | "cancelled" };

function retryAfter(headers: Headers, status: number): number | null {
	const raw = headers.get("Retry-After");
	return (status === 429 || status === 503) && raw !== null && /^\d+$/.test(raw)
		? Math.min(Number(raw), MAX_RETRY_AFTER_SECONDS)
		: null;
}

export async function requestScan(
	request: ScanRequest,
	cancellation: AbortSignal,
	timeoutMs = SCAN_TIMEOUT_MS,
): Promise<ScanOutcome> {
	const deadline = AbortSignal.timeout(timeoutMs);
	const signal = AbortSignal.any([cancellation, deadline]);

	try {
		const response = await fetch("/api/scan", {
			method: "POST",
			headers: {
				Accept: "application/json",
				"Content-Type": "application/json",
			},
			mode: "same-origin",
			redirect: "error",
			body: JSON.stringify(request),
			signal,
		});
		const contentType = response.headers
			.get("Content-Type")
			?.split(";")[0]
			?.trim()
			.toLowerCase();
		let body: unknown;
		if (contentType === "application/json") {
			try {
				body = await response.json();
			} catch (error) {
				if (!(error instanceof SyntaxError)) throw error;
			}
		}
		signal.throwIfAborted();

		if (response.status !== 200) {
			if (response.ok) return { kind: "malformed" };
			const problem =
				isRecord(body) &&
				typeof body.error === "string" &&
				typeof body.message === "string"
					? { error: body.error, message: body.message }
					: {
							error: null,
							message: `The scan request failed with HTTP ${response.status}.`,
						};
			return {
				kind: "http",
				status: response.status,
				...problem,
				retryAfter: retryAfter(response.headers, response.status),
			};
		}

		return isScanReport(body)
			? { kind: "success", report: body }
			: { kind: "malformed" };
	} catch {
		if (signal.aborted) {
			return {
				kind: signal.reason === deadline.reason ? "timeout" : "cancelled",
			};
		}
		return { kind: "network" };
	}
}
