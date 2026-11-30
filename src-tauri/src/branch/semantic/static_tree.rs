//! Phase 1 — static L0 → L3 hierarchy (no LLM).
//!
//! Pipeline: utility collapse → dominator absorption (with chain merge) → side-effect split →
//! L2/L3 community clustering (Louvain + size constraints) → edge roll-up → heuristic labels.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::branch::treesitter::{WorkspaceSymbol, WorkspaceSymbolTable};
use crate::models::{
    SemanticEdge, SemanticGraph, SemanticLevel, SemanticNode, SemanticUtility, SymbolEvidence,
};

use super::heuristic;
use super::sha256_hex;

pub const GRAPH_VERSION: u32 = 1;
const CHAIN_MERGE_MAX_LINES: u32 = 30;
const UTILITY_MAX_LINES: u32 = 60;
const MAX_UNDERLYING_EDGES: usize = 32;
pub const GROUP_MIN: usize = 3;
pub const GROUP_MAX: usize = 7;
pub const MAX_L3: usize = 8;

#[derive(Debug, Clone)]
pub struct StaticParams {
    pub max_l1_lines: u32,
    pub utility_fan_in_threshold: u32,
    pub language: String,
}

impl Default for StaticParams {
    fn default() -> Self {
        Self {
            max_l1_lines: 150,
            utility_fan_in_threshold: 6,
            language: "ko".to_string(),
        }
    }
}

/// Side-effect boundary categories used for utility purity and L1 split decisions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Effect {
    FileIo,
    Git,
    Process,
    Network,
    State,
}

impl Effect {
    pub fn slug(self) -> &'static str {
        match self {
            Effect::FileIo => "fs",
            Effect::Git => "git",
            Effect::Process => "proc",
            Effect::Network => "net",
            Effect::State => "state",
        }
    }
}

const EFFECT_PATTERNS: &[(Effect, &[&str])] = &[
    (Effect::Git, &["\"git\"", "git2::", "'git'", "Command::new(\"git"]),
    (
        Effect::Network,
        &[
            "reqwest", "fetch(", "axios", "requests.", "urllib", "TcpStream", "http::",
            "XMLHttpRequest", "WebSocket",
        ],
    ),
    (
        Effect::Process,
        &["Command::new", "subprocess", "child_process", "spawn(", "execSync", "os.system"],
    ),
    (
        Effect::FileIo,
        &[
            "fs::", "File::", "read_to_string", "create_dir", "remove_file", "readFile",
            "writeFile", "open(", "shutil.", "Path(",
        ],
    ),
    (
        Effect::State,
        &[
            ".write().", ".lock()", "setStore(", "setState(", "localStorage", ".emit(",
            "invoke<", "self.state.",
        ],
    ),
];

pub fn detect_effects(body: &str) -> BTreeSet<Effect> {
    let mut out = BTreeSet::new();
    for (effect, pats) in EFFECT_PATTERNS {
        if pats.iter().any(|p| body.contains(p)) {
            out.insert(*effect);
        }
    }
    // Git commands via `Command::new` count as Git I/O, not generic process spawning.
    if out.contains(&Effect::Git) {
        out.remove(&Effect::Process);
    }
    out
}

fn is_behavior_kind(kind: &str) -> bool {
    matches!(kind, "function" | "method")
}

fn is_type_kind(kind: &str) -> bool {
    matches!(kind, "struct" | "enum" | "class" | "interface" | "trait")
}

fn line_count(sym: &WorkspaceSymbol) -> u32 {
    sym.end_line.saturating_sub(sym.start_line) + 1
}

pub fn evidence_of(sym: &WorkspaceSymbol) -> SymbolEvidence {
    SymbolEvidence {
        symbol_id: sym.id.clone(),
        symbol_name: match &sym.parent_name {
            Some(p) => format!("{p}.{}", sym.name),
            None => sym.name.clone(),
        },
        path: sym.path.clone(),
        start_line: sym.start_line,
        end_line: sym.end_line,
    }
}

/// Per-L1 facts kept alongside the graph for the summarizer and the Merkle cache.
#[derive(Debug, Clone, Default)]
pub struct L1Digest {
    pub root_name: String,
    pub member_keys: Vec<String>,
    pub signatures: Vec<String>,
    pub snippet: String,
    pub calls_out: Vec<String>,
    pub effects: Vec<String>,
    pub doc: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct StaticTree {
    pub graph: SemanticGraph,
    /// symbol key → sha256(normalized body)
    pub symbol_hashes: BTreeMap<String, String>,
    /// L1 id → digest
    pub digests: HashMap<String, L1Digest>,
}

impl Default for SemanticGraph {
    fn default() -> Self {
        Self {
            version: GRAPH_VERSION,
            scope: "workspace".to_string(),
            generated_at: String::new(),
            summarizer: "heuristic".to_string(),
            nodes: Vec::new(),
            edges: Vec::new(),
            utilities: Vec::new(),
            files_scanned: 0,
            truncated: false,
        }
    }
}

/// Merkle hash of an L1 from its members' `(key, body_hash)` pairs.
pub fn l1_hash<'a>(members: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut lines: Vec<String> = members
        .into_iter()
        .map(|(k, h)| format!("{k}:{h}"))
        .collect();
    lines.sort();
    sha256_hex(lines.join("\n").as_bytes())
}

pub fn summary_hash(node: &SemanticNode) -> String {
    sha256_hex(format!("{}\n{}", node.label, node.summary).as_bytes())
}

/// Merkle hash of an L2/L3 from its children's `(id, summary_hash)` and child-level edges.
pub fn parent_hash(node: &SemanticNode, graph: &SemanticGraph) -> String {
    let by_id: HashMap<&str, &SemanticNode> =
        graph.nodes.iter().map(|n| (n.id.as_str(), n)).collect();
    let children: HashSet<&str> = node.children_ids.iter().map(String::as_str).collect();
    let mut lines: Vec<String> = node
        .children_ids
        .iter()
        .filter_map(|cid| by_id.get(cid.as_str()))
        .map(|c| format!("n:{}:{}", c.id, summary_hash(c)))
        .collect();
    for e in &graph.edges {
        if children.contains(e.source.as_str()) && children.contains(e.target.as_str()) {
            lines.push(format!("e:{}->{}:{}", e.source, e.target, e.weight));
        }
    }
    lines.sort();
    sha256_hex(lines.join("\n").as_bytes())
}

/// Build the static Semantic Tree for `table` with heuristic labels and Merkle hashes.
pub fn build_static_tree(
    table: &WorkspaceSymbolTable,
    scope: &str,
    params: &StaticParams,
) -> StaticTree {
    let syms = &table.symbols;
    let n = syms.len();
    let lang = params.language.as_str();

    let effects: Vec<BTreeSet<Effect>> = syms.iter().map(|s| detect_effects(&s.body)).collect();
    let symbol_hashes: BTreeMap<String, String> = syms
        .iter()
        .map(|s| (s.key.clone(), sha256_hex(s.normalized_body.as_bytes())))
        .collect();

    let behavior: Vec<bool> = syms.iter().map(|s| is_behavior_kind(&s.kind)).collect();

    // ---- 1. L0 call graph over behavior symbols
    let mut callers: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    let mut callees: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for r in &table.relations {
        if r.relation == "calls" && behavior[r.source] && behavior[r.target] {
            callers[r.target].insert(r.source);
            callees[r.source].insert(r.target);
        }
    }

    // ---- 2. Utility collapse
    let threshold = params.utility_fan_in_threshold.max(2) as usize;
    let utility: Vec<bool> = (0..n)
        .map(|i| {
            behavior[i]
                && callers[i].len() >= threshold
                && effects[i].is_empty()
                && line_count(&syms[i]) <= UTILITY_MAX_LINES
        })
        .collect();
    let active = |i: usize| behavior[i] && !utility[i];
    let callers_a: Vec<Vec<usize>> = (0..n)
        .map(|i| callers[i].iter().copied().filter(|&c| active(c)).collect())
        .collect();
    let callees_a: Vec<Vec<usize>> = (0..n)
        .map(|i| callees[i].iter().copied().filter(|&c| active(c)).collect())
        .collect();

    // ---- 3. Dominator absorption (+ 1:1 chain merge)
    let mut parent: Vec<Option<usize>> = vec![None; n];
    for v in 0..n {
        if !active(v) || callers_a[v].len() != 1 {
            continue;
        }
        let u = callers_a[v][0];
        let chain_merge = callees_a[u].len() == 1
            && line_count(&syms[u]) < CHAIN_MERGE_MAX_LINES
            && line_count(&syms[v]) < CHAIN_MERGE_MAX_LINES;
        if !syms[v].is_public || chain_merge {
            parent[v] = Some(u);
        }
    }
    let mut owner: Vec<Option<usize>> = vec![None; n];
    for v in 0..n {
        if !active(v) {
            continue;
        }
        let mut path = vec![v];
        let mut seen: HashSet<usize> = HashSet::from([v]);
        let mut cur = v;
        let root = loop {
            if let Some(o) = owner[cur] {
                break o;
            }
            match parent[cur] {
                Some(p) if seen.insert(p) => {
                    path.push(p);
                    cur = p;
                }
                // Cycle or root: the current node owns itself.
                _ => break cur,
            }
        };
        for p in path {
            if owner[p].is_none() {
                owner[p] = Some(root);
            }
        }
        // Break cycles: a root must own itself.
        owner[root] = Some(root);
    }

    // Group members by owner root.
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for v in 0..n {
        if let Some(o) = owner[v] {
            groups.entry(o).or_default().push(v);
        }
    }

    // Attach type symbols to the group that references them most (or their own methods).
    let mut type_refs: HashMap<usize, HashMap<usize, u32>> = HashMap::new();
    for r in &table.relations {
        if r.relation == "references" && is_type_kind(&syms[r.target].kind) {
            if let Some(o) = owner[r.source] {
                *type_refs.entry(r.target).or_default().entry(o).or_insert(0) += 1;
            }
        }
    }
    let mut method_owner_of: HashMap<(&str, &str), usize> = HashMap::new();
    for m in 0..n {
        if let (Some(o), Some(parent)) = (owner[m], syms[m].parent_name.as_deref()) {
            method_owner_of.entry((syms[m].path.as_str(), parent)).or_insert(o);
        }
    }
    let mut file_type_groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for t in 0..n {
        if !is_type_kind(&syms[t].kind) {
            continue;
        }
        let method_owner = method_owner_of
            .get(&(syms[t].path.as_str(), syms[t].name.as_str()))
            .copied();
        let best = type_refs.get(&t).and_then(|m| {
            m.iter()
                .max_by(|a, b| {
                    a.1.cmp(b.1).then_with(|| {
                        let a_same = syms[*a.0].path == syms[t].path;
                        let b_same = syms[*b.0].path == syms[t].path;
                        a_same.cmp(&b_same).then_with(|| b.0.cmp(a.0))
                    })
                })
                .map(|(o, _)| *o)
        });
        match method_owner.or(best) {
            Some(o) => groups.entry(o).or_default().push(t),
            None => file_type_groups.entry(syms[t].path.clone()).or_default().push(t),
        }
    }

    // ---- 3b. Split oversized groups with mixed side-effect boundaries
    struct L1Group {
        root: usize,
        members: Vec<usize>,
        suffix: Option<String>,
        types_only: bool,
    }
    let primary_effect = |i: usize| effects[i].iter().next().copied();
    let mut l1_groups: Vec<L1Group> = Vec::new();
    for (root, mut members) in groups {
        members.sort_by_key(|&m| (m != root, syms[m].path.clone(), syms[m].start_line));
        let total: u32 = members.iter().map(|&m| line_count(&syms[m])).sum();
        let distinct: BTreeSet<Effect> = members
            .iter()
            .filter(|&&m| behavior[m])
            .filter_map(|&m| primary_effect(m))
            .collect();
        if total > params.max_l1_lines && distinct.len() >= 2 {
            let root_effect = primary_effect(root);
            let mut keep = Vec::new();
            let mut buckets: BTreeMap<Effect, Vec<usize>> = BTreeMap::new();
            for m in members {
                match primary_effect(m) {
                    Some(e) if behavior[m] && Some(e) != root_effect => {
                        buckets.entry(e).or_default().push(m)
                    }
                    _ => keep.push(m),
                }
            }
            l1_groups.push(L1Group { root, members: keep, suffix: None, types_only: false });
            for (e, ms) in buckets {
                let sub_root = ms[0];
                l1_groups.push(L1Group {
                    root: sub_root,
                    members: ms,
                    suffix: Some(e.slug().to_string()),
                    types_only: false,
                });
            }
        } else {
            l1_groups.push(L1Group { root, members, suffix: None, types_only: false });
        }
    }
    for (_, mut members) in file_type_groups {
        members.sort_by_key(|&m| syms[m].start_line);
        l1_groups.push(L1Group { root: members[0], members, suffix: None, types_only: true });
    }

    // Symbol → L1 index
    let mut sym_l1: Vec<Option<usize>> = vec![None; n];
    for (gi, g) in l1_groups.iter().enumerate() {
        for &m in &g.members {
            sym_l1[m] = Some(gi);
        }
    }

    // ---- Build L1 nodes
    let mut nodes: Vec<SemanticNode> = Vec::new();
    let mut digests: HashMap<String, L1Digest> = HashMap::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut l1_ids: Vec<String> = Vec::new();
    for g in &l1_groups {
        let root = &syms[g.root];
        let mut id = match (&g.suffix, g.types_only) {
            (Some(s), _) => format!("sem:l1:{}#{s}", root.key),
            (None, true) => format!("sem:l1:{}#types", root.path),
            (None, false) => format!("sem:l1:{}", root.key),
        };
        let mut k = 2;
        while !used_ids.insert(id.clone()) {
            id = format!("{id}~{k}");
            k += 1;
        }
        let member_keys: Vec<String> = g.members.iter().map(|&m| syms[m].key.clone()).collect();
        let content_hash = l1_hash(
            g.members
                .iter()
                .map(|&m| (syms[m].key.as_str(), symbol_hashes[&syms[m].key].as_str())),
        );
        let mut collapsed: BTreeSet<String> = BTreeSet::new();
        let mut calls_out: BTreeSet<String> = BTreeSet::new();
        let mut group_effects: BTreeSet<Effect> = BTreeSet::new();
        for &m in &g.members {
            group_effects.extend(effects[m].iter().copied());
            for &c in &callees[m] {
                if utility[c] {
                    collapsed.insert(syms[c].name.clone());
                } else if sym_l1[c] != sym_l1[m] {
                    calls_out.insert(syms[c].name.clone());
                }
            }
        }
        let digest = L1Digest {
            root_name: root.name.clone(),
            member_keys,
            signatures: g.members.iter().take(8).map(|&m| syms[m].signature.clone()).collect(),
            snippet: heuristic::snippet(&root.body, 14, 900),
            calls_out: calls_out.into_iter().take(12).collect(),
            effects: group_effects.iter().map(|e| e.slug().to_string()).collect(),
            doc: root.doc.clone(),
        };
        let (label, summary) = if g.types_only {
            heuristic::types_label(&g.members.iter().map(|&m| &syms[m]).collect::<Vec<_>>(), lang)
        } else {
            heuristic::l1_label(root, g.members.len(), &digest, lang)
        };
        nodes.push(SemanticNode {
            id: id.clone(),
            level: SemanticLevel::L1,
            label,
            summary,
            parent_id: None,
            children_ids: Vec::new(),
            evidence: g.members.iter().map(|&m| evidence_of(&syms[m])).collect(),
            collapsed_utils: collapsed.into_iter().collect(),
            content_hash,
            is_stale: false,
            shared_callers_count: 0,
            label_source: "heuristic".to_string(),
        });
        digests.insert(id.clone(), digest);
        l1_ids.push(id);
    }

    // ---- L1 call weights (directed) with underlying L0 edges
    let mut l1_edges: BTreeMap<(usize, usize), (u32, Vec<String>, BTreeMap<String, u32>)> =
        BTreeMap::new();
    for r in &table.relations {
        if r.relation != "calls" {
            continue;
        }
        let (Some(a), Some(b)) = (sym_l1[r.source], sym_l1[r.target]) else {
            continue;
        };
        if a == b {
            continue;
        }
        let entry = l1_edges.entry((a, b)).or_insert_with(|| (0, Vec::new(), BTreeMap::new()));
        entry.0 += 1;
        if entry.1.len() < MAX_UNDERLYING_EDGES {
            entry.1.push(r.branch_edge_id(syms));
        }
        *entry.2.entry(syms[r.target].name.clone()).or_insert(0) += 1;
    }

    // ---- 4. L2 clustering
    let l1_count = l1_groups.len();
    let l1_paths: Vec<String> = l1_groups.iter().map(|g| syms[g.root].path.clone()).collect();
    let l1_lines: Vec<u32> = l1_groups.iter().map(|g| syms[g.root].start_line).collect();
    let mut undirected: HashMap<(usize, usize), f64> = HashMap::new();
    for (&(a, b), (w, _, _)) in &l1_edges {
        let key = if a < b { (a, b) } else { (b, a) };
        *undirected.entry(key).or_insert(0.0) += *w as f64;
    }
    let l2_groups = cluster::group_items(l1_count, &undirected, &l1_paths, &l1_lines, GROUP_MIN, GROUP_MAX);

    let mut l1_l2: Vec<usize> = vec![0; l1_count];
    for (gi, g) in l2_groups.iter().enumerate() {
        for &i in g {
            l1_l2[i] = gi;
        }
    }

    // ---- L3 clustering over L2 groups
    let l2_count = l2_groups.len();
    let mut l2_undirected: HashMap<(usize, usize), f64> = HashMap::new();
    for (&(a, b), w) in &undirected {
        let (ga, gb) = (l1_l2[a], l1_l2[b]);
        if ga != gb {
            let key = if ga < gb { (ga, gb) } else { (gb, ga) };
            *l2_undirected.entry(key).or_insert(0.0) += w;
        }
    }
    let l2_paths: Vec<String> = l2_groups
        .iter()
        .map(|g| heuristic::dominant(g.iter().map(|&i| l1_paths[i].as_str())))
        .collect();
    let l2_lines: Vec<u32> = l2_groups.iter().map(|g| l1_lines[g[0]]).collect();
    let mut l3_max = GROUP_MAX;
    if l2_count > MAX_L3 * GROUP_MAX {
        l3_max = l2_count.div_ceil(MAX_L3);
    }
    let mut l3_groups = cluster::group_items(l2_count, &l2_undirected, &l2_paths, &l2_lines, GROUP_MIN, l3_max);
    if l3_groups.len() > MAX_L3 {
        l3_groups = cluster::merge_to_count(l3_groups, &l2_undirected, &l2_paths, MAX_L3, l3_max);
    }
    let mut l2_l3: Vec<usize> = vec![0; l2_count];
    for (gi, g) in l3_groups.iter().enumerate() {
        for &i in g {
            l2_l3[i] = gi;
        }
    }

    // ---- L2 nodes
    let mut l2_ids: Vec<String> = Vec::new();
    let mut l2_nodes: Vec<SemanticNode> = Vec::new();
    for g in &l2_groups {
        let rep = *g
            .iter()
            .max_by_key(|&&i| {
                let deg: u32 = l1_edges
                    .iter()
                    .filter(|((a, b), _)| *a == i || *b == i)
                    .map(|(_, (w, _, _))| *w)
                    .sum();
                (deg, std::cmp::Reverse(i))
            })
            .unwrap_or(&g[0]);
        let mut member_ids: Vec<&str> = g.iter().map(|&i| l1_ids[i].as_str()).collect();
        member_ids.sort();
        let id = format!(
            "sem:l2:{}-{}",
            heuristic::slug(&l1_groups[rep].members.first().map(|&m| syms[m].name.as_str()).unwrap_or("group")),
            &sha256_hex(member_ids.join(",").as_bytes())[..6]
        );
        let children: Vec<&SemanticNode> = g.iter().map(|&i| &nodes[i]).collect();
        let (label, summary) = heuristic::group_label(
            &children,
            &g.iter().map(|&i| digests[&l1_ids[i]].root_name.as_str()).collect::<Vec<_>>(),
            &g.iter().map(|&i| l1_paths[i].as_str()).collect::<Vec<_>>(),
            SemanticLevel::L2,
            lang,
        );
        let evidence = representative_evidence(&children, 4);
        l2_nodes.push(SemanticNode {
            id: id.clone(),
            level: SemanticLevel::L2,
            label,
            summary,
            parent_id: None,
            children_ids: g.iter().map(|&i| l1_ids[i].clone()).collect(),
            evidence,
            collapsed_utils: Vec::new(),
            content_hash: String::new(),
            is_stale: false,
            shared_callers_count: 0,
            label_source: "heuristic".to_string(),
        });
        l2_ids.push(id);
    }
    for (gi, g) in l2_groups.iter().enumerate() {
        for &i in g {
            nodes[i].parent_id = Some(l2_ids[gi].clone());
        }
    }

    // ---- L3 nodes
    let mut l3_ids: Vec<String> = Vec::new();
    let mut l3_nodes: Vec<SemanticNode> = Vec::new();
    for g in &l3_groups {
        let mut child_ids: Vec<&str> = g.iter().map(|&i| l2_ids[i].as_str()).collect();
        child_ids.sort();
        let all_paths: Vec<&str> = g
            .iter()
            .flat_map(|&i| l2_groups[i].iter().map(|&j| l1_paths[j].as_str()))
            .collect();
        let area = heuristic::area_name(&all_paths);
        let id = format!(
            "sem:l3:{}-{}",
            heuristic::slug(&area),
            &sha256_hex(child_ids.join(",").as_bytes())[..6]
        );
        let children: Vec<&SemanticNode> = g.iter().map(|&i| &l2_nodes[i]).collect();
        let root_names: Vec<&str> = g
            .iter()
            .flat_map(|&i| l2_groups[i].iter().map(|&j| digests[&l1_ids[j]].root_name.as_str()))
            .collect();
        let (label, summary) =
            heuristic::group_label(&children, &root_names, &all_paths, SemanticLevel::L3, lang);
        let evidence = representative_evidence(&children, 4);
        l3_nodes.push(SemanticNode {
            id: id.clone(),
            level: SemanticLevel::L3,
            label,
            summary,
            parent_id: None,
            children_ids: g.iter().map(|&i| l2_ids[i].clone()).collect(),
            evidence,
            collapsed_utils: Vec::new(),
            content_hash: String::new(),
            is_stale: false,
            shared_callers_count: 0,
            label_source: "heuristic".to_string(),
        });
        l3_ids.push(id);
    }
    for (gi, g) in l3_groups.iter().enumerate() {
        for &i in g {
            l2_nodes[i].parent_id = Some(l3_ids[gi].clone());
        }
    }

    // ---- shared_callers_count (distinct external L0 callers from another L2 / L3)
    let mut l1_ext: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); l1_count];
    let mut l2_ext: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); l2_count];
    let mut l3_ext: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); l3_groups.len()];
    for r in &table.relations {
        if r.relation != "calls" {
            continue;
        }
        let (Some(a), Some(b)) = (sym_l1[r.source], sym_l1[r.target]) else {
            continue;
        };
        if l1_l2[a] != l1_l2[b] {
            l1_ext[b].insert(r.source);
            l2_ext[l1_l2[b]].insert(r.source);
        }
        if l2_l3[l1_l2[a]] != l2_l3[l1_l2[b]] {
            l3_ext[l2_l3[l1_l2[b]]].insert(r.source);
        }
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        node.shared_callers_count = l1_ext[i].len() as u32;
    }
    for (i, node) in l2_nodes.iter_mut().enumerate() {
        node.shared_callers_count = l2_ext[i].len() as u32;
    }
    for (i, node) in l3_nodes.iter_mut().enumerate() {
        node.shared_callers_count = l3_ext[i].len() as u32;
    }

    // ---- 5. Edge roll-up
    let mut edges: Vec<SemanticEdge> = Vec::new();
    let mut l2_roll: BTreeMap<(usize, usize), (u32, Vec<String>, BTreeMap<String, u32>)> = BTreeMap::new();
    let mut l3_roll: BTreeMap<(usize, usize), (u32, Vec<String>, BTreeMap<String, u32>)> = BTreeMap::new();
    for (&(a, b), (w, under, targets)) in &l1_edges {
        edges.push(SemanticEdge {
            id: format!("sem:e:{}->{}", l1_ids[a], l1_ids[b]),
            level: SemanticLevel::L1,
            source: l1_ids[a].clone(),
            target: l1_ids[b].clone(),
            label: None,
            weight: *w,
            underlying_edges: under.clone(),
        });
        let (ga, gb) = (l1_l2[a], l1_l2[b]);
        if ga != gb {
            merge_roll(&mut l2_roll, (ga, gb), *w, under, targets);
            let (ta, tb) = (l2_l3[ga], l2_l3[gb]);
            if ta != tb {
                merge_roll(&mut l3_roll, (ta, tb), *w, under, targets);
            }
        }
    }
    for ((a, b), (w, under, targets)) in l2_roll {
        edges.push(SemanticEdge {
            id: format!("sem:e:{}->{}", l2_ids[a], l2_ids[b]),
            level: SemanticLevel::L2,
            source: l2_ids[a].clone(),
            target: l2_ids[b].clone(),
            label: Some(heuristic::edge_label(&targets, lang)),
            weight: w,
            underlying_edges: under,
        });
    }
    for ((a, b), (w, under, targets)) in l3_roll {
        edges.push(SemanticEdge {
            id: format!("sem:e:{}->{}", l3_ids[a], l3_ids[b]),
            level: SemanticLevel::L3,
            source: l3_ids[a].clone(),
            target: l3_ids[b].clone(),
            label: Some(heuristic::edge_label(&targets, lang)),
            weight: w,
            underlying_edges: under,
        });
    }

    nodes.extend(l2_nodes);
    nodes.extend(l3_nodes);

    let mut utilities: Vec<SemanticUtility> = (0..n)
        .filter(|&i| utility[i])
        .map(|i| SemanticUtility {
            evidence: evidence_of(&syms[i]),
            fan_in: callers[i].len() as u32,
        })
        .collect();
    utilities.sort_by(|a, b| b.fan_in.cmp(&a.fan_in).then_with(|| a.evidence.symbol_id.cmp(&b.evidence.symbol_id)));

    let mut graph = SemanticGraph {
        version: GRAPH_VERSION,
        scope: scope.to_string(),
        generated_at: chrono::Utc::now().to_rfc3339(),
        summarizer: "heuristic".to_string(),
        nodes,
        edges,
        utilities,
        files_scanned: table.files_scanned as u32,
        truncated: table.truncated,
    };
    recompute_parent_hashes(&mut graph);

    StaticTree {
        graph,
        symbol_hashes,
        digests,
    }
}

fn merge_roll(
    map: &mut BTreeMap<(usize, usize), (u32, Vec<String>, BTreeMap<String, u32>)>,
    key: (usize, usize),
    w: u32,
    under: &[String],
    targets: &BTreeMap<String, u32>,
) {
    let entry = map.entry(key).or_insert_with(|| (0, Vec::new(), BTreeMap::new()));
    entry.0 += w;
    for u in under {
        if entry.1.len() >= MAX_UNDERLYING_EDGES {
            break;
        }
        entry.1.push(u.clone());
    }
    for (t, c) in targets {
        *entry.2.entry(t.clone()).or_insert(0) += c;
    }
}

fn representative_evidence(children: &[&SemanticNode], limit: usize) -> Vec<SymbolEvidence> {
    children
        .iter()
        .filter_map(|c| c.evidence.first().cloned())
        .take(limit)
        .collect()
}

/// Recompute L2 then L3 Merkle hashes bottom-up from current child summaries.
pub fn recompute_parent_hashes(graph: &mut SemanticGraph) {
    for level in [SemanticLevel::L2, SemanticLevel::L3] {
        let hashes: Vec<(usize, String)> = graph
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.level == level)
            .map(|(i, n)| (i, parent_hash(n, graph)))
            .collect();
        for (i, h) in hashes {
            graph.nodes[i].content_hash = h;
        }
    }
}

pub mod cluster {
    //! Size-constrained community grouping: Louvain modularity + locality chaining,
    //! then oversized split and undersized merge to keep groups within `[min, max]`.

    use std::collections::{BTreeMap, HashMap};

    const FILE_CHAIN_WEIGHT: f64 = 0.6;
    const DIR_CHAIN_WEIGHT: f64 = 0.25;

    fn dir_of(path: &str) -> &str {
        path.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
    }

    fn common_prefix_len(a: &str, b: &str) -> usize {
        a.split('/')
            .zip(b.split('/'))
            .take_while(|(x, y)| x == y)
            .count()
    }

    /// Group `n` items into communities of roughly `min..=max` members.
    pub fn group_items(
        n: usize,
        weights: &HashMap<(usize, usize), f64>,
        paths: &[String],
        lines: &[u32],
        min: usize,
        max: usize,
    ) -> Vec<Vec<usize>> {
        if n == 0 {
            return Vec::new();
        }
        if n <= max {
            return vec![(0..n).collect()];
        }
        let mut w: HashMap<(usize, usize), f64> = weights.clone();
        // Locality chaining: consecutive items in a file, consecutive files in a directory.
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| paths[a].cmp(&paths[b]).then(lines[a].cmp(&lines[b])));
        for pair in order.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let weight = if paths[a] == paths[b] {
                FILE_CHAIN_WEIGHT
            } else if dir_of(&paths[a]) == dir_of(&paths[b]) {
                DIR_CHAIN_WEIGHT
            } else {
                continue;
            };
            let key = if a < b { (a, b) } else { (b, a) };
            *w.entry(key).or_insert(0.0) += weight;
        }

        let items: Vec<usize> = (0..n).collect();
        let mut groups = louvain(&items, &w);
        groups = split_oversized(groups, &w, &order, max, 0);
        groups = merge_undersized(groups, &w, paths, min, max);
        for g in &mut groups {
            g.sort_by(|&a, &b| paths[a].cmp(&paths[b]).then(lines[a].cmp(&lines[b])));
        }
        groups.sort_by(|a, b| paths[a[0]].cmp(&paths[b[0]]).then(lines[a[0]].cmp(&lines[b[0]])));
        groups
    }

    /// Multi-level Louvain over the induced subgraph of `items`.
    pub fn louvain(items: &[usize], w: &HashMap<(usize, usize), f64>) -> Vec<Vec<usize>> {
        let idx: HashMap<usize, usize> = items.iter().enumerate().map(|(i, &v)| (v, i)).collect();
        let size = items.len();
        // adjacency with self-loop weights kept separately
        let mut adj: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); size];
        let mut self_w: Vec<f64> = vec![0.0; size];
        for (&(a, b), &wt) in w {
            let (Some(&ia), Some(&ib)) = (idx.get(&a), idx.get(&b)) else {
                continue;
            };
            if ia == ib {
                self_w[ia] += wt;
            } else {
                *adj[ia].entry(ib).or_insert(0.0) += wt;
                *adj[ib].entry(ia).or_insert(0.0) += wt;
            }
        }
        // membership of original items in current super-nodes
        let mut members: Vec<Vec<usize>> = items.iter().map(|&v| vec![v]).collect();

        for _level in 0..10 {
            let count = adj.len();
            let k: Vec<f64> = (0..count)
                .map(|i| adj[i].values().sum::<f64>() + 2.0 * self_w[i])
                .collect();
            let m2: f64 = k.iter().sum();
            if m2 <= 0.0 {
                break;
            }
            let mut comm: Vec<usize> = (0..count).collect();
            let mut tot: Vec<f64> = k.clone();
            let mut improved_any = false;
            for _pass in 0..20 {
                let mut moved = false;
                for i in 0..count {
                    let ci = comm[i];
                    tot[ci] -= k[i];
                    let mut links: BTreeMap<usize, f64> = BTreeMap::new();
                    for (&j, &wt) in &adj[i] {
                        *links.entry(comm[j]).or_insert(0.0) += wt;
                    }
                    let mut best = ci;
                    let mut best_gain = links.get(&ci).copied().unwrap_or(0.0) - tot[ci] * k[i] / m2;
                    for (&c, &kin) in &links {
                        let gain = kin - tot[c] * k[i] / m2;
                        if gain > best_gain + 1e-12 {
                            best_gain = gain;
                            best = c;
                        }
                    }
                    tot[best] += k[i];
                    if best != ci {
                        comm[i] = best;
                        moved = true;
                        improved_any = true;
                    }
                }
                if !moved {
                    break;
                }
            }
            if !improved_any {
                break;
            }
            // Aggregate
            let mut remap: BTreeMap<usize, usize> = BTreeMap::new();
            for &c in &comm {
                let next = remap.len();
                remap.entry(c).or_insert(next);
            }
            let new_count = remap.len();
            if new_count == count {
                break;
            }
            let mut new_adj: Vec<BTreeMap<usize, f64>> = vec![BTreeMap::new(); new_count];
            let mut new_self: Vec<f64> = vec![0.0; new_count];
            let mut new_members: Vec<Vec<usize>> = vec![Vec::new(); new_count];
            for i in 0..count {
                let ci = remap[&comm[i]];
                new_self[ci] += self_w[i];
                new_members[ci].append(&mut members[i]);
                for (&j, &wt) in &adj[i] {
                    let cj = remap[&comm[j]];
                    if ci == cj {
                        // each internal edge is seen twice (i→j and j→i)
                        new_self[ci] += wt / 2.0;
                    } else {
                        *new_adj[ci].entry(cj).or_insert(0.0) += wt;
                    }
                }
            }
            adj = new_adj;
            self_w = new_self;
            members = new_members;
        }
        members.into_iter().filter(|m| !m.is_empty()).collect()
    }

    fn split_oversized(
        groups: Vec<Vec<usize>>,
        w: &HashMap<(usize, usize), f64>,
        order: &[usize],
        max: usize,
        depth: u32,
    ) -> Vec<Vec<usize>> {
        let mut out = Vec::new();
        for g in groups {
            if g.len() <= max {
                out.push(g);
                continue;
            }
            let sub = if depth < 3 { louvain(&g, w) } else { vec![g.clone()] };
            if sub.len() > 1 {
                out.extend(split_oversized(sub, w, order, max, depth + 1));
                continue;
            }
            // Deterministic balanced chunking in locality order.
            let set: std::collections::HashSet<usize> = g.iter().copied().collect();
            let ordered: Vec<usize> = order.iter().copied().filter(|i| set.contains(i)).collect();
            let chunks = ordered.len().div_ceil(max);
            let base = ordered.len() / chunks;
            let extra = ordered.len() % chunks;
            let mut start = 0;
            for c in 0..chunks {
                let len = base + usize::from(c < extra);
                out.push(ordered[start..start + len].to_vec());
                start += len;
            }
        }
        out
    }

    /// Merge the smallest groups into their best-linked neighbor until at most `max_groups`
    /// remain, preferring merges that keep groups within `max` members.
    pub fn merge_to_count(
        mut groups: Vec<Vec<usize>>,
        w: &HashMap<(usize, usize), f64>,
        paths: &[String],
        max_groups: usize,
        max: usize,
    ) -> Vec<Vec<usize>> {
        while groups.len() > max_groups.max(1) {
            let mut gid: HashMap<usize, usize> = HashMap::new();
            for (g, members) in groups.iter().enumerate() {
                for &m in members {
                    gid.insert(m, g);
                }
            }
            let small = (0..groups.len())
                .min_by_key(|&g| (groups[g].len(), g))
                .unwrap_or(0);
            let mut link: BTreeMap<usize, f64> = BTreeMap::new();
            for (&(a, b), &wt) in w {
                let (Some(&ga), Some(&gb)) = (gid.get(&a), gid.get(&b)) else {
                    continue;
                };
                if ga == small && gb != small {
                    *link.entry(gb).or_insert(0.0) += wt;
                } else if gb == small && ga != small {
                    *link.entry(ga).or_insert(0.0) += wt;
                }
            }
            let small_len = groups[small].len();
            let pick = |fits_only: bool| {
                link.iter()
                    .filter(|(g, _)| !fits_only || groups[**g].len() + small_len <= max)
                    .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(a.0)))
                    .map(|(g, _)| *g)
            };
            let small_path = &paths[groups[small][0]];
            let target = pick(true).or_else(|| pick(false)).unwrap_or_else(|| {
                (0..groups.len())
                    .filter(|&g| g != small)
                    .max_by_key(|&g| (common_prefix_len(small_path, &paths[groups[g][0]]), std::cmp::Reverse(groups[g].len()), std::cmp::Reverse(g)))
                    .unwrap_or(0)
            });
            if target == small {
                break;
            }
            let moved = std::mem::take(&mut groups[small]);
            groups[target].extend(moved);
            groups.retain(|g| !g.is_empty());
        }
        groups
    }

    fn merge_undersized(
        mut groups: Vec<Vec<usize>>,
        w: &HashMap<(usize, usize), f64>,
        paths: &[String],
        min: usize,
        max: usize,
    ) -> Vec<Vec<usize>> {
        let mut frozen: std::collections::HashSet<usize> = std::collections::HashSet::new();
        loop {
            let mut gid: HashMap<usize, usize> = HashMap::new();
            for (g, members) in groups.iter().enumerate() {
                for &m in members {
                    gid.insert(m, g);
                }
            }
            let Some(small) = (0..groups.len())
                .filter(|&g| groups[g].len() < min && !frozen.contains(&groups[g][0]))
                .min_by_key(|&g| (groups[g].len(), g))
            else {
                break;
            };
            let mut link: BTreeMap<usize, f64> = BTreeMap::new();
            for (&(a, b), &wt) in w {
                let (Some(&ga), Some(&gb)) = (gid.get(&a), gid.get(&b)) else {
                    continue;
                };
                if ga == small && gb != small {
                    *link.entry(gb).or_insert(0.0) += wt;
                } else if gb == small && ga != small {
                    *link.entry(ga).or_insert(0.0) += wt;
                }
            }
            let small_len = groups[small].len();
            let fits = |g: usize| groups[g].len() + small_len <= max;
            let by_link = link
                .iter()
                .filter(|(g, _)| fits(**g))
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal).then(b.0.cmp(a.0)))
                .map(|(g, _)| *g);
            let small_path = &paths[groups[small][0]];
            let by_locality = (0..groups.len())
                .filter(|&g| g != small && fits(g))
                .max_by_key(|&g| (common_prefix_len(small_path, &paths[groups[g][0]]), std::cmp::Reverse(groups[g].len()), std::cmp::Reverse(g)));
            let Some(target) = by_link.or(by_locality) else {
                // Nothing fits: freeze this group and keep merging the others.
                frozen.insert(groups[small][0]);
                continue;
            };
            let moved = std::mem::take(&mut groups[small]);
            groups[target].extend(moved);
            groups.retain(|g| !g.is_empty());
        }
        groups
    }
}
