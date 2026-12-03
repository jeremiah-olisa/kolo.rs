use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct ServiceDbScan {
    pub roots: BTreeSet<String>,
    pub sql_literals: Vec<String>,
}

impl<'ast> Visit<'ast> for ServiceDbScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        if let Some(root) = use_tree_root(&node.tree) {
            self.roots.insert(root);
        }
        visit::visit_item_use(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        if let Some(first) = node.segments.first() {
            self.roots.insert(first.ident.to_string());
        }
        visit::visit_path(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if let Some(first) = node.path.segments.first() {
            self.roots.insert(first.ident.to_string());
        }
        visit::visit_macro(self, node);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.sql_literals.push(node.value());
        visit::visit_lit_str(self, node);
    }
}
