import type {
  LineDiff,
  SemanticEdge,
  SemanticGraph,
  SemanticNode,
} from "../types/pineburst";

export const SEM_LEAF_WIDTH = 228;
export const SEM_LEAF_HEIGHT = 84;
export const SEM_UTIL_WIDTH = 176;
export const SEM_UTIL_HEIGHT = 44;
export const SEM_GROUP_HEADER = 30;
export const UTILS_GROUP_ID = "sem:utils";

export type SemanticBox = {
  id: string;
  kind: "group" | "leaf" | "util";
  parentId?: string;
  /** Absolute top-left. */
  x: number;
  y: number;
  width: number;
  height: number;
};

export type VisibleEdge = {
  id: string;
  source: string;
  target: string;
  weight: number;
  label: string | null;
};

/** Index nodes by id. */
export function indexNodes(graph: SemanticGraph): Map<string, SemanticNode> {
  return new Map(graph.nodes.map((n) => [n.id, n]));
}

/**
 * Roll L1 edges up to the currently visible nodes: an L1 is visible when its L2 is expanded,
 * otherwise it is represented by its L2 block. Backend L2 edge labels are reused when both
 * endpoints are collapsed L2 blocks.
 */
export function aggregateVisibleEdges(
  graph: SemanticGraph,
  byId: Map<string, SemanticNode>,
  expanded: Set<string>,
): VisibleEdge[] {
  const visibleOf = (l1Id: string): string | null => {
    const l1 = byId.get(l1Id);
    if (!l1) return null;
    const parent = l1.parent_id ?? null;
    if (!parent) return l1.id;
    return expanded.has(parent) ? l1.id : parent;
  };
  const l2Labels = new Map<string, string | null | undefined>();
  for (const e of graph.edges) {
    if (e.level === "l2") l2Labels.set(`${e.source}->${e.target}`, e.label);
  }
  const acc = new Map<string, VisibleEdge>();
  for (const e of graph.edges) {
    if (e.level !== "l1") continue;
    const s = visibleOf(e.source);
    const t = visibleOf(e.target);
    if (!s || !t || s === t) continue;
    const key = `${s}->${t}`;
    const prev = acc.get(key);
    if (prev) {
      prev.weight += e.weight;
    } else {
      acc.set(key, {
        id: `vis:${key}`,
        source: s,
        target: t,
        weight: e.weight,
        label: l2Labels.get(key) ?? null,
      });
    }
  }
  return [...acc.values()];
}

const GAP_X = 28;
const GAP_Y = 26;
const PAD = 14;

type Sized = { id: string; width: number; height: number };

/**
 * Order siblings by call-flow rank (longest path from sibling sources) so arrows mostly
 * point left→right / top→bottom; ties keep backend order.
 */
function rankSiblings(ids: string[], edges: VisibleEdge[]): string[] {
  const set = new Set(ids);
  const out = new Map<string, string[]>();
  const indeg = new Map<string, number>(ids.map((id) => [id, 0]));
  for (const e of edges) {
    if (!set.has(e.source) || !set.has(e.target)) continue;
    out.set(e.source, [...(out.get(e.source) ?? []), e.target]);
    indeg.set(e.target, (indeg.get(e.target) ?? 0) + 1);
  }
  const rank = new Map<string, number>(ids.map((id) => [id, 0]));
  const queue = ids.filter((id) => (indeg.get(id) ?? 0) === 0);
  const remaining = new Map(indeg);
  while (queue.length > 0) {
    const id = queue.shift()!;
    for (const t of out.get(id) ?? []) {
      rank.set(t, Math.max(rank.get(t) ?? 0, (rank.get(id) ?? 0) + 1));
      const left = (remaining.get(t) ?? 1) - 1;
      remaining.set(t, left);
      if (left === 0) queue.push(t);
    }
  }
  const order = new Map(ids.map((id, i) => [id, i]));
  return [...ids].sort((a, b) => (rank.get(a)! - rank.get(b)!) || (order.get(a)! - order.get(b)!));
}

/** Shelf-pack items into rows aiming for a roughly 16:10 block; returns relative positions. */
function shelfPack(items: Sized[]): { pos: Map<string, { x: number; y: number }>; width: number; height: number } {
  const pos = new Map<string, { x: number; y: number }>();
  if (items.length === 0) return { pos, width: 0, height: 0 };
  const area = items.reduce((acc, it) => acc + (it.width + GAP_X) * (it.height + GAP_Y), 0);
  const maxItem = Math.max(...items.map((it) => it.width));
  const target = Math.max(maxItem, Math.sqrt(area * 1.6));
  let x = 0;
  let y = 0;
  let rowH = 0;
  let width = 0;
  for (const it of items) {
    if (x > 0 && x + it.width > target) {
      y += rowH + GAP_Y;
      x = 0;
      rowH = 0;
    }
    pos.set(it.id, { x, y });
    x += it.width + GAP_X;
    rowH = Math.max(rowH, it.height);
    width = Math.max(width, x - GAP_X);
  }
  return { pos, width, height: y + rowH };
}

/**
 * Compound layout: L3 containers → L2 blocks (or expanded L2 containers → L1 leaves), plus an
 * optional shared-utilities container. Each container shelf-packs its children (ordered by
 * call-flow rank) below a header band. Returns absolute boxes, parents before children.
 */
export function layoutSemanticTree(
  graph: SemanticGraph,
  byId: Map<string, SemanticNode>,
  expanded: Set<string>,
  edges: VisibleEdge[],
  showUtils: boolean,
): SemanticBox[] {
  const boxes: SemanticBox[] = [];

  // Returns size; records child boxes with positions relative to the container (fixed up later).
  type Built = { box: SemanticBox; children: Built[] };
  const buildLeaf = (id: string, kind: SemanticBox["kind"], w: number, h: number, parentId?: string): Built => ({
    box: { id, kind, parentId, x: 0, y: 0, width: w, height: h },
    children: [],
  });
  const buildGroup = (id: string, childIds: string[], make: (cid: string) => Built | null, parentId?: string): Built => {
    const children = rankSiblings(childIds, edges)
      .map(make)
      .filter((c): c is Built => c !== null);
    const packed = shelfPack(children.map((c) => c.box));
    for (const c of children) {
      const p = packed.pos.get(c.box.id)!;
      c.box.x = PAD + p.x;
      c.box.y = SEM_GROUP_HEADER + PAD + p.y;
    }
    return {
      box: {
        id,
        kind: "group",
        parentId,
        x: 0,
        y: 0,
        width: Math.max(packed.width + PAD * 2, 220),
        height: SEM_GROUP_HEADER + packed.height + PAD * 2,
      },
      children,
    };
  };

  const makeL2 = (l3Id: string) => (l2Id: string): Built | null => {
    const l2 = byId.get(l2Id);
    if (!l2) return null;
    if (expanded.has(l2.id) && l2.children_ids.length > 0) {
      return buildGroup(
        l2.id,
        l2.children_ids.filter((c) => byId.has(c)),
        (l1Id) => buildLeaf(l1Id, "leaf", SEM_LEAF_WIDTH, SEM_LEAF_HEIGHT, l2.id),
        l3Id,
      );
    }
    return buildLeaf(l2.id, "leaf", SEM_LEAF_WIDTH, SEM_LEAF_HEIGHT, l3Id);
  };

  const top: Built[] = graph.nodes
    .filter((n) => n.level === "l3")
    .map((l3) => buildGroup(l3.id, l3.children_ids, makeL2(l3.id)));
  if (showUtils && graph.utilities.length > 0) {
    top.push(
      buildGroup(
        UTILS_GROUP_ID,
        graph.utilities.map((u) => utilNodeId(u.evidence.symbol_id)),
        (id) => buildLeaf(id, "util", SEM_UTIL_WIDTH, SEM_UTIL_HEIGHT, UTILS_GROUP_ID),
      ),
    );
  }
  const packedTop = shelfPack(top.map((t) => t.box));
  for (const t of top) {
    const p = packedTop.pos.get(t.box.id)!;
    t.box.x = p.x;
    t.box.y = p.y;
  }

  // Flatten breadth-first, converting relative positions to absolute.
  const queue: Array<{ built: Built; ox: number; oy: number }> = top.map((t) => ({ built: t, ox: 0, oy: 0 }));
  while (queue.length > 0) {
    const { built, ox, oy } = queue.shift()!;
    const abs = { ...built.box, x: built.box.x + ox, y: built.box.y + oy };
    boxes.push(abs);
    for (const c of built.children) queue.push({ built: c, ox: abs.x, oy: abs.y });
  }
  return boxes;
}

export function utilNodeId(symbolId: string): string {
  return `sem:util:${symbolId}`;
}

/**
 * Node ids touched by a worktree diff: L1 nodes whose evidence overlaps a changed line, plus
 * every ancestor (L2, L3) on the path up.
 */
export function impactedNodeIds(
  graph: SemanticGraph,
  byId: Map<string, SemanticNode>,
  diffs: Record<string, LineDiff[]> | undefined,
): Set<string> {
  const out = new Set<string>();
  if (!diffs) return out;
  const changed = new Map<string, number[]>();
  for (const [path, list] of Object.entries(diffs)) {
    if (list.length > 0) changed.set(path, list.map((d) => d.line));
  }
  if (changed.size === 0) return out;
  for (const node of graph.nodes) {
    if (node.level !== "l1") continue;
    const hit = node.evidence.some((ev) => {
      const lines = changed.get(ev.path);
      return lines?.some((l) => l >= ev.start_line && l <= ev.end_line) ?? false;
    });
    if (!hit) continue;
    let cur: SemanticNode | undefined = node;
    while (cur) {
      out.add(cur.id);
      cur = cur.parent_id ? byId.get(cur.parent_id) : undefined;
    }
  }
  return out;
}

/** Visible-edge highlight: true when both endpoints are impacted. */
export function isImpactedEdge(e: VisibleEdge | SemanticEdge, impacted: Set<string>): boolean {
  return impacted.has(e.source) && impacted.has(e.target);
}
