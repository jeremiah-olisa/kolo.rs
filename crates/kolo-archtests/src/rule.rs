use std::path::Path;

pub type RuleFn = fn(&Path) -> Vec<String>;

/// One architecture rule. `id` is the identifier used in CI output.
#[derive(Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub summary: &'static str,
    pub run: RuleFn,
}
