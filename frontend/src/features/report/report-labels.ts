export const COVERAGE_STATUS_LABELS = {
	queried: "Queried",
	skipped: "Skipped",
	incomplete: "Incomplete",
	failed: "Failed",
};

export const SKIP_REASON_LABELS: Record<string, string> = {
	ineligible_origin: "ineligible origin (not a supported registry source)",
	unverified_origin: "unverified origin",
	uncertain_identity: "uncertain package identity",
	uncertain_version: "uncertain version",
	budget: "advisory budget exhausted",
};

export const GRAPH_ISSUE_EXPLANATIONS: Record<string, string> = {
	node_limit:
		"the graph node limit was reached; some dependencies may be omitted",
	edge_limit:
		"the graph edge limit was reached; some relationships may be omitted",
	clone_byte_limit:
		"the graph clone byte limit was reached; input data may be incomplete",
	root_limit: "the root limit was reached; some roots may be omitted",
	target_limit:
		"the target limit was reached; some dependency targets may be omitted",
	work_limit: "the graph work limit was reached; traversal may be incomplete",
	depth_limit:
		"the depth limit was reached; deeper dependency paths may be omitted",
	depth_limited:
		"the depth limit was reached; deeper dependency paths may be omitted",
	path_limit:
		"the path limit was reached; some dependency paths may be omitted",
	missing_root: "a declared root could not be resolved",
	ambiguous_root: "multiple roots match; root selection is ambiguous",
	missing_link_target: "a dependency link target is missing",
	ambiguous_link_target: "a dependency link target is ambiguous",
	missing_dependency_target: "a dependency target is missing",
	ambiguous_dependency_target: "a dependency target is ambiguous",
	finding_location_mismatch: "a finding location does not match the graph",
	unreachable_affected: "an affected package is unreachable from a root",
	alternative_path_limit:
		"the alternative path limit was reached; some paths may be omitted",
	input_incomplete: "input data was incomplete; coverage is limited",
	input_limit: "an input limit was reached; coverage is limited",
};
