use syn::visit::{self, Visit};

use crate::*;

#[derive(Default)]
pub struct F64Scan {
    pub found: bool,
}

impl<'ast> Visit<'ast> for F64Scan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        if node
            .path
            .segments
            .last()
            .is_some_and(|segment| segment.ident == "f64")
        {
            self.found = true;
        }
        visit::visit_type_path(self, node);
    }
}
