use std::collections::BTreeMap;

use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct StructLiteralFields {
    pub fields: BTreeMap<String, bool>,
}

impl<'ast> Visit<'ast> for StructLiteralFields {
    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        let is_target =
            node.path.segments.last().is_some_and(|segment| {
                segment.ident == "Self" || segment.ident == "LedgerFeatures"
            });
        if is_target {
            for field in &node.fields {
                let Some(name) = named_member(&field.member) else {
                    continue;
                };
                if let syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Bool(value),
                    ..
                }) = &field.expr
                {
                    self.fields.insert(name, value.value);
                }
            }
        }
        visit::visit_expr_struct(self, node);
    }
}
