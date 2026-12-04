use std::{cell::RefCell, collections::BTreeSet, rc::Rc, sync::Arc};

use affine_store::directory::DocMode;

use super::{DocOrder, DocRowKey, order_docs};
use crate::doc_store::{DesktopDocStore, DocViews};

#[derive(Clone)]
pub(super) struct CachedExplorerOrder {
    pub(super) order_ids: Rc<Vec<String>>,
    pub(super) row_keys: Rc<Vec<DocRowKey>>,
}

impl CachedExplorerOrder {
    pub(super) fn selected(&self, active: &BTreeSet<String>) -> Vec<String> {
        self.order_ids
            .iter()
            .filter(|id| active.contains(*id))
            .cloned()
            .collect()
    }
}

pub(super) struct ExplorerOrderCache {
    views: Arc<DocViews>,
    input_ids: Vec<String>,
    filter: Option<DocMode>,
    order: DocOrder,
    ascending: bool,
    order_ids: Rc<Vec<String>>,
    row_keys: Rc<Vec<DocRowKey>>,
}

impl ExplorerOrderCache {
    pub(super) fn resolve(
        slot: &RefCell<Option<Self>>,
        store: &DesktopDocStore,
        input_ids: Vec<String>,
        filter: Option<DocMode>,
        order: DocOrder,
        ascending: bool,
    ) -> CachedExplorerOrder {
        let views = store.views();
        if let Some(cached) = slot.borrow().as_ref()
            && Arc::ptr_eq(&cached.views, &views)
            && cached.filter == filter
            && cached.order == order
            && cached.ascending == ascending
            && cached.input_ids == input_ids
        {
            return CachedExplorerOrder {
                order_ids: Rc::clone(&cached.order_ids),
                row_keys: Rc::clone(&cached.row_keys),
            };
        }

        let available = input_ids
            .iter()
            .filter_map(|id| store.get_doc(id).map(|entry| &entry.meta))
            .collect();
        let docs = order_docs(store, available, filter, order, ascending);
        let order_ids = Rc::new(docs.iter().map(|doc| doc.id.clone()).collect::<Vec<_>>());
        let row_keys = Rc::new(
            docs.into_iter()
                .map(|doc| DocRowKey::explorer(doc, &views))
                .collect(),
        );

        *slot.borrow_mut() = Some(Self {
            views,
            input_ids,
            filter,
            order,
            ascending,
            order_ids: Rc::clone(&order_ids),
            row_keys: Rc::clone(&row_keys),
        });

        CachedExplorerOrder {
            order_ids,
            row_keys,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use affine_store::directory::DocMode;

    use super::*;
    use crate::doc_store::DesktopDocStore;

    fn resolve_visible(
        slot: &RefCell<Option<ExplorerOrderCache>>,
        store: &DesktopDocStore,
        filter: Option<DocMode>,
        order: DocOrder,
        ascending: bool,
    ) -> CachedExplorerOrder {
        let ids = store.views().visible.clone();
        ExplorerOrderCache::resolve(slot, store, ids, filter, order, ascending)
    }

    #[test]
    fn explorer_order_cache_hits_on_unchanged_views_and_invalidates_on_every_input_change() {
        let mut store = DesktopDocStore::seed_showcase("2026-12-03");
        let a = store.create_doc("Alpha Note", DocMode::Page, None, 2_000_000_000_100);
        let b = store.create_doc("Beta Board", DocMode::Edgeless, None, 2_000_000_000_200);
        let slot = RefCell::new(None);

        let cold = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert_eq!(cold.order_ids[0], b);
        assert_eq!(cold.order_ids[1], a);

        // Repeated read at identical metadata revision hits via Rc::ptr_eq.
        let hit = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(Rc::ptr_eq(&cold.order_ids, &hit.order_ids));
        assert!(Rc::ptr_eq(&cold.row_keys, &hit.row_keys));

        // Sort order, direction, and filter each invalidate cleanly.
        let by_title = resolve_visible(&slot, &store, None, DocOrder::Title, true);
        assert!(!Rc::ptr_eq(&hit.order_ids, &by_title.order_ids));
        assert!(
            by_title.order_ids.iter().position(|id| id == &a)
                < by_title.order_ids.iter().position(|id| id == &b)
        );

        let by_title_desc = resolve_visible(&slot, &store, None, DocOrder::Title, false);
        assert!(!Rc::ptr_eq(&by_title.order_ids, &by_title_desc.order_ids));
        assert!(
            by_title_desc.order_ids.iter().position(|id| id == &b)
                < by_title_desc.order_ids.iter().position(|id| id == &a)
        );

        let by_created = resolve_visible(&slot, &store, None, DocOrder::Created, true);
        assert!(!Rc::ptr_eq(&by_title_desc.order_ids, &by_created.order_ids));

        let edgeless_only = resolve_visible(
            &slot,
            &store,
            Some(DocMode::Edgeless),
            DocOrder::Updated,
            false,
        );
        assert!(!Rc::ptr_eq(&hit.order_ids, &edgeless_only.order_ids));
        assert!(edgeless_only.order_ids.contains(&b));
        assert!(!edgeless_only.order_ids.contains(&a));

        // Re-establish Updated descending baseline before store mutations.
        let base = resolve_visible(&slot, &store, None, DocOrder::Updated, false);

        // Renaming a doc bumps meta_rev and reorders immediately.
        assert!(store.rename_doc(&a, "Zeta Note", 2_000_000_000_500));
        let after_rename = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(!Rc::ptr_eq(&base.order_ids, &after_rename.order_ids));
        assert_eq!(after_rename.order_ids[0], a);

        // Adding a tag to a doc invalidates row keys immediately.
        store
            .docs
            .get_mut(&b)
            .expect("doc b")
            .meta
            .tags
            .push("architecture".into());
        store.touch_meta();
        let after_tag_add = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(!Rc::ptr_eq(&after_rename.row_keys, &after_tag_add.row_keys));
        let key_before_tag_rename = after_tag_add
            .row_keys
            .iter()
            .find(|k| k.id == b)
            .expect("key b")
            .clone();

        // Renaming a workspace tag invalidates row keys via Arc<DocViews> pointer inequality.
        assert!(store.rename_tag("architecture", "Architecture v2"));
        let after_tag_rename = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(!Rc::ptr_eq(
            &after_tag_add.row_keys,
            &after_tag_rename.row_keys
        ));
        let key_after_tag_rename = after_tag_rename
            .row_keys
            .iter()
            .find(|k| k.id == b)
            .expect("key b")
            .clone();
        assert!(key_before_tag_rename != key_after_tag_rename);

        // Creating and trashing a doc each invalidate immediately.
        let c = store.create_doc("Gamma Doc", DocMode::Page, None, 2_000_000_000_900);
        let after_create = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(!Rc::ptr_eq(
            &after_tag_rename.order_ids,
            &after_create.order_ids
        ));
        assert_eq!(after_create.order_ids[0], c);

        assert!(store.trash_doc(&c, 2_000_000_000_950));
        let after_trash = resolve_visible(&slot, &store, None, DocOrder::Updated, false);
        assert!(!Rc::ptr_eq(&after_create.order_ids, &after_trash.order_ids));
        assert!(!after_trash.order_ids.contains(&c));

        // Changing input_ids without mutating store invalidates via input_ids check.
        let subset = ExplorerOrderCache::resolve(
            &slot,
            &store,
            vec![a.clone(), b.clone()],
            None,
            DocOrder::Updated,
            false,
        );
        assert!(!Rc::ptr_eq(&after_trash.order_ids, &subset.order_ids));
        assert_eq!(subset.order_ids.as_slice(), &[a, b]);
    }

    #[test]
    fn favorite_change_adopts_equal_row_keys_for_the_next_frame() {
        use crate::views_extra::scroll::{RowGeometry, RowLayout, RowStyle};
        use ui::px;

        let mut store = DesktopDocStore::seed_showcase("2026-12-03");
        let id = store.create_doc("Alpha Note", DocMode::Page, None, 2_000_000_000_100);
        let slot = RefCell::new(None);
        let geometry = || RowGeometry {
            width: px(700.0),
            rem: px(16.0),
            scale: 1.0,
            text: Default::default(),
            style: RowStyle::List { selecting: false },
        };
        let mut layout = RowLayout::default();
        let initial = resolve_visible(&slot, &store, None, DocOrder::Title, true);
        layout.configure(Rc::clone(&initial.row_keys), geometry());

        assert!(store.toggle_favorite(&id));
        let changed = resolve_visible(&slot, &store, None, DocOrder::Title, true);
        assert!(!Rc::ptr_eq(&initial.row_keys, &changed.row_keys));
        assert!(initial.row_keys == changed.row_keys);
        layout.configure(Rc::clone(&changed.row_keys), geometry());
        assert!(layout.shares_documents(&changed.row_keys));

        let next = resolve_visible(&slot, &store, None, DocOrder::Title, true);
        assert!(layout.shares_documents(&next.row_keys));
        layout.configure(Rc::clone(&next.row_keys), geometry());
        assert!(layout.shares_documents(&next.row_keys));
    }
}
