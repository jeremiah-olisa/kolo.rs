use std::collections::BTreeSet;

use syn::visit::{self, Visit};

#[derive(Default)]
pub struct ModuleRefCollector {
    pub modules: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ModuleRefCollector {
    fn visit_path(&mut self, node: &'ast syn::Path) {
        let segments: Vec<String> = node
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        if let Some(position) = segments.iter().position(|segment| segment == "modules") {
            if let Some(name) = segments.get(position + 1) {
                if name != "Module" {
                    self.modules.insert(name.clone());
                }
            }
        }
        visit::visit_path(self, node);
    }
}
