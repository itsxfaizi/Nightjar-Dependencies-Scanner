use std::time::Duration;

use serde_json::{Value, json};
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

const REPO: &str = "/repos/org/repo";
const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const TREE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn client(server: &MockServer) -> GitHub {
    GitHub {
        client: http::client(false).unwrap(),
        origin: Url::parse(&server.uri()).unwrap(),
        slots: Arc::new(Semaphore::new(4)),
    }
}

fn request(commit: Option<&str>) -> RepoRequest {
    RepoRequest::parse("https://github.com/org/repo", commit).unwrap()
}

async fn json_response(server: &MockServer, route: &str, value: Value) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_json(value))
        .expect(1)
        .mount(server)
        .await;
}

fn repo(branch: &str) -> Value {
    json!({"full_name": "Org/Repo", "private": false, "visibility": "public", "default_branch": branch})
}

async fn pinned(server: &MockServer, default_branch: bool) {
    json_response(server, REPO, repo("release/stable")).await;
    if default_branch {
        json_response(
            server,
            &format!("{REPO}/git/ref/heads/release/stable"),
            json!({"ref": "refs/heads/release/stable", "object": {"type": "commit", "sha": COMMIT}}),
        )
        .await;
    }
    json_response(
        server,
        &format!("{REPO}/git/commits/{COMMIT}"),
        json!({"sha": COMMIT, "tree": {"sha": TREE}, "url": "https://example.invalid/ignored"}),
    )
    .await;
}

async fn tree(server: &MockServer, entries: Vec<Value>, truncated: bool) {
    Mock::given(method("GET"))
        .and(path(format!("{REPO}/git/trees/{TREE}")))
        .and(query_param("recursive", "1"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"sha": TREE, "tree": entries, "truncated": truncated})),
        )
        .expect(1)
        .mount(server)
        .await;
}

fn entry(path: &str, contents: &[u8]) -> Value {
    json!({"path": path, "mode": "100644", "type": "blob", "sha": blob_id(contents),
           "size": contents.len(), "url": "https://example.invalid/ignored"})
}

fn object_path(contents: &[u8]) -> String {
    format!("{REPO}/git/blobs/{}", blob_id(contents))
}

fn object(contents: &[u8]) -> Value {
    json!({"sha": blob_id(contents), "size": contents.len(), "encoding": "base64",
           "content": format!("{}\n", STANDARD.encode(contents))})
}

async fn blob(server: &MockServer, contents: &[u8]) {
    json_response(server, &object_path(contents), object(contents)).await;
}

#[tokio::test]
async fn resolves_default_branch_once_and_fetches_verified_objects() {
    let server = MockServer::start().await;
    let npm = b"m01-fixture-marker";
    let cargo = b"cargo fixture";
    let manifest = b"unparsed colocated context";
    pinned(&server, true).await;
    tree(
        &server,
        vec![
            entry("nested/package-lock.json", npm),
            entry("nested/package.json", manifest),
            entry("target/Cargo.lock", b"ignored"),
            entry("node_modules/package-lock.json", b"ignored"),
            entry("Cargo.lock", cargo),
            entry("another/package-lock.json", npm),
            entry("unrelated/package.json", b"ignored"),
        ],
        false,
    )
    .await;
    blob(&server, cargo).await;
    blob(&server, npm).await;
    blob(&server, manifest).await;

    let result = client(&server).ingest(request(None)).await.unwrap();
    assert_eq!(result.repository, "https://github.com/Org/Repo");
    assert_eq!(result.commit.as_str(), COMMIT);
    assert_eq!(result.tree.as_str(), TREE);
    assert_eq!(result.status, IngestionStatus::Complete);
    assert!(result.issues.is_empty());
    assert_eq!(
        result
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [
            "Cargo.lock",
            "another/package-lock.json",
            "nested/package-lock.json",
            "nested/package.json"
        ],
    );
    assert_eq!(result.files[2].bytes(), npm);
    assert!(Arc::ptr_eq(&result.files[1].bytes, &result.files[2].bytes));
    let serialized = serde_json::to_string(&result).unwrap();
    assert!(!serialized.contains("m01-fixture-marker"));
    assert!(!serialized.contains("example.invalid"));
    assert_eq!(server.received_requests().await.unwrap().len(), 7);
}

#[tokio::test]
async fn explicit_sha_must_match_returned_commit() {
    let server = MockServer::start().await;
    json_response(&server, REPO, repo("branch")).await;
    json_response(
        &server,
        &format!("{REPO}/git/commits/{COMMIT}"),
        json!({"sha": TREE, "tree": {"sha": TREE}}),
    )
    .await;
    let result = client(&server).ingest(request(Some(COMMIT))).await;
    assert!(matches!(result, Err(Error::MalformedResponse)));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn returned_tree_must_match_commit_tree() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    json_response(
        &server,
        &format!("{REPO}/git/trees/{TREE}"),
        json!({"sha": COMMIT, "tree": [], "truncated": false}),
    )
    .await;
    let result = client(&server).ingest(request(Some(COMMIT))).await;
    assert!(matches!(result, Err(Error::MalformedResponse)));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn blocks_branch_path_changes_and_checks_ref_identity() {
    let server = MockServer::start().await;
    json_response(&server, REPO, repo("../elsewhere")).await;
    let result = client(&server).ingest(request(None)).await;
    assert!(matches!(result, Err(Error::MalformedResponse)));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    let server = MockServer::start().await;
    json_response(&server, REPO, repo("stable")).await;
    json_response(
        &server,
        &format!("{REPO}/git/ref/heads/stable"),
        json!({"ref": "refs/heads/other", "object": {"type": "commit", "sha": COMMIT}}),
    )
    .await;
    let result = client(&server).ingest(request(None)).await;
    assert!(matches!(result, Err(Error::MalformedResponse)));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn rejects_private_or_malformed_repo_and_reports_missing_ref() {
    for (response, expected) in [
        (
            ResponseTemplate::new(200).set_body_json(json!({
                "full_name": "Org/Repo", "private": true, "visibility": "private"
            })),
            Error::NonPublicRepository,
        ),
        (
            ResponseTemplate::new(200).set_body_string("{"),
            Error::MalformedResponse,
        ),
        (ResponseTemplate::new(404), Error::NotFound),
    ] {
        let server = MockServer::start().await;
        Mock::given(path(REPO))
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
        assert!(
            matches!(client(&server).ingest(request(None)).await, Err(error) if error == expected)
        );
    }

    let server = MockServer::start().await;
    json_response(&server, REPO, repo("stable")).await;
    Mock::given(path(format!("{REPO}/git/ref/heads/stable")))
        .respond_with(ResponseTemplate::new(404))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        client(&server).ingest(request(None)).await,
        Err(Error::NotFound)
    ));
}

#[tokio::test]
async fn redirects_do_not_reach_the_destination() {
    let server = MockServer::start().await;
    let ignored = MockServer::start().await;
    Mock::given(path(REPO))
        .respond_with(ResponseTemplate::new(302).insert_header("location", ignored.uri()))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        client(&server).ingest(request(None)).await,
        Err(Error::Redirect)
    ));
    assert!(ignored.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn unsupported_entries_are_not_requested() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    let mut symlink = entry("Cargo.lock", b"elsewhere");
    symlink["mode"] = json!("120000");
    let mut gitlink = entry("nested/package-lock.json", b"unreadable");
    gitlink["mode"] = json!("160000");
    gitlink["type"] = json!("commit");
    tree(&server, vec![symlink, gitlink], false).await;
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Unsupported);
    assert_eq!(result.issues.len(), 2);
    assert!(
        result
            .issues
            .iter()
            .all(|issue| issue.kind == IssueKind::UnsupportedEntry)
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn distinguishes_empty_and_truncated_coverage() {
    for truncated in [false, true] {
        let server = MockServer::start().await;
        pinned(&server, false).await;
        tree(&server, vec![], truncated).await;
        let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
        assert_eq!(
            result.status,
            if truncated {
                IngestionStatus::Failed
            } else {
                IngestionStatus::Unsupported
            }
        );
        assert_eq!(result.issues.len(), usize::from(truncated));
        assert!(result.files.is_empty());
    }

    let server = MockServer::start().await;
    pinned(&server, false).await;
    tree(
        &server,
        vec![
            entry("Cargo.lock", b"x"),
            entry("../package-lock.json", b"ignored"),
        ],
        true,
    )
    .await;
    blob(&server, b"x").await;
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Partial);
    assert_eq!(result.issues[0].kind, IssueKind::TruncatedTree);
    assert_eq!(result.issues[1].kind, IssueKind::InvalidPath);
    assert_eq!(result.issues[1].path, None);
}

#[tokio::test]
async fn rejects_oversized_and_unverified_blobs() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    let mut oversized = entry("Cargo.lock", b"x");
    oversized["size"] = json!(MAX_BLOB_BYTES + 1);
    tree(
        &server,
        vec![oversized, entry("package-lock.json", b"a")],
        false,
    )
    .await;
    let mut invalid = object(b"b");
    invalid["sha"] = json!(blob_id(b"a"));
    json_response(&server, &object_path(b"a"), invalid).await;
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Failed);
    assert_eq!(result.issues[0].kind, IssueKind::ByteLimit);
    assert_eq!(result.issues[1].kind, IssueKind::InvalidBlob);
    assert!(result.files.is_empty());
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn rate_limit_preserves_prior_results_without_retry() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    tree(
        &server,
        vec![
            entry("Cargo.lock", b"a"),
            entry("package-lock.json", b"b"),
            entry("z/Cargo.lock", b"c"),
        ],
        false,
    )
    .await;
    blob(&server, b"a").await;
    Mock::given(path(object_path(b"b")))
        .respond_with(ResponseTemplate::new(403).insert_header("retry-after", "900"))
        .expect(1)
        .mount(&server)
        .await;
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Partial);
    assert_eq!(result.files.len(), 1);
    for issue in &result.issues {
        assert_eq!(
            issue.kind,
            IssueKind::Request(Error::RateLimited {
                retry_after_seconds: Some(300)
            })
        );
    }
    assert_eq!(result.issues.len(), 2);
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn retries_transient_response_once_within_total_request_budget() {
    let server = MockServer::start().await;
    pinned(&server, true).await;
    tree(
        &server,
        (0..MAX_BLOBS)
            .map(|index| entry(&format!("{index}/Cargo.lock"), &[index as u8]))
            .collect(),
        false,
    )
    .await;
    Mock::given(path(object_path(&[0])))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    for index in 0..MAX_BLOBS - 1 {
        blob(&server, &[index as u8]).await;
    }
    let result = client(&server).ingest(request(None)).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Partial);
    assert_eq!(result.files.len(), 7);
    assert_eq!(
        result.issues[0].kind,
        IssueKind::Request(Error::RequestBudget)
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 12);
}

#[tokio::test]
async fn scan_admission_is_bounded_without_an_unbounded_queue() {
    let server = MockServer::start().await;
    let github = client(&server);
    let permits = github.slots.acquire_many(4).await.unwrap();
    assert!(matches!(
        github.clone().ingest(request(None)).await,
        Err(Error::Busy)
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
    drop(permits);

    Mock::given(path(REPO))
        .respond_with(ResponseTemplate::new(404).set_delay(Duration::from_millis(10)))
        .expect(1)
        .mount(&server)
        .await;
    assert!(matches!(
        github.ingest(request(None)).await,
        Err(Error::NotFound)
    ));
}

#[tokio::test]
async fn production_transport_rejects_plain_http() {
    let server = MockServer::start().await;
    let github = GitHub {
        origin: Url::parse(&server.uri()).unwrap(),
        ..GitHub::new().unwrap()
    };
    assert!(matches!(
        github.ingest(request(None)).await,
        Err(Error::Upstream)
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn decoded_bytes_are_capped_across_distinct_blobs() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    let mut entries = Vec::new();
    for index in 0..=4 {
        let bytes = vec![index; MAX_BLOB_BYTES];
        entries.push(entry(&format!("{index}/Cargo.lock"), &bytes));
        if index < 4 {
            blob(&server, &bytes).await;
        }
    }
    tree(&server, entries, false).await;
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Partial);
    assert_eq!(
        result
            .files
            .iter()
            .map(|file| file.bytes().len())
            .sum::<usize>(),
        MAX_TOTAL_BYTES
    );
    assert_eq!(result.issues.len(), 1);
    assert_eq!(result.issues[0].kind, IssueKind::ByteLimit);
    assert_eq!(server.received_requests().await.unwrap().len(), 7);
}

#[test]
fn caps_tree_selection_and_diagnostics() {
    let id = ObjectId::try_from(COMMIT.to_owned()).unwrap();
    let entry = |path| TreeEntry {
        path,
        mode: "100644".into(),
        kind: "blob".into(),
        sha: id.clone(),
        size: Some(0),
    };
    let mut entries: Vec<_> = (0..MAX_TREE_ENTRIES)
        .map(|index| entry(format!("{index}/unrelated.txt")))
        .collect();
    entries.insert(0, entry("z/Cargo.lock".into()));
    let tree = Tree {
        sha: id.clone(),
        truncated: false,
        tree: entries,
    };
    let mut diagnostics = Diagnostics::default();
    let (locks, _) = select(&tree, &mut diagnostics).unwrap();
    assert!(locks.is_empty());
    assert_eq!(diagnostics.issues[0].kind, IssueKind::TreeEntryLimit);

    for _ in 0..MAX_ISSUES + 2 {
        diagnostics.record(None, IssueKind::InvalidPath);
    }
    assert_eq!(diagnostics.issues.len(), MAX_ISSUES);
    assert_eq!(diagnostics.omitted, 3);
    assert!(diagnostics.has_failure);
}

#[tokio::test]
async fn unique_blob_cap_leaves_unfetched_paths_explicit() {
    let server = MockServer::start().await;
    pinned(&server, false).await;
    tree(
        &server,
        (0..=MAX_BLOBS)
            .map(|index| entry(&format!("{index}/Cargo.lock"), &[index as u8]))
            .collect(),
        false,
    )
    .await;
    for index in 0..MAX_BLOBS {
        blob(&server, &[index as u8]).await;
    }
    let result = client(&server).ingest(request(Some(COMMIT))).await.unwrap();
    assert_eq!(result.status, IngestionStatus::Partial);
    assert_eq!(result.files.len(), MAX_BLOBS);
    assert_eq!(result.issues[0].kind, IssueKind::BlobLimit);
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        3 + MAX_BLOBS
    );
}
