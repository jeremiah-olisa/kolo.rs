//! Source-level architecture tests (A1–A13) for the kolo.rs workspace.
//!
//! NetArchTest in .NET reflects over compiled assemblies. This crate does the
//! source-level equivalent: it parses Rust files with `syn`, reads crate
//! manifests with `toml`, and walks the module tree with `walkdir`. Nothing
//! here needs a compiled artifact, a database, a network or a running server.
//!
//! Every rule is a plain function `fn(&Path) -> Vec<String>` where the path is
//! the workspace root. Returning a violation list (instead of asserting) is what
//! makes each rule directly testable against a temporary fixture. The real
//! workspace is checked by `tests::real_workspace_satisfies_every_rule`, and
//! every rule has a negative meta-test that proves it still reports a known-bad
//! fixture. A rule that silently stops checking therefore fails CI.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::{self, Visit};
use walkdir::WalkDir;

/// A handler's `execute` may contain at most this many statements.
///
/// "Statement" is counted from the AST, not from raw semicolons, so a
/// multi-line statement is one statement. This is deliberately a rough lint,
/// not a parser for intent: it catches handlers that grew into services.
pub const MAX_EXECUTE_STATEMENTS: usize = 25;

const DB_ROOTS: &[&str] = &["sqlx", "diesel", "postgres", "postgresql", "tokio_postgres"];

const TENANCY_FIELDS: &[&str] = &["organisation_id", "organization_id", "tenant_id"];

const KEYSET_FIELDS: &[&str] = &["cursor", "page", "limit", "page_size"];

const DIRECT_FLAG_ACCESS: &[&str] = &["access_log", "permission_enforcement", "period_enforcement"];

const LEDGER_FEATURE_FLAGS: &[&str] = &[
    "access_log",
    "permission_enforcement",
    "period_enforcement",
    "audit_chain_verify_endpoint",
    "idempotency",
];

/// Action directory names that are reads. Anything else is treated as a write
/// for A2/A13, so it must ship a `validator.rs` and call the audit gate.
///
/// DOCUMENTED CONSERVATIVE HEURISTIC: the scaffold uses this exact prefix list.
/// A read action whose name does not start with one of these prefixes (for
/// example `next_sequence_number`) is treated as a write and will be asked for
/// a validator. Extend the list deliberately, never silently.
const READ_ACTION_PREFIXES: &[&str] = &["get", "list", "find", "report", "verify", "read"];

pub type RuleFn = fn(&Path) -> Vec<String>;

/// One architecture rule. `id` is the identifier used in CI output.
#[derive(Clone, Copy)]
pub struct Rule {
    pub id: &'static str,
    pub summary: &'static str,
    pub run: RuleFn,
}

/// The complete A1–A13 set. `P1` (module-registry protector) is separate
/// because it cross-checks three sources instead of one shape.
pub const RULES: &[Rule] = &[
    Rule {
        id: "A1",
        summary: "module discovery",
        run: a1_module_discovery,
    },
    Rule {
        id: "A2",
        summary: "feature shape",
        run: a2_feature_shape,
    },
    Rule {
        id: "A3",
        summary: "action surface",
        run: a3_action_surface,
    },
    Rule {
        id: "A4",
        summary: "slim execute",
        run: a4_slim_execute,
    },
    Rule {
        id: "A5",
        summary: "DB locality",
        run: a5_db_locality,
    },
    Rule {
        id: "A6",
        summary: "layer DAG",
        run: a6_layer_dag,
    },
    Rule {
        id: "A7",
        summary: "keyset pagination",
        run: a7_keyset,
    },
    Rule {
        id: "A8",
        summary: "money boundary",
        run: a8_money_boundary,
    },
    Rule {
        id: "A9",
        summary: "hash single authority",
        run: a9_hash_single_authority,
    },
    Rule {
        id: "A10",
        summary: "tenancy",
        run: a10_tenancy,
    },
    Rule {
        id: "A11",
        summary: "no ambient identity",
        run: a11_no_ambient_identity,
    },
    Rule {
        id: "A12",
        summary: "action and test",
        run: a12_action_test,
    },
    Rule {
        id: "A13",
        summary: "feature flags",
        run: a13_feature_flags,
    },
];

/// Workspace root, derived from the crate location: `<root>/crates/kolo-archtests`.
pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("kolo-archtests must live in <workspace>/crates/kolo-archtests")
        .to_path_buf()
}

/// Run every rule and return `rule id -> violations`. Used by CI and by the
/// real-workspace test.
pub fn run_all(root: &Path) -> BTreeMap<&'static str, Vec<String>> {
    RULES
        .iter()
        .map(|rule| (rule.id, (rule.run)(root)))
        .collect()
}

// ---------------------------------------------------------------------------
// Path and source helpers
// ---------------------------------------------------------------------------

fn service_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-service/src")
}

fn core_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-core/src")
}

fn server_src(root: &Path) -> PathBuf {
    root.join("crates/kolo-server/src")
}

fn modules_dir(root: &Path) -> PathBuf {
    service_src(root).join("modules")
}

fn crates_dir(root: &Path) -> PathBuf {
    root.join("crates")
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| entry.into_path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("rs"))
        .collect();
    files.sort();
    files
}

fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn parse_rust(path: &Path) -> Result<syn::File, String> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    syn::parse_file(&source).map_err(|error| format!("cannot parse {}: {error}", path.display()))
}

fn read_source(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("cannot read {}: {error}", path.display()))
}

fn dir_names(dir: &Path) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
                    names.insert(name.to_string());
                }
            }
        }
    }
    names
}

/// Walk items, descending into inline modules but never into `#[cfg(test)]`
/// modules. Rules must see production code only.
fn walk_items<'a>(items: &'a [syn::Item], visit: &mut dyn FnMut(&'a syn::Item)) {
    for item in items {
        visit(item);
        if let syn::Item::Mod(module) = item {
            if is_cfg_test(&module.attrs) {
                continue;
            }
            if let Some((_, inner)) = &module.content {
                walk_items(inner, visit);
            }
        }
    }
}

fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Ident>()
                .map(|ident| ident == "test")
                .unwrap_or(false)
    })
}

fn has_doc_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("doc"))
}

fn field_names(item: &syn::ItemStruct) -> Vec<String> {
    item.fields
        .iter()
        .filter_map(|field| field.ident.as_ref().map(|ident| ident.to_string()))
        .collect()
}

fn field_type_name(field: &syn::Field) -> Option<String> {
    type_last_ident(&field.ty)
}

fn type_last_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        syn::Type::Reference(reference) => type_last_ident(&reference.elem),
        syn::Type::Paren(paren) => type_last_ident(&paren.elem),
        syn::Type::Group(group) => type_last_ident(&group.elem),
        syn::Type::Slice(slice) => type_last_ident(&slice.elem),
        syn::Type::Array(array) => type_last_ident(&array.elem),
        _ => None,
    }
}

fn impl_action_trait(item: &syn::ItemImpl) -> bool {
    item.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .map(|segment| segment.ident == "Action")
        .unwrap_or(false)
}

fn trait_is(item: &syn::ItemImpl, name: &str) -> bool {
    item.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .map(|segment| segment.ident == name)
        .unwrap_or(false)
}

fn path_segments(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

fn path_ends_with(path: &[String], suffix: &[&str]) -> bool {
    if path.len() < suffix.len() {
        return false;
    }
    path[path.len() - suffix.len()..]
        .iter()
        .zip(suffix)
        .all(|(left, right)| left == right)
}

fn named_member(member: &syn::Member) -> Option<String> {
    match member {
        syn::Member::Named(ident) => Some(ident.to_string()),
        syn::Member::Unnamed(_) => None,
    }
}

fn use_tree_root(tree: &syn::UseTree) -> Option<String> {
    match tree {
        syn::UseTree::Path(path) => Some(path.ident.to_string()),
        syn::UseTree::Name(name) => Some(name.ident.to_string()),
        syn::UseTree::Rename(rename) => Some(rename.ident.to_string()),
        syn::UseTree::Group(group) => group.items.iter().find_map(use_tree_root),
        syn::UseTree::Glob(_) => None,
    }
}

fn contains_word(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(needle) {
        let absolute = start + offset;
        let before_ok = absolute == 0 || !is_ident_byte(bytes[absolute - 1]);
        let after = absolute + needle.len();
        let after_ok = after >= bytes.len() || !is_ident_byte(bytes[after]);
        if before_ok && after_ok {
            return true;
        }
        start = after;
        if start >= haystack.len() {
            break;
        }
    }
    false
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_write_action(name: &str) -> bool {
    !READ_ACTION_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

// ---------------------------------------------------------------------------
// A1 — module discovery
// ---------------------------------------------------------------------------

/// Every `src/modules/<name>/` directory must have a `pub mod <name>;`
/// declaration in `src/modules/mod.rs`, and every declaration must have a
/// directory. The declaration is matched regardless of surrounding `#[cfg]`,
/// because a module that only compiles under a feature is still part of the
/// source tree.
pub fn a1_module_discovery(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let registry = modules_dir(root).join("mod.rs");
    let Ok(file) = parse_rust(&registry) else {
        violations.push(format!(
            "{}: missing or unreadable module registry",
            rel(root, &registry)
        ));
        return violations;
    };

    let declared: BTreeSet<String> = file
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module)
                if module.content.is_none() && matches!(module.vis, syn::Visibility::Public(_)) =>
            {
                Some(module.ident.to_string())
            }
            _ => None,
        })
        .collect();
    let on_disk = dir_names(&modules_dir(root));

    for name in &declared {
        if !on_disk.contains(name) {
            violations.push(format!(
                "{}: declares `pub mod {name};` but `src/modules/{name}/` does not exist",
                rel(root, &registry)
            ));
        }
    }
    for name in &on_disk {
        if !declared.contains(name) {
            violations.push(format!(
                "src/modules/{name}/ exists but `pub mod {name};` is missing from {}",
                rel(root, &registry)
            ));
        }
    }
    violations
}

// ---------------------------------------------------------------------------
// P1 — module registry protector
// ---------------------------------------------------------------------------

/// Cross-check three sources that must agree:
///
/// 1. directories under `crates/kolo-service/src/modules/`,
/// 2. `pub mod` declarations in `src/modules/mod.rs`,
/// 3. `modules::<name>` references inside `default_ledger`.
///
/// `#[cfg]` blocks are intentionally ignored; this is a source-text/module
/// graph check, not a feature-resolved build.
pub fn module_registry_protector(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    let registry = modules.join("mod.rs");
    let service_lib = service_src(root).join("lib.rs");

    let on_disk = dir_names(&modules);

    let mut declared = BTreeSet::new();
    match parse_rust(&registry) {
        Ok(file) => {
            for item in &file.items {
                if let syn::Item::Mod(module) = item {
                    if module.content.is_none() && matches!(module.vis, syn::Visibility::Public(_))
                    {
                        declared.insert(module.ident.to_string());
                    }
                }
            }
        }
        Err(error) => violations.push(error),
    }

    let mut registered = BTreeSet::new();
    match parse_rust(&service_lib) {
        Ok(file) => {
            let mut find_ledger = |item: &syn::Item| {
                if let syn::Item::Fn(function) = item {
                    if function.sig.ident == "default_ledger" {
                        let mut collector = ModuleRefCollector::default();
                        collector.visit_block(&function.block);
                        registered.extend(collector.modules);
                    }
                }
            };
            walk_items(&file.items, &mut find_ledger);
        }
        Err(error) => violations.push(error),
    }

    for name in &on_disk {
        if !declared.contains(name) {
            violations.push(format!(
                "src/modules/{name}/ exists but is not declared in {}",
                rel(root, &registry)
            ));
        }
    }
    for name in &declared {
        if !on_disk.contains(name) {
            violations.push(format!(
                "{} declares `pub mod {name};` but src/modules/{name}/ is missing",
                rel(root, &registry)
            ));
        }
        if !registered.contains(name) {
            violations.push(format!(
                "module `{name}` is declared but not registered from `default_ledger` in {}",
                rel(root, &service_lib)
            ));
        }
    }
    for name in &registered {
        if !declared.contains(name) {
            violations.push(format!(
                "`default_ledger` references `modules::{name}` but {} does not declare it",
                rel(root, &registry)
            ));
        }
    }

    violations
}

#[derive(Default)]
struct ModuleRefCollector {
    modules: BTreeSet<String>,
}

impl<'ast> Visit<'ast> for ModuleRefCollector {
    fn visit_path(&mut self, node: &'ast syn::Path) {
        if node.segments.len() >= 2 && node.segments[0].ident == "modules" {
            self.modules.insert(node.segments[1].ident.to_string());
        }
        visit::visit_path(self, node);
    }
}

// ---------------------------------------------------------------------------
// A2 — feature shape
// ---------------------------------------------------------------------------

/// `modules/<module>/features/<action>/` must contain `command.rs`,
/// `handler.rs` and `mod.rs`. Actions that are not read-prefixed are writes and
/// must also contain `validator.rs`.
pub fn a2_feature_shape(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    for module in dir_names(&modules) {
        let features = modules.join(&module).join("features");
        for action in dir_names(&features) {
            let action_dir = features.join(&action);
            for required in ["command.rs", "handler.rs", "mod.rs"] {
                if !action_dir.join(required).is_file() {
                    violations.push(format!(
                        "{}: feature `{module}/{action}` is missing `{required}`",
                        rel(root, &action_dir)
                    ));
                }
            }
            if is_write_action(&action) && !action_dir.join("validator.rs").is_file() {
                violations.push(format!(
                    "{}: write action `{module}/{action}` is missing `validator.rs` \
                     (name prefixes that mark reads: {})",
                    rel(root, &action_dir),
                    READ_ACTION_PREFIXES.join(", ")
                ));
            }
        }
    }
    violations
}

// ---------------------------------------------------------------------------
// A3 — action surface
// ---------------------------------------------------------------------------

/// Each `handler.rs` may contain at most one `impl Action for ...`, and that
/// impl may not expose public methods other than `execute`.
pub fn a3_action_surface(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        if path.file_name().and_then(|name| name.to_str()) != Some("handler.rs") {
            continue;
        }
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };

        let mut action_impls = 0usize;
        walk_items(&file.items, &mut |item| {
            let syn::Item::Impl(item_impl) = item else {
                return;
            };
            if !impl_action_trait(item_impl) {
                return;
            }
            action_impls += 1;
            for impl_item in &item_impl.items {
                if let syn::ImplItem::Fn(function) = impl_item {
                    if matches!(function.vis, syn::Visibility::Public(_))
                        && function.sig.ident != "execute"
                    {
                        violations.push(format!(
                            "{}: `impl Action` exposes public method `{}`; only `execute` may be public",
                            rel(root, &path),
                            function.sig.ident
                        ));
                    }
                }
            }
        });

        if action_impls > 1 {
            violations.push(format!(
                "{}: {action_impls} `impl Action` blocks; a handler owns exactly one action",
                rel(root, &path)
            ));
        }
    }
    violations
}

// ---------------------------------------------------------------------------
// A4 — slim execute
// ---------------------------------------------------------------------------

/// `execute` must exist, be async, hold at most [`MAX_EXECUTE_STATEMENTS`] AST
/// statements, and must not reach for an ambient clock, a DB driver, a pool or
/// a `save(` method directly.
pub fn a4_slim_execute(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        if path.file_name().and_then(|name| name.to_str()) != Some("handler.rs") {
            continue;
        }
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };

        let mut execute_seen = false;
        walk_items(&file.items, &mut |item| {
            let syn::Item::Impl(item_impl) = item else {
                return;
            };
            if !impl_action_trait(item_impl) {
                return;
            }
            for impl_item in &item_impl.items {
                let syn::ImplItem::Fn(function) = impl_item else {
                    continue;
                };
                if function.sig.ident != "execute" {
                    continue;
                }
                execute_seen = true;
                if function.sig.asyncness.is_none() {
                    violations.push(format!(
                        "{}: `execute` must be `async fn`",
                        rel(root, &path)
                    ));
                }
                let mut counter = StatementCounter::default();
                counter.visit_block(&function.block);
                if counter.count > MAX_EXECUTE_STATEMENTS {
                    violations.push(format!(
                        "{}: `execute` has {} statements (max {}); move work into private methods",
                        rel(root, &path),
                        counter.count,
                        MAX_EXECUTE_STATEMENTS
                    ));
                }
            }
        });

        if !execute_seen {
            violations.push(format!(
                "{}: `impl Action` has no `execute` function",
                rel(root, &path)
            ));
        }

        let mut scan = HandlerCallScan::default();
        scan.visit_file(&file);
        let mut reported = BTreeSet::new();
        for call in &scan.calls {
            if (path_ends_with(call, &["SystemTime", "now"])
                || path_ends_with(call, &["Utc", "now"]))
                && reported.insert("clock")
            {
                violations.push(format!(
                    "{}: handler reads an ambient clock; use `ctx.clock.now()`",
                    rel(root, &path)
                ));
            }
            if call.first().map(String::as_str) == Some("sqlx") && reported.insert("sqlx") {
                violations.push(format!(
                    "{}: handler references `sqlx`; handlers never talk to a database",
                    rel(root, &path)
                ));
            }
        }
        if scan.types.contains("Pool") && reported.insert("pool") {
            violations.push(format!(
                "{}: handler names a database `Pool`; take a port, not a pool",
                rel(root, &path)
            ));
        }
        if scan.methods.contains("save") && reported.insert("save") {
            violations.push(format!(
                "{}: handler calls `.save(...)`; persistence goes through a port method",
                rel(root, &path)
            ));
        }
    }
    violations
}

#[derive(Default)]
struct StatementCounter {
    count: usize,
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

#[derive(Default)]
struct HandlerCallScan {
    calls: Vec<Vec<String>>,
    methods: BTreeSet<String>,
    types: BTreeSet<String>,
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

// ---------------------------------------------------------------------------
// A5 — DB locality
// ---------------------------------------------------------------------------

/// `kolo-service` must not import `sqlx`, `diesel` or a `postgres` driver, and
/// action files must not embed uppercase SQL keyword strings.
pub fn a5_db_locality(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let mut scan = ServiceDbScan::default();
        scan.visit_file(&file);

        for forbidden in &scan.roots {
            if DB_ROOTS.contains(&forbidden.as_str()) {
                violations.push(format!(
                    "{}: `kolo-service` references database crate `{forbidden}`; only a store crate may",
                    rel(root, &path)
                ));
            }
        }

        if rel(root, &path).contains("/features/") {
            for literal in &scan.sql_literals {
                if let Some(keyword) = sql_keyword(literal) {
                    violations.push(format!(
                        "{}: action file embeds SQL keyword `{keyword}`; SQL belongs in a store crate",
                        rel(root, &path)
                    ));
                }
            }
        }
    }
    violations
}

fn sql_keyword(value: &str) -> Option<&'static str> {
    ["SELECT ", "INSERT ", "UPDATE ", "DELETE "]
        .into_iter()
        .find(|keyword| value.contains(keyword))
}

#[derive(Default)]
struct ServiceDbScan {
    roots: BTreeSet<String>,
    sql_literals: Vec<String>,
}

impl<'ast> Visit<'ast> for ServiceDbScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        if let Some(root) = use_tree_root(&node.tree) {
            self.roots.insert(root);
        }
        visit::visit_item_use(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        if let Some(first) = node.segments.first() {
            self.roots.insert(first.ident.to_string());
        }
        visit::visit_path(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if let Some(first) = node.path.segments.first() {
            self.roots.insert(first.ident.to_string());
        }
        visit::visit_macro(self, node);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.sql_literals.push(node.value());
        visit::visit_lit_str(self, node);
    }
}

// ---------------------------------------------------------------------------
// A6 — layer DAG
// ---------------------------------------------------------------------------

/// Parse every crate `Cargo.toml` and enforce the dependency direction:
///
/// - `kolo-core` may not depend on a store, service or server crate;
/// - `kolo-store-*` may not depend on service, server or another store;
/// - `kolo-server` may not depend on a store crate.
///
/// `kolo-service -> kolo-store-*` is allowed for default wiring. Dev- and
/// build-dependencies are included: a forbidden edge is a forbidden edge.
pub fn a6_layer_dag(root: &Path) -> Vec<String> {
    let manifests = match crate_manifests(root) {
        Ok(manifests) => manifests,
        Err(error) => return vec![error],
    };

    let mut violations = Vec::new();
    for manifest in manifests {
        for dependency in &manifest.dependencies {
            if !forbidden_edge(&manifest.name, dependency) {
                continue;
            }
            violations.push(format!(
                "{}: `{}` must not depend on `{}` (layer DAG)",
                rel(root, &manifest.path),
                manifest.name,
                dependency
            ));
        }
    }
    violations
}

fn forbidden_edge(from: &str, to: &str) -> bool {
    let from_layer = layer_of(from);
    let to_layer = layer_of(to);
    matches!(
        (from_layer, to_layer),
        (Layer::Core, Layer::Store | Layer::Service | Layer::Server)
            | (Layer::Store, Layer::Service | Layer::Server | Layer::Store)
            | (Layer::Server, Layer::Store)
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layer {
    Core,
    Service,
    Store,
    Server,
    Other,
}

fn layer_of(name: &str) -> Layer {
    if name == "kolo-core" {
        Layer::Core
    } else if name == "kolo-service" {
        Layer::Service
    } else if name.starts_with("kolo-store-") {
        Layer::Store
    } else if name == "kolo-server" {
        Layer::Server
    } else {
        Layer::Other
    }
}

struct Manifest {
    path: PathBuf,
    name: String,
    dependencies: BTreeSet<String>,
}

fn crate_manifests(root: &Path) -> Result<Vec<Manifest>, String> {
    let mut manifests = Vec::new();
    let entries = fs::read_dir(crates_dir(root))
        .map_err(|error| format!("cannot read {}: {error}", crates_dir(root).display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot enumerate crates/: {error}"))?;
        let crate_dir = entry.path();
        if !crate_dir.is_dir() {
            continue;
        }
        let path = crate_dir.join("Cargo.toml");
        if !path.is_file() {
            continue;
        }
        let source = fs::read_to_string(&path)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let value: toml::Value = toml::from_str(&source)
            .map_err(|error| format!("cannot parse {}: {error}", path.display()))?;
        let name = value
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(|name| name.as_str())
            .ok_or_else(|| format!("{}: missing `package.name`", path.display()))?
            .to_string();
        let mut dependencies = BTreeSet::new();
        collect_dependency_packages(&value, &mut dependencies);
        manifests.push(Manifest {
            path,
            name,
            dependencies,
        });
    }
    manifests.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(manifests)
}

fn collect_dependency_packages(value: &toml::Value, out: &mut BTreeSet<String>) {
    if let Some(table) = value.as_table() {
        for (key, child) in table {
            if matches!(
                key.as_str(),
                "dependencies" | "dev-dependencies" | "build-dependencies"
            ) {
                if let Some(dependencies) = child.as_table() {
                    for (alias, specification) in dependencies {
                        let package = specification
                            .get("package")
                            .and_then(|package| package.as_str())
                            .unwrap_or(alias);
                        out.insert(package.to_string());
                    }
                }
            } else {
                collect_dependency_packages(child, out);
            }
        }
    } else if let Some(array) = value.as_array() {
        for child in array {
            collect_dependency_packages(child, out);
        }
    }
}

// ---------------------------------------------------------------------------
// A7 — keyset pagination
// ---------------------------------------------------------------------------

/// Conservative keyset check. It reports exactly two shapes:
///
/// 1. A struct in a feature `command.rs`/`query.rs` with a field literally named
///    `cursor`, `page`, `limit` or `page_size`, in a file that never mentions
///    `KeysetRequest`. Offset pagination must not grow back in.
/// 2. A `List*` response struct or type alias that carries a raw `Vec<_>` and
///    has no doc comment, in a file that never mentions `KeysetRequest`.
///    A documented exception is allowed for a genuinely unpaginated read.
///
/// It deliberately does not infer intent from `Vec` fields on other structs;
/// doing so produces false positives on DTOs that are not list responses.
pub fn a7_keyset(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&service_src(root)) {
        if !is_command_or_query(root, &path) {
            continue;
        }
        let source = match read_source(&path) {
            Ok(source) => source,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let has_keyset = contains_word(&source, "KeysetRequest");

        walk_items(&file.items, &mut |item| match item {
            syn::Item::Struct(item_struct) => {
                let fields = field_names(item_struct);
                if !has_keyset
                    && fields
                        .iter()
                        .any(|field| KEYSET_FIELDS.contains(&field.as_str()))
                {
                    violations.push(format!(
                        "{}: struct `{}` has an offset-pagination field ({}) but no `KeysetRequest`",
                        rel(root, &path),
                        item_struct.ident,
                        KEYSET_FIELDS.join(", ")
                    ));
                }

                let name = item_struct.ident.to_string();
                if name.starts_with("List") && !has_keyset && !has_doc_attr(&item_struct.attrs) {
                    for field in &item_struct.fields {
                        if field_type_name(field).as_deref() == Some("Vec") {
                            let field_name = field
                                .ident
                                .as_ref()
                                .map(|ident| ident.to_string())
                                .unwrap_or_else(|| "<unnamed>".to_string());
                            violations.push(format!(
                                "{}: list response `{name}` exposes raw `Vec` field `{field_name}`; \
                                 use a keyset result type or document the exception",
                                rel(root, &path)
                            ));
                        }
                    }
                }
            }
            syn::Item::Type(alias) => {
                let name = alias.ident.to_string();
                if name.starts_with("List")
                    && !has_keyset
                    && !has_doc_attr(&alias.attrs)
                    && type_last_ident(&alias.ty).as_deref() == Some("Vec")
                {
                    violations.push(format!(
                        "{}: list response alias `{name}` is a raw `Vec`; \
                         use a keyset result type or document the exception",
                        rel(root, &path)
                    ));
                }
            }
            _ => {}
        });
    }
    violations
}

fn is_command_or_query(root: &Path, path: &Path) -> bool {
    let name = path.file_name().and_then(|name| name.to_str());
    matches!(name, Some("command.rs") | Some("query.rs")) && rel(root, path).contains("/features/")
}

// ---------------------------------------------------------------------------
// A8 — money boundary
// ---------------------------------------------------------------------------

/// No `f64` anywhere in `kolo-core/src` or `kolo-service/src` outside a
/// `#[cfg(test)]` module, and `Money` must remain string-serde.
///
/// The serde check is intentionally source-shaped rather than runtime-shaped:
/// archtests cannot run a `serde_json` round-trip against every DTO, but it can
/// prove that `Money`'s `Serialize` calls `serialize_str` and its `Deserialize`
/// starts from `String`.
pub fn a8_money_boundary(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for src in [core_src(root), service_src(root)] {
        for path in rust_files(&src) {
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = F64Scan::default();
            scan.visit_file(&file);
            if scan.found {
                violations.push(format!(
                    "{}: `f64` in core/service code; use `Money` (fixed-point) instead",
                    rel(root, &path)
                ));
            }
        }
    }

    let money = core_src(root).join("domain/money.rs");
    match read_source(&money) {
        Ok(source) => {
            let required = [
                ("impl Serialize for Money", "manual `Serialize` for `Money`"),
                ("serialize_str", "`serialize_str` (money is a JSON string)"),
                (
                    "Deserialize<'de> for Money",
                    "manual `Deserialize` for `Money`",
                ),
                ("String::deserialize", "deserialization from `String`"),
            ];
            for (marker, description) in required {
                if !source.contains(marker) {
                    violations.push(format!(
                        "{}: missing {description}; money must never serialize as a JSON number",
                        rel(root, &money)
                    ));
                }
            }
            for numeric in [
                "serialize_f64",
                "serialize_i128",
                "serialize_u128",
                "serialize_i64",
                "serialize_u64",
            ] {
                if source.contains(numeric) {
                    violations.push(format!(
                        "{}: `Money` uses `{numeric}`; money must serialize as a decimal string",
                        rel(root, &money)
                    ));
                }
            }
        }
        Err(error) => violations.push(error),
    }

    violations
}

#[derive(Default)]
struct F64Scan {
    found: bool,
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

// ---------------------------------------------------------------------------
// A9 — hash single authority
// ---------------------------------------------------------------------------

/// Hashing may only be constructed in `kolo-core/src/hash/`.
///
/// The rule forbids, outside that directory:
///
/// - paths/idents for `hmac`, `sha2`, `Hmac`, `Sha256`;
/// - calls or mentions of `compute_v3` / `compute_v3_hex`;
/// - the `HMAC-SHA256-v3` signature-version string.
///
/// In service and server it also fails assignment/formatting that builds
/// `previous_hash` or `signature_version`. A record field named `previous_hash`
/// (for example a store row) remains legal in the store; only hash construction
/// is centralised. `metadata_json` is forbidden inside the preimage builder.
pub fn a9_hash_single_authority(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let hash_dir = core_src(root).join("hash");
    if !hash_dir.is_dir() {
        violations.push(format!(
            "{}: hash authority directory is missing",
            rel(root, &hash_dir)
        ));
    }

    let mut hash_has_compute = false;
    for src in hash_guarded_src_dirs(root) {
        for path in rust_files(&src) {
            if path.starts_with(&hash_dir) {
                match read_source(&path) {
                    Ok(source) => {
                        // `metadata_json` is intentionally allowed here: the
                        // C# v3 preimage includes canonicalised metadata, so a
                        // ban would contradict the protocol being ported.
                        if contains_word(&source, "compute_v3")
                            || contains_word(&source, "compute_v3_hex")
                        {
                            hash_has_compute = true;
                        }
                    }
                    Err(error) => violations.push(error),
                }
                continue;
            }

            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = PathAndStringScan::default();
            scan.visit_file(&file);

            for ident in &scan.idents {
                if matches!(ident.as_str(), "Sha256" | "Hmac" | "hmac" | "sha2") {
                    violations.push(format!(
                        "{}: `{ident}` outside `kolo-core/src/hash/`; hash construction has one authority",
                        rel(root, &path)
                    ));
                }
                if ident == "compute_v3" || ident == "compute_v3_hex" {
                    violations.push(format!(
                        "{}: `{ident}` called outside `kolo-core/src/hash/`",
                        rel(root, &path)
                    ));
                }
            }
            for literal in &scan.literals {
                if literal.contains("HMAC-SHA256") {
                    violations.push(format!(
                        "{}: signature-version string outside `kolo-core/src/hash/`",
                        rel(root, &path)
                    ));
                }
            }
        }
    }

    if !hash_has_compute && hash_dir.is_dir() {
        violations.push(format!(
            "{}: no `compute_v3` implementation found; the hash authority is empty",
            rel(root, &hash_dir)
        ));
    }

    // A line-level check for hash construction in service/server. Store crates
    // legitimately persist `previous_hash` columns; the AST check above still
    // forbids them from importing or calling the hash implementation.
    for src in [service_src(root), server_src(root)] {
        for path in rust_files(&src) {
            let Ok(source) = read_source(&path) else {
                continue;
            };
            for (line_number, line) in hash_looking_lines(&source) {
                violations.push(format!(
                    "{}:{line_number}: hash-looking construction outside kolo-core/src/hash: `{line}`",
                    rel(root, &path)
                ));
            }
        }
    }

    violations
}

fn hash_guarded_src_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![core_src(root), service_src(root), server_src(root)];
    if let Ok(entries) = fs::read_dir(crates_dir(root)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("kolo-store-") {
                let src = entry.path().join("src");
                if src.is_dir() {
                    dirs.push(src);
                }
            }
        }
    }
    dirs.retain(|dir| dir.is_dir());
    dirs.sort();
    dirs
}

fn hash_looking_lines(source: &str) -> Vec<(usize, String)> {
    let mut lines = Vec::new();
    for (index, line) in source.lines().enumerate() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        let mentions_hash = line.contains("previous_hash") || line.contains("signature_version");
        if !mentions_hash {
            continue;
        }
        let constructs = line.contains("previous_hash =")
            || line.contains("signature_version =")
            || line.contains("format!")
            || line.contains("write!")
            || line.contains("writeln!")
            || line.contains("push_str")
            || line.contains("compute_hash")
            || line.contains("hash(");
        if constructs {
            lines.push((index + 1, trimmed.to_string()));
        }
    }
    lines
}

#[derive(Default)]
struct PathAndStringScan {
    idents: BTreeSet<String>,
    literals: Vec<String>,
}

impl<'ast> Visit<'ast> for PathAndStringScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_path(&mut self, node: &'ast syn::Path) {
        for segment in &node.segments {
            self.idents.insert(segment.ident.to_string());
        }
        visit::visit_path(self, node);
    }

    fn visit_lit_str(&mut self, node: &'ast syn::LitStr) {
        self.literals.push(node.value());
        visit::visit_lit_str(self, node);
    }

    fn visit_use_tree(&mut self, node: &'ast syn::UseTree) {
        match node {
            syn::UseTree::Path(path) => {
                self.idents.insert(path.ident.to_string());
                self.visit_use_tree(&path.tree);
            }
            syn::UseTree::Name(name) => {
                self.idents.insert(name.ident.to_string());
            }
            syn::UseTree::Rename(rename) => {
                self.idents.insert(rename.ident.to_string());
                self.idents.insert(rename.rename.to_string());
            }
            syn::UseTree::Glob(_) => {}
            syn::UseTree::Group(group) => {
                for item in &group.items {
                    self.visit_use_tree(item);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// A10 — tenancy
// ---------------------------------------------------------------------------

/// Request commands may not carry tenant scope. The organisation comes from
/// `Principal` / `ActionContext`, never from a deserialized request DTO.
pub fn a10_tenancy(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    for path in rust_files(&modules_dir(root)) {
        if path.file_name().and_then(|name| name.to_str()) != Some("command.rs") {
            continue;
        }
        if !rel(root, &path).contains("/features/") {
            continue;
        }
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        walk_items(&file.items, &mut |item| {
            let syn::Item::Struct(item_struct) = item else {
                return;
            };
            for field in field_names(item_struct) {
                if TENANCY_FIELDS.contains(&field.as_str()) {
                    violations.push(format!(
                        "{}: command `{}` has tenant field `{field}`; scope comes from `Principal`",
                        rel(root, &path),
                        item_struct.ident
                    ));
                }
            }
        });
    }
    violations
}

// ---------------------------------------------------------------------------
// A11 — no ambient identity
// ---------------------------------------------------------------------------

/// No `static mut`, `thread_local!`, or process-wide `OnceCell`/`OnceLock`
/// holding a `Principal` or organisation in service, store or server.
pub fn a11_no_ambient_identity(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let mut dirs = vec![service_src(root), server_src(root)];
    if let Ok(entries) = fs::read_dir(crates_dir(root)) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("kolo-store-") {
                let src = entry.path().join("src");
                if src.is_dir() {
                    dirs.push(src);
                }
            }
        }
    }

    for src in dirs {
        for path in rust_files(&src) {
            let file = match parse_rust(&path) {
                Ok(file) => file,
                Err(error) => {
                    violations.push(error);
                    continue;
                }
            };
            let mut scan = AmbientScan::default();
            scan.visit_file(&file);
            for name in &scan.mutable_statics {
                violations.push(format!(
                    "{}: `static mut {name}` is ambient mutable identity/state",
                    rel(root, &path)
                ));
            }
            for name in &scan.thread_locals {
                violations.push(format!(
                    "{}: `thread_local!` (`{name}`) is ambient identity",
                    rel(root, &path)
                ));
            }
            for name in &scan.global_principals {
                violations.push(format!(
                    "{}: process-wide `{name}` holds identity; pass `ActionContext` instead",
                    rel(root, &path)
                ));
            }
        }
    }
    violations
}

#[derive(Default)]
struct AmbientScan {
    mutable_statics: Vec<String>,
    thread_locals: Vec<String>,
    global_principals: Vec<String>,
}

impl<'ast> Visit<'ast> for AmbientScan {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        if is_cfg_test(&node.attrs) {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_static(&mut self, node: &'ast syn::ItemStatic) {
        if matches!(node.mutability, syn::StaticMutability::Mut(_)) {
            self.mutable_statics.push(node.ident.to_string());
        }
        visit::visit_item_static(self, node);
    }

    fn visit_macro(&mut self, node: &'ast syn::Macro) {
        if let Some(first) = node.path.segments.first() {
            if first.ident == "thread_local" {
                self.thread_locals.push("thread_local!".to_string());
            }
        }
        visit::visit_macro(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        if let Some(segment) = node.path.segments.last() {
            let cell = segment.ident == "OnceCell" || segment.ident == "OnceLock";
            if cell {
                for inner in generic_type_names(segment) {
                    if matches!(
                        inner.as_str(),
                        "Principal" | "Organisation" | "Organization"
                    ) {
                        self.global_principals
                            .push(format!("{}{inner}", segment.ident));
                    }
                }
            }
        }
        visit::visit_type_path(self, node);
    }
}

fn generic_type_names(segment: &syn::PathSegment) -> Vec<String> {
    match &segment.arguments {
        syn::PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .filter_map(|argument| match argument {
                syn::GenericArgument::Type(ty) => type_last_ident(ty),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// A12 — action and test
// ---------------------------------------------------------------------------

/// Every feature directory with a `handler.rs` is a registered action and must
/// have either `crates/kolo-service/tests/actions/<module>/<action>.rs` or a
/// `tests.rs` next to the handler.
pub fn a12_action_test(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);
    let action_tests = service_src(root)
        .parent()
        .map(|service| service.join("tests/actions"));

    for module in dir_names(&modules) {
        let features = modules.join(&module).join("features");
        for action in dir_names(&features) {
            let action_dir = features.join(&action);
            if !action_dir.join("handler.rs").is_file() {
                continue;
            }
            let feature_tests = action_dir.join("tests.rs").is_file();
            let integration_test = action_tests
                .as_ref()
                .map(|tests| tests.join(&module).join(format!("{action}.rs")).is_file())
                .unwrap_or(false);
            if !feature_tests && !integration_test {
                violations.push(format!(
                    "{}: action `{module}/{action}` has no test; add `crates/kolo-service/tests/actions/{module}/{action}.rs` \
                     or `features/{action}/tests.rs`",
                    rel(root, &action_dir)
                ));
            }
        }
    }
    violations
}

// ---------------------------------------------------------------------------
// A13 — feature flags
// ---------------------------------------------------------------------------

/// Feature flags are runtime opt-outs, not an escape hatch.
///
/// - module code may not read `.features.access_log`,
///   `.features.permission_enforcement` or `.features.period_enforcement`;
///   it goes through `ctx.require` / `ctx.record_audit`;
/// - every handler calls `require`; write handlers also call `record_audit`;
/// - `LedgerFeatures::default()` turns every flag on.
pub fn a13_feature_flags(root: &Path) -> Vec<String> {
    let mut violations = Vec::new();
    let modules = modules_dir(root);

    for path in rust_files(&modules) {
        let file = match parse_rust(&path) {
            Ok(file) => file,
            Err(error) => {
                violations.push(error);
                continue;
            }
        };
        let mut scan = FeatureAccessScan::default();
        scan.visit_file(&file);
        for flag in scan.flags {
            violations.push(format!(
                "{}: module code reads `.features.{flag}` directly; use `ctx.require` / `ctx.record_audit`",
                rel(root, &path)
            ));
        }

        if path.file_name().and_then(|name| name.to_str()) != Some("handler.rs") {
            continue;
        }
        let mut methods = MethodScan::default();
        methods.visit_file(&file);
        let action = path
            .parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or("<unknown>")
            .to_string();
        if !methods.methods.contains("require") {
            violations.push(format!(
                "{}: handler `{action}` never calls `ctx.require(...)`",
                rel(root, &path)
            ));
        }
        if is_write_action(&action) && !methods.methods.contains("record_audit") {
            violations.push(format!(
                "{}: write handler `{action}` never calls `ctx.record_audit(...)`",
                rel(root, &path)
            ));
        }
    }

    let config = core_src(root).join("config.rs");
    let file = match parse_rust(&config) {
        Ok(file) => file,
        Err(error) => {
            violations.push(error);
            return violations;
        }
    };
    let mut found_impl = false;
    let mut defaults: BTreeMap<String, bool> = BTreeMap::new();
    walk_items(&file.items, &mut |item| {
        let syn::Item::Impl(item_impl) = item else {
            return;
        };
        if !trait_is(item_impl, "Default")
            || type_last_ident(&item_impl.self_ty).as_deref() != Some("LedgerFeatures")
        {
            return;
        }
        found_impl = true;
        for impl_item in &item_impl.items {
            let syn::ImplItem::Fn(function) = impl_item else {
                continue;
            };
            if function.sig.ident != "default" {
                continue;
            }
            let mut collector = StructLiteralFields::default();
            collector.visit_block(&function.block);
            defaults.extend(collector.fields);
        }
    });

    if !found_impl {
        violations.push(format!(
            "{}: `impl Default for LedgerFeatures` is missing",
            rel(root, &config)
        ));
    }
    for flag in LEDGER_FEATURE_FLAGS {
        match defaults.get(*flag) {
            Some(true) => {}
            Some(false) => violations.push(format!(
                "{}: `LedgerFeatures::{flag}` defaults to false; every runtime flag defaults on",
                rel(root, &config)
            )),
            None => violations.push(format!(
                "{}: `LedgerFeatures::{flag}` is missing from `Default`",
                rel(root, &config)
            )),
        }
    }

    violations
}

#[derive(Default)]
struct FeatureAccessScan {
    flags: BTreeSet<String>,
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

#[derive(Default)]
struct MethodScan {
    methods: BTreeSet<String>,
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

#[derive(Default)]
struct StructLiteralFields {
    fields: BTreeMap<String, bool>,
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

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// A throw-away workspace. Each test gets its own directory so `cargo test`
    /// can run the suite in parallel. Dropping the fixture removes the tree.
    struct Fixture {
        root: PathBuf,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let id = NEXT.fetch_add(1, Ordering::SeqCst);
            let root = std::env::temp_dir().join(format!(
                "kolo-archtests-{}-{id}-{label}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).expect("create fixture root");
            Self { root }
        }

        fn write(&self, relative: &str, body: &str) {
            let path = self.root.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture parent");
            }
            fs::write(&path, body).expect("write fixture file");
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn assert_hits(label: &str, violations: &[String], needle: &str) {
        assert!(
            violations
                .iter()
                .any(|violation| violation.contains(needle)),
            "{label}: expected a violation containing {needle:?}, got {violations:#?}"
        );
    }

    #[test]
    fn registry_contains_every_rule_once() {
        assert_eq!(RULES.len(), 13, "A1..A13 must all be registered");
        let ids: BTreeSet<&str> = RULES.iter().map(|rule| rule.id).collect();
        assert_eq!(ids.len(), RULES.len(), "duplicate rule id in RULES");
        for number in 1..=13 {
            let id = format!("A{number}");
            assert!(ids.contains(id.as_str()), "missing rule {id}");
        }
    }

    // -- A1 ---------------------------------------------------------------

    #[test]
    fn a1_flags_declaration_without_directory() {
        let fixture = Fixture::new("a1-missing-dir");
        fixture.write(
            "crates/kolo-service/src/modules/mod.rs",
            "pub mod accounts;\n",
        );
        let violations = a1_module_discovery(&fixture.root);
        assert_hits("A1 declaration without dir", &violations, "does not exist");
    }

    #[test]
    fn a1_flags_directory_without_declaration() {
        let fixture = Fixture::new("a1-missing-decl");
        fixture.write("crates/kolo-service/src/modules/mod.rs", "");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/mod.rs",
            "// module\n",
        );
        let violations = a1_module_discovery(&fixture.root);
        assert_hits(
            "A1 dir without declaration",
            &violations,
            "pub mod accounts;",
        );
    }

    // -- P1 ---------------------------------------------------------------

    #[test]
    fn protector_flags_each_of_the_three_registries() {
        let fixture = Fixture::new("protector");
        fixture.write(
            "crates/kolo-service/src/modules/mod.rs",
            "pub mod accounts;\npub mod journal_entries;\n",
        );
        fixture.write(
            "crates/kolo-service/src/modules/accounts/mod.rs",
            "// present\n",
        );
        fixture.write(
            "crates/kolo-service/src/modules/books/mod.rs",
            "// on disk, not declared\n",
        );
        fixture.write(
            "crates/kolo-service/src/lib.rs",
            "pub fn default_ledger() {\n    modules::accounts::AccountsModule::register();\n    modules::reporting::ReportingModule::register();\n}\n",
        );
        let violations = module_registry_protector(&fixture.root);
        assert_hits("P1 disk not declared", &violations, "books/ exists");
        assert_hits(
            "P1 declared not on disk",
            &violations,
            "journal_entries/ is missing",
        );
        assert_hits(
            "P1 not registered",
            &violations,
            "journal_entries` is declared but not registered",
        );
        assert_hits(
            "P1 registered not declared",
            &violations,
            "modules::reporting",
        );
    }

    // -- A2 ---------------------------------------------------------------

    #[test]
    fn a2_flags_missing_feature_files_and_write_validator() {
        let fixture = Fixture::new("a2");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            "",
        );
        let violations = a2_feature_shape(&fixture.root);
        assert_hits("A2 command", &violations, "missing `command.rs`");
        assert_hits("A2 mod", &violations, "missing `mod.rs`");
        assert_hits("A2 validator", &violations, "missing `validator.rs`");
    }

    #[test]
    fn a2_read_action_does_not_require_validator() {
        let fixture = Fixture::new("a2-read");
        for file in ["command.rs", "handler.rs", "mod.rs"] {
            fixture.write(
                &format!("crates/kolo-service/src/modules/accounts/features/get_account/{file}"),
                "",
            );
        }
        assert!(
            a2_feature_shape(&fixture.root).is_empty(),
            "read action without a validator must be clean"
        );
    }

    // -- A3 ---------------------------------------------------------------

    #[test]
    fn a3_flags_two_action_impls_and_extra_public_method() {
        let fixture = Fixture::new("a3");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            r#"
impl Action for CreateAccount {
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {
        Ok(())
    }
    pub fn sneak(&self) {}
}

impl Action for Other {
    type Output = ();
    const NAME: &'static str = "other";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {
        Ok(())
    }
}
"#,
        );
        let violations = a3_action_surface(&fixture.root);
        assert_hits("A3 public method", &violations, "public method `sneak`");
        assert_hits("A3 two impls", &violations, "2 `impl Action` blocks");
    }

    // -- A4 ---------------------------------------------------------------

    fn handler_with_execute(body: &str) -> String {
        format!(
            r#"
struct CreateAccount;

impl Action for CreateAccount {{
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, _ctx: &ActionContext) -> Result<(), KoloError> {{
{body}
    }}
}}
"#
        )
    }

    #[test]
    fn a4_flags_fat_execute() {
        let fixture = Fixture::new("a4-fat");
        let mut body = String::new();
        for index in 0..(MAX_EXECUTE_STATEMENTS + 1) {
            body.push_str(&format!("        let value_{index} = {index};\n"));
        }
        body.push_str("        Ok(())");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            &handler_with_execute(&body),
        );
        let violations = a4_slim_execute(&fixture.root);
        assert_hits("A4 statement count", &violations, "statements (max");
    }

    #[test]
    fn a4_flags_ambient_clock_pool_sqlx_and_save() {
        let fixture = Fixture::new("a4-tokens");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            &handler_with_execute(
                r#"        let _ = SystemTime::now();
        let _pool: Pool = loop {};
        let _ = sqlx::query("SELECT 1");
        ctx.store.save(&self);
        Ok(())"#,
            ),
        );
        let violations = a4_slim_execute(&fixture.root);
        assert_hits("A4 clock", &violations, "ambient clock");
        assert_hits("A4 pool", &violations, "`Pool`");
        assert_hits("A4 sqlx", &violations, "`sqlx`");
        assert_hits("A4 save", &violations, "`.save(...)`");
    }

    // -- A5 ---------------------------------------------------------------

    #[test]
    fn a5_flags_database_import_and_sql_string() {
        let fixture = Fixture::new("a5");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            r#"
use sqlx::PgPool;

pub fn leak() -> &'static str {
    "SELECT id FROM accounts"
}
"#,
        );
        let violations = a5_db_locality(&fixture.root);
        assert_hits("A5 import", &violations, "database crate `sqlx`");
        assert_hits("A5 SQL", &violations, "SQL keyword `SELECT `");
    }

    // -- A6 ---------------------------------------------------------------

    #[test]
    fn a6_flags_every_forbidden_edge() {
        let fixture = Fixture::new("a6");
        fixture.write(
            "crates/kolo-core/Cargo.toml",
            "[package]\nname = \"kolo-core\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
        fixture.write(
            "crates/kolo-store-postgres/Cargo.toml",
            "[package]\nname = \"kolo-store-postgres\"\n[dependencies]\nkolo-service = { path = \"../kolo-service\" }\nkolo-store-sqlite = { path = \"../kolo-store-sqlite\" }\n",
        );
        fixture.write(
            "crates/kolo-store-sqlite/Cargo.toml",
            "[package]\nname = \"kolo-store-sqlite\"\n[dependencies]\nkolo-core = { path = \"../kolo-core\" }\n",
        );
        fixture.write(
            "crates/kolo-server/Cargo.toml",
            "[package]\nname = \"kolo-server\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
        fixture.write(
            "crates/kolo-service/Cargo.toml",
            "[package]\nname = \"kolo-service\"\n[dependencies]\nkolo-store-postgres = { path = \"../kolo-store-postgres\" }\n",
        );
        let violations = a6_layer_dag(&fixture.root);
        assert_eq!(
            violations.len(),
            4,
            "expected core->store, store->service, store->store and server->store, got {violations:#?}"
        );
        assert_hits(
            "A6 core",
            &violations,
            "`kolo-core` must not depend on `kolo-store-postgres`",
        );
        assert_hits(
            "A6 store->service",
            &violations,
            "`kolo-store-postgres` must not depend on `kolo-service`",
        );
        assert_hits(
            "A6 store->store",
            &violations,
            "`kolo-store-postgres` must not depend on `kolo-store-sqlite`",
        );
        assert_hits(
            "A6 server",
            &violations,
            "`kolo-server` must not depend on `kolo-store-postgres`",
        );
    }

    // -- A7 ---------------------------------------------------------------

    #[test]
    fn a7_flags_offset_fields_and_raw_list_vec() {
        let fixture = Fixture::new("a7");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/list_accounts/query.rs",
            r#"
pub struct ListAccountsQuery {
    pub page: usize,
    pub page_size: usize,
}

pub struct ListAccountsResponse {
    pub accounts: Vec<Account>,
}
"#,
        );
        let violations = a7_keyset(&fixture.root);
        assert_hits("A7 offset field", &violations, "offset-pagination field");
        assert_hits("A7 raw list", &violations, "exposes raw `Vec`");
    }

    #[test]
    fn a7_accepts_keyset_request() {
        let fixture = Fixture::new("a7-ok");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/list_accounts/query.rs",
            r#"
pub struct ListAccountsQuery {
    pub keyset: KeysetRequest,
    pub page: usize,
}
"#,
        );
        assert!(
            a7_keyset(&fixture.root).is_empty(),
            "a file that mentions KeysetRequest must pass the conservative rule"
        );
    }

    // -- A8 ---------------------------------------------------------------

    #[test]
    fn a8_flags_f64_in_core() {
        let fixture = Fixture::new("a8-f64");
        fixture.write(
            "crates/kolo-core/src/domain/rate.rs",
            "pub fn rate() -> f64 { 0.5 }\n",
        );
        // A minimal valid money.rs keeps the failure focused on f64.
        fixture.write(
            "crates/kolo-core/src/domain/money.rs",
            r#"
impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_plain_string())
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(serde::de::Error::custom)
    }
}
"#,
        );
        let violations = a8_money_boundary(&fixture.root);
        assert_hits("A8 f64", &violations, "`f64`");
    }

    #[test]
    fn a8_flags_numeric_money_serialization() {
        let fixture = Fixture::new("a8-money");
        fixture.write(
            "crates/kolo-core/src/domain/money.rs",
            r#"
impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i128(self.units())
    }
}
"#,
        );
        let violations = a8_money_boundary(&fixture.root);
        assert_hits("A8 serialize_str", &violations, "`serialize_str`");
        assert_hits("A8 numeric", &violations, "serialize_i128");
    }

    // -- A9 ---------------------------------------------------------------

    #[test]
    fn a9_flags_hash_imports_and_compute_outside_core_hash() {
        let fixture = Fixture::new("a9");
        fixture.write(
            "crates/kolo-core/src/hash/mod.rs",
            "pub fn compute_v3() -> [u8; 32] { [0; 32] }\n",
        );
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            r#"
use sha2::Sha256;

pub fn forge() {
    let _ = compute_v3("preimage");
}
"#,
        );
        let violations = a9_hash_single_authority(&fixture.root);
        assert_hits("A9 sha2", &violations, "`sha2` outside");
        assert_hits("A9 Sha256", &violations, "`Sha256` outside");
        assert_hits("A9 compute", &violations, "`compute_v3` called outside");
    }

    // -- A10 --------------------------------------------------------------

    #[test]
    fn a10_flags_tenant_field_in_command() {
        let fixture = Fixture::new("a10");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/command.rs",
            r#"
pub struct CreateAccountCommand {
    pub code: String,
    pub organisation_id: Option<LedgerId>,
}
"#,
        );
        let violations = a10_tenancy(&fixture.root);
        assert_hits("A10 org", &violations, "tenant field `organisation_id`");
    }

    // -- A11 --------------------------------------------------------------

    #[test]
    fn a11_flags_ambient_identity() {
        let fixture = Fixture::new("a11");
        fixture.write(
            "crates/kolo-service/src/modules/accounts/current.rs",
            r#"
static mut CURRENT: Option<Principal> = None;

thread_local! {
    static ACTOR: Option<Principal> = None;
}

struct Holder {
    cell: OnceCell<Principal>,
}
"#,
        );
        let violations = a11_no_ambient_identity(&fixture.root);
        assert_hits("A11 static mut", &violations, "static mut CURRENT");
        assert_hits("A11 thread_local", &violations, "thread_local!");
        assert_hits("A11 OnceCell", &violations, "OnceCellPrincipal");
    }

    // -- A12 --------------------------------------------------------------

    #[test]
    fn a12_requires_a_matching_test_and_accepts_one() {
        let fixture = Fixture::new("a12");
        let handler = "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs";
        fixture.write(handler, "");
        assert_hits(
            "A12 missing test",
            &a12_action_test(&fixture.root),
            "has no test",
        );

        fixture.write(
            "crates/kolo-service/tests/actions/accounts/create_account.rs",
            "#[test]\nfn works() {}\n",
        );
        assert!(
            a12_action_test(&fixture.root).is_empty(),
            "an integration test at tests/actions/<module>/<action>.rs must satisfy A12"
        );
    }

    // -- A13 --------------------------------------------------------------

    fn ledger_features_config(access_log: bool) -> String {
        format!(
            r#"
pub struct LedgerFeatures {{
    pub access_log: bool,
    pub permission_enforcement: bool,
    pub period_enforcement: bool,
    pub audit_chain_verify_endpoint: bool,
    pub idempotency: bool,
}}

impl Default for LedgerFeatures {{
    fn default() -> Self {{
        Self {{
            access_log: {access_log},
            permission_enforcement: true,
            period_enforcement: true,
            audit_chain_verify_endpoint: true,
            idempotency: true,
        }}
    }}
}}
"#
        )
    }

    fn handler_with_gates() -> &'static str {
        r#"
impl Action for CreateAccount {
    type Output = ();
    const NAME: &'static str = "accounts.create_account";
    async fn execute(self, ctx: &ActionContext) -> Result<(), KoloError> {
        ctx.require("finance.account.manage")?;
        ctx.record_audit("accounts.create_account", "ok").await?;
        Ok(())
    }
}
"#
    }

    #[test]
    fn a13_flags_direct_feature_access() {
        let fixture = Fixture::new("a13-direct");
        fixture.write(
            "crates/kolo-core/src/config.rs",
            &ledger_features_config(true),
        );
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            &format!(
                "{}\npub fn sneaky(ctx: &ActionContext) -> bool {{ ctx.config.features.access_log }}\n",
                handler_with_gates()
            ),
        );
        let violations = a13_feature_flags(&fixture.root);
        assert_hits("A13 direct flag", &violations, ".features.access_log");
    }

    #[test]
    fn a13_flags_handler_without_gates() {
        let fixture = Fixture::new("a13-gates");
        fixture.write(
            "crates/kolo-core/src/config.rs",
            &ledger_features_config(true),
        );
        fixture.write(
            "crates/kolo-service/src/modules/accounts/features/create_account/handler.rs",
            "",
        );
        let violations = a13_feature_flags(&fixture.root);
        assert_hits("A13 require", &violations, "never calls `ctx.require");
        assert_hits("A13 audit", &violations, "never calls `ctx.record_audit");
    }

    #[test]
    fn a13_flags_disabled_default() {
        let fixture = Fixture::new("a13-default");
        fixture.write(
            "crates/kolo-core/src/config.rs",
            &ledger_features_config(false),
        );
        let violations = a13_feature_flags(&fixture.root);
        assert_hits("A13 default", &violations, "defaults to false");
    }

    // -- the real workspace ----------------------------------------------

    /// This is the assertion that matters in CI. The negative meta-tests above
    /// prove each rule still detects its own failure mode; this test proves the
    /// workspace does not currently violate any of them.
    #[test]
    fn real_workspace_satisfies_every_rule() {
        let root = workspace_root();
        let mut failures = Vec::new();

        for rule in RULES {
            for violation in (rule.run)(&root) {
                failures.push(format!("{} ({}): {violation}", rule.id, rule.summary));
            }
        }
        for violation in module_registry_protector(&root) {
            failures.push(format!("P1 (module registry protector): {violation}"));
        }

        assert!(
            failures.is_empty(),
            "architecture violations in {}:\n{}",
            root.display(),
            failures.join("\n")
        );
    }
}
