import {
	isCommit,
	isRepository,
	type ScanRequest,
} from "../../api/scan-contract.ts";

export type FieldErrors = { repository?: string; commit?: string };

export function validateScan(
	repositoryInput: string,
	commitInput: string,
): { request: ScanRequest } | { errors: FieldErrors } {
	const repository = repositoryInput.trim().replace(/\/+$/, "");
	const commit = commitInput.trim();
	const errors: FieldErrors = {};
	if (!isRepository(repository)) {
		errors.repository =
			"Enter a canonical https://github.com/owner/repository URL.";
	}
	if (commit && !isCommit(commit)) {
		errors.commit = "Enter a full 40-character commit SHA, or leave it empty.";
	}
	return errors.repository || errors.commit
		? { errors }
		: { request: { repository, ...(commit ? { commit } : {}) } };
}
