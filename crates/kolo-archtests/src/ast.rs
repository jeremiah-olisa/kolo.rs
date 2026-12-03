use crate::*;

pub fn walk_items<'a>(items: &'a [syn::Item], visit: &mut dyn FnMut(&'a syn::Item)) {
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

pub fn is_cfg_test(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Ident>()
                .map(|ident| ident == "test")
                .unwrap_or(false)
    })
}

pub fn has_doc_attr(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| attr.path().is_ident("doc"))
}

pub fn field_names(item: &syn::ItemStruct) -> Vec<String> {
    item.fields
        .iter()
        .filter_map(|field| field.ident.as_ref().map(|ident| ident.to_string()))
        .collect()
}

pub fn field_type_name(field: &syn::Field) -> Option<String> {
    type_last_ident(&field.ty)
}

pub fn type_last_ident(ty: &syn::Type) -> Option<String> {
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

pub fn impl_action_trait(item: &syn::ItemImpl) -> bool {
    item.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .map(|segment| segment.ident == "Action")
        .unwrap_or(false)
}

pub fn trait_is(item: &syn::ItemImpl, name: &str) -> bool {
    item.trait_
        .as_ref()
        .and_then(|(_, path, _)| path.segments.last())
        .map(|segment| segment.ident == name)
        .unwrap_or(false)
}

pub fn path_segments(path: &syn::Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect()
}

pub fn path_ends_with(path: &[String], suffix: &[&str]) -> bool {
    if path.len() < suffix.len() {
        return false;
    }
    path[path.len() - suffix.len()..]
        .iter()
        .zip(suffix)
        .all(|(left, right)| left == right)
}

pub fn named_member(member: &syn::Member) -> Option<String> {
    match member {
        syn::Member::Named(ident) => Some(ident.to_string()),
        syn::Member::Unnamed(_) => None,
    }
}

pub fn use_tree_root(tree: &syn::UseTree) -> Option<String> {
    match tree {
        syn::UseTree::Path(path) => Some(path.ident.to_string()),
        syn::UseTree::Name(name) => Some(name.ident.to_string()),
        syn::UseTree::Rename(rename) => Some(rename.ident.to_string()),
        syn::UseTree::Group(group) => group.items.iter().find_map(use_tree_root),
        syn::UseTree::Glob(_) => None,
    }
}

pub fn contains_word(haystack: &str, needle: &str) -> bool {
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

pub fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

pub fn is_write_action(name: &str) -> bool {
    !READ_ACTION_PREFIXES
        .iter()
        .any(|prefix| name.starts_with(prefix))
}

pub fn generic_type_names(segment: &syn::PathSegment) -> Vec<String> {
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
