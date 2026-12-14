import {
	type Ref,
	type SubmitEvent,
	useEffect,
	useLayoutEffect,
	useRef,
	useState,
} from "react";
import { requestScan, type ScanOutcome } from "../../api/scan-client";
import type { ReportStatus, ScanReport } from "../../api/scan-contract";
import { type FieldErrors, validateScan } from "./validation";

type View =
	| { kind: "idle" | "loading" }
	| { kind: "invalid"; errors: FieldErrors }
	| ScanOutcome;

const REPORT_LABEL: Record<ReportStatus, string> = {
	complete: "Complete scan",
	partial: "Partial — incomplete coverage",
	unsupported: "No supported lockfiles were processed",
	failed: "The scan failed or coverage cannot be trusted",
};

function recoveryHint(status: number): string | undefined {
	switch (status) {
		case 400:
			return "Check the repository URL and optional commit SHA.";
		case 403:
			return "Use a public GitHub repository.";
		case 404:
			return "Verify the repository name and optional commit SHA.";
		case 408:
			return "Shorten the request and try again.";
		case 413:
			return "Keep the request under 8 KiB.";
		case 415:
			return "The scan endpoint expects JSON.";
		case 422:
			return "Try a smaller repository.";
		case 429:
			return "Wait for the rate limit to reset before retrying.";
		case 502:
			return "Check the repository URL or try again shortly.";
		case 503:
			return "Try again shortly.";
		case 504:
			return "Try a smaller repository or pin an exact commit.";
	}
}

export function ScanPage() {
	const [repository, setRepository] = useState("");
	const [commit, setCommit] = useState("");
	const [view, setView] = useState<View>({ kind: "idle" });
	const currentRequest = useRef<AbortController | null>(null);
	const repositoryField = useRef<HTMLInputElement>(null);
	const commitField = useRef<HTMLInputElement>(null);
	const submitButton = useRef<HTMLButtonElement>(null);
	const cancelButton = useRef<HTMLButtonElement>(null);
	const resultTitle = useRef<HTMLHeadingElement>(null);

	useEffect(
		() => () => {
			const request = currentRequest.current;
			currentRequest.current = null;
			request?.abort();
		},
		[],
	);

	useLayoutEffect(() => {
		switch (view.kind) {
			case "invalid":
				(view.errors.repository
					? repositoryField
					: commitField
				).current?.focus();
				break;
			case "loading":
				cancelButton.current?.focus();
				break;
			case "success":
				resultTitle.current?.focus();
				break;
			case "http":
			case "timeout":
			case "network":
			case "malformed":
			case "cancelled":
				submitButton.current?.focus();
				break;
		}
	}, [view]);

	async function submit(event: SubmitEvent<HTMLFormElement>) {
		event.preventDefault();
		if (currentRequest.current) return;

		const validation = validateScan(repository, commit);
		if ("errors" in validation) {
			setView({ kind: "invalid", errors: validation.errors });
			return;
		}

		const request = new AbortController();
		currentRequest.current = request;
		setView({ kind: "loading" });
		const outcome = await requestScan(validation.request, request.signal);
		if (currentRequest.current === request) {
			currentRequest.current = null;
			setView(outcome);
		}
	}

	function cancel() {
		const request = currentRequest.current;
		if (!request) return;
		currentRequest.current = null;
		request.abort();
		setView({ kind: "cancelled" });
	}

	const busy = view.kind === "loading";
	const errors = view.kind === "invalid" ? view.errors : {};
	const statusText = busy
		? "Checking GitHub and advisory metadata."
		: view.kind === "cancelled"
			? "Stopped waiting for the scan."
			: "";

	const hint = view.kind === "http" ? recoveryHint(view.status) : undefined;
	let failure: string | undefined;
	switch (view.kind) {
		case "http":
			failure = view.message;
			break;
		case "timeout":
			failure =
				"The browser stopped waiting for the scan. Try a smaller repository or an exact commit.";
			break;
		case "network":
			failure =
				"The scan could not be completed. Check the connection and try again.";
			break;
		case "malformed":
			failure =
				"The scanner returned an invalid or unsupported report. Try again.";
			break;
	}

	return (
		<>
			<main id="main" className="wrap" tabIndex={-1}>
				<section className="intro" aria-labelledby="scan-title">
					<div className="intro-copy">
						<h1 id="scan-title">Find what hides in your dependencies.</h1>
						<p className="lede">
							Check dependencies for known advisories and published malware at a
							pinned commit. The report shows gaps in coverage.
						</p>
						<p className="scope-line">
							Supports <code>Cargo.lock</code> v3/v4 and{" "}
							<code>package-lock.json</code> v2/v3. Scans do not execute
							repository code.
						</p>
					</div>
					<div className="scan-card">
						<form id="scan-form" noValidate onSubmit={submit} aria-busy={busy}>
							<div className="form-row">
								<div className="field">
									<label htmlFor="repository">Repository URL</label>
									<input
										id="repository"
										name="repository"
										type="url"
										inputMode="url"
										autoComplete="url"
										spellCheck={false}
										required
										value={repository}
										onChange={(event) => setRepository(event.target.value)}
										ref={repositoryField}
										disabled={busy}
										aria-invalid={errors.repository ? true : undefined}
										aria-describedby={
											errors.repository
												? "repository-help repository-error"
												: "repository-help"
										}
									/>
									<p id="repository-help" className="hint">
										Use a public <code>https://github.com/owner/repo</code> URL.
									</p>
									{errors.repository && (
										<p id="repository-error" className="error">
											{errors.repository}
										</p>
									)}
								</div>
								<div className="field">
									<label htmlFor="commit">
										Commit SHA <span className="optional">(optional)</span>
									</label>
									<input
										id="commit"
										name="commit"
										type="text"
										autoComplete="off"
										spellCheck={false}
										pattern="[0-9a-fA-F]{40}"
										placeholder="40-character commit SHA"
										value={commit}
										onChange={(event) => setCommit(event.target.value)}
										ref={commitField}
										disabled={busy}
										aria-invalid={errors.commit ? true : undefined}
										aria-describedby={
											errors.commit ? "commit-help commit-error" : "commit-help"
										}
									/>
									<p id="commit-help" className="hint">
										Omit to resolve the default branch head once.
									</p>
									{errors.commit && (
										<p id="commit-error" className="error">
											{errors.commit}
										</p>
									)}
								</div>
								<button
									id="scan-submit"
									type="submit"
									className="primary m-0"
									disabled={busy}
									ref={submitButton}
								>
									{busy ? "Scanning…" : "Scan repository"}
									<span className="btn-arrow" aria-hidden="true">
										→
									</span>
								</button>
							</div>
						</form>
						<div
							id="status"
							role="status"
							aria-live="polite"
							aria-atomic="true"
						>
							{statusText && (
								<p className="status">
									{busy && <span className="spinner" aria-hidden="true" />}
									{statusText}
								</p>
							)}
						</div>
						{busy && (
							<button
								type="button"
								className="cancel-scan"
								ref={cancelButton}
								onClick={cancel}
							>
								Cancel
							</button>
						)}
						<div id="scan-error" role="alert">
							{failure && (
								<div className="error">
									<p className="error-primary">{failure}</p>
									{view.kind === "http" && (
										<>
											{view.error && (
												<p className="error-code">
													Error code: <code>{view.error}</code>
												</p>
											)}
											{view.retryAfter !== null ? (
												<p className="error-code">
													Retry after {view.retryAfter}{" "}
													{view.retryAfter === 1 ? "second" : "seconds"}.
												</p>
											) : (
												hint && <p className="error-code">{hint}</p>
											)}
										</>
									)}
								</div>
							)}
						</div>
					</div>
				</section>
				{view.kind === "success" && (
					<ScanReceipt report={view.report} titleRef={resultTitle} />
				)}
			</main>
			<footer className="site-footer wrap">
				<p>
					Scanner limits: 8 KiB requests · 64 lockfiles · 25,000 occurrences ·
					32 MiB reports. Heuristics are not evaluated.
				</p>
			</footer>
		</>
	);
}

function ScanReceipt({
	report,
	titleRef,
}: {
	report: ScanReport;
	titleRef: Ref<HTMLHeadingElement>;
}) {
	return (
		<section
			id="results"
			className="scan-receipt"
			aria-labelledby="results-title"
		>
			<h2 id="results-title" tabIndex={-1} ref={titleRef}>
				Scan result
			</h2>
			<p>{REPORT_LABEL[report.status]}</p>
			<p>
				{report.ingestion.repository} · <code>{report.ingestion.commit}</code>
			</p>
		</section>
	);
}
