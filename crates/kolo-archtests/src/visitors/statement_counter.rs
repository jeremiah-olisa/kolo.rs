use syn::visit::{self, Visit};

#[derive(Default)]
pub struct StatementCounter {
    pub count: usize,
}

impl<'ast> Visit<'ast> for StatementCounter {
    fn visit_stmt(&mut self, node: &'ast syn::Stmt) {
        match node {
            // Items are declarations, not orchestration statements.
            syn::Stmt::Item(_) => {}
            // A tail expression has no semicolon and is the return value.
            syn::Stmt::Expr(_, None) => {}
            _ => self.count += 1,
        }
        visit::visit_stmt(self, node);
    }
}
