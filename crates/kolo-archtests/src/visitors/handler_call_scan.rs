use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct HandlerCallScan {
    pub calls: Vec<Vec<String>>,
    pub methods: BTreeSet<String>,
    pub types: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for HandlerCallScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        if let syn::Expr::Path(path) = &*node.func {
            self.calls.push(path_segments(&path.path));
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        self.methods.insert(node.method.to_string());
        visit::visit_expr_method_call(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        self.calls.push(path_segments(&node.path));
        visit::visit_macro(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        if let Some(segment) = node.path.segments.last() {
            self.types.insert(segment.ident.to_string());
        }
        visit::visit_type_path(self, node);
    }
}
