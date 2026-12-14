//! Commit-pinned repository inputs for Nightjar's dependency scanner.

pub mod advisory;
pub mod graph;
mod parse;
pub mod report;
mod repository;

#[cfg(feature = "github")]
mod github;

#[cfg(feature = "github")]
pub use github::GitHub;
pub use parse::{
    Dependency, DependencyKind, Ecosystem, ManifestContext, ManifestInput, Package, ParseIssue,
    ParseIssueKind, ParseReport, ParseStatus, Source, SourceKind, WorkspaceContext, parse_lockfile,
};
pub use repository::{
    DependencyFile, Error, FileKind, Ingestion, IngestionStatus, Issue, IssueKind, ObjectId,
    RepoRequest,
};
