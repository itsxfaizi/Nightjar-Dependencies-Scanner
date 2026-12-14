use super::*;
use serde::Deserialize;
use toml::Value;
use url::Url;

const CRATES_IO_INDEX: &str = "registry+https://github.com/rust-lang/crates.io-index";
const CRATES_IO_SPARSE: &str = "sparse+https://index.crates.io/";

#[derive(Deserialize)]
struct Lock {
    version: Option<u64>,
    #[serde(default)]
    package: Vec<Value>,
    root: Option<Value>,
}

#[derive(Deserialize)]
struct Record {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
    replace: Option<String>,
}

pub(super) fn parse(bytes: &[u8], manifests: &[ManifestInput<'_>], out: &mut Output) {
    let Some(lock) = decode::<Lock>(bytes) else {
        out.malformed();
        return;
    };
    let Some(lock_version) = lock.version else {
        if lock.root.is_some() || !lock.package.is_empty() {
            out.issue(ParseIssueKind::UnsupportedVersion, None);
            out.report.status = ParseStatus::Unsupported;
        } else {
            out.malformed();
        }
        return;
    };
    if !out.version(lock_version, &[3, 4]) {
        return;
    }
    if lock.root.is_some() {
        out.malformed();
        return;
    }
    if lock.package.len() > MAX_PACKAGES {
        out.issue(ParseIssueKind::PackageLimit, None);
        return;
    }

    let mut packages = BTreeMap::new();
    for item in lock.package {
        let Ok(record) = item.try_into::<Record>() else {
            out.issue(ParseIssueKind::MalformedPackage, None);
            continue;
        };
        let Some(package) = normalize(&record, out) else {
            continue;
        };
        let key = (
            record.name.clone(),
            record.version.clone(),
            record.source.clone(),
        );
        match packages.entry(key) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(Some((record, package)));
            }
            std::collections::btree_map::Entry::Occupied(mut slot) => {
                slot.insert(None);
                out.issue(ParseIssueKind::AmbiguousIdentity, None);
            }
        }
    }

    let mut records: Vec<_> = packages.into_values().flatten().collect();
    // Keep raw source IDs private, including when distinct refs have the same public form.
    let mut counts = BTreeMap::<String, usize>::new();
    for (_, package) in &records {
        *counts.entry(package.id.clone()).or_default() += 1;
    }
    let mut order = BTreeMap::<String, usize>::new();
    for (_, package) in &mut records {
        if counts[&package.id] > 1 {
            let suffix = order.entry(package.id.clone()).or_default();
            *suffix += 1;
            package.id = format!("{} [source {suffix}]", package.id);
        }
    }
    let mut index = Selectors::default();
    for (record, package) in &records {
        index.add(record, &package.id);
    }

    for (record, package) in &records {
        let mut package = package.clone();
        let selectors = record
            .dependencies
            .iter()
            .map(|value| (value, DependencyKind::Locked));
        let replacement = record
            .replace
            .iter()
            .map(|value| (value, DependencyKind::Replacement));
        for (selector, kind) in selectors.chain(replacement) {
            if out.relationship_limit_reached() {
                break;
            }
            let target = index.resolve(selector);
            if target.is_none() {
                out.issue(
                    ParseIssueKind::UnresolvedDependency,
                    package.name.as_deref(),
                );
            }
            let mut parts = selector.splitn(3, ' ');
            let name = parts
                .next()
                .filter(|value| valid_name(value))
                .unwrap_or_default();
            if !out.edge(
                &mut package.dependencies,
                Dependency {
                    name: name.to_owned(),
                    requirement: parts.next().and_then(version),
                    source: parts
                        .next()
                        .and_then(|value| safe_source(value.strip_prefix('(')?.strip_suffix(')')?)),
                    kind,
                    target: target.map(str::to_owned),
                    ..Dependency::default()
                },
            ) {
                break;
            }
        }
        out.report.packages.push(package);
    }
    parse_manifests(manifests, out);
}

fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    toml::from_str(std::str::from_utf8(bytes).ok()?).ok()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
}

fn normalize(record: &Record, out: &mut Output) -> Option<Package> {
    let resolved = version(&record.version).filter(|_| valid_name(&record.name));
    let (Some(resolved), Some(kind)) = (resolved, source_kind(record.source.as_deref())) else {
        out.issue(ParseIssueKind::MalformedPackage, None);
        return None;
    };
    if kind == SourceKind::Unknown {
        out.issue(ParseIssueKind::UnknownOrigin, Some(&record.name));
    }

    let reference = record.source.as_deref().and_then(safe_source);
    let id = match &reference {
        Some(source) => format!("{} {} ({source})", record.name, resolved),
        None => format!("{} {}", record.name, resolved),
    };
    Some(Package {
        id,
        name: Some(record.name.clone()),
        source: Source { kind, reference },
        purl: (kind == SourceKind::CratesIo)
            .then(|| purl(Ecosystem::Cargo, &record.name, &resolved))
            .flatten(),
        version: Some(resolved),
        integrity: record.checksum.clone(),
        ..Package::default()
    })
}

fn source_kind(source: Option<&str>) -> Option<SourceKind> {
    let Some(source) = source else {
        return Some(SourceKind::Local);
    };
    if source.len() > 4096 || source.chars().any(char::is_control) {
        return None;
    }
    if matches!(source, CRATES_IO_INDEX | CRATES_IO_SPARSE) {
        return Some(SourceKind::CratesIo);
    }
    let (protocol, address) = source.split_once('+')?;
    let address = Url::parse(address).ok()?;
    if !safe_source_url(&address) {
        return None;
    }
    Some(match protocol {
        "registry" | "sparse" => SourceKind::Registry,
        "git" => SourceKind::Git,
        "path" => SourceKind::Local,
        _ => SourceKind::Unknown,
    })
}

fn safe_source(source: &str) -> Option<String> {
    let (protocol, address) = source.split_once('+')?;
    let mut url = Url::parse(address).ok()?;
    if !safe_source_url(&url) {
        return None;
    }
    if !url.username().is_empty() {
        url.set_username("").ok()?;
    }
    url.set_query(None);
    let pinned_commit = protocol == "git"
        && url.fragment().is_some_and(|fragment| {
            fragment.len() == 40 && fragment.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
    if !pinned_commit {
        url.set_fragment(None);
    }
    Some(format!("{protocol}+{url}"))
}

fn safe_source_url(url: &Url) -> bool {
    url.password().is_none() && (url.username().is_empty() || url.scheme() == "ssh")
}

#[derive(Default)]
struct Selectors<'a> {
    names: BTreeMap<&'a str, Option<&'a str>>,
    versions: BTreeMap<(&'a str, &'a str), Option<&'a str>>,
    sources: BTreeMap<(&'a str, &'a str, &'a str), &'a str>,
}

impl<'a> Selectors<'a> {
    fn add(&mut self, record: &'a Record, id: &'a str) {
        let name = record.name.as_str();
        let resolved = record.version.as_str();
        self.names
            .entry(name)
            .and_modify(|entry| *entry = None)
            .or_insert(Some(id));
        self.versions
            .entry((name, resolved))
            .and_modify(|entry| *entry = None)
            .or_insert(Some(id));
        if let Some(source) = &record.source {
            self.sources.insert((name, resolved, source), id);
        }
    }

    fn resolve(&self, selector: &str) -> Option<&'a str> {
        let mut parts = selector.splitn(3, ' ');
        let name = parts.next()?;
        let Some(version) = parts.next() else {
            return self.names.get(name).copied().flatten();
        };
        let Some(source) = parts.next() else {
            return self.versions.get(&(name, version)).copied().flatten();
        };
        self.sources
            .get(&(name, version, source.strip_prefix('(')?.strip_suffix(')')?))
            .copied()
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct CargoManifest {
    package: Option<CargoPackage>,
    workspace: Option<Workspace>,
    #[serde(default, flatten)]
    declarations: Declarations,
    #[serde(default)]
    target: BTreeMap<String, Declarations>,
}

#[derive(Deserialize)]
struct CargoPackage {
    name: String,
    version: Option<ManifestVersion>,
    workspace: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ManifestVersion {
    Text(String),
    Inherited { workspace: bool },
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct Workspace {
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    default_members: Vec<String>,
    #[serde(default)]
    dependencies: BTreeMap<String, Value>,
    package: Option<WorkspacePackage>,
}

#[derive(Deserialize)]
struct WorkspacePackage {
    version: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
struct Declarations {
    #[serde(default)]
    dependencies: BTreeMap<String, Value>,
    #[serde(default)]
    dev_dependencies: BTreeMap<String, Value>,
    #[serde(default)]
    build_dependencies: BTreeMap<String, Value>,
}

impl Declarations {
    fn groups(&self) -> [(DependencyKind, &BTreeMap<String, Value>); 3] {
        [
            (DependencyKind::Normal, &self.dependencies),
            (DependencyKind::Development, &self.dev_dependencies),
            (DependencyKind::Build, &self.build_dependencies),
        ]
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Declaration {
    Version(String),
    Detail(DependencyDetail),
}

#[derive(Deserialize)]
struct DependencyDetail {
    package: Option<String>,
    version: Option<String>,
    optional: Option<bool>,
    workspace: Option<bool>,
    git: Option<String>,
    path: Option<String>,
    registry: Option<String>,
}

fn parse_manifests(manifests: &[ManifestInput<'_>], out: &mut Output) {
    for manifest in manifests {
        let Some(value) = decode::<CargoManifest>(manifest.bytes) else {
            out.issue(ParseIssueKind::MalformedManifest, Some(manifest.path));
            continue;
        };
        let context = manifest_context(manifest.path, value, out);
        out.report.manifests.push(context);
    }
}

fn manifest_context(path: &str, manifest: CargoManifest, out: &mut Output) -> ManifestContext {
    let mut context = ManifestContext {
        path: path.to_owned(),
        ..ManifestContext::default()
    };
    if let Some(workspace) = &manifest.workspace {
        context.workspace = Some(WorkspaceContext {
            members: workspace.members.clone(),
            exclude: workspace.exclude.clone(),
            default_members: workspace.default_members.clone(),
            package_version: workspace
                .package
                .as_ref()
                .and_then(|package| package.version.as_deref())
                .and_then(version),
        });
        declarations(
            &workspace.dependencies,
            DependencyKind::Workspace,
            None,
            &mut context,
            out,
        );
    }
    if let Some(package) = manifest.package {
        context.name = valid_name(&package.name).then_some(package.name);
        context.workspace_path = package.workspace;
        match package.version {
            Some(ManifestVersion::Text(raw)) => context.version = version(&raw),
            Some(ManifestVersion::Inherited { workspace: true }) => {
                context.version_inherited = true;
                context.version = context
                    .workspace
                    .as_ref()
                    .and_then(|workspace| workspace.package_version.clone());
            }
            None => context.version = Some("0.0.0".into()),
            Some(ManifestVersion::Inherited { workspace: false }) => {}
        }
        if context.name.is_none() || (context.version.is_none() && !context.version_inherited) {
            out.issue(ParseIssueKind::MalformedManifest, Some(path));
        }
    }
    for (kind, values) in manifest.declarations.groups() {
        declarations(values, kind, None, &mut context, out);
    }
    for (condition, group) in manifest.target {
        for (kind, values) in group.groups() {
            declarations(values, kind, Some(&condition), &mut context, out);
        }
    }
    context
}

fn declarations(
    values: &BTreeMap<String, Value>,
    kind: DependencyKind,
    condition: Option<&str>,
    context: &mut ManifestContext,
    out: &mut Output,
) {
    for (name, value) in values {
        let Ok(declaration) = value.clone().try_into::<Declaration>() else {
            out.issue(ParseIssueKind::MalformedManifest, Some(&context.path));
            continue;
        };
        let mut dep = Dependency {
            name: name.clone(),
            kind,
            condition: condition.map(str::to_owned),
            ..Dependency::default()
        };
        match declaration {
            Declaration::Version(value) => dep.requirement = Some(value),
            Declaration::Detail(details) => {
                dep.package = details.package;
                dep.requirement = details.version;
                dep.optional = details.optional;
                dep.source = if details.workspace == Some(true) {
                    Some("workspace".into())
                } else if let Some(path) = details.path {
                    Some(format!("path:{path}"))
                } else if let Some(git) = details.git {
                    let source = safe_source(&format!("git+{git}"));
                    if source.is_none() {
                        out.issue(ParseIssueKind::MalformedManifest, Some(&context.path));
                    }
                    source
                } else {
                    details
                        .registry
                        .map(|registry| format!("registry:{registry}"))
                };
            }
        }
        if !out.edge(&mut context.dependencies, dep) {
            break;
        }
    }
}
