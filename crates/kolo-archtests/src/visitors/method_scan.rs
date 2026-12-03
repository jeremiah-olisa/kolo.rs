use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct MethodScan {
    pub methods: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for MethodScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        self.methods.insert(node.method.to_string());
        visit::visit_expr_method_call(self, node);
    }
}
