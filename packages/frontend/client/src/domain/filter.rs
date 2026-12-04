use std::{
    borrow::Cow,
    ops::{Range, RangeInclusive},
    sync::{Arc, OnceLock},
};

use serde::{Deserialize, Serialize};

use super::{CivilDate, FilterScope};

/// Smart collection filter rule.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CollectionRule {
    HasTag(String),
    ModeIs(String),
    TitleContains(String),
    IncludeDocIds(Vec<String>),
    /// One `rules.filters` entry, kept as it is stored.
    Filter(FilterRule),
}

/// One `rules.filters` entry of a collection (`FilterParams`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FilterParams {
    #[serde(rename = "type")]
    pub kind: String,
    pub key: String,
    pub method: String,
    pub value: Option<String>,
}

/// A stored filter with the workspace facts it reads.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FilterRule {
    params: FilterParams,
    #[serde(skip)]
    scope: Arc<FilterScope>,
    #[serde(skip)]
    prepared: OnceLock<PreparedFilter>,
}

/// The document fields that collection filters read.
#[derive(Clone, Copy, Debug)]
pub struct DocFacts<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub tags: &'a [String],
    /// `page` or `edgeless`.
    pub mode: &'a str,
    /// `standard` or `fullWidth`, or `None` for the default width.
    pub page_width: Option<&'a str>,
    pub favorite: bool,
    pub journal: bool,
    pub trashed: bool,
    /// Creation time in Unix milliseconds.
    pub created: Option<i64>,
    /// Time of the last change in Unix milliseconds.
    pub updated: Option<i64>,
}

impl FilterRule {
    pub fn new(params: FilterParams, scope: Arc<FilterScope>) -> Self {
        let prepared = PreparedFilter::new(
            &params.kind,
            &params.key,
            &params.method,
            params.value.as_deref(),
            &scope,
        );
        Self {
            params,
            scope,
            prepared: OnceLock::from(prepared),
        }
    }

    pub fn params(&self) -> &FilterParams {
        &self.params
    }

    /// Whether the document matches the filter, or `None` for an unsupported filter.
    pub fn matches(&self, doc: &DocFacts<'_>) -> Option<bool> {
        self.matches_with_scratch(doc, &mut String::new())
    }

    fn prepared(&self) -> &PreparedFilter {
        self.prepared.get_or_init(|| {
            let FilterParams {
                kind,
                key,
                method,
                value,
            } = &self.params;
            PreparedFilter::new(kind, key, method, value.as_deref(), &self.scope)
        })
    }

    #[inline]
    fn matches_with_scratch(&self, doc: &DocFacts<'_>, scratch: &mut String) -> Option<bool> {
        self.prepared()
            .matches(self.params.value.as_deref(), &self.scope, doc, scratch)
    }
}

impl PartialEq for FilterRule {
    fn eq(&self, other: &Self) -> bool {
        self.params == other.params && self.scope == other.scope
    }
}

impl Eq for FilterRule {}

/// A filter for a document list.
pub enum CompiledFilter<'a> {
    HasTag(&'a str),
    ModeIs(&'a str),
    IncludeDocIds(&'a [String]),
    Title(TitleFilter),
    System(PreparedRule<'a>),
}

/// One prepared system filter and the values it reads.
pub struct PreparedRule<'a> {
    filter: Cow<'a, PreparedFilter>,
    value: Option<&'a str>,
    scope: &'a FilterScope,
}

impl<'a> CompiledFilter<'a> {
    pub fn new(
        kind: &str,
        key: &str,
        method: &str,
        value: Option<&'a str>,
        scope: &'a FilterScope,
    ) -> Self {
        Self::System(PreparedRule {
            filter: Cow::Owned(PreparedFilter::new(kind, key, method, value, scope)),
            value,
            scope,
        })
    }

    /// Match a tag ID directly, as legacy collection rules do.
    pub fn has_tag(tag: &'a str) -> Self {
        Self::HasTag(tag)
    }

    /// Use the same scratch string for each document in the list.
    #[inline]
    pub fn matches(&self, doc: &DocFacts<'_>, scratch: &mut String) -> Option<bool> {
        Some(match self {
            Self::HasTag(tag) => doc.tags.iter().any(|id| id == tag),
            Self::ModeIs(mode) => doc.mode == *mode,
            Self::IncludeDocIds(ids) => ids.iter().any(|id| id == doc.id),
            Self::Title(title) => title.matches(doc.title, scratch),
            Self::System(rule) => return rule.filter.matches(rule.value, rule.scope, doc, scratch),
        })
    }
}

#[derive(Clone, Debug)]
enum PreparedFilter {
    Unsupported,
    NoMatch,
    Mode {
        equal: bool,
    },
    PageWidth {
        equal: bool,
    },
    Title(TitleFilter),
    TagPresence {
        present: bool,
    },
    Tag {
        range: Range<usize>,
        include: bool,
    },
    Tags {
        ids: Vec<Range<usize>>,
        all: bool,
        include: bool,
    },
    Date {
        created: bool,
        test: DateTest,
    },
    Favorite(bool),
    Trash(bool),
    Journal(bool),
}

#[derive(Clone, Debug)]
enum DateTest {
    Empty(bool),
    Range(RangeInclusive<CivilDate>),
}

impl PreparedFilter {
    fn new(kind: &str, key: &str, method: &str, value: Option<&str>, scope: &FilterScope) -> Self {
        if kind != "system" {
            return Self::Unsupported;
        }
        let equal = method == "is";
        match (key, method) {
            ("title", "match") => Self::Title(TitleFilter::new(value.unwrap_or_default())),
            ("tags", "is-empty" | "is-not-empty") => Self::TagPresence {
                present: method == "is-not-empty",
            },
            (
                "tags",
                "include-all" | "include-any-of" | "not-include-all" | "not-include-any-of",
            ) => {
                let mut start = 0;
                let mut ids = value.unwrap_or_default().split(',').filter_map(|id| {
                    let range = start..start + id.len();
                    start = range.end + 1;
                    (!id.is_empty() && scope.tags.as_ref().is_none_or(|tags| tags.contains(id)))
                        .then_some(range)
                });
                let Some(first) = ids.next() else {
                    return Self::NoMatch;
                };
                let include = !method.starts_with("not-");
                let Some(second) = ids.next() else {
                    return Self::Tag {
                        range: first,
                        include,
                    };
                };
                Self::Tags {
                    ids: [first, second].into_iter().chain(ids).collect(),
                    all: method.ends_with("-all"),
                    include,
                }
            }
            ("createdAt" | "updatedAt", _) => {
                let test = match method {
                    "is-empty" => DateTest::Empty(true),
                    "is-not-empty" => DateTest::Empty(false),
                    _ => {
                        let Some(range) = date_range(method, value, scope.today) else {
                            return Self::Unsupported;
                        };
                        DateTest::Range(range)
                    }
                };
                Self::Date {
                    created: key == "createdAt",
                    test,
                }
            }
            ("favorite", "is") => match value {
                Some("true") => Self::Favorite(true),
                Some("false") => Self::Favorite(false),
                _ => Self::Unsupported,
            },
            ("trash", "is") => match value {
                Some("true") => Self::Trash(true),
                Some("false") => Self::Trash(false),
                _ => Self::Unsupported,
            },
            ("journal", "is" | "is-not") => Self::Journal(equal == (value == Some("true"))),
            ("docPrimaryMode", "is" | "is-not") => Self::Mode { equal },
            ("pageWidth", "is" | "is-not") => Self::PageWidth { equal },
            _ => Self::Unsupported,
        }
    }

    #[inline]
    fn matches(
        &self,
        value: Option<&str>,
        scope: &FilterScope,
        doc: &DocFacts<'_>,
        scratch: &mut String,
    ) -> Option<bool> {
        Some(match self {
            Self::Unsupported => return None,
            Self::NoMatch => false,
            Self::Mode { equal } => (Some(doc.mode) == value) == *equal,
            Self::PageWidth { equal } => {
                (Some(doc.page_width.unwrap_or("standard")) == value) == *equal
            }
            Self::Title(title) => title.matches(doc.title, scratch),
            Self::TagPresence { present } => {
                doc.tags
                    .iter()
                    .any(|tag| scope.tags.as_ref().is_none_or(|tags| tags.contains(tag)))
                    == *present
            }
            Self::Tag { range, include } => has_tag_at(value?, range, doc.tags) == *include,
            Self::Tags { ids, all, include } => {
                let value = value?;
                let has = |range: &Range<usize>| has_tag_at(value, range, doc.tags);
                let matched = if *all {
                    ids.iter().all(has)
                } else {
                    ids.iter().any(has)
                };
                matched == *include
            }
            Self::Date { created, test } => {
                let date = if *created {
                    doc.created
                        .or_else(|| scope.created.get(doc.id).copied())
                        .map(|ms| scope.calendar.date(ms))
                        .or(scope.today)
                } else {
                    doc.updated.map(|ms| scope.calendar.date(ms))
                };
                match test {
                    DateTest::Empty(empty) => date.is_none() == *empty,
                    DateTest::Range(range) => date.is_some_and(|date| range.contains(&date)),
                }
            }
            Self::Favorite(expected) => doc.favorite == *expected,
            Self::Trash(expected) => doc.trashed == *expected,
            Self::Journal(expected) => doc.journal == *expected,
        })
    }
}

fn has_tag_at(value: &str, range: &Range<usize>, tags: &[String]) -> bool {
    value
        .get(range.clone())
        .is_some_and(|id| tags.iter().any(|tag| tag == id))
}

/// A lower-case search term for a document title.
#[derive(Clone, Debug)]
pub struct TitleFilter {
    needle: String,
    sigma: bool,
}

impl TitleFilter {
    fn new(needle: &str) -> Self {
        let needle = needle.to_lowercase();
        let sigma = needle.contains(['σ', 'ς']);
        Self { needle, sigma }
    }

    fn matches(&self, title: &str, scratch: &mut String) -> bool {
        let needle = &self.needle;
        if needle.is_empty() {
            return true;
        }
        if title.is_ascii() {
            return needle.is_ascii()
                && title
                    .as_bytes()
                    .windows(needle.len())
                    .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()));
        }
        if let [byte] = needle.as_bytes() {
            return title
                .chars()
                .flat_map(char::to_lowercase)
                .any(|ch| ch == char::from(*byte));
        }
        if self.sigma && title.contains('Σ') {
            // Greek capital sigma depends on its surrounding text.
            return title.to_lowercase().contains(needle);
        }
        scratch.clear();
        scratch.extend(title.chars().flat_map(char::to_lowercase));
        scratch.contains(needle)
    }
}

/// A saved collection compiled once for a document list.
pub struct CompiledCollection<'a> {
    include_ids: Vec<&'a [String]>,
    first_filter: Option<CompiledFilter<'a>>,
    filters: Vec<CompiledFilter<'a>>,
}

impl<'a> CompiledCollection<'a> {
    pub fn new(rules: &'a [CollectionRule]) -> Self {
        let mut collection = Self {
            include_ids: Vec::new(),
            first_filter: None,
            filters: Vec::new(),
        };
        for rule in rules {
            match rule.compile() {
                CompiledFilter::IncludeDocIds(ids) => collection.include_ids.push(ids),
                filter if collection.first_filter.is_none() => {
                    collection.first_filter = Some(filter)
                }
                filter => collection.filters.push(filter),
            }
        }
        collection
    }

    /// Use the same scratch string for each document in the list.
    #[inline]
    pub fn matches(&self, doc: &DocFacts<'_>, scratch: &mut String) -> bool {
        !doc.trashed
            && (self
                .include_ids
                .iter()
                .any(|ids| ids.iter().any(|id| id == doc.id))
                || filters_match(
                    self.first_filter
                        .iter()
                        .chain(&self.filters)
                        .map(|filter| filter.matches(doc, scratch)),
                ))
    }
}

fn date_range(
    method: &str,
    value: Option<&str>,
    today: Option<CivilDate>,
) -> Option<RangeInclusive<CivilDate>> {
    let mut dates = value
        .unwrap_or_default()
        .split(',')
        .filter_map(CivilDate::parse);
    let (min, max) = (CivilDate(i32::MIN), CivilDate(i32::MAX));
    Some(match method {
        "between" => dates.next()?..=dates.next()?,
        "after" => dates.next()?..=max,
        "before" => min..=dates.next()?,
        _ => today?.range_start(method)?..=max,
    })
}

impl CollectionRule {
    pub(super) fn compile(&self) -> CompiledFilter<'_> {
        match self {
            Self::HasTag(tag) => CompiledFilter::has_tag(tag),
            Self::ModeIs(mode) => CompiledFilter::ModeIs(mode),
            Self::TitleContains(needle) => CompiledFilter::Title(TitleFilter::new(needle)),
            Self::IncludeDocIds(ids) => CompiledFilter::IncludeDocIds(ids),
            Self::Filter(rule) => CompiledFilter::System(PreparedRule {
                filter: Cow::Borrowed(rule.prepared()),
                value: rule.params.value.as_deref(),
                scope: &rule.scope,
            }),
        }
    }
}

/// Whether a collection holds a document, as `CollectionService` decides: a document that is
/// not in Trash is in the collection when its ID is in an allow list or when it matches all
/// filters. A collection without filters matches only its allow list. When the first filter is
/// unsupported, no document matches the filters, and later unsupported filters are ignored.
pub fn collection_holds(rules: &[CollectionRule], doc: &DocFacts<'_>) -> bool {
    if doc.trashed {
        return false;
    }
    if rules
        .iter()
        .any(|rule| matches!(rule, CollectionRule::IncludeDocIds(ids) if ids.iter().any(|id| id == doc.id)))
    {
        return true;
    }
    let mut scratch = String::new();
    filters_match(
        rules
            .iter()
            .filter(|rule| !matches!(rule, CollectionRule::IncludeDocIds(_)))
            .map(|rule| match rule {
                CollectionRule::Filter(rule) => rule.matches_with_scratch(doc, &mut scratch),
                _ => rule.compile().matches(doc, &mut scratch),
            }),
    )
}

/// Apply collection filters in order. The first filter must match.
pub fn filters_match(mut results: impl Iterator<Item = Option<bool>>) -> bool {
    results.next() == Some(Some(true)) && results.all(|result| result != Some(false))
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::domain::LocalCalendar;

    #[test]
    fn civil_dates_round_trip_and_start_relative_ranges() {
        for text in ["1969-12-31", "1970-01-01", "2000-02-29", "2026-12-03"] {
            let date = CivilDate::parse(text).unwrap();
            assert_eq!(date.to_string(), text);
        }
        for text in ["2026-02-29", "2026-13-01", "2026-1-01", "x026-01-01"] {
            assert_eq!(CivilDate::parse(text), None, "{text}");
        }
        assert_eq!(
            CivilDate::from_unix_ms(-1),
            CivilDate::parse("1969-12-31").unwrap()
        );
        // 2026-12-03 is a Thursday.
        let today = CivilDate::parse("2026-12-03").unwrap();
        for (method, start) in [
            ("last-3-days", "2026-11-30"),
            ("last-30-days", "2026-11-03"),
            ("this-week", "2026-11-29"),
            ("this-month", "2026-12-01"),
            ("this-quarter", "2026-10-01"),
            ("this-year", "2026-01-01"),
        ] {
            assert_eq!(today.range_start(method).unwrap().to_string(), start);
        }
    }

    #[test]
    fn collection_filters_match_like_the_web_client() {
        let date = |text| CivilDate::parse(text);
        // Noon UTC of a date.
        let noon =
            |text| date(text).map(|date: CivilDate| i64::from(date.0) * 86_400_000 + 43_200_000);
        let scope = Arc::new(FilterScope {
            today: date("2026-12-03"),
            calendar: LocalCalendar::default(),
            tags: Some(BTreeSet::from(["a".into(), "b".into(), "c".into()])),
            created: BTreeMap::from([("doc".into(), noon("2026-11-01").unwrap())]),
        });
        let tags = vec!["a".to_owned(), "b".to_owned(), "deleted".to_owned()];
        let doc = DocFacts {
            id: "doc",
            title: "Weekly Standup",
            tags: &tags,
            mode: "edgeless",
            page_width: None,
            favorite: true,
            journal: false,
            trashed: false,
            created: None,
            updated: noon("2026-12-02"),
        };
        let rule = |key: &str, method: &str, value: Option<&str>| {
            FilterRule::new(
                FilterParams {
                    kind: "system".into(),
                    key: key.into(),
                    method: method.into(),
                    value: value.map(Into::into),
                },
                scope.clone(),
            )
        };
        for (key, method, value, expected) in [
            ("tags", "include-all", Some("a,b"), Some(true)),
            ("tags", "include-all", Some("a,c"), Some(false)),
            ("tags", "include-all", Some("a,missing"), Some(true)),
            ("tags", "include-all", Some("missing"), Some(false)),
            ("tags", "include-any-of", Some("c,b"), Some(true)),
            ("tags", "not-include-all", Some("a,c"), Some(true)),
            ("tags", "not-include-any-of", Some("c"), Some(true)),
            ("tags", "not-include-any-of", Some(""), Some(false)),
            ("tags", "is-not-empty", None, Some(true)),
            ("tags", "is-empty", None, Some(false)),
            ("createdAt", "after", Some("2026-11-01"), Some(true)),
            ("createdAt", "before", Some("2026-10-31"), Some(false)),
            ("createdAt", "last-30-days", None, Some(false)),
            ("createdAt", "this-quarter", None, Some(true)),
            (
                "updatedAt",
                "between",
                Some("2026-12-01,2026-12-02"),
                Some(true),
            ),
            ("updatedAt", "this-week", None, Some(true)),
            ("updatedAt", "is-empty", None, Some(false)),
            ("favorite", "is", Some("true"), Some(true)),
            ("favorite", "is", Some("maybe"), None),
            ("journal", "is", Some("false"), Some(true)),
            ("journal", "is-not", Some("false"), Some(false)),
            ("docPrimaryMode", "is", Some("edgeless"), Some(true)),
            ("docPrimaryMode", "is-not", Some("edgeless"), Some(false)),
            ("pageWidth", "is", Some("standard"), Some(true)),
            ("pageWidth", "is-not", Some("fullWidth"), Some(true)),
            ("title", "match", Some("standup"), Some(true)),
            ("shared", "is", Some("true"), None),
            ("tags", "unknown", None, None),
        ] {
            assert_eq!(
                rule(key, method, value).matches(&doc),
                expected,
                "{key} {method} {value:?}"
            );
        }

        let filter = |key, method, value| CollectionRule::Filter(rule(key, method, value));
        let unsupported = || filter("shared", "is", Some("true"));
        let edgeless = || filter("docPrimaryMode", "is", Some("edgeless"));
        let journal = || filter("journal", "is", Some("true"));
        let listed = || CollectionRule::IncludeDocIds(vec!["doc".into()]);
        for (rules, expected) in [
            (vec![], false),
            (vec![listed()], true),
            (vec![edgeless()], true),
            (vec![edgeless(), journal()], false),
            (vec![journal(), listed()], true),
            (
                vec![
                    CollectionRule::IncludeDocIds(vec!["other".into()]),
                    listed(),
                ],
                true,
            ),
            (
                vec![
                    CollectionRule::IncludeDocIds(vec!["other".into()]),
                    edgeless(),
                ],
                true,
            ),
            (
                vec![CollectionRule::IncludeDocIds(vec!["other".into()])],
                false,
            ),
            (vec![edgeless(), unsupported()], true),
            (vec![unsupported(), edgeless()], false),
        ] {
            assert_eq!(collection_holds(&rules, &doc), expected, "{rules:?}");
            let compiled = CompiledCollection::new(&rules);
            let mut scratch = String::new();
            assert_eq!(compiled.matches(&doc, &mut scratch), expected, "{rules:?}");
            assert!(!compiled.matches(
                &DocFacts {
                    trashed: true,
                    ..doc
                },
                &mut scratch
            ));
        }
        let trashed = DocFacts {
            trashed: true,
            ..doc
        };
        assert!(!collection_holds(&[listed()], &trashed));
    }

    #[test]
    fn saved_filter_preparation_does_not_change_its_serialized_form_or_equality() {
        let params = FilterParams {
            kind: "system".into(),
            key: "title".into(),
            method: "match".into(),
            value: Some("A".into()),
        };
        let rule = FilterRule::new(params, Arc::new(FilterScope::default()));
        let json = serde_json::to_value(&rule).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 1);
        let loaded: FilterRule = serde_json::from_value(json).unwrap();
        assert_eq!(loaded, rule);
        let doc = DocFacts {
            id: "id",
            title: "Memo a",
            tags: &[],
            mode: "page",
            page_width: None,
            favorite: false,
            journal: false,
            trashed: false,
            created: None,
            updated: None,
        };
        assert_eq!(loaded.matches(&doc), Some(true));
        assert_eq!(loaded, rule);
    }

    #[test]
    fn compiled_title_filter_matches_unicode_lowercase_substrings() {
        let scope = FilterScope::default();
        let mut scratch = String::new();
        for needle in ["", "old", "É", "i", "\u{307}", "σ", "ς", "ΟΣ", "İ", "🌱"] {
            let filter = CompiledFilter::new("system", "title", "match", Some(needle), &scope);
            for title in [
                "",
                "OLD",
                "CAFÉ",
                "İstanbul",
                "ΟΣ",
                "Ο'ΣΑ",
                "ΟΣ\u{301}",
                "ǅΣ",
                "🌱",
            ] {
                let doc = DocFacts {
                    id: "",
                    title,
                    tags: &[],
                    mode: "page",
                    page_width: None,
                    favorite: false,
                    journal: false,
                    trashed: false,
                    created: None,
                    updated: None,
                };
                assert_eq!(
                    filter.matches(&doc, &mut scratch),
                    Some(title.to_lowercase().contains(&needle.to_lowercase())),
                    "{title:?} / {needle:?}"
                );
            }
        }
    }

    #[test]
    fn date_filters_compare_local_calendar_days_around_midnight() {
        // 2026-12-03 14:30Z and 15:30Z are 23:30 and 00:30 in Tokyo (UTC+9); 2026-12-04 07:30Z
        // and 08:30Z are 23:30 and 00:30 in Los Angeles (UTC-8).
        let tokyo = LocalCalendar::new(|_| 9 * 60);
        let los_angeles = LocalCalendar::new(|_| -8 * 60);
        let date = |text| CivilDate::parse(text);
        for (calendar, today, before, after) in [
            (&tokyo, "2026-12-04", 1_796_308_200_000, 1_796_311_800_000),
            (
                &los_angeles,
                "2026-12-04",
                1_796_369_400_000,
                1_796_373_000_000,
            ),
        ] {
            assert_eq!(calendar.date(before), date("2026-12-03").unwrap());
            assert_eq!(calendar.date(after), date("2026-12-04").unwrap());
            let scope = Arc::new(FilterScope {
                today: date(today),
                calendar: calendar.clone(),
                ..FilterScope::default()
            });
            let rule = |key: &str, method: &str, value: Option<&str>| {
                FilterRule::new(
                    FilterParams {
                        kind: "system".into(),
                        key: key.into(),
                        method: method.into(),
                        value: value.map(Into::into),
                    },
                    scope.clone(),
                )
            };
            for (method, value, matches_before, matches_after) in [
                ("after", Some("2026-12-04"), false, true),
                ("before", Some("2026-12-03"), true, false),
                ("between", Some("2026-12-04,2026-12-04"), false, true),
                ("between", Some("2026-12-03,2026-12-03"), true, false),
                ("last-3-days", None, true, true),
                ("this-month", None, true, true),
            ] {
                for (key, created, updated) in [
                    ("createdAt", Some(before), None),
                    ("updatedAt", None, Some(before)),
                ] {
                    let shifted = |ms: Option<i64>| ms.map(|_| after);
                    for (ms, expected) in [
                        ((created, updated), matches_before),
                        ((shifted(created), shifted(updated)), matches_after),
                    ] {
                        let doc = DocFacts {
                            id: "doc",
                            title: "",
                            tags: &[],
                            mode: "page",
                            page_width: None,
                            favorite: false,
                            journal: false,
                            trashed: false,
                            created: ms.0,
                            updated: ms.1,
                        };
                        assert_eq!(
                            rule(key, method, value).matches(&doc),
                            Some(expected),
                            "{calendar:?} {key} {method} {value:?} {ms:?}"
                        );
                    }
                }
            }
        }
        // A creation time from the workspace pages also reads in the local zone.
        let scope = Arc::new(FilterScope {
            today: date("2026-12-04"),
            calendar: tokyo,
            created: BTreeMap::from([("doc".into(), 1_796_311_800_000)]),
            ..FilterScope::default()
        });
        let rule = FilterRule::new(
            FilterParams {
                kind: "system".into(),
                key: "createdAt".into(),
                method: "after".into(),
                value: Some("2026-12-04".into()),
            },
            scope,
        );
        let doc = DocFacts {
            id: "doc",
            title: "",
            tags: &[],
            mode: "page",
            page_width: None,
            favorite: false,
            journal: false,
            trashed: false,
            created: None,
            updated: None,
        };
        assert_eq!(rule.matches(&doc), Some(true));
    }
}
