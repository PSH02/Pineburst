use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::Path;

use tree_sitter::{Language, Node, Parser};

use crate::models::{BranchEdge, BranchGraph, BranchNode};

const MAX_WORKSPACE_FILES: usize = 250;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_GRAPH_NODES: usize = 40;

const IGNORED_DIRS: &[&str] = &[
    "target",
    "node_modules",
    "dist",
    ".git",
    "build",
    ".next",
    ".turbo",
    "__pycache__",
    ".venv",
    "venv",
    "out",
    ".pineburst",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceLang {
    Rust,
    TypeScript,
    Tsx,
    Python,
}

impl SourceLang {
    pub fn from_path(path: &str) -> Option<Self> {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())?;
        match ext.as_str() {
            "rs" => Some(Self::Rust),
            "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(Self::Tsx),
            "py" => Some(Self::Python),
            _ => None,
        }
    }

    fn ts_language(self) -> Language {
        match self {
            Self::Rust => tree_sitter_rust::LANGUAGE.into(),
            Self::TypeScript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
            Self::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
            Self::Python => tree_sitter_python::LANGUAGE.into(),
        }
    }
}

#[derive(Debug, Clone)]
struct CallTarget {
    name: String,
    qualifier: Option<String>,
}

#[derive(Debug, Clone)]
struct RefTarget {
    name: String,
    qualifier: Option<String>,
}

#[derive(Debug, Clone)]
struct SymbolDef {
    id: String,
    name: String,
    kind: String,
    path: String,
    start_line: u32,
    end_line: u32,
    name_line_0: u32,
    name_col_0: u32,
    parent_name: Option<String>,
    calls: Vec<CallTarget>,
    refs: Vec<RefTarget>,
}

#[derive(Debug, Clone)]
enum EdgeRelation {
    Calls,
    CalledBy,
    References,
}

impl EdgeRelation {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Calls => "calls",
            Self::CalledBy => "called_by",
            Self::References => "references",
        }
    }

    fn sort_rank(&self) -> u8 {
        match self {
            Self::Calls => 0,
            Self::CalledBy => 1,
            Self::References => 2,
        }
    }
}

/// Build a `BranchGraph` for `(target_rel_path, symbol_name)` using Tree-sitter across the workspace.
pub fn build_treesitter_branch(
    workspace_root: &Path,
    target_rel_path: &str,
    symbol_name: &str,
    depth: u32,
) -> BranchGraph {
    let clamped_depth = depth.clamp(1, 2);
    let norm_target = normalize_rel(workspace_root, target_rel_path);
    let files = collect_workspace_files(workspace_root, &norm_target);

    let mut symbols: Vec<SymbolDef> = Vec::new();
    for (rel_path, abs_path) in files {
        let Some(lang) = SourceLang::from_path(&rel_path) else {
            continue;
        };
        let Ok(content) = fs::read_to_string(&abs_path) else {
            continue;
        };
        let mut extracted = extract_file_symbols(&rel_path, &content, lang);
        symbols.append(&mut extracted);
    }

    build_graph_from_symbols(&symbols, &norm_target, symbol_name, clamped_depth)
}

/// Find the 0-indexed `(line, character)` of `symbol_name`'s definition identifier in `content`.
/// Used by the LSP client to position `prepareCallHierarchy` and `references` requests accurately.
pub fn find_symbol_position(rel_path: &str, content: &str, symbol_name: &str) -> Option<(u32, u32)> {
    let (tail, qualifier) = split_qualified_name(symbol_name);
    if let Some(lang) = SourceLang::from_path(rel_path) {
        let syms = extract_file_symbols(rel_path, content, lang);
        if let Some(q) = qualifier {
            if let Some(sym) = syms
                .iter()
                .find(|s| s.name == tail && s.parent_name.as_deref() == Some(q))
            {
                return Some((sym.name_line_0, sym.name_col_0));
            }
        }
        if let Some(sym) = syms.iter().find(|s| s.name == tail) {
            return Some((sym.name_line_0, sym.name_col_0));
        }
    }

    // Fallback word-boundary scan for languages not parsed by Tree-sitter (e.g. Go, C/C++)
    find_identifier_in_text(content, tail)
}

/// Find the enclosing symbol `(label, kind, start_line, end_line)` at a 1-indexed line number.
pub fn find_enclosing_symbol(
    rel_path: &str,
    content: &str,
    line_1_based: u32,
) -> Option<(String, String, u32, u32)> {
    let lang = SourceLang::from_path(rel_path)?;
    let syms = extract_file_symbols(rel_path, content, lang);
    syms.into_iter()
        .filter(|s| s.start_line <= line_1_based && line_1_based <= s.end_line)
        .min_by_key(|s| s.end_line.saturating_sub(s.start_line))
        .map(|s| (s.name, s.kind, s.start_line, s.end_line))
}

fn find_identifier_in_text(content: &str, ident: &str) -> Option<(u32, u32)> {
    if ident.is_empty() {
        return None;
    }
    for (line_idx, line) in content.lines().enumerate() {
        let mut search_from = 0;
        while let Some(pos) = line[search_from..].find(ident) {
            let abs_pos = search_from + pos;
            let before_ok = abs_pos == 0
                || !is_ident_char(line[..abs_pos].chars().next_back().unwrap_or(' '));
            let after_idx = abs_pos + ident.len();
            let after_ok = after_idx >= line.len()
                || !is_ident_char(line[after_idx..].chars().next().unwrap_or(' '));
            if before_ok && after_ok {
                let col_utf16 = line[..abs_pos].encode_utf16().count() as u32;
                return Some((line_idx as u32, col_utf16));
            }
            search_from = abs_pos + ident.len();
        }
    }
    None
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn normalize_rel(workspace_root: &Path, raw_path: &str) -> String {
    let p = Path::new(raw_path);
    if p.is_absolute() {
        let clean = p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let clean_root = workspace_root
            .canonicalize()
            .unwrap_or_else(|_| workspace_root.to_path_buf());
        if let Ok(rel) = clean.strip_prefix(&clean_root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    raw_path
        .trim_start_matches("./")
        .replace('\\', "/")
}

fn collect_workspace_files(workspace_root: &Path, norm_target: &str) -> Vec<(String, std::path::PathBuf)> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();

    // Always include target file first if it exists on disk
    let target_abs = {
        let candidate = Path::new(norm_target);
        if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            workspace_root.join(candidate)
        }
    };
    if target_abs.is_file() && SourceLang::from_path(norm_target).is_some() {
        if let Ok(meta) = fs::metadata(&target_abs) {
            if meta.len() <= MAX_FILE_BYTES {
                seen.insert(norm_target.to_string());
                result.push((norm_target.to_string(), target_abs));
            }
        }
    }

    if !workspace_root.is_dir() {
        return result;
    }

    let clean_root = workspace_root
        .canonicalize()
        .unwrap_or_else(|_| workspace_root.to_path_buf());
    let mut queue = VecDeque::new();
    queue.push_back(clean_root.clone());

    while let Some(dir) = queue.pop_front() {
        if result.len() >= MAX_WORKSPACE_FILES {
            break;
        }
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut sorted_entries: Vec<_> = entries.flatten().collect();
        sorted_entries.sort_by_key(|e| e.file_name());

        for entry in sorted_entries {
            if result.len() >= MAX_WORKSPACE_FILES {
                break;
            }
            let path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();

            if path.is_dir() {
                if IGNORED_DIRS.contains(&name.as_ref()) || name.starts_with('.') {
                    continue;
                }
                queue.push_back(path);
            } else if path.is_file() {
                let rel = match path.strip_prefix(&clean_root) {
                    Ok(r) => r.to_string_lossy().replace('\\', "/"),
                    Err(_) => continue,
                };
                if SourceLang::from_path(&rel).is_none() || seen.contains(&rel) {
                    continue;
                }
                if let Ok(meta) = entry.metadata() {
                    if meta.len() > MAX_FILE_BYTES {
                        continue;
                    }
                }
                seen.insert(rel.clone());
                result.push((rel, path));
            }
        }
    }

    result
}

fn extract_file_symbols(rel_path: &str, content: &str, lang: SourceLang) -> Vec<SymbolDef> {
    let mut parser = Parser::new();
    if parser.set_language(&lang.ts_language()).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(content, None) else {
        return Vec::new();
    };

    let mut ctx = ExtractCtx {
        rel_path,
        src: content.as_bytes(),
        lang,
        symbols: Vec::new(),
    };
    ctx.visit(tree.root_node(), None, None, true);
    ctx.symbols
}

struct ExtractCtx<'a> {
    rel_path: &'a str,
    src: &'a [u8],
    lang: SourceLang,
    symbols: Vec<SymbolDef>,
}

impl<'a> ExtractCtx<'a> {
    fn text(&self, node: Node<'_>) -> String {
        node.utf8_text(self.src).unwrap_or("").to_string()
    }

    fn push_symbol(
        &mut self,
        name: String,
        kind: &str,
        span_node: Node<'_>,
        name_node: Node<'_>,
        parent_name: Option<String>,
    ) -> usize {
        let start_line = span_node.start_position().row as u32 + 1;
        let end_line = (span_node.end_position().row as u32 + 1).max(start_line);
        let name_pos = name_node.start_position();
        let id = format!("{}::{}:{}", self.rel_path, name, start_line);
        let idx = self.symbols.len();
        self.symbols.push(SymbolDef {
            id,
            name,
            kind: kind.to_string(),
            path: self.rel_path.to_string(),
            start_line,
            end_line,
            name_line_0: name_pos.row as u32,
            name_col_0: name_pos.column as u32,
            parent_name,
            calls: Vec::new(),
            refs: Vec::new(),
        });
        idx
    }

    fn visit(
        &mut self,
        node: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
        at_module_scope: bool,
    ) {
        match self.lang {
            SourceLang::Rust => self.visit_rust(node, enclosing_sym, enclosing_type),
            SourceLang::TypeScript | SourceLang::Tsx => {
                self.visit_ts(node, enclosing_sym, enclosing_type, at_module_scope)
            }
            SourceLang::Python => {
                self.visit_python(node, enclosing_sym, enclosing_type, at_module_scope)
            }
        }
    }

    fn visit_children(
        &mut self,
        node: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
        at_module_scope: bool,
    ) {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            self.visit(child, enclosing_sym, enclosing_type, at_module_scope);
        }
    }

    fn visit_rust(
        &mut self,
        node: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
    ) {
        match node.kind() {
            "impl_item" => {
                let type_name = node
                    .child_by_field_name("type")
                    .and_then(|n| extract_rust_type_name(n, self.src));
                // Record reference to implemented type/trait if inside a symbol, or just traverse body
                let type_ref = type_name.as_deref().or(enclosing_type);
                self.visit_children(node, enclosing_sym, type_ref, false);
            }
            "trait_item" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(
                        name.clone(),
                        "trait",
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    if let Some(body) = node.child_by_field_name("body") {
                        self.visit_children(body, Some(idx), Some(&name), false);
                    }
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "struct_item" | "enum_item" | "type_item" | "macro_definition" => {
                let kind = match node.kind() {
                    "struct_item" => "struct",
                    "enum_item" => "enum",
                    "type_item" => "type",
                    "macro_definition" => "macro",
                    _ => "symbol",
                };
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(name, kind, node, name_node, None);
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "const_item" | "static_item" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(
                        name,
                        "constant",
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "function_item" | "function_signature_item" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let kind = if enclosing_type.is_some() {
                        "method"
                    } else {
                        "function"
                    };
                    let idx = self.push_symbol(
                        name,
                        kind,
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "call_expression" => {
                if let (Some(sym_idx), Some(func_node)) =
                    (enclosing_sym, node.child_by_field_name("function"))
                {
                    if let Some(target) = extract_rust_callee(func_node, self.src, enclosing_type) {
                        self.symbols[sym_idx].calls.push(target);
                    }
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    self.visit(args, enclosing_sym, enclosing_type, false);
                }
                // Also visit receiver in field_expression (e.g., `foo().bar()`)
                if let Some(func_node) = node.child_by_field_name("function") {
                    if func_node.kind() == "field_expression" {
                        if let Some(recv) = func_node.child_by_field_name("value") {
                            self.visit(recv, enclosing_sym, enclosing_type, false);
                        }
                    }
                }
            }
            "macro_invocation" => {
                if let (Some(sym_idx), Some(mac_node)) =
                    (enclosing_sym, node.child_by_field_name("macro"))
                {
                    if let Some(target) = extract_rust_callee(mac_node, self.src, enclosing_type) {
                        self.symbols[sym_idx].calls.push(target);
                    }
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "struct_expression" => {
                if let (Some(sym_idx), Some(name_node)) =
                    (enclosing_sym, node.child_by_field_name("name"))
                {
                    if let Some((name, qualifier)) = extract_rust_scoped_parts(name_node, self.src) {
                        self.symbols[sym_idx].refs.push(RefTarget { name, qualifier });
                    }
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "type_identifier" | "identifier" => {
                if let Some(sym_idx) = enclosing_sym {
                    let name = self.text(node);
                    // Avoid recording the symbol's own declaration identifier
                    if name != self.symbols[sym_idx].name && !is_common_keyword(&name) {
                        self.symbols[sym_idx].refs.push(RefTarget {
                            name,
                            qualifier: None,
                        });
                    }
                }
            }
            "scoped_identifier" | "scoped_type_identifier" => {
                if let Some(sym_idx) = enclosing_sym {
                    if let Some((name, qualifier)) = extract_rust_scoped_parts(node, self.src) {
                        if !is_common_keyword(&name) {
                            self.symbols[sym_idx].refs.push(RefTarget { name, qualifier });
                        }
                    }
                }
            }
            _ => {
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
        }
    }

    fn visit_ts(
        &mut self,
        node: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
        at_module_scope: bool,
    ) {
        match node.kind() {
            "program" | "export_statement" | "statement_block" => {
                let next_module_scope = node.kind() != "statement_block" && at_module_scope;
                self.visit_children(node, enclosing_sym, enclosing_type, next_module_scope);
            }
            "class_declaration" | "abstract_class_declaration" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(name.clone(), "class", node, name_node, None);
                    self.visit_children(node, Some(idx), Some(&name), false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "interface_declaration" | "type_alias_declaration" | "enum_declaration" => {
                let kind = match node.kind() {
                    "interface_declaration" => "interface",
                    "type_alias_declaration" => "type",
                    "enum_declaration" => "enum",
                    _ => "symbol",
                };
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(name, kind, node, name_node, None);
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "function_declaration" | "generator_function_declaration" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(
                        name,
                        "function",
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "method_definition" | "method_signature" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(
                        name,
                        "method",
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "lexical_declaration" | "variable_declaration" => {
                let is_const = self.text(node).trim_start().starts_with("const ");
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    if child.kind() == "variable_declarator" {
                        self.visit_ts_declarator(
                            child,
                            node,
                            enclosing_sym,
                            enclosing_type,
                            at_module_scope && is_const,
                        );
                    } else {
                        self.visit(child, enclosing_sym, enclosing_type, false);
                    }
                }
            }
            "call_expression" => {
                if let (Some(sym_idx), Some(func_node)) =
                    (enclosing_sym, node.child_by_field_name("function"))
                {
                    if let Some(target) = extract_ts_callee(func_node, self.src, enclosing_type) {
                        self.symbols[sym_idx].calls.push(target);
                    }
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    self.visit(args, enclosing_sym, enclosing_type, false);
                }
                if let Some(func_node) = node.child_by_field_name("function") {
                    if func_node.kind() == "member_expression" {
                        if let Some(obj) = func_node.child_by_field_name("object") {
                            self.visit(obj, enclosing_sym, enclosing_type, false);
                        }
                    }
                }
            }
            "new_expression" => {
                if let (Some(sym_idx), Some(ctor_node)) =
                    (enclosing_sym, node.child_by_field_name("constructor"))
                {
                    if let Some(target) = extract_ts_callee(ctor_node, self.src, enclosing_type) {
                        self.symbols[sym_idx].calls.push(target);
                    }
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    self.visit(args, enclosing_sym, enclosing_type, false);
                }
            }
            "type_identifier" | "identifier" => {
                if let Some(sym_idx) = enclosing_sym {
                    let name = self.text(node);
                    if name != self.symbols[sym_idx].name && !is_common_keyword(&name) {
                        self.symbols[sym_idx].refs.push(RefTarget {
                            name,
                            qualifier: None,
                        });
                    }
                }
            }
            _ => {
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
        }
    }

    fn visit_ts_declarator(
        &mut self,
        declarator: Node<'_>,
        decl_span: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
        allow_const: bool,
    ) {
        let Some(name_node) = declarator.child_by_field_name("name") else {
            self.visit_children(declarator, enclosing_sym, enclosing_type, false);
            return;
        };
        let value_node = declarator.child_by_field_name("value");
        let is_func_value = value_node.is_some_and(|v| {
            matches!(
                v.kind(),
                "arrow_function" | "function_expression" | "function" | "generator_function"
            )
        });

        if name_node.kind() == "identifier" && (is_func_value || allow_const) {
            let name = self.text(name_node);
            let kind = if is_func_value { "function" } else { "constant" };
            let idx = self.push_symbol(
                name,
                kind,
                decl_span,
                name_node,
                enclosing_type.map(str::to_string),
            );
            if let Some(val) = value_node {
                self.visit(val, Some(idx), enclosing_type, false);
            }
        } else if let Some(val) = value_node {
            self.visit(val, enclosing_sym, enclosing_type, false);
        }
    }

    fn visit_python(
        &mut self,
        node: Node<'_>,
        enclosing_sym: Option<usize>,
        enclosing_type: Option<&str>,
        at_module_scope: bool,
    ) {
        match node.kind() {
            "module" => {
                self.visit_children(node, enclosing_sym, enclosing_type, true);
            }
            "decorated_definition" => {
                self.visit_children(node, enclosing_sym, enclosing_type, at_module_scope);
            }
            "class_definition" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let idx = self.push_symbol(name.clone(), "class", node, name_node, None);
                    if let Some(bases) = node.child_by_field_name("superclasses") {
                        self.visit(bases, Some(idx), Some(&name), false);
                    }
                    if let Some(body) = node.child_by_field_name("body") {
                        self.visit_children(body, Some(idx), Some(&name), false);
                    }
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "function_definition" => {
                if let Some(name_node) = node.child_by_field_name("name") {
                    let name = self.text(name_node);
                    let kind = if enclosing_type.is_some() {
                        "method"
                    } else {
                        "function"
                    };
                    let idx = self.push_symbol(
                        name,
                        kind,
                        node,
                        name_node,
                        enclosing_type.map(str::to_string),
                    );
                    self.visit_children(node, Some(idx), enclosing_type, false);
                    return;
                }
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
            "expression_statement" if at_module_scope => {
                let mut cursor = node.walk();
                for child in node.children(&mut cursor) {
                    if child.kind() == "assignment" {
                        if let Some(left) = child.child_by_field_name("left") {
                            if left.kind() == "identifier" {
                                let name = self.text(left);
                                let idx = self.push_symbol(name, "constant", child, left, None);
                                if let Some(right) = child.child_by_field_name("right") {
                                    self.visit(right, Some(idx), None, false);
                                }
                                continue;
                            }
                        }
                    }
                    self.visit(child, enclosing_sym, enclosing_type, false);
                }
            }
            "call" => {
                if let (Some(sym_idx), Some(func_node)) =
                    (enclosing_sym, node.child_by_field_name("function"))
                {
                    if let Some(target) = extract_py_callee(func_node, self.src, enclosing_type) {
                        self.symbols[sym_idx].calls.push(target);
                    }
                }
                if let Some(args) = node.child_by_field_name("arguments") {
                    self.visit(args, enclosing_sym, enclosing_type, false);
                }
                if let Some(func_node) = node.child_by_field_name("function") {
                    if func_node.kind() == "attribute" {
                        if let Some(obj) = func_node.child_by_field_name("object") {
                            self.visit(obj, enclosing_sym, enclosing_type, false);
                        }
                    }
                }
            }
            "identifier" => {
                if let Some(sym_idx) = enclosing_sym {
                    let name = self.text(node);
                    if name != self.symbols[sym_idx].name && !is_common_keyword(&name) {
                        self.symbols[sym_idx].refs.push(RefTarget {
                            name,
                            qualifier: None,
                        });
                    }
                }
            }
            _ => {
                self.visit_children(node, enclosing_sym, enclosing_type, false);
            }
        }
    }
}

fn extract_rust_type_name(node: Node<'_>, src: &[u8]) -> Option<String> {
    match node.kind() {
        "type_identifier" => node.utf8_text(src).ok().map(str::to_string),
        "generic_type" => node
            .child_by_field_name("type")
            .and_then(|n| extract_rust_type_name(n, src)),
        "scoped_type_identifier" => node
            .child_by_field_name("name")
            .and_then(|n| n.utf8_text(src).ok().map(str::to_string)),
        _ => None,
    }
}

fn extract_rust_scoped_parts(node: Node<'_>, src: &[u8]) -> Option<(String, Option<String>)> {
    match node.kind() {
        "identifier" | "type_identifier" => {
            let name = node.utf8_text(src).ok()?.to_string();
            Some((name, None))
        }
        "scoped_identifier" | "scoped_type_identifier" => {
            let name = node.child_by_field_name("name")?.utf8_text(src).ok()?.to_string();
            let path = node.child_by_field_name("path").and_then(|p| {
                if p.kind() == "scoped_identifier" || p.kind() == "scoped_type_identifier" {
                    p.child_by_field_name("name")
                        .and_then(|n| n.utf8_text(src).ok().map(str::to_string))
                } else {
                    p.utf8_text(src).ok().map(str::to_string)
                }
            });
            Some((name, path))
        }
        _ => None,
    }
}

fn extract_rust_callee(
    node: Node<'_>,
    src: &[u8],
    enclosing_type: Option<&str>,
) -> Option<CallTarget> {
    match node.kind() {
        "identifier" => Some(CallTarget {
            name: node.utf8_text(src).ok()?.to_string(),
            qualifier: None,
        }),
        "scoped_identifier" => {
            let (name, qualifier) = extract_rust_scoped_parts(node, src)?;
            let qualifier = match qualifier.as_deref() {
                Some("Self") => enclosing_type.map(str::to_string),
                _ => qualifier,
            };
            Some(CallTarget { name, qualifier })
        }
        "field_expression" => {
            let field = node.child_by_field_name("field")?.utf8_text(src).ok()?.to_string();
            let recv_text = node
                .child_by_field_name("value")
                .and_then(|v| v.utf8_text(src).ok());
            let qualifier = if recv_text == Some("self") {
                enclosing_type.map(str::to_string)
            } else {
                None
            };
            Some(CallTarget {
                name: field,
                qualifier,
            })
        }
        "generic_function" => {
            let inner = node.child_by_field_name("function")?;
            extract_rust_callee(inner, src, enclosing_type)
        }
        _ => None,
    }
}

fn extract_ts_callee(
    node: Node<'_>,
    src: &[u8],
    enclosing_type: Option<&str>,
) -> Option<CallTarget> {
    match node.kind() {
        "identifier" => Some(CallTarget {
            name: node.utf8_text(src).ok()?.to_string(),
            qualifier: None,
        }),
        "member_expression" => {
            let prop = node
                .child_by_field_name("property")?
                .utf8_text(src)
                .ok()?
                .to_string();
            let obj_node = node.child_by_field_name("object");
            let qualifier = obj_node.and_then(|o| match o.kind() {
                "this" => enclosing_type.map(str::to_string),
                "identifier" => o.utf8_text(src).ok().map(str::to_string),
                _ => None,
            });
            Some(CallTarget {
                name: prop,
                qualifier,
            })
        }
        _ => None,
    }
}

fn extract_py_callee(
    node: Node<'_>,
    src: &[u8],
    enclosing_type: Option<&str>,
) -> Option<CallTarget> {
    match node.kind() {
        "identifier" => Some(CallTarget {
            name: node.utf8_text(src).ok()?.to_string(),
            qualifier: None,
        }),
        "attribute" => {
            let attr = node
                .child_by_field_name("attribute")?
                .utf8_text(src)
                .ok()?
                .to_string();
            let obj_node = node.child_by_field_name("object");
            let qualifier = obj_node.and_then(|o| {
                if o.kind() == "identifier" {
                    let txt = o.utf8_text(src).ok()?;
                    if txt == "self" || txt == "cls" {
                        enclosing_type.map(str::to_string)
                    } else {
                        Some(txt.to_string())
                    }
                } else {
                    None
                }
            });
            Some(CallTarget {
                name: attr,
                qualifier,
            })
        }
        _ => None,
    }
}

fn is_common_keyword(name: &str) -> bool {
    matches!(
        name,
        "self"
            | "Self"
            | "this"
            | "super"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "true"
            | "false"
            | "null"
            | "undefined"
            | "String"
            | "Vec"
            | "Option"
            | "Result"
            | "Box"
            | "Arc"
            | "Rc"
            | "bool"
            | "usize"
            | "isize"
            | "u8"
            | "u16"
            | "u32"
            | "u64"
            | "i8"
            | "i16"
            | "i32"
            | "i64"
            | "f32"
            | "f64"
            | "str"
            | "number"
            | "string"
            | "boolean"
            | "void"
            | "any"
            | "unknown"
            | "Promise"
            | "int"
            | "float"
            | "dict"
            | "list"
            | "set"
            | "tuple"
            | "print"
            | "len"
    )
}

fn split_qualified_name(symbol_name: &str) -> (&str, Option<&str>) {
    if let Some((q, tail)) = symbol_name.rsplit_once("::") {
        let q_tail = q.rsplit_once("::").map(|(_, last)| last).unwrap_or(q);
        (tail, Some(q_tail))
    } else if let Some((q, tail)) = symbol_name.rsplit_once('.') {
        let q_tail = q.rsplit_once('.').map(|(_, last)| last).unwrap_or(q);
        (tail, Some(q_tail))
    } else {
        (symbol_name, None)
    }
}

fn build_graph_from_symbols(
    symbols: &[SymbolDef],
    target_rel_path: &str,
    symbol_name: &str,
    depth: u32,
) -> BranchGraph {
    let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, sym) in symbols.iter().enumerate() {
        by_name.entry(sym.name.as_str()).or_default().push(idx);
    }

    // Resolve root symbol
    let root_opt = locate_root_symbol(symbols, &by_name, target_rel_path, symbol_name);

    // Precompute resolved outgoing & incoming edges across the symbol table
    let mut outgoing: Vec<Vec<(usize, EdgeRelation)>> = vec![Vec::new(); symbols.len()];
    let mut incoming: Vec<Vec<(usize, EdgeRelation)>> = vec![Vec::new(); symbols.len()];

    // Also track callers/referrers targeting an unresolved synthetic root name
    let (root_tail, _) = split_qualified_name(symbol_name);
    let mut synthetic_incoming: Vec<(usize, EdgeRelation)> = Vec::new();

    for (src_idx, sym) in symbols.iter().enumerate() {
        let mut called_targets: HashSet<usize> = HashSet::new();

        for call in &sym.calls {
            let resolved = resolve_target(symbols, &by_name, src_idx, &call.name, call.qualifier.as_deref());
            if resolved.is_empty() && root_opt.is_none() && call.name == root_tail {
                synthetic_incoming.push((src_idx, EdgeRelation::CalledBy));
            }
            for dst_idx in resolved {
                if dst_idx == src_idx || !called_targets.insert(dst_idx) {
                    continue;
                }
                outgoing[src_idx].push((dst_idx, EdgeRelation::Calls));
                incoming[dst_idx].push((src_idx, EdgeRelation::CalledBy));
            }
        }

        let mut ref_targets: HashSet<usize> = HashSet::new();
        for rf in &sym.refs {
            let resolved = resolve_target(symbols, &by_name, src_idx, &rf.name, rf.qualifier.as_deref());
            if resolved.is_empty()
                && root_opt.is_none()
                && rf.name == root_tail
                && !synthetic_incoming.iter().any(|(i, _)| *i == src_idx)
            {
                synthetic_incoming.push((src_idx, EdgeRelation::References));
            }
            for dst_idx in resolved {
                if dst_idx == src_idx
                    || called_targets.contains(&dst_idx)
                    || !ref_targets.insert(dst_idx)
                {
                    continue;
                }
                outgoing[src_idx].push((dst_idx, EdgeRelation::References));
                incoming[dst_idx].push((src_idx, EdgeRelation::References));
            }
        }
    }

    // Sort adjacency lists deterministically
    for adj in outgoing.iter_mut().chain(incoming.iter_mut()) {
        adj.sort_by(|(idx_a, rel_a), (idx_b, rel_b)| {
            rel_a
                .sort_rank()
                .cmp(&rel_b.sort_rank())
                .then_with(|| symbols[*idx_a].path.cmp(&symbols[*idx_b].path))
                .then_with(|| symbols[*idx_a].start_line.cmp(&symbols[*idx_b].start_line))
                .then_with(|| symbols[*idx_a].name.cmp(&symbols[*idx_b].name))
        });
    }

    let mut nodes: Vec<BranchNode> = Vec::new();
    let mut edges: Vec<BranchEdge> = Vec::new();
    let mut added_nodes: HashMap<usize, String> = HashMap::new();
    let mut edge_keys: HashSet<(String, String, String)> = HashSet::new();

    if let Some(root_idx) = root_opt {
        let root_sym = &symbols[root_idx];
        let root_node = symbol_to_node(root_sym, true);
        let root_id = root_node.id.clone();
        nodes.push(root_node);
        added_nodes.insert(root_idx, root_id.clone());

        let mut queue: VecDeque<(usize, u32)> = VecDeque::new();
        queue.push_back((root_idx, 0));

        while let Some((curr_idx, hop)) = queue.pop_front() {
            if hop >= depth {
                continue;
            }
            let curr_id = added_nodes[&curr_idx].clone();

            // Interleave outgoing and incoming so depth-1 shows both callers and callees before hitting node cap
            let mut neighbors: Vec<(usize, &EdgeRelation, bool)> = Vec::new();
            for (dst_idx, rel) in &outgoing[curr_idx] {
                neighbors.push((*dst_idx, rel, true));
            }
            for (src_idx, rel) in &incoming[curr_idx] {
                neighbors.push((*src_idx, rel, false));
            }

            for (nbr_idx, rel, is_outgoing) in neighbors {
                let nbr_id = if let Some(existing_id) = added_nodes.get(&nbr_idx) {
                    existing_id.clone()
                } else {
                    if nodes.len() >= MAX_GRAPH_NODES {
                        continue;
                    }
                    let node = symbol_to_node(&symbols[nbr_idx], false);
                    let id = node.id.clone();
                    nodes.push(node);
                    added_nodes.insert(nbr_idx, id.clone());
                    queue.push_back((nbr_idx, hop + 1));
                    id
                };

                let (edge_src, edge_dst) = if is_outgoing {
                    (curr_id.clone(), nbr_id)
                } else {
                    (nbr_id, curr_id.clone())
                };
                push_unique_edge(&mut edges, &mut edge_keys, edge_src, edge_dst, rel.as_str());
            }
        }

        BranchGraph {
            root_symbol: symbol_name.to_string(),
            path: root_sym.path.clone(),
            depth,
            source: "tree-sitter".to_string(),
            nodes,
            edges,
        }
    } else {
        // Synthetic root node when symbol definition isn't found
        let root_id = format!("{target_rel_path}::{symbol_name}:1");
        nodes.push(BranchNode {
            id: root_id.clone(),
            label: symbol_name.to_string(),
            kind: "symbol".to_string(),
            path: target_rel_path.to_string(),
            start_line: 1,
            end_line: 1,
            is_root: true,
            node_type: None,
            arch_status: None,
        });

        synthetic_incoming.sort_by(|(a, ra), (b, rb)| {
            ra.sort_rank()
                .cmp(&rb.sort_rank())
                .then_with(|| symbols[*a].path.cmp(&symbols[*b].path))
                .then_with(|| symbols[*a].start_line.cmp(&symbols[*b].start_line))
        });

        let mut queue: VecDeque<(usize, u32)> = VecDeque::new();
        for (caller_idx, rel) in synthetic_incoming {
            if nodes.len() >= MAX_GRAPH_NODES {
                break;
            }
            let caller_id = if let Some(id) = added_nodes.get(&caller_idx) {
                id.clone()
            } else {
                let node = symbol_to_node(&symbols[caller_idx], false);
                let id = node.id.clone();
                nodes.push(node);
                added_nodes.insert(caller_idx, id.clone());
                queue.push_back((caller_idx, 1));
                id
            };
            push_unique_edge(&mut edges, &mut edge_keys, caller_id, root_id.clone(), rel.as_str());
        }

        while let Some((curr_idx, hop)) = queue.pop_front() {
            if hop >= depth {
                continue;
            }
            let curr_id = added_nodes[&curr_idx].clone();
            for (src_idx, rel) in &incoming[curr_idx] {
                let nbr_id = if let Some(id) = added_nodes.get(src_idx) {
                    id.clone()
                } else {
                    if nodes.len() >= MAX_GRAPH_NODES {
                        continue;
                    }
                    let node = symbol_to_node(&symbols[*src_idx], false);
                    let id = node.id.clone();
                    nodes.push(node);
                    added_nodes.insert(*src_idx, id.clone());
                    queue.push_back((*src_idx, hop + 1));
                    id
                };
                push_unique_edge(&mut edges, &mut edge_keys, nbr_id, curr_id.clone(), rel.as_str());
            }
        }

        BranchGraph {
            root_symbol: symbol_name.to_string(),
            path: target_rel_path.to_string(),
            depth,
            source: "tree-sitter".to_string(),
            nodes,
            edges,
        }
    }
}

fn locate_root_symbol(
    symbols: &[SymbolDef],
    by_name: &HashMap<&str, Vec<usize>>,
    target_rel_path: &str,
    symbol_name: &str,
) -> Option<usize> {
    let (tail, qualifier) = split_qualified_name(symbol_name);
    let candidates = by_name.get(tail)?;

    // 1. Exact path + qualifier match
    if let Some(q) = qualifier {
        if let Some(&idx) = candidates.iter().find(|&&i| {
            symbols[i].path == target_rel_path && symbols[i].parent_name.as_deref() == Some(q)
        }) {
            return Some(idx);
        }
    }

    // 2. Exact path match
    if let Some(&idx) = candidates.iter().find(|&&i| symbols[i].path == target_rel_path) {
        return Some(idx);
    }

    // 3. Workspace-wide qualifier match
    if let Some(q) = qualifier {
        if let Some(&idx) = candidates
            .iter()
            .find(|&&i| symbols[i].parent_name.as_deref() == Some(q))
        {
            return Some(idx);
        }
    }

    // 4. Workspace-wide match (prefer non-constant definitions)
    candidates
        .iter()
        .copied()
        .min_by_key(|&i| kind_priority(&symbols[i].kind))
}

fn kind_priority(kind: &str) -> u8 {
    match kind {
        "function" | "method" => 0,
        "struct" | "class" | "interface" | "trait" | "enum" => 1,
        "type" | "macro" => 2,
        _ => 3,
    }
}

fn resolve_target(
    symbols: &[SymbolDef],
    by_name: &HashMap<&str, Vec<usize>>,
    src_idx: usize,
    target_name: &str,
    qualifier: Option<&str>,
) -> Vec<usize> {
    let Some(candidates) = by_name.get(target_name) else {
        return Vec::new();
    };
    let src_sym = &symbols[src_idx];

    // If qualifier is present, match parent_name or module file stem (e.g. `lsp::try_lsp_branch`)
    if let Some(q) = qualifier {
        let matched: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&i| {
                symbols[i].parent_name.as_deref() == Some(q)
                    || file_stem_matches(&symbols[i].path, q)
            })
            .collect();
        if !matched.is_empty() {
            return matched;
        }
    }

    // Prefer same-file symbol definitions
    let same_file: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&i| symbols[i].path == src_sym.path && i != src_idx)
        .collect();
    if !same_file.is_empty() {
        return same_file;
    }

    // If unique in workspace or low ambiguity, link across files; skip highly ambiguous unqualified names
    if candidates.len() <= 3 {
        candidates.clone()
    } else {
        Vec::new()
    }
}

fn file_stem_matches(rel_path: &str, qualifier: &str) -> bool {
    let stem = Path::new(rel_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    stem == qualifier
}

fn symbol_to_node(sym: &SymbolDef, is_root: bool) -> BranchNode {
    BranchNode {
        id: sym.id.clone(),
        label: sym.name.clone(),
        kind: sym.kind.clone(),
        path: sym.path.clone(),
        start_line: sym.start_line,
        end_line: sym.end_line,
        is_root,
        node_type: None,
        arch_status: None,
    }
}

fn push_unique_edge(
    edges: &mut Vec<BranchEdge>,
    seen: &mut HashSet<(String, String, String)>,
    source: String,
    target: String,
    relation: &str,
) {
    if source == target {
        return;
    }
    let key = (source.clone(), target.clone(), relation.to_string());
    if seen.insert(key) {
        let id = format!("{source}-[{relation}]->{target}");
        edges.push(BranchEdge {
            id,
            source,
            target,
            relation: relation.to_string(),
        });
    }
}
