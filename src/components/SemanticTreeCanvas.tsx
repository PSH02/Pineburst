import {
  Background,
  BackgroundVariant,
  Controls,
  Handle,
  MarkerType,
  Position,
  ReactFlow,
  ReactFlowProvider,
  useReactFlow,
  type Edge,
  type Node,
  type NodeProps,
  type NodeTypes,
} from "@xyflow/react";
import {
  ChevronDown,
  ChevronRight,
  Code2,
  ExternalLink,
  Filter,
  Layers,
  Loader2,
  Maximize2,
  RefreshCw,
  Search,
  Sparkles,
  Wrench,
  X,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "../i18n";
import {
  buildSemanticGraph,
  expandSemanticNode,
  getSemanticGraph,
} from "../lib/api";
import { hubActions, useHubStore } from "../store/useHubStore";
import type {
  BranchGraph,
  LineDiff,
  SemanticGraph,
  SemanticNode,
  SemanticUtility,
  SymbolEvidence,
} from "../types/pineburst";
import {
  SEM_GROUP_HEADER,
  SEM_LEAF_HEIGHT,
  SEM_LEAF_WIDTH,
  SEM_UTIL_HEIGHT,
  SEM_UTIL_WIDTH,
  UTILS_GROUP_ID,
  aggregateVisibleEdges,
  impactedNodeIds,
  indexNodes,
  isImpactedEdge,
  layoutSemanticTree,
  utilNodeId,
} from "../utils/semanticLayout";

const SCOPE = "workspace";

type LeafData = {
  node: SemanticNode;
  impacted: boolean;
  onRefresh: (id: string) => void;
  refreshing: boolean;
};
type GroupData = {
  node?: SemanticNode;
  title: string;
  impacted: boolean;
  dashed?: boolean;
  onToggle?: (id: string) => void;
};
type UtilData = { util: SemanticUtility };

type LeafFlowNode = Node<LeafData, "semLeaf">;
type GroupFlowNode = Node<GroupData, "semGroup">;
type UtilFlowNode = Node<UtilData, "semUtil">;

function fileBasename(p: string): string {
  const parts = p.split("/");
  return parts[parts.length - 1] || p;
}

function levelBadgeClass(level: string): string {
  switch (level) {
    case "l3":
      return "border-violet-500/30 bg-violet-500/10 text-violet-500";
    case "l2":
      return "border-sky-500/30 bg-sky-500/10 text-sky-500";
    default:
      return "border-emerald-500/30 bg-emerald-500/10 text-emerald-500";
  }
}

function StaleDot({ title }: { title: string }) {
  return (
    <span
      title={title}
      className="inline-block h-2 w-2 shrink-0 rounded-full bg-orange-500 shadow-[0_0_0_2px_rgba(249,115,22,0.25)]"
    />
  );
}

function SemanticLeafCard({ data, selected }: NodeProps<LeafFlowNode>) {
  const { t } = useTranslation();
  const { node, impacted, onRefresh, refreshing } = data;
  const first = node.evidence[0];
  const ring = selected
    ? "border-[var(--pb-accent)] shadow-[0_0_0_2px_var(--pb-accent-soft)]"
    : impacted
      ? "border-amber-500/70 shadow-[0_0_0_2px_rgba(245,158,11,0.22)]"
      : "border-[var(--pb-border-strong)] hover:border-[var(--pb-text-muted)]";
  return (
    <div
      className={`relative flex flex-col gap-1 rounded-xl border bg-[var(--pb-elevated)] px-2.5 py-2 shadow-[var(--pb-shadow-sm)] transition-colors ${ring}`}
      style={{ width: SEM_LEAF_WIDTH, height: SEM_LEAF_HEIGHT }}
    >
      <Handle
        type="target"
        position={Position.Left}
        className="!h-2 !w-2 !border-[var(--pb-border-strong)] !bg-[var(--pb-text-faint)]"
      />
      <div className="flex items-center gap-1.5">
        <span
          className={`rounded border px-1 py-px font-mono text-[9px] uppercase leading-none ${levelBadgeClass(node.level)}`}
        >
          {node.level}
        </span>
        <span
          className="min-w-0 flex-1 truncate text-[12px] font-semibold text-[var(--pb-text)]"
          title={node.label}
        >
          {node.label}
        </span>
        {node.is_stale && (
          <>
            <StaleDot title={t("branch.semStale")} />
            <button
              type="button"
              title={t("branch.semRefreshNode")}
              onClick={(e) => {
                e.stopPropagation();
                onRefresh(node.id);
              }}
              className="nodrag rounded p-0.5 text-orange-500 hover:bg-orange-500/10"
            >
              {refreshing ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <RefreshCw className="h-3 w-3" />
              )}
            </button>
          </>
        )}
      </div>
      <p
        className="line-clamp-2 text-[10.5px] leading-snug text-[var(--pb-text-muted)]"
        title={node.summary}
      >
        {node.summary}
      </p>
      <div className="mt-auto flex items-center gap-1.5 font-mono text-[9.5px] text-[var(--pb-text-faint)]">
        {node.level === "l1" && first ? (
          <span className="truncate">
            {fileBasename(first.path)}:{first.start_line}
          </span>
        ) : (
          <span className="inline-flex items-center gap-1">
            <ChevronRight className="h-2.5 w-2.5" />
            {t("branch.semChildren", { count: node.children_ids.length })}
          </span>
        )}
        {node.shared_callers_count > 0 && (
          <span className="ml-auto shrink-0">
            {t("branch.semSharedCallers", { count: node.shared_callers_count })}
          </span>
        )}
      </div>
      <Handle
        type="source"
        position={Position.Right}
        className="!h-2 !w-2 !border-[var(--pb-border-strong)] !bg-[var(--pb-text-faint)]"
      />
    </div>
  );
}

function SemanticGroupFrame({
  data,
  width,
  height,
  selected,
}: NodeProps<GroupFlowNode>) {
  const { t } = useTranslation();
  const { node, title, impacted, dashed, onToggle } = data;
  const level = node?.level ?? "util";
  const border = dashed
    ? "border-dashed border-[var(--pb-border-strong)]"
    : selected
      ? "border-[var(--pb-accent)]"
      : impacted
        ? "border-amber-500/60"
        : level === "l3"
          ? "border-violet-500/25"
          : "border-sky-500/30";
  const bg =
    level === "l3"
      ? "bg-violet-500/[0.035]"
      : dashed
        ? "bg-transparent"
        : "bg-sky-500/[0.045]";
  return (
    <div
      className={`rounded-2xl border ${border} ${bg}`}
      style={{ width, height }}
    >
      <div
        className="flex items-center gap-1.5 px-3"
        style={{ height: SEM_GROUP_HEADER }}
        onClick={(e) => {
          if (node && onToggle) {
            e.stopPropagation();
            onToggle(node.id);
          }
        }}
      >
        {node && onToggle && (
          <ChevronDown className="h-3 w-3 shrink-0 text-[var(--pb-text-muted)]" />
        )}
        {dashed ? (
          <Wrench className="h-3 w-3 shrink-0 text-[var(--pb-text-faint)]" />
        ) : (
          <span
            className={`rounded border px-1 py-px font-mono text-[9px] uppercase leading-none ${levelBadgeClass(level)}`}
          >
            {level}
          </span>
        )}
        <span
          className="truncate text-[12px] font-semibold text-[var(--pb-text)]"
          title={node?.summary ?? title}
        >
          {title}
        </span>
        {node?.is_stale && <StaleDot title={t("branch.semStale")} />}
      </div>
    </div>
  );
}

function SemanticUtilCard({ data }: NodeProps<UtilFlowNode>) {
  const { t } = useTranslation();
  const { util } = data;
  return (
    <div
      className="flex flex-col justify-center rounded-lg border border-dashed border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2 py-1"
      style={{ width: SEM_UTIL_WIDTH, height: SEM_UTIL_HEIGHT }}
      title={`${util.evidence.path}:${util.evidence.start_line}`}
    >
      <span className="truncate font-mono text-[11px] text-[var(--pb-text)]">
        {util.evidence.symbol_name}
      </span>
      <span className="font-mono text-[9.5px] text-[var(--pb-text-faint)]">
        {t("branch.semFanIn", { count: util.fan_in })} ·{" "}
        {fileBasename(util.evidence.path)}
      </span>
    </div>
  );
}

const nodeTypes: NodeTypes = {
  semLeaf: SemanticLeafCard,
  semGroup: SemanticGroupFrame,
  semUtil: SemanticUtilCard,
};

export interface SemanticTreeCanvasProps {
  theme?: "dark" | "light";
  /** Rendered at the start of the toolbar (the Symbol | Semantic mode switch). */
  toolbarLead?: ReactNode;
  onOpenEvidence?: (ev: SymbolEvidence, label: string) => void;
  onShowSymbols?: (graph: BranchGraph) => void;
  onAskNode?: (node: SemanticNode) => void;
  focusNodeRequest?: { id: string; nonce: number } | null;
}

function SemanticTreeCanvasInner({
  theme = "dark",
  toolbarLead,
  onOpenEvidence,
  onShowSymbols,
  onAskNode,
  focusNodeRequest = null,
}: SemanticTreeCanvasProps) {
  const { t } = useTranslation();
  const store = useHubStore();
  const { fitView } = useReactFlow();
  const semCfg = store.config.semantic_graph;
  const enabled = Boolean(semCfg?.enabled);

  const [fetched, setFetched] = useState<SemanticGraph | null>(null);
  const [loadedOnce, setLoadedOnce] = useState(false);
  const [building, setBuilding] = useState(false);
  const [refreshingIds, setRefreshingIds] = useState<Set<string>>(new Set());
  const [error, setError] = useState<string | null>(null);
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [showUtils, setShowUtils] = useState(false);
  const [overlayKey, setOverlayKey] = useState<string>("");
  const [impactedOnly, setImpactedOnly] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const rootWrapRef = useRef<HTMLDivElement | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const searchWrapRef = useRef<HTMLDivElement | null>(null);
  const pendingFocusNodeIdRef = useRef<string | null>(null);

  const graph: SemanticGraph | null = store.semanticGraphs[SCOPE] ?? fetched;
  const progress =
    store.semanticProgress?.scope === SCOPE ? store.semanticProgress : null;

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    getSemanticGraph({ scope: SCOPE })
      .then((g) => {
        if (!cancelled) setFetched(g);
      })
      .catch((err: unknown) => {
        if (!cancelled)
          setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (!cancelled) setLoadedOnce(true);
      });
    return () => {
      cancelled = true;
    };
  }, [enabled, store.workspaceRoot]);

  const runBuild = useCallback(async (nodeIds?: string[]) => {
    setError(null);
    if (nodeIds) {
      setRefreshingIds((prev) => new Set([...prev, ...nodeIds]));
    } else {
      setBuilding(true);
    }
    try {
      const g = await buildSemanticGraph({
        scope: SCOPE,
        node_ids: nodeIds,
        summarize: Boolean(nodeIds),
      });
      setFetched(g);
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      if (nodeIds) {
        setRefreshingIds((prev) => {
          const next = new Set(prev);
          nodeIds.forEach((id) => next.delete(id));
          return next;
        });
      } else {
        setBuilding(false);
      }
    }
  }, []);

  const handleEnable = useCallback(async () => {
    setError(null);
    try {
      await hubActions.updateWorkspaceConfig({
        ...store.config,
        semantic_graph: {
          language: "ko",
          max_depth: 3,
          max_l1_lines: 150,
          utility_fan_in_threshold: 6,
          auto_refresh_on_save: false,
          include_in_brief: true,
          ...(store.config.semantic_graph ?? {}),
          enabled: true,
        },
      });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }, [store.config]);

  const byId = useMemo(
    () => (graph ? indexNodes(graph) : new Map<string, SemanticNode>()),
    [graph],
  );

  const liveRun = store.orchestrationRuns.find(
    (r) =>
      !["awaiting_approval", "ready_to_land", "failed", "cancelled"].includes(
        r.phase,
      ),
  );
  const liveKey = liveRun ? `swarm:${liveRun.run_id}` : "";
  const liveDiffs = useMemo(() => {
    const files: Record<string, LineDiff[]> = {};
    for (const subtask of liveRun?.subtasks ?? []) {
      for (const path of subtask.changed_files)
        files[path] = store.worktreeDiffs[subtask.worktree_path ?? ""]?.[
          path
        ] ?? [{ line: 1, kind: "modified", old_text: null }];
      // Watcher diffs arrive before the worker result populates changed_files.
      const worker = store.workerPool.jobs.find(
        (j) =>
          j.worker_id === subtask.worker_id &&
          ["running", "verifying"].includes(j.status),
      );
      const wt = subtask.worktree_path ?? worker?.worktree_path;
      if (wt) Object.assign(files, store.worktreeDiffs[wt] ?? {});
    }
    return files;
  }, [liveRun, store.worktreeDiffs, store.workerPool.jobs]);
  const overlayOptions = useMemo(
    () => [
      ...(liveRun
        ? [{ key: liveKey, label: `Live Swarm (${liveRun.run_id})` }]
        : []),
      ...Object.entries(store.worktreeDiffs)
        .filter(([, files]) =>
          Object.values(files).some((list) => list.length > 0),
        )
        .map(([key]) => ({
          key,
          label: key.includes(".pineburst-worktrees")
            ? fileBasename(key)
            : "workspace",
        })),
    ],
    [liveRun, liveKey, store.worktreeDiffs],
  );
  useEffect(() => {
    if (liveKey) setOverlayKey(liveKey);
    else setOverlayKey((prev) => (prev.startsWith("swarm:") ? "" : prev));
  }, [liveKey]);
  const impacted = useMemo(() => {
    if (!graph || !overlayKey) return new Set<string>();
    return impactedNodeIds(
      graph,
      byId,
      overlayKey.startsWith("swarm:")
        ? liveDiffs
        : store.worktreeDiffs[overlayKey],
    );
  }, [graph, byId, overlayKey, liveDiffs, store.worktreeDiffs]);

  useEffect(() => {
    if (!overlayKey || impacted.size === 0) {
      setImpactedOnly(false);
    }
  }, [overlayKey, impacted.size]);

  useEffect(() => {
    if (!overlayKey || !graph || impacted.size === 0) return;
    setExpanded((prev) => {
      let changed = false;
      const next = new Set(prev);
      for (const node of graph.nodes) {
        if (
          node.level === "l2" &&
          impacted.has(node.id) &&
          !next.has(node.id)
        ) {
          next.add(node.id);
          changed = true;
        }
      }
      return changed ? next : prev;
    });
  }, [overlayKey, graph, impacted]);

  const searchMatches = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!graph || !q) return [] as SemanticNode[];
    const matches: SemanticNode[] = [];
    for (const node of graph.nodes) {
      const hit =
        node.label.toLowerCase().includes(q) ||
        node.summary.toLowerCase().includes(q) ||
        node.evidence.some(
          (ev) =>
            ev.path.toLowerCase().includes(q) ||
            ev.symbol_name.toLowerCase().includes(q),
        );
      if (hit) {
        matches.push(node);
        if (matches.length >= 10) break;
      }
    }
    return matches;
  }, [graph, searchQuery]);

  const focusSemanticNode = useCallback(
    (nodeId: string) => {
      const target = byId.get(nodeId);
      if (!target) return;
      if (target.level === "l1" && target.parent_id) {
        setExpanded((prev) => {
          if (prev.has(target.parent_id!)) return prev;
          const next = new Set(prev);
          next.add(target.parent_id!);
          return next;
        });
      }
      setSelectedId(target.id);
      pendingFocusNodeIdRef.current = target.id;
      window.setTimeout(() => {
        if (pendingFocusNodeIdRef.current === target.id) {
          pendingFocusNodeIdRef.current = null;
          void fitView({
            nodes: [{ id: target.id }],
            padding: 0.4,
            maxZoom: 1.2,
            duration: 300,
          });
        }
      }, 90);
    },
    [byId, fitView],
  );

  useEffect(() => {
    if (!focusNodeRequest || focusNodeRequest.nonce <= 0 || !graph) return;
    focusSemanticNode(focusNodeRequest.id);
  }, [focusNodeRequest, graph, focusSemanticNode]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "/" || e.metaKey || e.ctrlKey || e.altKey) return;
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable)
      ) {
        return;
      }
      const root = rootWrapRef.current;
      if (!root) return;
      if (document.activeElement && root.contains(document.activeElement)) {
        e.preventDefault();
        setSearchOpen(true);
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  useEffect(() => {
    if (!searchOpen) return;
    const onPointerDown = (e: MouseEvent) => {
      if (
        searchWrapRef.current &&
        !searchWrapRef.current.contains(e.target as globalThis.Node)
      ) {
        setSearchOpen(false);
      }
    };
    window.addEventListener("mousedown", onPointerDown);
    return () => window.removeEventListener("mousedown", onPointerDown);
  }, [searchOpen]);

  const lastToggledRef = useRef<string | null>(null);
  const toggleExpand = useCallback((id: string) => {
    lastToggledRef.current = id;
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const refreshNode = useCallback(
    (id: string) => void runBuild([id]),
    [runBuild],
  );

  const { flowNodes, flowEdges } = useMemo(() => {
    if (!graph) return { flowNodes: [] as Node[], flowEdges: [] as Edge[] };
    const visEdges = aggregateVisibleEdges(graph, byId, expanded);
    const boxes = layoutSemanticTree(
      graph,
      byId,
      expanded,
      visEdges,
      showUtils,
    );
    const absById = new Map(boxes.map((b) => [b.id, b]));
    const utilById = new Map(
      graph.utilities.map((u) => [utilNodeId(u.evidence.symbol_id), u]),
    );
    const dimByImpact = impactedOnly && impacted.size > 0;
    const nodes: Node[] = boxes.map((b) => {
      const parent = b.parentId ? absById.get(b.parentId) : undefined;
      const position = parent
        ? { x: b.x - parent.x, y: b.y - parent.y }
        : { x: b.x, y: b.y };
      const isImp = impacted.has(b.id);
      const dimmedStyle = dimByImpact && !isImp ? { opacity: 0.12 } : undefined;
      const base = {
        id: b.id,
        position,
        parentId: b.parentId,
        selected: b.id === selectedId,
      };
      if (b.kind === "util") {
        const util = utilById.get(b.id);
        return {
          ...base,
          type: "semUtil",
          style: dimmedStyle,
          data: { util },
          draggable: false,
          zIndex: 4,
        } as UtilFlowNode;
      }
      if (b.kind === "group") {
        const node = byId.get(b.id);
        return {
          ...base,
          type: "semGroup",
          width: b.width,
          height: b.height,
          style: { width: b.width, height: b.height, ...(dimmedStyle ?? {}) },
          draggable: false,
          selectable: Boolean(node),
          zIndex: -1,
          data: {
            node,
            title: node ? node.label : t("branch.semUtils"),
            impacted: isImp,
            dashed: b.id === UTILS_GROUP_ID,
            onToggle: node?.level === "l2" ? toggleExpand : undefined,
          },
        } as GroupFlowNode;
      }
      const node = byId.get(b.id)!;
      return {
        ...base,
        type: "semLeaf",
        style: dimmedStyle,
        draggable: false,
        zIndex: 4,
        data: {
          node,
          impacted: isImp,
          onRefresh: refreshNode,
          refreshing: refreshingIds.has(b.id),
        },
      } as LeafFlowNode;
    });
    const maxW = Math.max(1, ...visEdges.map((e) => e.weight));
    const accent = theme === "light" ? "#0f766e" : "#5eead4";
    const muted = theme === "light" ? "#a1a1aa" : "#52525b";
    const warn = "#f59e0b";
    const edges: Edge[] = visEdges.map((e) => {
      const hot = isImpactedEdge(e, impacted);
      const focused = Boolean(
        selectedId && (e.source === selectedId || e.target === selectedId),
      );
      const color = hot ? warn : focused ? accent : muted;
      // Dense repos produce many roll-up arrows: keep the background ones faint.
      const opacity = dimByImpact
        ? hot
          ? 1
          : 0.12
        : hot || focused || !selectedId
          ? hot || focused
            ? 1
            : 0.55
          : 0.18;
      return {
        id: e.id,
        source: e.source,
        target: e.target,
        // Labels only where attention is: edges of the selected node or the diff overlay.
        label:
          hot || focused
            ? e.label
              ? `${e.label} · ${e.weight}`
              : String(e.weight)
            : undefined,
        labelStyle: {
          fontSize: 10,
          fill: theme === "light" ? "#52525b" : "#a1a1aa",
        },
        labelBgStyle: {
          fill: theme === "light" ? "#ffffff" : "#18181b",
          fillOpacity: 0.85,
        },
        style: {
          stroke: color,
          opacity,
          strokeWidth:
            1 + (2.5 * Math.log2(1 + e.weight)) / Math.log2(1 + maxW),
        },
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color,
          width: 14,
          height: 14,
        },
        zIndex: hot || focused ? 5 : 0,
      };
    });
    return { flowNodes: nodes, flowEdges: edges };
  }, [
    graph,
    byId,
    expanded,
    showUtils,
    selectedId,
    impacted,
    impactedOnly,
    refreshingIds,
    refreshNode,
    toggleExpand,
    theme,
    t,
  ]);

  // Whole-graph fit when the graph or utilities change; expanding/collapsing focuses that block.
  useEffect(() => {
    if (!graph) return;
    const id = window.setTimeout(
      () => void fitView({ padding: 0.12, duration: 250 }),
      60,
    );
    return () => window.clearTimeout(id);
  }, [graph, showUtils, fitView]);
  useEffect(() => {
    const target = lastToggledRef.current;
    if (!target) return;
    lastToggledRef.current = null;
    const id = window.setTimeout(
      () =>
        void fitView({
          nodes: [{ id: target }],
          padding: 0.35,
          maxZoom: 1.1,
          duration: 300,
        }),
      60,
    );
    return () => window.clearTimeout(id);
  }, [expanded, fitView]);

  const selected = selectedId ? (byId.get(selectedId) ?? null) : null;

  const handleShowSymbols = useCallback(
    async (id: string) => {
      setError(null);
      try {
        const branch = await expandSemanticNode(id, SCOPE);
        onShowSymbols?.(branch);
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      }
    },
    [onShowSymbols],
  );

  const staleCount = graph?.nodes.filter((n) => n.is_stale).length ?? 0;
  const counts = useMemo(() => {
    const c = { l1: 0, l2: 0, l3: 0 };
    graph?.nodes.forEach((n) => {
      c[n.level] += 1;
    });
    return c;
  }, [graph]);

  const btn =
    "inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:opacity-50";

  let emptyState: ReactNode = null;
  if (!enabled) {
    emptyState = (
      <EmptyCard
        title={t("branch.semDisabled")}
        hint={t("branch.semDisabledHint")}
      >
        <button
          type="button"
          onClick={() => void handleEnable()}
          className={btn}
        >
          <Sparkles className="h-3.5 w-3.5" />
          {t("branch.semEnable")}
        </button>
      </EmptyCard>
    );
  } else if (!graph && loadedOnce) {
    emptyState = (
      <EmptyCard title={t("branch.semEmpty")} hint={t("branch.semEmptyHint")}>
        <button
          type="button"
          disabled={building}
          onClick={() => void runBuild()}
          className={btn}
        >
          {building ? (
            <Loader2 className="h-3.5 w-3.5 animate-spin" />
          ) : (
            <Layers className="h-3.5 w-3.5" />
          )}
          {building ? t("branch.semBuilding") : t("branch.semBuild")}
        </button>
        <p className="mt-2 font-mono text-[10.5px] text-[var(--pb-text-faint)]">
          pine_semantic_graph
        </p>
      </EmptyCard>
    );
  }

  return (
    <div
      ref={rootWrapRef}
      tabIndex={-1}
      className="relative flex h-full w-full flex-col bg-[var(--pb-bg)] focus:outline-none"
    >
      <div className="flex shrink-0 flex-wrap items-center gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-3 py-2">
        {toolbarLead}
        {graph && (
          <div className="flex min-w-0 flex-nowrap items-center gap-1.5 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2.5 py-1 font-mono text-[11px] tabular-nums text-[var(--pb-text-muted)] shadow-[var(--pb-shadow-sm)]">
            <span>L3 {counts.l3}</span>
            <span>· L2 {counts.l2}</span>
            <span>· L1 {counts.l1}</span>
            <span className="text-[var(--pb-border-strong)]">|</span>
            <span className="truncate" title={graph.generated_at}>
              {t("branch.semSummarizer", { name: graph.summarizer })}
            </span>
            {staleCount > 0 && (
              <span className="inline-flex items-center gap-1 text-orange-500">
                <StaleDot title={t("branch.semStale")} />
                {staleCount}
              </span>
            )}
          </div>
        )}
        {graph && (
          <div ref={searchWrapRef} className="relative">
            <div className="relative flex items-center">
              <Search className="pointer-events-none absolute left-2 h-3 w-3 text-[var(--pb-text-faint)]" />
              <input
                ref={searchInputRef}
                type="text"
                value={searchQuery}
                onFocus={() => setSearchOpen(true)}
                onChange={(e) => {
                  setSearchQuery(e.target.value);
                  setSearchOpen(true);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    setSearchOpen(false);
                    searchInputRef.current?.blur();
                  } else if (e.key === "Enter" && searchMatches.length > 0) {
                    e.preventDefault();
                    focusSemanticNode(searchMatches[0].id);
                    setSearchOpen(false);
                  }
                }}
                placeholder={t("branch.semSearchPlaceholder")}
                aria-label={t("branch.semSearchPlaceholder")}
                className="h-7 w-44 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] pr-6 pl-6 text-[11px] text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:w-56 focus:border-[var(--pb-accent)] focus:bg-[var(--pb-elevated)] focus:outline-none transition-all"
              />
              {searchQuery && (
                <button
                  type="button"
                  onClick={() => {
                    setSearchQuery("");
                    searchInputRef.current?.focus();
                  }}
                  aria-label={t("common.close")}
                  className="absolute right-1.5 rounded p-0.5 text-[var(--pb-text-faint)] hover:text-[var(--pb-text)]"
                >
                  <X className="h-3 w-3" />
                </button>
              )}
            </div>
            {searchOpen && searchQuery.trim() && (
              <div className="absolute top-full left-0 z-30 mt-1 w-72 overflow-hidden rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] p-1 shadow-[var(--pb-shadow-lg)]">
                {searchMatches.length === 0 ? (
                  <p className="px-2.5 py-2 text-[11px] text-[var(--pb-text-faint)]">
                    {t("branch.semSearchNoMatch")}
                  </p>
                ) : (
                  <div className="max-h-60 overflow-y-auto">
                    {searchMatches.map((node) => (
                      <button
                        key={node.id}
                        type="button"
                        onClick={() => {
                          focusSemanticNode(node.id);
                          setSearchOpen(false);
                        }}
                        className="flex w-full items-center gap-1.5 rounded-lg px-2 py-1.5 text-left text-[11px] text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                      >
                        <span
                          className={`shrink-0 rounded border px-1 py-px font-mono text-[9px] uppercase leading-none ${levelBadgeClass(node.level)}`}
                        >
                          {node.level}
                        </span>
                        <span className="min-w-0 flex-1 truncate font-medium">
                          {node.label}
                        </span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
          </div>
        )}
        <div className="ml-auto flex items-center gap-1.5">
          {progress && (
            <span className="inline-flex items-center gap-1 font-mono text-[10.5px] text-[var(--pb-text-muted)]">
              <Loader2 className="h-3 w-3 animate-spin" />
              {progress.total > 0
                ? t("branch.semProgress", {
                    done: progress.done,
                    total: progress.total,
                  })
                : progress.message}
            </span>
          )}
          {enabled && graph && (
            <>
              <select
                value={overlayKey}
                onChange={(e) => setOverlayKey(e.target.value)}
                aria-label={t("branch.semDiffOverlay")}
                title={t("branch.semDiffOverlay")}
                className="max-w-[160px] rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-1.5 py-1 font-mono text-[11px] text-[var(--pb-text)] focus:outline-none"
              >
                <option value="">
                  {overlayOptions.length
                    ? t("branch.semDiffOverlay")
                    : t("branch.semNoOverlay")}
                </option>
                {overlayOptions.map((o) => (
                  <option key={o.key} value={o.key}>
                    {o.label}
                  </option>
                ))}
              </select>
              {overlayKey && impacted.size > 0 && (
                <>
                  <span className="font-mono text-[10.5px] text-amber-500">
                    {t("branch.semChanged", { count: impacted.size })}
                  </span>
                  <button
                    type="button"
                    aria-pressed={impactedOnly}
                    onClick={() => setImpactedOnly((v) => !v)}
                    className={`inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-0.5 text-[10.5px] font-medium transition-all active:scale-95 ${
                      impactedOnly
                        ? "border-amber-500/50 bg-amber-500/15 text-amber-600 dark:text-amber-300"
                        : "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                    }`}
                  >
                    <Filter className="h-2.5 w-2.5" />
                    <span>{t("branch.semImpactedOnly")}</span>
                  </button>
                </>
              )}
              <button
                type="button"
                disabled={building}
                onClick={() => void runBuild()}
                className={btn}
              >
                {building ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <RefreshCw className="h-3.5 w-3.5" />
                )}
                {building ? t("branch.semBuilding") : t("branch.semRebuild")}
              </button>
              <button
                type="button"
                onClick={() => void fitView({ padding: 0.12, duration: 250 })}
                title="Fit graph to view"
                aria-label="Fit graph to view"
                className="rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-1 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
              >
                <Maximize2 className="h-3 w-3" />
              </button>
            </>
          )}
        </div>
      </div>

      {error && (
        <div className="shrink-0 border-b border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] px-3 py-1.5 text-[11px] text-[var(--pb-danger)]">
          {error}
        </div>
      )}

      <div className="relative min-h-0 flex-1">
        <ReactFlow
          nodes={flowNodes}
          edges={flowEdges}
          nodeTypes={nodeTypes}
          onNodeClick={(_e, n) => {
            if (n.type === "semUtil") {
              const util = (n.data as UtilData).util;
              onOpenEvidence?.(util.evidence, util.evidence.symbol_name);
              return;
            }
            const sem = byId.get(n.id);
            if (!sem) return;
            setSelectedId(sem.id);
            if (sem.level === "l2" && n.type === "semLeaf")
              toggleExpand(sem.id);
          }}
          onNodeDoubleClick={(_e, n) => {
            const sem = byId.get(n.id);
            if (sem?.level === "l2") toggleExpand(sem.id);
          }}
          onPaneClick={() => setSelectedId(null)}
          colorMode={theme}
          nodesConnectable={false}
          onlyRenderVisibleElements
          minZoom={0.08}
          maxZoom={2}
          proOptions={{ hideAttribution: true }}
        >
          <Background
            variant={BackgroundVariant.Dots}
            color={
              theme === "light"
                ? "rgba(15,15,18,0.12)"
                : "rgba(255,255,255,0.09)"
            }
            gap={18}
            size={1.2}
          />
          {graph && (
            <Controls
              style={{ bottom: 52 }}
              showInteractive={false}
              className="!m-2.5 !rounded-lg !border !border-[var(--pb-border)] !bg-[var(--pb-elevated)] !shadow-[var(--pb-shadow-md)] [&_button]:!border-[var(--pb-border)] [&_button]:!bg-[var(--pb-elevated)] [&_button]:!text-[var(--pb-text-muted)] [&_svg]:!fill-current"
            />
          )}
        </ReactFlow>

        {selected && (
          <SemanticInspector
            node={selected}
            parentLabel={
              selected.parent_id
                ? byId.get(selected.parent_id)?.label
                : undefined
            }
            refreshing={refreshingIds.has(selected.id)}
            onClose={() => setSelectedId(null)}
            onRefresh={() => refreshNode(selected.id)}
            onShowSymbols={() => void handleShowSymbols(selected.id)}
            onOpenEvidence={(ev) => onOpenEvidence?.(ev, selected.label)}
            onToggleExpand={
              selected.level === "l2"
                ? () => toggleExpand(selected.id)
                : undefined
            }
            onAsk={onAskNode ? () => onAskNode(selected) : undefined}
            isExpanded={expanded.has(selected.id)}
          />
        )}

        {emptyState && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center p-6">
            {emptyState}
          </div>
        )}
      </div>

      {graph && (
        <div className="pb-glass absolute right-3 bottom-3 left-3 z-20 flex items-center gap-2 rounded-full px-3 py-1.5 text-[11px]">
          <button
            type="button"
            aria-pressed={showUtils}
            onClick={() => setShowUtils((v) => !v)}
            disabled={graph.utilities.length === 0}
            className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 font-medium transition-all active:scale-95 disabled:opacity-40 ${
              showUtils
                ? "border-[var(--pb-accent)]/40 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                : "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            }`}
          >
            <Wrench className="h-3 w-3" />
            {t("branch.semUtils")}
            <span className="font-mono text-[10px] opacity-70">
              {graph.utilities.length}
            </span>
          </button>
          {expanded.size > 0 && (
            <button
              type="button"
              onClick={() => setExpanded(new Set())}
              className="inline-flex items-center gap-1 text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
            >
              <ChevronDown className="h-3 w-3" />
              {t("branch.semCollapse")} ({expanded.size})
            </button>
          )}
          <span className="ml-auto font-mono text-[10px] text-[var(--pb-text-faint)]">
            {graph.files_scanned} files{graph.truncated ? " (truncated)" : ""}
          </span>
        </div>
      )}
    </div>
  );
}

function EmptyCard({
  title,
  hint,
  children,
}: {
  title: string;
  hint: string;
  children?: ReactNode;
}) {
  return (
    <div className="pointer-events-auto max-w-md rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/95 p-6 text-center shadow-[var(--pb-shadow-md)] backdrop-blur-sm">
      <div className="mx-auto mb-3 flex h-12 w-12 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)]">
        <Layers className="h-6 w-6 text-[var(--pb-accent)]" />
      </div>
      <h3 className="text-sm font-semibold tracking-tight text-[var(--pb-text)]">
        {title}
      </h3>
      <p className="mt-1.5 text-xs leading-relaxed text-[var(--pb-text-muted)]">
        {hint}
      </p>
      <div className="mt-3 flex justify-center">{children}</div>
    </div>
  );
}

function SemanticInspector({
  node,
  parentLabel,
  refreshing,
  isExpanded,
  onClose,
  onRefresh,
  onShowSymbols,
  onOpenEvidence,
  onToggleExpand,
  onAsk,
}: {
  node: SemanticNode;
  parentLabel?: string;
  refreshing: boolean;
  isExpanded: boolean;
  onClose: () => void;
  onRefresh: () => void;
  onShowSymbols: () => void;
  onOpenEvidence: (ev: SymbolEvidence) => void;
  onToggleExpand?: () => void;
  onAsk?: () => void;
}) {
  const { t } = useTranslation();
  const small =
    "inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text)] transition-all hover:bg-[var(--pb-hover)] active:scale-95 disabled:opacity-50";
  return (
    <aside className="pb-glass absolute top-2.5 right-2.5 bottom-14 z-10 flex w-[300px] max-w-[calc(100%-20px)] flex-col overflow-hidden rounded-xl border border-[var(--pb-border-strong)] bg-[var(--pb-elevated)]/97 shadow-[var(--pb-shadow-md)] backdrop-blur-sm">
      <div className="flex items-start gap-2 border-b border-[var(--pb-border)] px-3 py-2">
        <span
          className={`mt-0.5 rounded border px-1 py-px font-mono text-[9px] uppercase leading-none ${levelBadgeClass(node.level)}`}
        >
          {node.level}
        </span>
        <div className="min-w-0 flex-1">
          <h4 className="text-[13px] font-semibold leading-snug text-[var(--pb-text)]">
            {node.label}
          </h4>
          {parentLabel && (
            <p className="truncate text-[10.5px] text-[var(--pb-text-faint)]">
              ↑ {parentLabel}
            </p>
          )}
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label="Close"
          className="rounded p-0.5 text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)]"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-3 py-2">
        <p className="text-[11.5px] leading-relaxed text-[var(--pb-text)]">
          {node.summary}
        </p>
        {node.is_stale && (
          <div className="mt-2 flex items-center gap-2 rounded-lg border border-orange-500/30 bg-orange-500/10 px-2 py-1.5 text-[10.5px] text-orange-600 dark:text-orange-400">
            <StaleDot title={t("branch.semStale")} />
            <span className="flex-1">{t("branch.semStale")}</span>
            <button
              type="button"
              disabled={refreshing}
              onClick={onRefresh}
              className={small}
            >
              {refreshing ? (
                <Loader2 className="h-3 w-3 animate-spin" />
              ) : (
                <RefreshCw className="h-3 w-3" />
              )}
              {t("branch.semRefreshNode")}
            </button>
          </div>
        )}
        <div className="mt-2 flex flex-wrap gap-1.5">
          <button type="button" onClick={onShowSymbols} className={small}>
            <Code2 className="h-3 w-3" />
            {t("branch.semShowSymbols")}
          </button>
          {onToggleExpand && (
            <button type="button" onClick={onToggleExpand} className={small}>
              {isExpanded ? (
                <ChevronDown className="h-3 w-3" />
              ) : (
                <ChevronRight className="h-3 w-3" />
              )}
              {isExpanded ? t("branch.semCollapse") : t("branch.semExpand")}
            </button>
          )}
          {onAsk && (
            <button
              type="button"
              onClick={onAsk}
              className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)] transition-all hover:brightness-110 active:scale-95"
            >
              <Sparkles className="h-3 w-3" />
              {t("branch.semAskNode")}
            </button>
          )}
        </div>
        <p className="mt-2 font-mono text-[9.5px] text-[var(--pb-text-faint)]">
          {t("branch.semLabelSource", { source: node.label_source })}
          {node.shared_callers_count > 0 &&
            ` · ${t("branch.semSharedCallers", { count: node.shared_callers_count })}`}
        </p>
        <h5 className="mt-3 mb-1 text-[10.5px] font-semibold uppercase tracking-wide text-[var(--pb-text-muted)]">
          {t("branch.semEvidence")}
        </h5>
        <ul className="flex flex-col gap-0.5">
          {node.evidence.map((ev) => (
            <li key={`${ev.symbol_id}`}>
              <button
                type="button"
                onClick={() => onOpenEvidence(ev)}
                className="group flex w-full items-center gap-1.5 rounded-md px-1.5 py-1 text-left font-mono text-[10.5px] text-[var(--pb-text)] hover:bg-[var(--pb-hover)]"
                title={`@${ev.path}:${ev.start_line}-${ev.end_line}`}
              >
                <span className="min-w-0 flex-1 truncate">
                  {ev.symbol_name}
                </span>
                <span className="shrink-0 text-[var(--pb-text-faint)]">
                  {fileBasename(ev.path)}:{ev.start_line}-{ev.end_line}
                </span>
                <ExternalLink className="h-2.5 w-2.5 shrink-0 opacity-0 group-hover:opacity-70" />
              </button>
            </li>
          ))}
        </ul>
        {node.collapsed_utils.length > 0 && (
          <>
            <h5 className="mt-3 mb-1 text-[10.5px] font-semibold uppercase tracking-wide text-[var(--pb-text-muted)]">
              {t("branch.semUtils")}
            </h5>
            <p className="font-mono text-[10.5px] leading-relaxed text-[var(--pb-text-muted)]">
              {node.collapsed_utils.join(", ")}
            </p>
          </>
        )}
      </div>
    </aside>
  );
}

export function SemanticTreeCanvas(props: SemanticTreeCanvasProps) {
  return (
    <ReactFlowProvider>
      <SemanticTreeCanvasInner {...props} />
    </ReactFlowProvider>
  );
}
