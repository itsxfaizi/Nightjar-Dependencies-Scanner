use super::*;
use percent_encoding::percent_decode_str;
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fmt;
use url::Url;

/// A serde_json value visitor which rejects duplicate keys at every depth.
struct Strict(Value);
impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Strict;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON value with unique object keys")
            }
            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(Strict(Value::Bool(v)))
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Strict(Value::Number(v.into())))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(Strict(Value::Number(v.into())))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                serde_json::Number::from_f64(v)
                    .map(|n| Strict(Value::Number(n)))
                    .ok_or_else(|| E::custom("invalid number"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Strict(Value::String(v.to_owned())))
            }
            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(Strict(Value::String(v)))
            }
            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(Strict(Value::Null))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(v) = a.next_element::<Strict>()? {
                    out.push(v.0);
                }
                Ok(Strict(Value::Array(out)))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Self::Value, A::Error> {
                let mut out = Map::new();
                while let Some((k, v)) = a.next_entry::<String, Strict>()? {
                    if out.contains_key(&k) {
                        return Err(serde::de::Error::custom("duplicate JSON key"));
                    }
                    out.insert(k, v.0);
                }
                Ok(Strict(Value::Object(out)))
            }
        }
        d.deserialize_any(V)
    }
}

pub(super) fn parse(bytes: &[u8], manifests: &[ManifestInput<'_>], out: &mut Output) {
    let root: Value = match serde_json::from_slice::<Strict>(bytes) {
        Ok(v) => v.0,
        Err(_) => {
            out.malformed();
            return;
        }
    };
    let Some(lock) = root.as_object() else {
        out.malformed();
        return;
    };
    let Some(lock_version) = lock.get("lockfileVersion").and_then(Value::as_u64) else {
        out.malformed();
        return;
    };
    if !out.version(lock_version, &[2, 3]) {
        return;
    }
    let Some(entries) = lock.get("packages").and_then(Value::as_object) else {
        out.malformed();
        return;
    };
    if entries.len() > MAX_PACKAGES {
        out.issue(ParseIssueKind::PackageLimit, None);
        return;
    }

    let top_name = lock.get("name").and_then(Value::as_str);
    let top_version = lock
        .get("version")
        .and_then(Value::as_str)
        .and_then(version);
    let mut packages = BTreeMap::<String, Package>::new();
    let mut raw = BTreeMap::<String, &Map<String, Value>>::new();
    for (location, value) in entries {
        if location.is_empty() {
            let Some(fields) = value.as_object() else {
                out.issue(ParseIssueKind::MalformedPackage, Some(""));
                continue;
            };
            let name = fields
                .get("name")
                .and_then(Value::as_str)
                .or(top_name)
                .map(str::to_owned);
            let ver = fields
                .get("version")
                .and_then(Value::as_str)
                .and_then(version)
                .or_else(|| top_version.clone());
            packages.insert(
                String::new(),
                Package {
                    id: String::new(),
                    name,
                    version: ver,
                    source: Source {
                        kind: SourceKind::Local,
                        reference: None,
                    },
                    ..Package::default()
                },
            );
            raw.insert(String::new(), fields);
            continue;
        }
        if !valid_location(location) {
            out.issue(ParseIssueKind::MalformedPackage, Some(location));
            continue;
        }
        let Some(fields) = value.as_object() else {
            out.issue(ParseIssueKind::MalformedPackage, Some(location));
            continue;
        };
        let installed = installed_name(location).map(str::to_owned);
        if installed.is_none() && location.split('/').any(|segment| segment == "node_modules") {
            out.issue(ParseIssueKind::MalformedPackage, Some(location));
            continue;
        }
        let is_link = fields.get("link").and_then(Value::as_bool) == Some(true);
        let declared = fields
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| valid_name(name));
        let name = declared
            .or_else(|| installed.as_deref().filter(|_| !is_link))
            .map(str::to_owned);
        let ver = fields
            .get("version")
            .and_then(Value::as_str)
            .and_then(version);
        let resolved = fields.get("resolved").and_then(Value::as_str);
        if (fields.contains_key("name") && declared.is_none())
            || (fields.contains_key("version") && ver.is_none())
            || (installed.is_some() && !is_link && ver.is_none())
            || fields
                .get("resolved")
                .is_some_and(|value| !value.is_string())
            || fields.get("link").is_some_and(|value| !value.is_boolean())
        {
            out.issue(ParseIssueKind::MalformedPackage, Some(location));
        }
        let link_target = if is_link {
            resolved
                .filter(|value| valid_location(value))
                .map(str::to_owned)
        } else {
            None
        };
        if is_link && link_target.is_none() {
            out.issue(ParseIssueKind::MalformedPackage, Some(location));
        }
        let (source, purl) = if is_link || (installed.is_none() && resolved.is_none()) {
            (
                Source {
                    kind: SourceKind::Local,
                    reference: link_target
                        .clone()
                        .or_else(|| (!is_link).then(|| location.clone())),
                },
                None,
            )
        } else {
            origin(name.as_deref(), ver.as_deref(), resolved)
        };
        if source.kind == SourceKind::Unknown {
            out.issue(ParseIssueKind::UnknownOrigin, Some(location));
        }
        let package = Package {
            id: location.clone(),
            name,
            version: ver,
            source,
            purl,
            integrity: fields
                .get("integrity")
                .and_then(Value::as_str)
                .map(str::to_owned),
            install_name: installed,
            optional: fields.get("optional").and_then(Value::as_bool),
            development: fields.get("dev").and_then(Value::as_bool),
            dev_optional: fields.get("devOptional").and_then(Value::as_bool),
            bundled: fields.get("inBundle").and_then(Value::as_bool),
            link_target,
            dependencies: Vec::new(),
        };
        packages.insert(location.clone(), package);
        raw.insert(location.clone(), fields);
    }

    // Link entries inherit descriptor identity from their exact local target.
    let links: Vec<_> = packages
        .iter()
        .filter_map(|(id, p)| p.link_target.as_ref().map(|t| (id.clone(), t.clone())))
        .collect();
    for (id, target) in links {
        let target_identity = packages
            .get(&target)
            .filter(|target| {
                target.source.kind == SourceKind::Local && target.link_target.is_none()
            })
            .map(|target| (target.name.clone(), target.version.clone()));
        let package = packages.get_mut(&id).expect("link occurrence exists");
        if let Some((name, version)) = target_identity {
            if package
                .name
                .as_ref()
                .zip(name.as_ref())
                .is_some_and(|(left, right)| left != right)
                || package
                    .version
                    .as_ref()
                    .zip(version.as_ref())
                    .is_some_and(|(left, right)| left != right)
            {
                out.issue(ParseIssueKind::AmbiguousIdentity, Some(&id));
                package.link_target = None;
            } else {
                package.name = name.or(package.name.take());
                package.version = version.or(package.version.take());
            }
        } else {
            package.link_target = None;
            out.issue(ParseIssueKind::MalformedPackage, Some(&id));
        }
    }

    let ids: Vec<_> = packages.keys().cloned().collect();
    'records: for id in ids {
        let fields = raw[&id];
        let lookup_from = packages[&id]
            .link_target
            .clone()
            .unwrap_or_else(|| id.clone());
        for (key, kind) in [
            ("dependencies", DependencyKind::Normal),
            ("devDependencies", DependencyKind::Development),
            ("optionalDependencies", DependencyKind::Optional),
            ("peerDependencies", DependencyKind::Peer),
        ] {
            let Some(deps) = fields.get(key) else {
                continue;
            };
            let Some(deps) = deps.as_object() else {
                out.issue(ParseIssueKind::MalformedPackage, Some(&id));
                continue;
            };
            for (name, spec) in deps {
                if out.relationship_limit_reached() {
                    break 'records;
                }
                if key == "dependencies"
                    && fields
                        .get("optionalDependencies")
                        .and_then(Value::as_object)
                        .is_some_and(|optional| optional.contains_key(name))
                {
                    continue;
                }
                let Some(spec) = spec.as_str().filter(|_| valid_name(name)) else {
                    out.issue(ParseIssueKind::MalformedPackage, Some(&id));
                    continue;
                };
                let alias_name = alias_name(spec);
                if spec.starts_with("npm:") && alias_name.is_none() {
                    out.issue(ParseIssueKind::MalformedPackage, Some(&id));
                    continue;
                }
                let peer_optional = key == "peerDependencies"
                    && fields
                        .get("peerDependenciesMeta")
                        .and_then(Value::as_object)
                        .and_then(|m| m.get(name))
                        .and_then(Value::as_object)
                        .and_then(|m| m.get("optional"))
                        .and_then(Value::as_bool)
                        == Some(true);
                let lookup_scope = if key == "peerDependencies" {
                    parent_scope(&lookup_from)
                } else {
                    lookup_from.as_str()
                };
                let occurrence = resolve_install(lookup_scope, name, &packages);
                let expected_real = alias_name;
                let occurrence = occurrence.filter(|target| {
                    let actual = packages[target].name.as_deref();
                    if expected_real.is_some_and(|n| Some(n) != actual) {
                        out.issue(ParseIssueKind::AmbiguousIdentity, Some(&id));
                        false
                    } else {
                        true
                    }
                });
                if occurrence.is_none() && !peer_optional && key != "optionalDependencies" {
                    out.issue(ParseIssueKind::UnresolvedDependency, Some(&id));
                }
                let dependency = Dependency {
                    name: name.clone(),
                    package: expected_real
                        .map(str::to_owned)
                        .or_else(|| occurrence.as_ref().and_then(|t| packages[t].name.clone())),
                    requirement: Some(safe_requirement(spec)),
                    kind,
                    optional: if key == "optionalDependencies" || peer_optional {
                        Some(true)
                    } else {
                        None
                    },
                    condition: None,
                    target: occurrence,
                    source: None,
                };
                out.edge(&mut packages.get_mut(&id).unwrap().dependencies, dependency);
            }
        }
    }
    out.report.packages.extend(packages.into_values());
    parse_manifests(manifests, out);
}

fn valid_name(name: &str) -> bool {
    fn part(name: &str) -> bool {
        !name.is_empty()
            && !name.starts_with(['.', '_'])
            && name.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~')
            })
    }
    name.len() <= 214
        && match name.strip_prefix('@') {
            Some(scoped) => scoped
                .split_once('/')
                .is_some_and(|(scope, name)| part(scope) && part(name)),
            None => part(name),
        }
}

fn installed_name(path: &str) -> Option<&str> {
    let name = path
        .rsplit_once("/node_modules/")
        .map(|(_, leaf)| leaf)
        .or_else(|| path.strip_prefix("node_modules/"))?;
    valid_name(name).then_some(name)
}

fn parent_scope(from: &str) -> &str {
    if installed_name(from).is_some() {
        from.rsplit_once("/node_modules/")
            .map(|(parent, _)| parent)
            .unwrap_or("")
    } else {
        from.rsplit_once('/')
            .map(|(parent, _)| parent)
            .unwrap_or("")
    }
}

fn resolve_install(
    mut scope: &str,
    name: &str,
    packages: &BTreeMap<String, Package>,
) -> Option<String> {
    loop {
        let candidate = if scope.is_empty() {
            format!("node_modules/{name}")
        } else {
            format!("{scope}/node_modules/{name}")
        };
        if packages.contains_key(&candidate) {
            return Some(candidate);
        }
        if scope.is_empty() {
            return None;
        }
        scope = parent_scope(scope);
    }
}

fn alias_name(spec: &str) -> Option<&str> {
    let spec = spec.strip_prefix("npm:")?;
    let name = spec
        .rfind('@')
        .filter(|index| *index > 0)
        .map_or(spec, |index| &spec[..index]);
    valid_name(name).then_some(name)
}

fn origin(
    name: Option<&str>,
    version: Option<&str>,
    resolved: Option<&str>,
) -> (Source, Option<String>) {
    let Some(raw) = resolved else {
        return (Source::default(), None);
    };
    if ["git+", "git://", "github:", "gitlab:", "bitbucket:"]
        .iter()
        .any(|prefix| raw.starts_with(prefix))
    {
        return (
            Source {
                kind: SourceKind::Git,
                reference: Some(safe_reference(raw)),
            },
            None,
        );
    }
    if raw.starts_with("file:") {
        return (
            Source {
                kind: SourceKind::Local,
                reference: Some(raw.to_owned()),
            },
            None,
        );
    }
    let Ok(url) = Url::parse(raw) else {
        return (Source::default(), None);
    };
    if !matches!(url.scheme(), "https" | "http") || url.host_str().is_none() {
        return (Source::default(), None);
    }
    let reference = Some(safe_reference(raw));
    let tarball = name.zip(version).map(|(name, version)| {
        let basename = name.rsplit('/').next().expect("validated name is nonempty");
        format!("/{name}/-/{basename}-{version}.tgz")
    });
    let path = percent_decode_str(url.path()).decode_utf8().ok();
    let coordinates_match = path
        .as_deref()
        .zip(tarball.as_deref())
        .is_some_and(|(path, tarball)| path.ends_with(tarball));
    let public = url.scheme() == "https"
        && url.host_str() == Some("registry.npmjs.org")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && path
            .as_deref()
            .zip(tarball.as_deref())
            .is_some_and(|(path, tarball)| path == tarball);
    if public {
        let purl = name
            .zip(version)
            .and_then(|(name, version)| purl(Ecosystem::Npm, name, version));
        return (
            Source {
                kind: SourceKind::NpmRegistry,
                reference,
            },
            purl,
        );
    }
    let kind = if coordinates_match && url.host_str() != Some("registry.npmjs.org") {
        SourceKind::Registry
    } else {
        SourceKind::Remote
    };
    (Source { kind, reference }, None)
}

fn safe_requirement(raw: &str) -> String {
    if raw.contains("://") {
        safe_reference(raw)
    } else {
        raw.to_owned()
    }
}

fn safe_reference(raw: &str) -> String {
    let (prefix, address) = raw
        .strip_prefix("git+")
        .map_or(("", raw), |value| ("git+", value));
    let Ok(mut url) = Url::parse(address) else {
        return "[invalid reference]".into();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.set_query(None);
    if !url.fragment().is_some_and(|fragment| {
        fragment.len() == 40 && fragment.bytes().all(|byte| byte.is_ascii_hexdigit())
    }) {
        url.set_fragment(None);
    }
    format!("{prefix}{url}")
}

fn parse_manifests(inputs: &[ManifestInput<'_>], out: &mut Output) {
    for input in inputs {
        let Ok(Strict(v)) = serde_json::from_slice::<Strict>(input.bytes) else {
            out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
            continue;
        };
        let Some(obj) = v.as_object() else {
            out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
            continue;
        };
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .filter(|value| valid_name(value));
        let resolved = obj.get("version").and_then(Value::as_str).and_then(version);
        if (obj.contains_key("name") && name.is_none())
            || (obj.contains_key("version") && resolved.is_none())
        {
            out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
        }
        let mut ctx = ManifestContext {
            path: input.path.to_owned(),
            name: name.map(str::to_owned),
            version: resolved,
            ..Default::default()
        };
        if let Some(workspaces) = obj.get("workspaces") {
            let raw = workspaces
                .as_array()
                .or_else(|| workspaces.get("packages").and_then(Value::as_array));
            if let Some(entries) = raw {
                let members: Vec<_> = entries
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                if members.len() != entries.len() {
                    out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
                }
                ctx.workspace = Some(WorkspaceContext {
                    members,
                    ..WorkspaceContext::default()
                });
            } else {
                out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
            }
        }
        for (key, kind) in [
            ("dependencies", DependencyKind::Normal),
            ("devDependencies", DependencyKind::Development),
            ("optionalDependencies", DependencyKind::Optional),
            ("peerDependencies", DependencyKind::Peer),
        ] {
            let Some(raw) = obj.get(key) else {
                continue;
            };
            let Some(deps) = raw.as_object() else {
                out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
                continue;
            };
            for (name, spec) in deps {
                let Some(spec) = spec.as_str().filter(|_| valid_name(name)) else {
                    out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
                    continue;
                };
                if spec.starts_with("npm:") && alias_name(spec).is_none() {
                    out.issue(ParseIssueKind::MalformedManifest, Some(input.path));
                    continue;
                }
                let optional = match kind {
                    DependencyKind::Optional => Some(true),
                    DependencyKind::Peer => obj
                        .get("peerDependenciesMeta")
                        .and_then(|meta| meta.get(name))
                        .and_then(|peer| peer.get("optional"))
                        .and_then(Value::as_bool),
                    _ => None,
                };
                let dep = Dependency {
                    name: name.clone(),
                    package: alias_name(spec).map(str::to_owned),
                    requirement: Some(safe_requirement(spec)),
                    kind,
                    optional,
                    ..Dependency::default()
                };
                if !out.edge(&mut ctx.dependencies, dep) {
                    break;
                }
            }
        }
        out.report.manifests.push(ctx);
    }
}
