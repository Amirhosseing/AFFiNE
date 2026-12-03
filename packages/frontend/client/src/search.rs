//! `threshold: 0` exact substring weighted search engine with UTF-16 highlight spans.

use blocksuite_editor::{Utf16HighlightSpan, directory::PreparedQuery};
use serde::{Deserialize, Serialize};

/// Field weights applied when combining exact substring match scores.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchWeights {
    pub title: f64,
    pub tags: f64,
    pub body: f64,
}

impl Default for SearchWeights {
    fn default() -> Self {
        Self {
            title: 3.0,
            tags: 2.0,
            body: 1.0,
        }
    }
}

/// Indexable document input for [`WeightedSearchEngine`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SearchDocument {
    pub id: String,
    pub title: String,
    pub tags: Vec<String>,
    pub body_preview: String,
    pub updated_at_ms: i64,
}

/// Borrowed view of a [`SearchDocument`], so callers can search their own records without
/// cloning them.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SearchDocumentRef<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub tags: &'a [String],
    pub body_preview: &'a str,
    pub updated_at_ms: i64,
}

impl<'a> From<&'a SearchDocument> for SearchDocumentRef<'a> {
    fn from(doc: &'a SearchDocument) -> Self {
        Self {
            id: &doc.id,
            title: &doc.title,
            tags: &doc.tags,
            body_preview: &doc.body_preview,
            updated_at_ms: doc.updated_at_ms,
        }
    }
}

/// Ranked search result from [`WeightedSearchEngine::search`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub doc_id: String,
    pub title: String,
    /// Higher score ranks first (`title` > `tags` > `body` exact substring matches).
    pub score: f64,
    pub title_highlights: Vec<Utf16HighlightSpan>,
    pub matched_tags: Vec<String>,
    pub body_highlights: Vec<Utf16HighlightSpan>,
    pub updated_at_ms: i64,
}

/// Exact substring (`threshold: 0`, zero fuzzy typos) weighted document search engine.
#[derive(Clone, Debug)]
pub struct WeightedSearchEngine {
    weights: SearchWeights,
}

impl Default for WeightedSearchEngine {
    fn default() -> Self {
        Self::new(SearchWeights::default())
    }
}

impl WeightedSearchEngine {
    pub fn new(weights: SearchWeights) -> Self {
        Self { weights }
    }

    pub fn search(&self, docs: &[SearchDocument], query: &str, limit: usize) -> Vec<SearchHit> {
        self.search_refs(docs.iter().map(SearchDocumentRef::from), query, limit)
    }

    /// Ranks borrowed documents by the same rules as [`Self::search`].
    pub fn search_refs<'a>(
        &self,
        docs: impl IntoIterator<Item = SearchDocumentRef<'a>>,
        query: &str,
        limit: usize,
    ) -> Vec<SearchHit> {
        let mut hits = Vec::new();
        let prepared = PreparedQuery::new(query);

        for doc in docs {
            if query.is_empty() {
                hits.push(SearchHit {
                    doc_id: doc.id.to_owned(),
                    title: doc.title.to_owned(),
                    score: 0.0,
                    title_highlights: Vec::new(),
                    matched_tags: Vec::new(),
                    body_highlights: Vec::new(),
                    updated_at_ms: doc.updated_at_ms,
                });
                continue;
            }

            let mut total_score = 0.0;
            let mut matched = false;

            let title_highlights = if let Some((dist, spans)) = prepared.match_utf16(doc.title) {
                matched = true;
                total_score += self.weights.title * (1.0 - dist);
                spans
            } else {
                Vec::new()
            };

            let mut matched_tags = Vec::new();
            for tag in doc.tags {
                if let Some((dist, _)) = prepared.match_utf16(tag) {
                    matched = true;
                    total_score += self.weights.tags * (1.0 - dist);
                    matched_tags.push(tag.clone());
                }
            }

            let body_highlights =
                if let Some((dist, spans)) = prepared.match_utf16(doc.body_preview) {
                    matched = true;
                    total_score += self.weights.body * (1.0 - dist);
                    spans
                } else {
                    Vec::new()
                };

            if matched {
                hits.push(SearchHit {
                    doc_id: doc.id.to_owned(),
                    title: doc.title.to_owned(),
                    score: total_score,
                    title_highlights,
                    matched_tags,
                    body_highlights,
                    updated_at_ms: doc.updated_at_ms,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| b.updated_at_ms.cmp(&a.updated_at_ms))
                .then_with(|| a.doc_id.cmp(&b.doc_id))
        });

        if limit > 0 && hits.len() > limit {
            hits.truncate(limit);
        }
        hits
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weighted_search_preserves_unicode_field_scores_and_highlights() {
        let docs = [SearchDocument {
            id: "unicode".into(),
            title: "🚀猫".into(),
            tags: vec!["猫🚀猫".into(), "猫".into()],
            body_preview: "前🚀猫后".into(),
            updated_at_ms: 100,
        }];
        let hits = WeightedSearchEngine::default().search(&docs, "🚀猫", 10);
        let [hit] = hits.as_slice() else {
            panic!("Expected one search hit.");
        };
        assert_eq!(
            hit.title_highlights,
            [Utf16HighlightSpan { start: 0, end: 3 }]
        );
        assert_eq!(hit.matched_tags, ["猫🚀猫"]);
        assert_eq!(
            hit.body_highlights,
            [Utf16HighlightSpan { start: 1, end: 4 }]
        );
        let expected = 3.0 + 2.0 * (1.0 - (1.0 - 2.0 / 3.0) * 0.5) + 0.75;
        assert_eq!(hit.score, expected);
    }

    #[test]
    fn borrowed_search_ranks_like_owned_search_with_top_k_prefixes() {
        let doc =
            |id: &str, title: &str, tags: &[&str], body: &str, updated_at_ms| SearchDocument {
                id: id.into(),
                title: title.into(),
                tags: tags.iter().map(|t| (*t).into()).collect(),
                body_preview: body.into(),
                updated_at_ms,
            };
        let docs = [
            doc("a", "Spec", &["spec"], "spec spec", 10),
            doc("b", "Spec Document", &[], "aa", 20),
            doc("c", "Notes", &["SPEC"], "Spec body", 20),
            doc("d", "İstanbul", &["ıi"], "Straße ﬁle", 5),
            doc("e", "\u{212A}elvin ΟΣ", &["ΟΣΑ"], "猫 spec", 5),
            doc("f", "😀a", &["🚀"], "前🚀猫后", 30),
            doc("g", "abab", &[], "", 30),
        ];
        let engine = WeightedSearchEngine::default();
        let queries = [
            "", "spec", "Spe", "a", "ab", "i", "İ", "ss", "ß", "fi", "k", "ος", "σ", "猫", "😀",
            "🚀猫",
        ];
        for query in queries {
            let owned = engine.search(&docs, query, 0);
            let borrowed = engine.search_refs(docs.iter().map(SearchDocumentRef::from), query, 0);
            assert_eq!(borrowed, owned, "query={query:?}");
            for limit in 1..=docs.len() {
                let top =
                    engine.search_refs(docs.iter().map(SearchDocumentRef::from), query, limit);
                assert_eq!(
                    top,
                    owned[..limit.min(owned.len())],
                    "query={query:?} limit={limit}"
                );
            }
        }
    }

    #[test]
    fn exact_substring_weighted_search_rejects_typos_and_ranks_title_above_body() {
        let engine = WeightedSearchEngine::default();
        let docs = vec![
            SearchDocument {
                id: "d-body".into(),
                title: "Notes".into(),
                tags: vec![],
                body_preview: "Contains sync protocol spec".into(),
                updated_at_ms: 200,
            },
            SearchDocument {
                id: "d-tag".into(),
                title: "Misc".into(),
                tags: vec!["sync".into()],
                body_preview: "Unrelated".into(),
                updated_at_ms: 150,
            },
            SearchDocument {
                id: "d-title".into(),
                title: "Sync".into(),
                tags: vec![],
                body_preview: "".into(),
                updated_at_ms: 100,
            },
        ];

        // threshold: 0 -> fuzzy typo "snyc" matches zero documents.
        assert!(engine.search(&docs, "snyc", 10).is_empty());

        let hits = engine.search(&docs, "sync", 10);
        let ids: Vec<&str> = hits.iter().map(|h| h.doc_id.as_str()).collect();
        assert_eq!(ids, vec!["d-title", "d-tag", "d-body"]);
        assert_eq!(hits[0].title_highlights.len(), 1);
    }
}
