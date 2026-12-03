use std::collections::BTreeSet;

use syn::visit::{self, Visit};

/// Finds process-environment reads (`std::env::var`, `env::var_os`, and the
/// `use std::env` alias). Collection only; the rule decides the policy.
#[derive(Default)]
pub struct EnvScan {
    pub calls: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for EnvScan {
    fn visit_path(&mut self, node: &'ast syn::Path) {
        let segments: Vec<String> = node
            .segments
            .iter()
            .map(|segment| segment.ident.to_string())
            .collect();
        let environment_reader = matches!(
            segments.last().map(String::as_str),
            Some("var" | "var_os" | "vars" | "vars_os")
        );
        let addresses_environment = segments
            .iter()
            .any(|segment| segment == "env" || segment == "std");
        if environment_reader && addresses_environment {
            self.calls.insert(segments.join("::"));
        }
        visit::visit_path(self, node);
    }
}
