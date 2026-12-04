//! Editor session state of the open mobile `Page`: the current view mode, the `Read-only`
//! toggle, the table of contents, and same-day journal conflicts.

use affine_store::directory::DocMode;

use super::{MobileAppState, MobileDocRecord, MobileRoute, MobileSheet};
use crate::strings::MobileStrings;

/// One row of the `Table of contents` sheet.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TocEntry {
    /// Heading block id, or `None` for the document title.
    pub heading: Option<String>,
    /// Heading level `1..=6`, or `0` for the document title.
    pub level: u8,
    pub text: String,
    pub active: bool,
}

impl TocEntry {
    pub(crate) const ROW_H: f32 = 44.0;
}

/// One row of the `DocActions` sheet, in the order of the `0.27.5` mobile page menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DocAction {
    /// `Default to Edgeless mode` / `Default to Page mode`, carrying the mode it sets.
    DefaultMode(DocMode),
    Favorite {
        favorited: bool,
    },
    LocationTrail,
    Toc,
    JournalConflicts,
    Trash,
}

impl DocAction {
    pub const fn a11y_id(self) -> &'static str {
        match self {
            Self::DefaultMode(_) => "mobile.sheet.doc_action.default_mode",
            Self::Favorite { .. } => "mobile.sheet.doc_action.favorite",
            Self::LocationTrail => "mobile.sheet.doc_action.location_trail",
            Self::Toc => "mobile.sheet.doc_action.toc",
            Self::JournalConflicts => "mobile.sheet.doc_action.journal_conflicts",
            Self::Trash => "mobile.sheet.doc_action.trash",
        }
    }

    pub const fn label(self, strings: &MobileStrings) -> &'static str {
        match self {
            Self::DefaultMode(DocMode::Edgeless) => strings.default_to_edgeless,
            Self::DefaultMode(DocMode::Page) => strings.default_to_page,
            Self::Favorite { favorited: true } => strings.remove_from_favorites,
            Self::Favorite { favorited: false } => strings.add_to_favorites,
            Self::LocationTrail => strings.location_trail_title,
            Self::Toc => strings.view_toc,
            Self::JournalConflicts => strings.journal_conflicts,
            Self::Trash => strings.move_to_trash,
        }
    }

    pub const fn danger(self) -> bool {
        matches!(self, Self::JournalConflicts | Self::Trash)
    }
}

type ViewModeSegment = (DocMode, fn(&MobileStrings) -> &'static str, &'static str);

/// View modes of the `Page | Edgeless` switch at the top of the `DocActions` sheet.
pub const VIEW_MODE_SWITCH: [ViewModeSegment; 2] = [
    (
        DocMode::Page,
        |s| s.mode_page,
        "mobile.sheet.doc_action.mode.page",
    ),
    (
        DocMode::Edgeless,
        |s| s.mode_edgeless,
        "mobile.sheet.doc_action.mode.edgeless",
    ),
];

/// Session state of the open page editor. Each value is keyed by the document it belongs to, so
/// another document opens with its own defaults, as a new editor does.
#[derive(Clone, Debug, Default)]
pub struct PageSession {
    view_mode: Option<(String, DocMode)>,
    readonly_doc: Option<String>,
    /// Outline of the open page, refreshed from the editor while the `Toc` sheet is open.
    pub toc: Vec<TocEntry>,
    pub(crate) toc_key: Option<(String, u64)>,
    /// Outline entry to reveal: `Some(None)` scrolls to the title.
    pending_reveal: Option<Option<String>>,
    /// Journal whose conflict operations the `JournalConflictOps` sheet shows.
    conflict_target: Option<String>,
}

impl PageSession {
    pub(crate) fn release_toc(&mut self) {
        self.toc_key = None;
        self.toc = Vec::new();
    }
}

impl MobileAppState {
    /// Document of the current `Page` route.
    pub fn page_doc_id(&self) -> Option<&str> {
        match &self.route {
            MobileRoute::Page(id) => Some(id),
            _ => None,
        }
    }

    /// Mode the editor shows `doc_id` in: the mode picked in this session, else the document's
    /// primary mode.
    pub fn page_view_mode(&self, doc_id: &str) -> DocMode {
        match &self.page_session.view_mode {
            Some((id, mode)) if id == doc_id => *mode,
            _ => self
                .doc_by_id(doc_id)
                .map_or(DocMode::Page, |d| d.primary_mode),
        }
    }

    /// `EditorModeSwitch`: show `doc_id` in `mode` without changing its primary mode, and close
    /// the menu.
    pub fn set_page_view_mode(&mut self, doc_id: &str, mode: DocMode, now_ms: f64) {
        self.page_session.view_mode = Some((doc_id.to_string(), mode));
        self.close_sheet(now_ms);
    }

    /// Whether the header shows the `Read-only` / `Editing` toggle: an untrashed document in Page
    /// mode (Edgeless stays read-only on mobile).
    pub fn page_toggles_readonly(&self, doc_id: &str) -> bool {
        self.doc_by_id(doc_id).is_some_and(|d| !d.trashed)
            && self.page_view_mode(doc_id) == DocMode::Page
    }

    /// Whether the editor gates Page-mode edits of `doc_id`.
    pub fn page_readonly(&self, doc_id: &str) -> bool {
        self.doc_by_id(doc_id).is_none_or(|d| d.trashed)
            || (self.page_toggles_readonly(doc_id)
                && self.page_session.readonly_doc.as_deref() == Some(doc_id))
    }

    /// Flip the `Read-only` mode of the open page. Returns whether the toggle applies.
    pub fn toggle_page_readonly(&mut self) -> bool {
        let Some(doc_id) = self.page_doc_id().map(str::to_string) else {
            return false;
        };
        if !self.page_toggles_readonly(&doc_id) {
            return false;
        }
        let session = &mut self.page_session;
        session.readonly_doc = match session.readonly_doc.take() {
            Some(id) if id == doc_id => None,
            _ => Some(doc_id),
        };
        true
    }

    /// Set the primary mode of an untrashed document of the active workspace and show it in that
    /// mode, as `Default to Edgeless mode` / `Default to Page mode` does.
    pub fn set_doc_primary_mode_scoped(
        &mut self,
        ws_id: &str,
        doc_id: &str,
        mode: DocMode,
    ) -> bool {
        let ws = self.active_workspace_mut();
        if ws.scope.workspace_id != ws_id || !ws.doc(doc_id).is_some_and(|d| !d.trashed) {
            return false;
        }
        if let Some(doc) = ws.doc_mut(doc_id) {
            doc.primary_mode = mode;
            doc.clock += 1;
        }
        self.page_session.view_mode = Some((doc_id.to_string(), mode));
        true
    }

    /// Rows of the `DocActions` sheet for `doc_id`.
    pub fn doc_actions(&self, doc_id: &str) -> Vec<DocAction> {
        let Some(doc) = self.doc_by_id(doc_id) else {
            return Vec::new();
        };
        let mut rows = vec![
            DocAction::DefaultMode(match doc.primary_mode {
                DocMode::Page => DocMode::Edgeless,
                DocMode::Edgeless => DocMode::Page,
            }),
            DocAction::Favorite {
                favorited: doc.is_favorite,
            },
            DocAction::LocationTrail,
            DocAction::Toc,
        ];
        if doc
            .journal_date
            .as_deref()
            .is_some_and(|date| self.has_journal_conflicts_on(date))
        {
            rows.push(DocAction::JournalConflicts);
        }
        rows.push(DocAction::Trash);
        rows
    }

    /// Untrashed journals of the active workspace that share the journal date of `doc_id`, when
    /// there is more than one.
    pub fn journal_conflicts(&self, doc_id: &str) -> Vec<&MobileDocRecord> {
        self.doc_by_id(doc_id)
            .and_then(|d| d.journal_date.as_deref())
            .map_or_else(Vec::new, |date| self.journal_conflicts_on(date))
    }

    fn journals_on<'a>(&'a self, date: &str) -> impl Iterator<Item = &'a MobileDocRecord> {
        self.active_workspace()
            .docs()
            .iter()
            .filter(move |doc| !doc.trashed && doc.journal_date.as_deref() == Some(date))
    }

    /// Whether at least two untrashed journals share this date.
    pub(crate) fn has_journal_conflicts_on(&self, date: &str) -> bool {
        self.journals_on(date).nth(1).is_some()
    }

    /// Untrashed journals of the active workspace for `date`, when there is more than one.
    pub fn journal_conflicts_on(&self, date: &str) -> Vec<&MobileDocRecord> {
        let mut journals = self.journals_on(date);
        match (journals.next(), journals.next()) {
            (Some(first), Some(second)) => {
                let mut conflicts = vec![first, second];
                conflicts.extend(journals);
                conflicts
            }
            _ => Vec::new(),
        }
    }

    /// Journals the `JournalConflicts` sheet lists: those of the open journal's date on a page,
    /// or of the selected date on the `Journals` tab.
    pub fn listed_journal_conflicts(&self) -> Vec<&MobileDocRecord> {
        match &self.route {
            MobileRoute::Page(id) => self.journal_conflicts(id),
            MobileRoute::Journals => self.journal_conflicts_on(&self.selected_journal_date),
            _ => Vec::new(),
        }
    }

    /// Remove the journal date of `doc_id` (`removeJournalDate`).
    pub fn remove_journal_date_scoped(&mut self, ws_id: &str, doc_id: &str) -> bool {
        let ws = self.active_workspace_mut();
        if ws.scope.workspace_id != ws_id
            || !ws.doc(doc_id).is_some_and(|d| d.journal_date.is_some())
        {
            return false;
        }
        if let Some(doc) = ws.doc_mut(doc_id) {
            doc.journal_date = None;
            doc.clock += 1;
        }
        true
    }

    /// Open the `Remove journal mark` / `Move to trash` sheet of one conflicting journal.
    pub fn open_journal_conflict_ops(&mut self, doc_id: &str, now_ms: f64) {
        self.page_session.conflict_target = Some(doc_id.to_string());
        self.open_sheet_from(
            MobileSheet::JournalConflictOps,
            Some("mobile.page.more_btn"),
            now_ms,
        );
    }

    pub fn journal_conflict_target(&self) -> Option<&str> {
        self.page_session.conflict_target.as_deref()
    }

    /// Open the `Delete doc?` confirmation that moves an untrashed document of the active
    /// workspace to trash, as `0.27.5` `useTrashModalHelper` does before the journal conflict
    /// `Move to trash` writes anything.
    pub fn request_trash_doc_scoped(
        &mut self,
        ws_id: &str,
        doc_id: &str,
        trigger_a11y_id: Option<&str>,
        now_ms: f64,
    ) -> bool {
        let ws = self.active_workspace();
        if ws.scope.workspace_id != ws_id || !ws.doc(doc_id).is_some_and(|d| !d.trashed) {
            return false;
        }
        self.pending_delete_target = Some((ws_id.to_string(), doc_id.to_string()));
        self.open_sheet_from(MobileSheet::ConfirmTrashDoc, trigger_a11y_id, now_ms);
        true
    }

    /// Close the outline and scroll the editor to `heading` (`None` is the title).
    pub fn reveal_toc_entry(&mut self, heading: Option<String>, now_ms: f64) {
        self.page_session.pending_reveal = Some(heading);
        self.close_sheet(now_ms);
    }

    pub(crate) fn take_toc_reveal(&mut self) -> Option<Option<String>> {
        self.page_session.pending_reveal.take()
    }
}

#[cfg(test)]
mod tests {
    use affine_client::{DirectKind, Origin};
    use ui_tokens::ThemeMode;

    use super::*;
    use crate::{MobileLocale, showcase::seed_showcase_state};

    #[test]
    fn view_mode_primary_mode_and_readonly_toggle_follow_the_open_doc() {
        let mut s = seed_showcase_state(MobileLocale::En, ThemeMode::Light, "2026-11-25");
        let ws = s.active_workspace_id().to_string();
        s.open_doc("doc-arch", Origin::Direct(DirectKind::Home));
        assert_eq!(s.page_view_mode("doc-arch"), DocMode::Page);
        assert!(s.page_toggles_readonly("doc-arch") && !s.page_readonly("doc-arch"));

        assert!(s.toggle_page_readonly());
        assert!(s.page_readonly("doc-arch"));
        assert!(!s.page_readonly("doc-sync"), "another doc opens editable");

        s.set_page_view_mode("doc-arch", DocMode::Edgeless, 0.0);
        assert_eq!(s.page_view_mode("doc-arch"), DocMode::Edgeless);
        assert_eq!(s.doc_by_id("doc-arch").unwrap().primary_mode, DocMode::Page);
        assert!(!s.page_toggles_readonly("doc-arch") && !s.toggle_page_readonly());

        assert!(s.set_doc_primary_mode_scoped(&ws, "doc-sync", DocMode::Edgeless));
        assert_eq!(
            s.doc_by_id("doc-sync").unwrap().primary_mode,
            DocMode::Edgeless
        );
        assert_eq!(s.page_view_mode("doc-sync"), DocMode::Edgeless);
        assert_eq!(s.page_view_mode("doc-arch"), DocMode::Page);
        assert!(!s.set_doc_primary_mode_scoped("ws-other", "doc-sync", DocMode::Page));
        assert!(!s.set_doc_primary_mode_scoped(&ws, "doc-trash", DocMode::Edgeless));
        assert!(s.page_readonly("doc-trash"));
    }
}
