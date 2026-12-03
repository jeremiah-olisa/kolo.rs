use syn::visit::{self, Visit};

/// Collects every string and byte-string literal in a parsed file.
#[derive(Default)]
pub struct LiteralScan {
    pub strings: Vec<String>,
    pub byte_strings: Vec<Vec<u8>>,
}

impl<'ast> Visit<'ast> for LiteralScan {
    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.strings.push(node.value());
        visit::visit_lit_str(self, node);
    }

    fn visit_lit_byte_str(&mut self, node: &'ast syn::LitByteStr) {
        self.byte_strings.push(node.value());
        visit::visit_lit_byte_str(self, node);
    }
}
