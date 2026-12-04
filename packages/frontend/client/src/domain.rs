//! Core L3 workspace domain models and services (`Workspace`, `Doc`, `Folder`, `Collection`,
//! `Tag`, `Favorite`, `Journal`, `Trash`) backed by a shared `Arc<Mutex<WorkspaceDirectory>>`.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard},
};

use affine_store::{
    directory::{DocId, WorkspaceDirectory},
    workspace_db::{
        DocPropertiesRow, FavoriteRow, FolderRow, UserdataTableName, WorkspaceDbTableName,
    },
};
use serde::{Deserialize, Serialize};

use crate::{ClientError, ClientResult};

/// High-level workspace identity and sync flavour.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceModel {
    pub id: String,
    pub name: String,
    pub flavour: String,
    pub is_cloud: bool,
}

/// Projected document summary in the L3 client domain.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocModel {
    pub id: String,
    pub title: String,
    pub mode: String,
    pub create_date_ms: i64,
    pub updated_date_ms: Option<i64>,
    pub trashed: bool,
    pub tags: Vec<String>,
    pub journal_date: Option<String>,
    pub is_favorite: bool,
}

/// Tree node in the workspace folder hierarchy (`db$folders`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderNode {
    pub id: String,
    pub parent_id: Option<String>,
    pub node_type: String,
    pub data: String,
    pub index: String,
}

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

/// A calendar date as days since `1970-01-01`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct CivilDate(i32);

impl CivilDate {
    pub fn from_ymd(year: i32, month: u32, day: u32) -> Option<Self> {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days = [
            31,
            if leap { 29 } else { 28 },
            31,
            30,
            31,
            30,
            31,
            31,
            30,
            31,
            30,
            31,
        ];
        if !(1..=12).contains(&month) || day == 0 || day > days[month as usize - 1] {
            return None;
        }
        // Days from civil, after Howard Hinnant.
        let year = if month <= 2 { year - 1 } else { year };
        let era = year.div_euclid(400);
        let year_of_era = year - era * 400;
        let month_index = (month as i32 + 9) % 12;
        let day_of_year = (153 * month_index + 2) / 5 + day as i32 - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        Some(Self(era * 146_097 + day_of_era - 719_468))
    }

    /// Parse `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
            return None;
        }
        let number = |range: std::ops::Range<usize>| {
            text.get(range)
                .filter(|part| part.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|part| part.parse().ok())
        };
        Self::from_ymd(number(0..4)? as i32, number(5..7)?, number(8..10)?)
    }

    /// The UTC date of a Unix time in milliseconds.
    pub fn from_unix_ms(ms: i64) -> Self {
        Self(ms.div_euclid(86_400_000) as i32)
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        let days = self.0 + 719_468;
        let era = days.div_euclid(146_097);
        let day_of_era = days - era * 146_097;
        let year_of_era =
            (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_index = (5 * day_of_year + 2) / 153;
        let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
        let month = if month_index < 10 {
            month_index + 3
        } else {
            month_index - 9
        } as u32;
        (year_of_era + era * 400 + i32::from(month <= 2), month, day)
    }

    pub fn add_days(self, days: i32) -> Self {
        Self(self.0 + days)
    }

    /// The first day of the method's relative range: weeks start on Sunday.
    fn range_start(self, method: &str) -> Option<Self> {
        let (year, month, _) = self.ymd();
        match method {
            "last-3-days" => Some(self.add_days(-3)),
            "last-7-days" => Some(self.add_days(-7)),
            "last-15-days" => Some(self.add_days(-15)),
            "last-30-days" => Some(self.add_days(-30)),
            // 1970-01-01 was a Thursday.
            "this-week" => Some(self.add_days(-(self.0 + 4).rem_euclid(7))),
            "this-month" => Self::from_ymd(year, month, 1),
            "this-quarter" => Self::from_ymd(year, (month - 1) / 3 * 3 + 1, 1),
            "this-year" => Self::from_ymd(year, 1, 1),
            _ => None,
        }
    }
}

impl std::fmt::Display for CivilDate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (year, month, day) = self.ymd();
        write!(f, "{year:04}-{month:02}-{day:02}")
    }
}

/// The local time zone that splits times into calendar days, as `dayjs` does in the web
/// client. The default is UTC.
#[derive(Clone, Default)]
pub struct LocalCalendar(Option<Arc<dyn Fn(i64) -> i32 + Send + Sync>>);

impl LocalCalendar {
    /// A calendar whose `offset_minutes` tells how many minutes the local time runs ahead of
    /// UTC at a Unix time in milliseconds.
    pub fn new(offset_minutes: impl Fn(i64) -> i32 + Send + Sync + 'static) -> Self {
        Self(Some(Arc::new(offset_minutes)))
    }

    /// The local date of a Unix time in milliseconds.
    pub fn date(&self, ms: i64) -> CivilDate {
        let offset = self
            .0
            .as_ref()
            .map_or(0, |offset_minutes| offset_minutes(ms));
        CivilDate::from_unix_ms(ms.saturating_add(i64::from(offset) * 60_000))
    }
}

impl std::fmt::Debug for LocalCalendar {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "LocalCalendar(local)"
        } else {
            "LocalCalendar(UTC)"
        })
    }
}

impl PartialEq for LocalCalendar {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        }
    }
}

impl Eq for LocalCalendar {}

/// Workspace facts that filters read besides the document itself.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FilterScope {
    /// The current local date. Relative date methods match nothing without it.
    pub today: Option<CivilDate>,
    /// The zone that turns document times into local dates.
    pub calendar: LocalCalendar,
    /// Defined tag IDs, or `None` when the workspace has no tag table and every tag counts.
    pub tags: Option<BTreeSet<String>>,
    /// Creation times in Unix milliseconds by document ID. Documents not in this map were
    /// created today.
    pub created: BTreeMap<String, i64>,
}

/// A stored filter with the workspace facts it reads.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FilterRule {
    pub params: FilterParams,
    #[serde(skip)]
    pub scope: Arc<FilterScope>,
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
    /// Whether the document matches the filter, or `None` for a filter that this client does
    /// not evaluate (workspace properties, sharing, and unknown keys or methods).
    pub fn matches(&self, doc: &DocFacts<'_>) -> Option<bool> {
        let FilterParams {
            kind, key, method, ..
        } = &self.params;
        let value = self.params.value.as_deref();
        if kind != "system" {
            return None;
        }
        let flag = || match value {
            Some("true") => Some(true),
            Some("false") => Some(false),
            _ => None,
        };
        match (key.as_str(), method.as_str()) {
            ("tags", _) => self.tags_match(method, doc),
            ("createdAt", _) => self.date_match(
                doc.created
                    .or_else(|| self.scope.created.get(doc.id).copied())
                    .map(|ms| self.scope.calendar.date(ms))
                    .or(self.scope.today),
            ),
            ("updatedAt", _) => self.date_match(doc.updated.map(|ms| self.scope.calendar.date(ms))),
            ("favorite", "is") => Some(doc.favorite == flag()?),
            ("trash", "is") => Some(doc.trashed == flag()?),
            ("journal", "is") => Some(doc.journal == (value == Some("true"))),
            ("journal", "is-not") => Some(doc.journal != (value == Some("true"))),
            ("docPrimaryMode", "is") => Some(Some(doc.mode) == value),
            ("docPrimaryMode", "is-not") => Some(Some(doc.mode) != value),
            ("pageWidth", "is") => Some(Some(doc.page_width.unwrap_or("standard")) == value),
            ("pageWidth", "is-not") => Some(Some(doc.page_width.unwrap_or("standard")) != value),
            ("title", "match") => Some(
                doc.title
                    .to_lowercase()
                    .contains(&value.unwrap_or_default().to_lowercase()),
            ),
            _ => None,
        }
    }

    fn tags_match(&self, method: &str, doc: &DocFacts<'_>) -> Option<bool> {
        let defined = |id: &str| {
            self.scope
                .tags
                .as_ref()
                .is_none_or(|tags| tags.contains(id))
        };
        let has = |id: &str| doc.tags.iter().any(|tag| tag == id);
        let ids: Vec<&str> = self
            .params
            .value
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .filter(|id| !id.is_empty())
            .filter(|id| defined(id))
            .collect();
        let any = || ids.iter().any(|id| has(id));
        let all = || ids.iter().all(|id| has(id));
        match method {
            // Missing or deleted tags match no document.
            "include-all" | "include-any-of" | "not-include-all" | "not-include-any-of"
                if ids.is_empty() =>
            {
                Some(false)
            }
            "include-all" => Some(all()),
            "include-any-of" => Some(any()),
            "not-include-all" => Some(!all()),
            "not-include-any-of" => Some(!any()),
            "is-not-empty" => Some(doc.tags.iter().any(|tag| defined(tag))),
            "is-empty" => Some(!doc.tags.iter().any(|tag| defined(tag))),
            _ => None,
        }
    }

    fn date_match(&self, date: Option<CivilDate>) -> Option<bool> {
        let method = self.params.method.as_str();
        let values: Vec<CivilDate> = self
            .params
            .value
            .as_deref()
            .unwrap_or_default()
            .split(',')
            .filter_map(CivilDate::parse)
            .collect();
        match (method, values.as_slice()) {
            ("is-empty", _) => Some(date.is_none()),
            ("is-not-empty", _) => Some(date.is_some()),
            ("between", [from, to, ..]) => {
                Some(date.is_some_and(|date| *from <= date && date <= *to))
            }
            ("after", [from, ..]) => Some(date.is_some_and(|date| *from <= date)),
            ("before", [to, ..]) => Some(date.is_some_and(|date| date <= *to)),
            _ => {
                let start = self.scope.today?.range_start(method)?;
                Some(date.is_some_and(|date| start <= date))
            }
        }
    }
}

impl CollectionRule {
    /// The result of one primary filter rule, or `None` for an allow list or an
    /// unsupported filter.
    fn filter_result(&self, doc: &DocFacts<'_>) -> Option<bool> {
        match self {
            Self::HasTag(tag) => Some(doc.tags.contains(tag)),
            Self::ModeIs(mode) => Some(doc.mode == mode),
            Self::TitleContains(needle) => {
                Some(doc.title.to_lowercase().contains(&needle.to_lowercase()))
            }
            Self::IncludeDocIds(_) => None,
            Self::Filter(rule) => rule.matches(doc),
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
    let mut filters = rules
        .iter()
        .filter(|rule| !matches!(rule, CollectionRule::IncludeDocIds(_)))
        .peekable();
    let Some(first) = filters.next() else {
        return false;
    };
    first.filter_result(doc) == Some(true)
        && filters.all(|rule| rule.filter_result(doc) != Some(false))
}

/// User-defined collection grouping documents by explicit IDs and filter rules.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionModel {
    pub id: String,
    pub name: String,
    pub rules: Vec<CollectionRule>,
}

/// Tag descriptor with document count.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagModel {
    pub id: String,
    pub name: String,
    pub color: String,
    pub doc_count: usize,
}

/// Pinned favorite entry (`userdata$<uid>$favorite`).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteItem {
    pub key: String,
    pub index: String,
}

/// Daily journal entry keyed by `YYYY-MM-DD`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub date: String,
    pub doc_id: String,
    pub title: String,
}

/// Soft-deleted document in workspace Trash.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub doc_id: String,
    pub title: String,
    pub trashed_at_ms: Option<i64>,
}

/// L3 domain service projecting and mutating workspace entities over a shared [`WorkspaceDirectory`].
pub struct WorkspaceDomainService {
    directory: Arc<Mutex<WorkspaceDirectory>>,
    collections: BTreeMap<String, CollectionModel>,
    tag_palette: BTreeMap<String, (String, String)>,
}

impl WorkspaceDomainService {
    /// Wrap a newly owned [`WorkspaceDirectory`] in a shared single-root-writer handle.
    pub fn new(directory: WorkspaceDirectory) -> Self {
        Self::from_shared(Arc::new(Mutex::new(directory)))
    }

    /// Attach to an existing shared [`WorkspaceDirectory`] (shared with [`crate::StoreBackedDocDirectory`]).
    pub fn from_shared(directory: Arc<Mutex<WorkspaceDirectory>>) -> Self {
        Self {
            directory,
            collections: BTreeMap::new(),
            tag_palette: BTreeMap::new(),
        }
    }

    pub fn shared_directory(&self) -> Arc<Mutex<WorkspaceDirectory>> {
        Arc::clone(&self.directory)
    }

    pub fn lock_directory(&self) -> MutexGuard<'_, WorkspaceDirectory> {
        self.directory.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn register_tag_meta(
        &mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        color: impl Into<String>,
    ) {
        self.tag_palette
            .insert(id.into(), (name.into(), color.into()));
    }

    pub fn upsert_collection(&mut self, collection: CollectionModel) {
        self.collections.insert(collection.id.clone(), collection);
    }

    /// List all non-trashed documents enriched with `journal` and `favorite` metadata.
    pub fn list_docs(&self) -> ClientResult<Vec<DocModel>> {
        let fav_keys = self.favorite_keys()?;
        let dir = self.lock_directory();
        let props_table = dir.db().db_table(WorkspaceDbTableName::DocProperties);
        let page = dir.query_docs(
            &affine_store::directory::DocQuery {
                include_trashed: false,
                ..Default::default()
            },
            None,
        )?;

        let mut docs = Vec::with_capacity(page.entries.len());
        for entry in page.entries {
            let journal_date = props_table
                .and_then(|t| t.get_row::<DocPropertiesRow>(entry.id.as_str()).ok())
                .flatten()
                .and_then(|r| r.journal);
            let fav_key = format!("doc:{}", entry.id.as_str());
            docs.push(DocModel {
                id: entry.id.as_str().to_string(),
                title: entry.title,
                mode: entry.mode.as_str().to_string(),
                create_date_ms: entry.create_date_ms,
                updated_date_ms: entry.updated_date_ms,
                trashed: entry.trashed,
                tags: entry.tags,
                journal_date,
                is_favorite: fav_keys.contains(&fav_key),
            });
        }
        Ok(docs)
    }

    /// List soft-deleted documents in Trash.
    pub fn list_trash(&self) -> ClientResult<Vec<TrashItem>> {
        let page = self.lock_directory().query_docs(
            &affine_store::directory::DocQuery {
                include_trashed: true,
                ..Default::default()
            },
            None,
        )?;
        Ok(page
            .entries
            .into_iter()
            .filter(|e| e.trashed)
            .map(|e| TrashItem {
                doc_id: e.id.as_str().to_string(),
                title: e.title,
                trashed_at_ms: e.updated_date_ms,
            })
            .collect())
    }

    /// List daily journal entries ordered by date (`YYYY-MM-DD`).
    pub fn list_journals(&self) -> ClientResult<Vec<JournalEntry>> {
        let mut journals: Vec<JournalEntry> = self
            .list_docs()?
            .into_iter()
            .filter_map(|doc| {
                doc.journal_date.map(|date| JournalEntry {
                    date,
                    doc_id: doc.id,
                    title: doc.title,
                })
            })
            .collect();
        journals.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.doc_id.cmp(&b.doc_id)));
        Ok(journals)
    }

    /// Aggregate tags across active documents.
    pub fn list_tags(&self) -> ClientResult<Vec<TagModel>> {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for doc in self.list_docs()? {
            for tag in doc.tags {
                *counts.entry(tag).or_insert(0) += 1;
            }
        }
        for id in self.tag_palette.keys() {
            counts.entry(id.clone()).or_insert(0);
        }
        Ok(counts
            .into_iter()
            .map(|(id, doc_count)| {
                let (name, color) = self
                    .tag_palette
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| (id.clone(), "default".to_string()));
                TagModel {
                    id,
                    name,
                    color,
                    doc_count,
                }
            })
            .collect())
    }

    /// Evaluate a collection's rules against active documents.
    pub fn evaluate_collection(&self, collection_id: &str) -> ClientResult<Vec<DocModel>> {
        let Some(col) = self.collections.get(collection_id) else {
            return Ok(Vec::new());
        };
        let docs = self.list_docs()?;
        Ok(docs
            .into_iter()
            .filter(|doc| matches_collection(doc, &col.rules))
            .collect())
    }

    /// Upsert a folder node in `db$folders`.
    pub fn upsert_folder(&mut self, node: FolderNode) -> ClientResult<()> {
        self.lock_directory().db_mut().upsert_db_row(
            WorkspaceDbTableName::Folders,
            &FolderRow {
                id: node.id,
                parent_id: node.parent_id,
                data: node.data,
                folder_type: node.node_type,
                index: node.index,
            },
        )?;
        Ok(())
    }

    /// List all folder nodes from `db$folders` sorted by `(parent_id, index, id)`.
    pub fn list_folders(&self) -> ClientResult<Vec<FolderNode>> {
        let dir = self.lock_directory();
        let Some(table) = dir.db().db_table(WorkspaceDbTableName::Folders) else {
            return Ok(Vec::new());
        };
        let mut rows: Vec<FolderNode> = table
            .list_rows::<FolderRow>()?
            .into_iter()
            .map(|r| FolderNode {
                id: r.id,
                parent_id: r.parent_id,
                node_type: r.folder_type,
                data: r.data,
                index: r.index,
            })
            .collect();
        rows.sort_by(|a, b| {
            a.parent_id
                .cmp(&b.parent_id)
                .then_with(|| a.index.cmp(&b.index))
                .then_with(|| a.id.cmp(&b.id))
        });
        Ok(rows)
    }

    /// Pin a favorite item in `userdata$<uid>$favorite`.
    pub fn add_favorite(
        &mut self,
        key: impl Into<String>,
        index: impl Into<String>,
    ) -> ClientResult<()> {
        self.lock_directory().db_mut().upsert_userdata_row(
            UserdataTableName::Favorite,
            &FavoriteRow {
                key: key.into(),
                index: index.into(),
            },
        )?;
        Ok(())
    }

    /// List favorites from `userdata$<uid>$favorite` ordered by fractional index.
    pub fn list_favorites(&self) -> ClientResult<Vec<FavoriteItem>> {
        let dir = self.lock_directory();
        let Some(table) = dir.db().userdata_table(UserdataTableName::Favorite) else {
            return Ok(Vec::new());
        };
        let mut items: Vec<FavoriteItem> = table
            .list_rows::<FavoriteRow>()?
            .into_iter()
            .map(|r| FavoriteItem {
                key: r.key,
                index: r.index,
            })
            .collect();
        items.sort_by(|a, b| a.index.cmp(&b.index).then_with(|| a.key.cmp(&b.key)));
        Ok(items)
    }

    /// Mark an existing non-trashed document as a daily journal entry for `date` (`YYYY-MM-DD`).
    ///
    /// Rejects missing/trashed documents and tombstoned rows, and preserves all existing
    /// `DocPropertiesRow` fields (including `primaryMode = edgeless` and custom fields).
    pub fn set_journal_date(&mut self, doc_id: &DocId, date: &str) -> ClientResult<()> {
        let mut dir = self.lock_directory();
        let entry = dir
            .get_doc(doc_id)?
            .filter(|e| !e.trashed)
            .ok_or_else(|| ClientError::DocNotFound(doc_id.as_str().to_string()))?;

        let existing_row =
            if let Some(table) = dir.db().db_table(WorkspaceDbTableName::DocProperties) {
                if table.is_soft_deleted(doc_id.as_str())? {
                    return Err(ClientError::RowTombstoned(doc_id.as_str().to_string()));
                }
                table.get_row::<DocPropertiesRow>(doc_id.as_str())?
            } else {
                None
            };

        let mut row = existing_row.unwrap_or_else(|| DocPropertiesRow {
            id: doc_id.as_str().to_string(),
            primary_mode: Some(entry.mode.as_str().to_string()),
            edgeless_color_theme: None,
            journal: None,
            page_width: None,
            is_template: None,
            integration_type: None,
            created_by: None,
            updated_by: None,
            custom_fields: BTreeMap::new(),
        });
        row.journal = Some(date.to_string());
        dir.db_mut()
            .upsert_db_row(WorkspaceDbTableName::DocProperties, &row)?;
        Ok(())
    }

    fn favorite_keys(&self) -> ClientResult<Vec<String>> {
        Ok(self.list_favorites()?.into_iter().map(|f| f.key).collect())
    }
}

fn matches_collection(doc: &DocModel, rules: &[CollectionRule]) -> bool {
    if rules.is_empty() {
        return true;
    }
    rules.iter().all(|rule| match rule {
        CollectionRule::HasTag(tag) => doc.tags.iter().any(|t| t == tag),
        CollectionRule::ModeIs(mode) => doc.mode == *mode,
        CollectionRule::TitleContains(needle) => {
            doc.title.to_lowercase().contains(&needle.to_lowercase())
        }
        CollectionRule::IncludeDocIds(ids) => ids.iter().any(|id| id == &doc.id),
        CollectionRule::Filter(rule) => {
            let facts = DocFacts {
                id: &doc.id,
                title: &doc.title,
                tags: &doc.tags,
                mode: &doc.mode,
                page_width: None,
                favorite: doc.is_favorite,
                journal: doc.journal_date.is_some(),
                trashed: doc.trashed,
                created: Some(doc.create_date_ms),
                updated: Some(doc.updated_date_ms.unwrap_or(doc.create_date_ms)),
            };
            rule.matches(&facts) == Some(true)
        }
    })
}

#[cfg(test)]
mod tests {
    use affine_store::{
        directory::{CreateDocId, CreateDocRequest, DocMode},
        workspace_db::WorkspaceDb,
    };
    use blocksuite_editor::{EditorDocMode, WorkspaceDocDirectory};

    use super::*;
    use crate::doc_directory::StoreBackedDocDirectory;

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
        let rule = |key: &str, method: &str, value: Option<&str>| FilterRule {
            params: FilterParams {
                kind: "system".into(),
                key: key.into(),
                method: method.into(),
                value: value.map(Into::into),
            },
            scope: scope.clone(),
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
            (vec![edgeless(), unsupported()], true),
            (vec![unsupported(), edgeless()], false),
        ] {
            assert_eq!(collection_holds(&rules, &doc), expected, "{rules:?}");
        }
        let trashed = DocFacts {
            trashed: true,
            ..doc
        };
        assert!(!collection_holds(&[listed()], &trashed));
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
            let rule = |key: &str, method: &str, value: Option<&str>| FilterRule {
                params: FilterParams {
                    kind: "system".into(),
                    key: key.into(),
                    method: method.into(),
                    value: value.map(Into::into),
                },
                scope: scope.clone(),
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
        let rule = FilterRule {
            params: FilterParams {
                kind: "system".into(),
                key: "createdAt".into(),
                method: "after".into(),
                value: Some("2026-12-04".into()),
            },
            scope,
        };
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

    #[test]
    fn domain_service_projects_docs_folders_collections_favorites_journals_and_trash() {
        let mut db = WorkspaceDb::new("ws-dom", "u1", 1);
        db.initialize_meta().unwrap();
        let mut svc = WorkspaceDomainService::new(WorkspaceDirectory::new(db));

        let d1 = svc
            .lock_directory()
            .create_doc(CreateDocRequest {
                id: CreateDocId::from_op("op-1").unwrap(),
                title: "Daily Standup".into(),
                mode: DocMode::Edgeless,
                now_ms: 100,
            })
            .unwrap()
            .doc_id;
        let d2 = svc
            .lock_directory()
            .create_doc(CreateDocRequest {
                id: CreateDocId::from_op("op-2").unwrap(),
                title: "Trash Candidate".into(),
                mode: DocMode::Page,
                now_ms: 200,
            })
            .unwrap()
            .doc_id;

        // Seed existing Edgeless DocProperties fields before calling set_journal_date.
        svc.lock_directory()
            .db_mut()
            .upsert_db_row(
                WorkspaceDbTableName::DocProperties,
                &DocPropertiesRow {
                    id: d1.as_str().to_string(),
                    primary_mode: Some("edgeless".into()),
                    edgeless_color_theme: Some("dark".into()),
                    journal: None,
                    page_width: Some("fullWidth".into()),
                    is_template: Some(true),
                    integration_type: None,
                    created_by: Some("u1".into()),
                    updated_by: Some("u1".into()),
                    custom_fields: BTreeMap::from([(
                        "custom:priority".into(),
                        serde_json::json!("high"),
                    )]),
                },
            )
            .unwrap();
        svc.set_journal_date(&d1, "2026-11-25").unwrap();
        let preserved = svc
            .lock_directory()
            .db()
            .db_table(WorkspaceDbTableName::DocProperties)
            .unwrap()
            .get_row::<DocPropertiesRow>(d1.as_str())
            .unwrap()
            .unwrap();
        assert_eq!(preserved.primary_mode.as_deref(), Some("edgeless"));
        assert_eq!(preserved.journal.as_deref(), Some("2026-11-25"));
        assert_eq!(preserved.page_width.as_deref(), Some("fullWidth"));
        assert_eq!(
            preserved.custom_fields.get("custom:priority"),
            Some(&serde_json::json!("high"))
        );

        // Tombstoned DocProperties row MUST NOT be revived by set_journal_date.
        svc.lock_directory()
            .db_mut()
            .soft_delete_db_row(WorkspaceDbTableName::DocProperties, d1.as_str())
            .unwrap();
        assert_eq!(
            svc.set_journal_date(&d1, "2026-11-26"),
            Err(ClientError::RowTombstoned(d1.as_str().to_string()))
        );

        svc.add_favorite(format!("doc:{}", d1.as_str()), "a0")
            .unwrap();
        svc.upsert_folder(FolderNode {
            id: "f-1".into(),
            parent_id: None,
            node_type: "folder".into(),
            data: "Projects".into(),
            index: "a0".into(),
        })
        .unwrap();
        svc.upsert_collection(CollectionModel {
            id: "col-1".into(),
            name: "Standups".into(),
            rules: vec![CollectionRule::TitleContains("standup".into())],
        });
        svc.lock_directory().trash_doc(&d2, 300).unwrap();

        assert_eq!(svc.list_trash().unwrap().len(), 1);
        assert_eq!(svc.list_folders().unwrap().len(), 1);
        assert_eq!(svc.evaluate_collection("col-1").unwrap().len(), 1);
    }

    #[test]
    fn shared_single_root_writer_exposes_linked_doc_immediately_in_domain_service() {
        let mut db = WorkspaceDb::new("ws-shared", "u1", 1);
        db.initialize_meta().unwrap();
        let shared = Arc::new(Mutex::new(WorkspaceDirectory::new(db)));

        let mut editor_dir = StoreBackedDocDirectory::from_shared(Arc::clone(&shared), 500);
        let domain_svc = WorkspaceDomainService::from_shared(Arc::clone(&shared));

        let created = editor_dir
            .create_linked_doc("Shared Note", EditorDocMode::Page, Some("intent-shared"))
            .unwrap();
        let docs = domain_svc.list_docs().unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].id, created.id.as_str());
        assert_eq!(docs[0].title, "Shared Note");
    }
}
