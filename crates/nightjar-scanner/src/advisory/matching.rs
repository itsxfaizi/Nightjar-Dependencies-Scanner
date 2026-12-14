use std::collections::BTreeMap;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;
use std::time::{Duration, Instant};

use super::*;
use crate::{Package, ParseStatus, SourceKind};
use ranges::{Evaluation, evaluate};

const FRESH_FOR: Duration = Duration::from_secs(300);
const SCAN_TIME: Duration = Duration::from_secs(25);
const MAX_INPUTS: usize = 64;
const MAX_LOCATIONS: usize = 25_000;
const MAX_LOCATION_BYTES: usize = 8 * 1024 * 1024;
const MAX_QUERIES: usize = 256;
const MAX_PAGES: usize = 4;
const MAX_REFS: usize = 128;
const MAX_DETAILS: usize = 64;
const MAX_SCAN_RECORD_BYTES: usize = 16 * 1024 * 1024;
const MAX_EVALUATION_BYTES: usize = 64 * 1024 * 1024;
const MAX_FIX_VERSIONS: usize = 32;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_CACHED_RECORDS: usize = 64;
const MAX_CACHED_QUERIES: usize = 512;

/// Serializes provider work and keeps a bounded, process-local freshness cache.
pub struct Matcher<P> {
    provider: P,
    queries: BTreeMap<PackageQuery, Cached<BTreeSet<AdvisoryRef>>>,
    records: BTreeMap<AdvisoryRef, Cached<AdvisoryRecord>>,
}

struct Cached<T> {
    since: Instant,
    value: T,
}

#[derive(Default)]
struct Search {
    received: bool,
    references: BTreeSet<AdvisoryRef>,
    cursors: BTreeSet<String>,
    problems: BTreeSet<CoverageProblem>,
}

impl<P: IntelligenceProvider> Matcher<P> {
    pub fn new(provider: P) -> Self {
        Self {
            provider,
            queries: BTreeMap::new(),
            records: BTreeMap::new(),
        }
    }

    pub async fn scan(
        &mut self,
        inputs: &[AdvisoryInput<'_>],
        public_npm: &PublicNpm,
    ) -> AdvisoryReport {
        self.scan_at(inputs, public_npm, Instant::now()).await
    }

    async fn scan_at(
        &mut self,
        inputs: &[AdvisoryInput<'_>],
        public_npm: &PublicNpm,
        now: Instant,
    ) -> AdvisoryReport {
        self.queries
            .retain(|_, entry| now.saturating_duration_since(entry.since) < FRESH_FOR);
        self.records
            .retain(|_, entry| now.saturating_duration_since(entry.since) < FRESH_FOR);
        let (eligible, skipped, input_incomplete) = collect(inputs, public_npm);
        let mut budget = Budget::default();
        let mut searches = self
            .search(eligible.keys().cloned(), &mut budget, now)
            .await;
        let mut run = RecordRun {
            conflicts: competing_revisions(searches.values().flat_map(|search| &search.references)),
            details: BTreeMap::new(),
            budget,
            since: now,
        };
        let mut results = skipped;
        for (query, locations) in eligible {
            let Some(search) = searches.remove(&query) else {
                results.push(skipped_coverage(
                    SkipReason::Budget,
                    locations,
                    Some(query.clone()),
                ));
                continue;
            };
            results.push(self.resolve(query, locations, search, &mut run).await);
        }
        AdvisoryReport {
            provider: self.provider.source(),
            packages: results,
            input_incomplete,
        }
    }

    async fn search(
        &mut self,
        queries: impl Iterator<Item = PackageQuery>,
        budget: &mut Budget,
        now: Instant,
    ) -> BTreeMap<PackageQuery, Search> {
        let mut states = BTreeMap::new();
        let mut pending = Vec::new();
        for package in queries {
            if states.len() == MAX_QUERIES {
                break;
            }
            let cached = self.queries.get(&package);
            let state = cached.map_or_else(Search::default, |entry| Search {
                received: true,
                references: entry.value.clone(),
                ..Search::default()
            });
            if cached.is_none() {
                pending.push(PageQuery {
                    package: package.clone(),
                    page_token: None,
                });
            }
            states.insert(package, state);
        }
        for batch in pending.chunks(MAX_BATCH) {
            let mut requests = batch.to_vec();
            for _ in 0..MAX_PAGES {
                if requests.is_empty() {
                    break;
                }
                let answer = budget
                    .run(async { self.provider.query_page(&requests).await })
                    .await;
                let pages = match answer {
                    Ok(pages) if pages.len() == requests.len() => pages,
                    error => {
                        let error = error.err().unwrap_or(ProviderError::Malformed);
                        budget.observe(error);
                        for request in &requests {
                            states
                                .get_mut(&request.package)
                                .expect("existing query")
                                .problems
                                .insert(CoverageProblem::Query(error));
                        }
                        requests.clear();
                        break;
                    }
                };

                requests = requests
                    .into_iter()
                    .zip(pages)
                    .filter_map(|(request, page)| {
                        let state = states.get_mut(&request.package).expect("existing query");
                        state.received = true;
                        let next = accept_page(state, page);
                        next.map(|page_token| PageQuery {
                            page_token: Some(page_token),
                            ..request
                        })
                    })
                    .collect();
            }
            for request in requests {
                states
                    .get_mut(&request.package)
                    .expect("existing query")
                    .problems
                    .insert(CoverageProblem::Query(ProviderError::Budget));
            }
            for request in batch {
                let state = &states[&request.package];
                if state.received && state.problems.is_empty() {
                    self.queries.insert(
                        request.package.clone(),
                        Cached {
                            since: now,
                            value: state.references.clone(),
                        },
                    );
                    if self.queries.len() > MAX_CACHED_QUERIES {
                        evict_oldest(&mut self.queries);
                    }
                }
            }
        }
        states
    }

    async fn resolve(
        &mut self,
        query: PackageQuery,
        locations: Vec<Occurrence>,
        search: Search,
        run: &mut RecordRun,
    ) -> PackageCoverage {
        let mut problems = search.problems;
        let mut withdrawn = Vec::new();
        let mut groups = Vec::new();
        let mut unmatched = Vec::new();
        for reference in search.references {
            if run.conflicts.contains(&reference.id) {
                self.queries.remove(&query);
                problems.insert(CoverageProblem::RevisionMismatch(reference.id));
                continue;
            }
            let detail = match run.details.get(&reference) {
                Some(detail) => detail.clone(),
                None => {
                    let detail = self.record(&reference, &mut run.budget, run.since).await;
                    if run.details.len() < MAX_DETAILS {
                        run.details.insert(reference.clone(), detail.clone());
                    }
                    detail
                }
            };
            let record = match detail {
                Ok(record) => record,
                Err(problem) => {
                    if matches!(problem, CoverageProblem::RevisionMismatch(_)) {
                        self.queries.remove(&query);
                    }
                    problems.insert(problem);
                    continue;
                }
            };
            if record.advisory.withdrawn.is_some() {
                withdrawn.push(reference);
                continue;
            }
            if run.budget.evaluate(record.size).is_err() {
                problems.insert(CoverageProblem::EvaluationLimit);
                break;
            }
            let evaluation = evaluate(&record.advisory, &query, &query.version);
            if evaluation.incomplete {
                problems.insert(CoverageProblem::UnevaluableRecord(reference.id.clone()));
            }
            if !evaluation.bases.is_empty() {
                merge(&mut groups, record, evaluation);
            } else if !evaluation.incomplete {
                unmatched.push(record);
            }
        }
        for record in unmatched {
            if groups.iter().any(|group| {
                group.ids.contains(&record.advisory.id)
                    || record
                        .advisory
                        .aliases
                        .iter()
                        .any(|alias| group.ids.contains(alias))
            }) {
                problems.insert(CoverageProblem::AliasDisagreement(
                    record.advisory.id.clone(),
                ));
            }
        }
        let mut findings: Vec<_> = groups
            .into_iter()
            .map(|group| group.finish(&query, &mut run.budget, &mut problems))
            .collect();
        if !problems.is_empty() {
            for finding in &mut findings {
                finding.fixed_versions.clear();
            }
        }
        findings.sort_unstable_by(|left, right| {
            (&left.category, &left.id).cmp(&(&right.category, &right.id))
        });
        let status = if !search.received {
            CoverageStatus::Failed
        } else if problems.is_empty() {
            CoverageStatus::Queried
        } else {
            CoverageStatus::Incomplete
        };
        PackageCoverage {
            status,
            query: Some(query),
            package: None,
            locations,
            skip_reason: None,
            problems,
            withdrawn,
            findings,
        }
    }

    async fn record(
        &mut self,
        reference: &AdvisoryRef,
        budget: &mut Budget,
        now: Instant,
    ) -> Result<AdvisoryRecord, CoverageProblem> {
        if let Some(entry) = self.records.get(reference) {
            return Ok(entry.value.clone());
        }
        let request = budget.check().and_then(|()| budget.detail());
        let response = match request {
            Ok(()) => {
                budget
                    .run(async { self.provider.advisory(reference).await })
                    .await
            }
            Err(error) => Err(error),
        };
        let record = response.map_err(|error| {
            budget.observe(error);
            CoverageProblem::Record {
                id: reference.id.clone(),
                error,
            }
        })?;
        if &record.reference() != reference {
            return Err(CoverageProblem::RevisionMismatch(reference.id.clone()));
        }
        if record.size > MAX_SCAN_RECORD_BYTES - budget.record_bytes {
            return Err(CoverageProblem::Record {
                id: reference.id.clone(),
                error: ProviderError::Budget,
            });
        }
        budget.record_bytes += record.size;
        self.records.insert(
            reference.clone(),
            Cached {
                since: now,
                value: record.clone(),
            },
        );
        while self.records.len() > MAX_CACHED_RECORDS
            || self
                .records
                .values()
                .map(|entry| entry.value.size)
                .sum::<usize>()
                > MAX_CACHE_BYTES
        {
            evict_oldest(&mut self.records);
        }
        Ok(record)
    }
}

fn evict_oldest<K: Clone + Ord, V>(cache: &mut BTreeMap<K, Cached<V>>) {
    if let Some((key, _)) = cache.iter().min_by_key(|(_, value)| value.since) {
        let key = key.clone();
        cache.remove(&key);
    }
}

fn accept_page(state: &mut Search, page: QueryPage) -> Option<String> {
    for reference in page.advisories {
        if state.references.len() >= MAX_REFS {
            state
                .problems
                .insert(CoverageProblem::Query(ProviderError::Budget));
            return None;
        }
        match reference.normalized() {
            Ok(reference) => {
                state.references.insert(reference);
            }
            Err(error) => {
                state.problems.insert(CoverageProblem::Query(error));
            }
        }
    }
    let token = page.next_page_token?;
    if token.is_empty()
        || token.len() > MAX_PAGE_TOKEN_BYTES
        || !state.cursors.insert(token.clone())
    {
        state
            .problems
            .insert(CoverageProblem::Query(ProviderError::Malformed));
        return None;
    }
    Some(token)
}

fn competing_revisions<'a>(references: impl Iterator<Item = &'a AdvisoryRef>) -> BTreeSet<String> {
    let mut revisions = BTreeMap::new();
    let mut conflicts = BTreeSet::new();
    for reference in references {
        if let Some(previous) = revisions.insert(&reference.id, &reference.modified)
            && previous != &reference.modified
        {
            conflicts.insert(reference.id.clone());
        }
    }
    conflicts
}

struct RecordRun {
    conflicts: BTreeSet<String>,
    details: BTreeMap<AdvisoryRef, Result<AdvisoryRecord, CoverageProblem>>,
    budget: Budget,
    since: Instant,
}

struct Budget {
    deadline: Instant,
    stopped: Option<ProviderError>,
    details: usize,
    record_bytes: usize,
    evaluation_bytes: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            deadline: Instant::now() + SCAN_TIME,
            stopped: None,
            details: 0,
            record_bytes: 0,
            evaluation_bytes: 0,
        }
    }
}

impl Budget {
    fn check(&self) -> Result<(), ProviderError> {
        if let Some(error) = self.stopped {
            return Err(error);
        }
        if Instant::now() >= self.deadline {
            return Err(ProviderError::Timeout);
        }
        Ok(())
    }

    async fn run<T>(
        &self,
        future: impl Future<Output = Result<T, ProviderError>>,
    ) -> Result<T, ProviderError> {
        self.check()?;
        let mut timeout = pin!(futures_timer::Delay::new(
            self.deadline.saturating_duration_since(Instant::now())
        ));
        let mut future = pin!(future);
        poll_fn(|context| {
            if timeout.as_mut().poll(context).is_ready() {
                return Poll::Ready(Err(ProviderError::Timeout));
            }
            future.as_mut().poll(context)
        })
        .await
    }

    fn evaluate(&mut self, bytes: usize) -> Result<(), CoverageProblem> {
        if Instant::now() >= self.deadline || bytes > MAX_EVALUATION_BYTES - self.evaluation_bytes {
            return Err(CoverageProblem::EvaluationLimit);
        }
        self.evaluation_bytes += bytes;
        Ok(())
    }

    fn observe(&mut self, error: ProviderError) {
        if matches!(error, ProviderError::RateLimited { .. }) {
            self.stopped = Some(error);
        }
    }

    fn detail(&mut self) -> Result<(), ProviderError> {
        if self.details >= MAX_DETAILS {
            return Err(ProviderError::Budget);
        }
        self.details += 1;
        Ok(())
    }
}

type Eligible = BTreeMap<PackageQuery, Vec<Occurrence>>;

fn collect(
    inputs: &[AdvisoryInput<'_>],
    public_npm: &PublicNpm,
) -> (Eligible, Vec<PackageCoverage>, bool) {
    let mut eligible = Eligible::new();
    let mut skipped: BTreeMap<(SkipReason, Option<PackageQuery>), Vec<Occurrence>> =
        BTreeMap::new();
    let mut count = 0;
    let mut location_bytes = 0;
    let mut incomplete = inputs.len() > MAX_INPUTS;
    'inputs: for input in inputs.iter().take(MAX_INPUTS) {
        if input.lockfile.is_empty() || input.lockfile.len() > 1024 {
            incomplete = true;
            continue;
        }
        incomplete |= input.report.status != ParseStatus::Valid;
        for package in &input.report.packages {
            if count == MAX_LOCATIONS {
                incomplete = true;
                break 'inputs;
            }
            let bytes = input.lockfile.len().saturating_add(package.id.len());
            if bytes > MAX_LOCATION_BYTES - location_bytes {
                incomplete = true;
                break 'inputs;
            }
            location_bytes += bytes;
            count += 1;
            let location = Occurrence {
                lockfile: input.lockfile.to_owned(),
                package_id: package.id.clone(),
            };
            match eligible_query(input.report.ecosystem, package, public_npm) {
                Ok(query) => eligible.entry(query).or_default().push(location),
                Err(reason) => skipped
                    .entry((reason, skipped_query(input.report.ecosystem, package)))
                    .or_default()
                    .push(location),
            }
        }
    }
    for locations in eligible.values_mut().chain(skipped.values_mut()) {
        locations.sort_unstable();
        locations.dedup();
    }
    (
        eligible,
        skipped
            .into_iter()
            .map(|((reason, query), locations)| skipped_coverage(reason, locations, query))
            .collect(),
        incomplete,
    )
}

fn skipped_query(ecosystem: Ecosystem, package: &Package) -> Option<PackageQuery> {
    let name = package.name.as_ref()?;
    let version = package.version.as_ref()?;
    if valid_query_name(ecosystem, name) && semver::Version::parse(version).is_ok() {
        Some(PackageQuery::new(ecosystem, name.clone(), version.clone()))
    } else {
        None
    }
}

fn skipped_coverage(
    reason: SkipReason,
    locations: Vec<Occurrence>,
    query: Option<PackageQuery>,
) -> PackageCoverage {
    PackageCoverage {
        status: CoverageStatus::Skipped,
        query: None,
        package: query,
        locations,
        skip_reason: Some(reason),
        problems: BTreeSet::new(),
        withdrawn: Vec::new(),
        findings: Vec::new(),
    }
}

pub(crate) fn eligible_query(
    ecosystem: Ecosystem,
    package: &Package,
    public_npm: &PublicNpm,
) -> Result<PackageQuery, SkipReason> {
    use SkipReason::*;
    match (ecosystem, package.source.kind) {
        (Ecosystem::Cargo, SourceKind::CratesIo)
            if matches!(
                package.source.reference.as_deref(),
                Some(
                    "registry+https://github.com/rust-lang/crates.io-index"
                        | "sparse+https://index.crates.io/"
                )
            ) => {}
        (Ecosystem::Npm, SourceKind::NpmRegistry) if package.purl.is_some() => {}
        (_, SourceKind::Unknown | SourceKind::NpmRegistry | SourceKind::CratesIo) => {
            return Err(UnverifiedOrigin);
        }
        _ => return Err(IneligibleOrigin),
    }
    let name = package
        .name
        .as_ref()
        .filter(|name| valid_query_name(ecosystem, name))
        .ok_or(UncertainIdentity)?;
    let version = package
        .version
        .as_ref()
        .filter(|version| version.len() <= 128 && semver::Version::parse(version).is_ok())
        .ok_or(UncertainVersion)?;
    if ecosystem == Ecosystem::Npm && !public_npm.contains(&(name.clone(), version.clone())) {
        return Err(UnverifiedOrigin);
    }
    Ok(PackageQuery {
        ecosystem,
        name: name.clone(),
        version: version.clone(),
    })
}

fn valid_query_name(ecosystem: Ecosystem, name: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'~')
            })
    };
    match ecosystem {
        Ecosystem::Cargo => {
            name.len() <= 128
                && !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        }
        Ecosystem::Npm => {
            name.len() <= 214
                && match name.strip_prefix('@') {
                    Some(scoped) => scoped
                        .split_once('/')
                        .is_some_and(|(scope, name)| part(scope) && part(name)),
                    None => part(name),
                }
        }
    }
}

struct Group {
    category: FindingCategory,
    ids: BTreeSet<String>,
    records: Vec<(AdvisoryRecord, Evaluation)>,
}

fn merge(groups: &mut Vec<Group>, record: AdvisoryRecord, matched: Evaluation) {
    let mut category = category(&record.advisory);
    let mut ids: BTreeSet<_> = record.advisory.aliases.iter().cloned().collect();
    ids.insert(record.advisory.id.clone());
    let mut records = vec![(record, matched)];
    groups.retain_mut(|group| {
        if group.ids.is_disjoint(&ids) {
            true
        } else {
            if group.category == FindingCategory::PublishedMalware {
                category = FindingCategory::PublishedMalware;
            }
            ids.append(&mut group.ids);
            records.append(&mut group.records);
            false
        }
    });
    groups.push(Group {
        category,
        ids,
        records,
    });
}

fn category(advisory: &Advisory) -> FindingCategory {
    if advisory.id.starts_with("MAL-")
        || advisory
            .aliases
            .iter()
            .any(|alias| alias.starts_with("MAL-"))
    {
        FindingCategory::PublishedMalware
    } else {
        FindingCategory::Vulnerability
    }
}

impl Group {
    fn finish(
        mut self,
        query: &PackageQuery,
        budget: &mut Budget,
        problems: &mut BTreeSet<CoverageProblem>,
    ) -> Finding {
        self.records
            .sort_unstable_by(|left, right| left.0.advisory.id.cmp(&right.0.advisory.id));
        let id = self.records[0].0.advisory.id.clone();
        self.ids.remove(&id);
        let fixed_versions =
            if self.category == FindingCategory::Vulnerability && problems.is_empty() {
                self.verified_fixes(query, budget)
                    .unwrap_or_else(|problem| {
                        problems.insert(problem);
                        Vec::new()
                    })
            } else {
                Vec::new()
            };
        let records = self
            .records
            .into_iter()
            .map(|(record, evaluation)| RecordEvidence {
                id: record.advisory.id.clone(),
                modified: record.advisory.modified.clone(),
                published: record.advisory.published.clone(),
                aliases: record.advisory.aliases.clone(),
                sha256: record.sha256,
                affected_by: evaluation.bases.into_iter().collect(),
            })
            .collect();
        Finding {
            category: self.category,
            id,
            aliases: self.ids.into_iter().collect(),
            records,
            fixed_versions,
        }
    }
    fn verified_fixes(
        &self,
        query: &PackageQuery,
        budget: &mut Budget,
    ) -> Result<Vec<String>, CoverageProblem> {
        let candidates: BTreeSet<_> = self
            .records
            .iter()
            .flat_map(|(_, evaluation)| evaluation.fixes.iter())
            .collect();
        if candidates.len() > MAX_FIX_VERSIONS {
            return Err(CoverageProblem::EvaluationLimit);
        }
        let mut verified = Vec::new();
        'candidate: for version in candidates {
            for (record, _) in &self.records {
                budget.evaluate(record.size)?;
                let result = evaluate(&record.advisory, query, version);
                if result.incomplete || !result.bases.is_empty() {
                    continue 'candidate;
                }
            }
            verified.push(version.clone());
        }
        Ok(verified)
    }
}

#[cfg(test)]
mod tests;
