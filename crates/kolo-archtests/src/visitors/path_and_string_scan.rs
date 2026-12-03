use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct PathAndStringScan {
    pub idents: BTreeSet<String>,
    pub literals: Vec<String>,
}

impl<'ast> Visit<'ast> for PathAndStringScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        for segment in &node.segments {
            self.idents.insert(segment.ident.to_string());
        }
        visit::visit_path(self, node);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.literals.push(node.value());
        visit::visit_lit_str(self, node);
    }

    fn visit_use_tree(&mut self, node: &'ast syn::UseTree) {
        match node {
            syn::UseTree::Path(path) => {
                self.idents.insert(path.ident.to_string());
                self.visit_use_tree(&path.tree);
            }
            syn::UseTree::Name(name) => {
                self.idents.insert(name.ident.to_string());
            }
            syn::UseTree::Rename(rename) => {
                self.idents.insert(rename.ident.to_string());
                self.idents.insert(rename.rename.to_string());
            }
            syn::UseTree::Glob(_) => {}
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.visit_use_tree(item);
                }
            }
        }
    }
}
