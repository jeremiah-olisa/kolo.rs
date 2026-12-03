use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct AmbientScan {
    pub mutable_statics: Vec<String>,
    pub thread_locals: Vec<String>,
    pub global_principals: Vec<String>,
}

impl<'ast> Visit<'ast> for AmbientScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_static(&mut self, node: &'ast syn::ItemStatic) {
        if matches!(node.mutability, syn::StaticMutability::Mut(_)) {
            self.mutable_statics.push(node.ident.to_string());
        }
        visit::visit_item_static(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if let Some(first) = node.path.segments.first() {
            if first.ident == "thread_local" {
                self.thread_locals.push("thread_local!".to_string());
            }
        }
        visit::visit_macro(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        if let Some(segment) = node.path.segments.last() {
            let cell = segment.ident == "OnceCell" || segment.ident == "OnceLock";
            if cell {
                for inner in generic_type_names(segment) {
                    if matches!(
                        inner.as_str(),
                        "Principal" | "Organisation" | "Organization"
                    ) {
                        self.global_principals
                            .push(format!("{}{inner}", segment.ident));
                    }
                }
            }
        }
        visit::visit_type_path(self, node);
    }
}
