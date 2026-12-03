use std::collections::BTreeSet;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct FeatureAccessScan {
    pub flags: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for FeatureAccessScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_expr_field(&mut self, node: &'ast syn::ExprField) {
        if let syn::Expr::Field(base) = &*node.base {
            if named_member(&base.member).as_deref() == Some("features") {
                if let Some(field) = named_member(&node.member) {
                    if DIRECT_FLAG_ACCESS.contains(&field.as_str()) {
                        self.flags.insert(field);
                    }
                }
            }
        }
        visit::visit_expr_field(self, node);
    }
}
