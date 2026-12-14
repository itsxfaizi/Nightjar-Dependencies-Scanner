use std::cmp::Ordering;

use semver::Version;

use super::*;

const MAX_RANGES: usize = 64;
const MAX_EVENTS: usize = 128;
const MAX_BASES: usize = 32;

#[derive(Default)]
pub(super) struct Evaluation {
    pub bases: BTreeSet<AffectedBy>,
    pub fixes: BTreeSet<String>,
    pub incomplete: bool,
}

impl Ecosystem {
    pub(super) fn osv_name(self) -> &'static str {
        match self {
            Self::Cargo => "crates.io",
            Self::Npm => "npm",
        }
    }
}

pub(super) fn evaluate(advisory: &Advisory, query: &PackageQuery, text: &str) -> Evaluation {
    let mut result = Evaluation::default();
    let mut relevant = false;
    let Some(target) = parse_version(text) else {
        result.incomplete = true;
        return result;
    };
    for affected in &advisory.affected {
        if !affected.package.as_ref().is_some_and(|package| {
            package.ecosystem == query.ecosystem.osv_name() && package.name == query.name
        }) {
            continue;
        }
        relevant = true;
        if affected.versions.iter().any(|listed| listed == text) {
            result.bases.insert(AffectedBy::ListedVersion {
                version: text.to_owned(),
            });
        }
        if (affected.versions.is_empty() && affected.ranges.is_empty())
            || affected.ranges.len() > MAX_RANGES
        {
            result.incomplete = true;
            continue;
        }
        for range in &affected.ranges {
            match match_range(range, &target) {
                Some(Some(basis)) if result.bases.len() < MAX_BASES => {
                    if let AffectedBy::Range {
                        boundary: Some(Boundary::Fixed { version }),
                        ..
                    } = &basis
                    {
                        result.fixes.insert(version.clone());
                    }
                    result.bases.insert(basis);
                }
                Some(None) => {}
                _ => result.incomplete = true,
            }
        }
    }
    result.incomplete |= !relevant;
    result
}

fn parse_version(text: &str) -> Option<Version> {
    (text.len() <= 128)
        .then(|| Version::parse(text).ok())
        .flatten()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Introduced,
    Fixed,
    LastAffected,
    Limit,
}

struct Marker<'a> {
    kind: Kind,
    text: &'a str,
    version: Option<Version>,
}

fn match_range(range: &Range, target: &Version) -> Option<Option<AffectedBy>> {
    if !matches!(range.kind.as_str(), "SEMVER" | "ECOSYSTEM") || range.events.len() > MAX_EVENTS {
        return None;
    }
    let markers = range
        .events
        .iter()
        .map(marker)
        .collect::<Option<Vec<_>>>()?;
    if !markers.iter().any(|item| item.kind == Kind::Introduced)
        || markers.iter().any(|item| item.kind == Kind::Fixed)
            && markers.iter().any(|item| item.kind == Kind::LastAffected)
    {
        return None;
    }
    let (limits, mut timeline): (Vec<_>, Vec<_>) = markers
        .into_iter()
        .partition(|item| item.kind == Kind::Limit);
    let limit = limits
        .iter()
        .max_by(|left, right| match (&left.version, &right.version) {
            (Some(left), Some(right)) => left.cmp_precedence(right),
            (None, None) => Ordering::Equal,
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        });
    let within_limit = limit
        .and_then(|item| item.version.as_ref())
        .is_none_or(|version| target.cmp_precedence(version) == Ordering::Less);
    timeline.sort_by(|left, right| match (&left.version, &right.version) {
        (Some(left), Some(right)) => left.cmp_precedence(right),
        (None, None) => Ordering::Equal,
        (None, _) => Ordering::Less,
        (_, None) => Ordering::Greater,
    });
    if timeline.windows(2).any(|events| {
        events[0]
            .version
            .as_ref()
            .zip(events[1].version.as_ref())
            .is_some_and(|(left, right)| left.cmp_precedence(right) == Ordering::Equal)
            || (events[0].version.is_none() && events[1].version.is_none())
    }) {
        return None;
    }

    let basis = |open: &Marker<'_>, boundary| AffectedBy::Range {
        range_type: range.kind.clone(),
        introduced: open.text.to_owned(),
        boundary,
        limit: limit.map(|item| item.text.to_owned()),
    };
    let after_open = |open: &Marker<'_>| {
        open.version
            .as_ref()
            .is_none_or(|version| target.cmp_precedence(version) != Ordering::Less)
    };
    let mut matched = None;
    let mut open = None;
    for event in &timeline {
        if event.kind == Kind::Introduced {
            open.get_or_insert(event);
            continue;
        }
        let start = open.take()?;
        let compare = target.cmp_precedence(event.version.as_ref()?);
        if within_limit
            && after_open(start)
            && (compare == Ordering::Less
                || compare == Ordering::Equal && event.kind == Kind::LastAffected)
        {
            let version = event.text.to_owned();
            let boundary = if event.kind == Kind::Fixed {
                Boundary::Fixed { version }
            } else {
                Boundary::LastAffected { version }
            };
            matched = Some(basis(start, Some(boundary)));
        }
    }
    if let Some(open) = open
        && within_limit
        && after_open(open)
    {
        matched = Some(basis(open, None));
    }
    Some(matched)
}

fn marker(value: &Event) -> Option<Marker<'_>> {
    let mut values = [
        (Kind::Introduced, value.introduced.as_deref()),
        (Kind::Fixed, value.fixed.as_deref()),
        (Kind::LastAffected, value.last_affected.as_deref()),
        (Kind::Limit, value.limit.as_deref()),
    ]
    .into_iter()
    .filter_map(|(kind, text)| Some((kind, text?)));
    let (kind, text) = values.next()?;
    if values.next().is_some() {
        return None;
    }
    let version = if matches!((kind, text), (Kind::Introduced, "0") | (Kind::Limit, "*")) {
        None
    } else {
        Some(parse_version(text)?)
    };
    Some(Marker {
        kind,
        text,
        version,
    })
}
