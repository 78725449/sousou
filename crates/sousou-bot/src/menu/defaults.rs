use sousou_core::*;

use crate::menu::registry::all_modules;

/// Build the default menu from the module registry: no hand-written SQL duplicate.
pub fn default_menu_doc() -> MenuDoc {
    let mut doc = MenuDoc::default();
    doc.root_text = crate::body_vars::default_template("root")
        .unwrap_or_default()
        .to_string();
    doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
    for module in all_modules() {
        for page in module.default_pages() {
            doc.pages.entry(page.page_key.clone()).or_insert(page);
        }
        for action in module.default_actions() {
            doc.actions.insert(action.key.clone(), action);
        }
        doc.nodes.extend(module.default_placements());
    }
    doc.nodes.sort_by(|a, b| (a.slot, a.order, a.node_key.as_str()).cmp(&(b.slot, b.order, b.node_key.as_str())));
    doc
}

/// Fill missing pages/actions from registry for an older or partial document.
pub fn enrich_with_registry_pages(doc: &mut MenuDoc) {
    doc.ensure_page(ROOT_PAGE_KEY, "根菜单");
    for page in crate::menu::registry::default_pages_from_modules() {
        doc.pages.entry(page.page_key.clone()).or_insert(page);
    }
}
