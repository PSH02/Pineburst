import { layout as dagreLayout, graphlib } from "@dagrejs/dagre";
import {
  Background,
  BackgroundVariant,
  Controls,
  Handle,
  MarkerType,
  MiniMap,
  Position,
  ReactFlow,
  ReactFlowProvider,
  useEdgesState,
  useNodesState,
  useReactFlow,
  type Edge,
  type Node,
  type NodeProps,
  type NodeTypes,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import {
  ArrowLeft,
  ArrowRight,
  ArrowRightLeft,
  Clock,
  Copy,
  Crosshair,
  ExternalLink,
  FileText,
  GitBranch,
  Layers,
  Loader2,
  Maximize2,
  Pause,
  Play,
  Search,
  SkipBack,
  SkipForward,
  X,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
} from "react";
import { useTranslation } from "../i18n";
import { queryBranch } from "../lib/api";
import type {
  AgentSession,
  BranchGraph,
  BranchNode,
  CatalogEntry,
  SemanticNode,
  TrajectoryEvent,
  TrajectoryKind,
} from "../types/pineburst";
import {
  copyToClipboardForAgent,
  formatBranchNodeForAgent,
} from "../utils/agentCopy";
import {
  FruitAvatar,
  PineappleMascot,
  getFruitPastelColor,
  resolveAgentFruit,
  statusToFruitExpression,
  type FruitKind,
} from "./FruitIcons";
import { SemanticTreeCanvas } from "./SemanticTreeCanvas";

export interface BranchCanvasProps {
  graph: BranchGraph | null;
  onSelectNode?: (node: BranchNode) => void;
  activeFilePath?: string | null;
  trajectory?: TrajectoryEvent[];
  agents?: AgentSession[];
  onReplayEvent?: (ev: TrajectoryEvent | null) => void;
  theme?: "dark" | "light";
  includeDocs?: boolean;
  catalogEntries?: CatalogEntry[];
  changedPaths?: string[];
  requestedSemanticNode?: { id: string; nonce: number } | null;
  onAskSemanticNode?: (node: SemanticNode) => void;
}

type LayoutDirection = "LR" | "TB";

interface BranchHistoryEntry {
  path: string;
  symbol: string;
  depth: 1 | 2;
  includeDocs: boolean;
}

const MAX_BRANCH_HISTORY = 30;

function isNonSymbolBranchNode(node: BranchNode): boolean {
  const nodeType = (node.node_type || node.kind || "").toLowerCase();
  return nodeType === "doc" || nodeType === "docs" || nodeType === "research";
}

export interface ReplayNodeBadge {
  fruit: FruitKind;
  color: string;
  action: TrajectoryKind;
  isCurrent: boolean;
  agentName: string;
}

type SymbolNodeData = {
  branchNode: BranchNode;
  direction: LayoutDirection;
  isReplayActive?: boolean;
  replayBadge?: ReplayNodeBadge;
  isDimmed?: boolean;
  onCopyNode?: (node: BranchNode) => void;
};

type SymbolFlowNode = Node<SymbolNodeData, "symbolNode">;

const NODE_WIDTH = 240;
const NODE_HEIGHT = 62;

function fileBasename(filePath: string): string {
  const parts = filePath.split(/[\\/]/);
  return parts[parts.length - 1] || filePath;
}

function normalizePath(filePath: string): string {
  return filePath
    .trim()
    .replace(/\\/g, "/")
    .replace(/^\.\//, "")
    .replace(/\/+/g, "/");
}

function rangesOverlap(
  aStart: number,
  aEnd: number,
  bStart: number,
  bEnd: number,
): boolean {
  const normAEnd = Math.max(aStart, aEnd);
  const normBEnd = Math.max(bStart, bEnd);
  return aStart <= normBEnd && normAEnd >= bStart;
}

function symbolMatchesNode(
  symbolName: string | null | undefined,
  nodeLabel: string,
): boolean {
  if (!symbolName) return false;
  const cleanSym = symbolName.trim();
  if (!cleanSym) return false;
  if (nodeLabel === cleanSym) return true;
  return (
    nodeLabel.endsWith(`::${cleanSym}`) ||
    nodeLabel.endsWith(`.${cleanSym}`) ||
    cleanSym.endsWith(`::${nodeLabel}`) ||
    cleanSym.endsWith(`.${nodeLabel}`)
  );
}

function matchNodesForEvent(
  nodes: BranchNode[],
  ev: TrajectoryEvent,
): BranchNode[] {
  const targetPath = normalizePath(ev.path);
  const fileNodes = nodes.filter((n) => normalizePath(n.path) === targetPath);
  if (fileNodes.length === 0) return [];

  const symMatches = fileNodes.filter((n) =>
    symbolMatchesNode(ev.symbol_name, n.label),
  );
  if (symMatches.length > 0) return symMatches;

  const lineMatches = fileNodes.filter((n) =>
    rangesOverlap(n.start_line, n.end_line, ev.start_line, ev.end_line),
  );
  if (lineMatches.length > 0) return lineMatches;

  return fileNodes;
}

function resolveEventVisuals(
  ev: TrajectoryEvent,
  agents: AgentSession[],
): { fruit: FruitKind; color: string; agentName: string } {
  const session = agents.find((a) => a.id === ev.agent_id);
  const fruit = resolveAgentFruit(
    ev.agent_id,
    ev.agent_avatar || session?.avatar,
  );
  const color = ev.agent_color || session?.color || getFruitPastelColor(fruit);
  const agentName = ev.agent_name || session?.name || ev.agent_id;
  return { fruit, color, agentName };
}

function formatReplayTime(isoTimestamp: string): string {
  const date = new Date(isoTimestamp);
  if (Number.isNaN(date.getTime())) {
    const match = isoTimestamp.match(/\d{2}:\d{2}:\d{2}/);
    return match ? match[0] : isoTimestamp;
  }
  const hh = String(date.getHours()).padStart(2, "0");
  const mm = String(date.getMinutes()).padStart(2, "0");
  const ss = String(date.getSeconds()).padStart(2, "0");
  return `${hh}:${mm}:${ss}`;
}

function getTrajectoryKindBadgeClass(kind: TrajectoryKind): string {
  switch (kind) {
    case "edit":
      return "border-[var(--pb-warning)]/30 bg-[var(--pb-warning-soft)] text-amber-700 dark:text-amber-300";
    case "open":
      return "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]";
    case "read":
    default:
      return "border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300";
  }
}

function computeReplayBadges(
  graphNodes: BranchNode[],
  trajectory: TrajectoryEvent[],
  replayIndex: number | null,
  agents: AgentSession[],
): {
  badgesByNodeId: Map<string, ReplayNodeBadge>;
  visitedByPath: Map<string, TrajectoryEvent>;
} {
  const badgesByNodeId = new Map<string, ReplayNodeBadge>();
  const visitedByPath = new Map<string, TrajectoryEvent>();

  if (
    replayIndex === null ||
    trajectory.length === 0 ||
    graphNodes.length === 0
  ) {
    return { badgesByNodeId, visitedByPath };
  }

  const clampedIdx = Math.min(Math.max(0, replayIndex), trajectory.length - 1);
  const slice = trajectory.slice(0, clampedIdx + 1);
  const graphPathSet = new Set(graphNodes.map((n) => normalizePath(n.path)));
  const visitedByNodeId = new Map<string, TrajectoryEvent>();

  for (const ev of slice) {
    const normPath = normalizePath(ev.path);
    if (!graphPathSet.has(normPath)) continue;
    visitedByPath.set(normPath, ev);
    const matched = matchNodesForEvent(graphNodes, ev);
    for (const node of matched) {
      visitedByNodeId.set(node.id, ev);
    }
  }

  const activeStep = trajectory[clampedIdx];
  const activeMatchIds = new Set(
    matchNodesForEvent(graphNodes, activeStep).map((n) => n.id),
  );

  for (const node of graphNodes) {
    const isCurrent = activeMatchIds.has(node.id);
    const ev = isCurrent
      ? activeStep
      : (visitedByNodeId.get(node.id) ?? undefined);
    if (!ev) continue;

    const visuals = resolveEventVisuals(ev, agents);
    badgesByNodeId.set(node.id, {
      fruit: visuals.fruit,
      color: visuals.color,
      action: ev.kind,
      isCurrent,
      agentName: visuals.agentName,
    });
  }

  return { badgesByNodeId, visitedByPath };
}

function getEdgeStyle(
  relation: string,
  theme: "dark" | "light",
): {
  stroke: string;
  labelColor: string;
  animated: boolean;
} {
  const isLight = theme === "light";
  switch (relation.toLowerCase()) {
    case "calls":
      return {
        stroke: isLight ? "#059669" : "#34D399",
        labelColor: isLight ? "#047857" : "#6EE7B7",
        animated: false,
      };
    case "called_by":
      return {
        stroke: isLight ? "#0284C7" : "#38BDF8",
        labelColor: isLight ? "#0369A1" : "#7DD3FC",
        animated: false,
      };
    case "references":
      return {
        stroke: isLight ? "#D97706" : "#FBBF24",
        labelColor: isLight ? "#B45309" : "#FCD34D",
        animated: false,
      };
    default:
      return {
        stroke: isLight ? "#71717A" : "#71717A",
        labelColor: isLight ? "#52525B" : "#A1A1AA",
        animated: false,
      };
  }
}

function getSourceBadgeClass(source: string): string {
  const lower = source.toLowerCase();
  if (lower.includes("lsp")) {
    return "border-[var(--pb-accent)]/30 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]";
  }
  if (lower.includes("hybrid")) {
    return "border-sky-500/30 bg-sky-500/10 text-sky-700 dark:text-sky-300";
  }
  return "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]";
}

function getArchStatusMeta(
  archStatus: string | null | undefined,
  t: ReturnType<typeof useTranslation>["t"],
): { label: string; className: string } | null {
  const normalized = archStatus?.trim().toLowerCase();
  if (!normalized) return null;
  switch (normalized) {
    case "canonical":
      return {
        label: t("branch.archCanonical"),
        className:
          "border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]",
      };
    case "do_not_mimic":
      return {
        label: t("branch.archDoNotMimic"),
        className:
          "border-[var(--pb-danger)]/35 bg-[var(--pb-danger-soft)] text-[var(--pb-danger)]",
      };
    case "frozen":
      return {
        label: t("branch.archFrozen"),
        className:
          "border-[var(--pb-warning)]/35 bg-[var(--pb-warning-soft)] text-[var(--pb-warning)]",
      };
    default:
      return {
        label: archStatus!.trim(),
        className:
          "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)]",
      };
  }
}

function SymbolNodeCard({ data, selected }: NodeProps<SymbolFlowNode>) {
  const {
    branchNode: node,
    direction,
    isReplayActive,
    replayBadge,
    isDimmed,
  } = data;
  const accent =
    replayBadge?.color ??
    (node.is_root || selected ? "var(--pb-accent)" : "var(--pb-border-strong)");
  return (
    <div
      title={`${node.path}:${node.start_line}-${node.end_line}`}
      className={`pb-symbol-node relative cursor-pointer rounded-lg bg-[var(--pb-elevated)] px-3 py-2.5 shadow-[var(--pb-shadow-sm)] ${isDimmed && !isReplayActive ? "opacity-[0.18] hover:opacity-100" : ""} ${selected ? "ring-1 ring-[var(--pb-accent)]/35" : ""}`}
      style={{
        width: NODE_WIDTH,
        minHeight: NODE_HEIGHT,
        borderLeft: `2.5px solid ${accent}`,
      }}
    >
      <Handle
        type="target"
        position={direction === "LR" ? Position.Left : Position.Top}
        className="!h-1.5 !w-1.5 !border-0 !bg-[var(--pb-text-faint)]"
      />
      <div className="truncate text-[12.5px] font-medium text-[var(--pb-text)]">
        {node.label}
      </div>
      <div className="mt-1 truncate font-mono text-[10.5px] text-[var(--pb-text-muted)]">
        {fileBasename(node.path)}:{node.start_line}
      </div>
      <Handle
        type="source"
        position={direction === "LR" ? Position.Right : Position.Bottom}
        className="!h-1.5 !w-1.5 !border-0 !bg-[var(--pb-text-faint)]"
      />
    </div>
  );
}

const nodeTypes: NodeTypes = {
  symbolNode: SymbolNodeCard,
};

function layoutBranchGraph(
  graph: BranchGraph,
  direction: LayoutDirection,
  theme: "dark" | "light",
): { nodes: SymbolFlowNode[]; edges: Edge[] } {
  const g = new graphlib.Graph();
  g.setDefaultEdgeLabel(() => ({}));
  g.setGraph({
    rankdir: direction,
    nodesep: 42,
    ranksep: 88,
    marginx: 24,
    marginy: 24,
  });

  const nodeIds = new Set<string>();
  for (const node of graph.nodes) {
    nodeIds.add(node.id);
    g.setNode(node.id, { width: NODE_WIDTH, height: NODE_HEIGHT });
  }

  for (const edge of graph.edges) {
    if (nodeIds.has(edge.source) && nodeIds.has(edge.target)) {
      g.setEdge(edge.source, edge.target);
    }
  }

  dagreLayout(g);

  const nodes: SymbolFlowNode[] = graph.nodes.map((branchNode) => {
    const pos = g.node(branchNode.id);
    return {
      id: branchNode.id,
      type: "symbolNode",
      position: {
        x: (pos?.x ?? 0) - NODE_WIDTH / 2,
        y: (pos?.y ?? 0) - NODE_HEIGHT / 2,
      },
      data: {
        branchNode,
        direction,
      },
    };
  });

  const isLight = theme === "light";
  const edges: Edge[] = graph.edges
    .filter((e) => nodeIds.has(e.source) && nodeIds.has(e.target))
    .map((edge) => {
      const styleMeta = getEdgeStyle(edge.relation, theme);
      return {
        id: edge.id,
        source: edge.source,
        target: edge.target,
        type: "smoothstep",
        animated: styleMeta.animated,
        label: edge.relation,
        style: {
          stroke: styleMeta.stroke,
          strokeWidth: 1.75,
        },
        labelStyle: {
          fill: styleMeta.labelColor,
          fontSize: 10,
          fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace",
          fontWeight: 500,
        },
        labelShowBg: true,
        labelBgStyle: {
          fill: isLight ? "#FFFFFF" : "#18181C",
          fillOpacity: 0.94,
          stroke: isLight
            ? "rgba(15, 15, 18, 0.14)"
            : "rgba(255, 255, 255, 0.14)",
          strokeWidth: 1,
        },
        labelBgPadding: [6, 3] as [number, number],
        labelBgBorderRadius: 6,
        markerEnd: {
          type: MarkerType.ArrowClosed,
          color: styleMeta.stroke,
          width: 16,
          height: 16,
        },
      };
    });

  return { nodes, edges };
}

function BranchCanvasInner({
  graph,
  onSelectNode,
  activeFilePath,
  trajectory = [],
  agents = [],
  onReplayEvent,
  theme = "dark",
  includeDocs: includeDocsProp = false,
  catalogEntries = [],
  changedPaths = [],
  requestedSemanticNode = null,
  onAskSemanticNode,
}: BranchCanvasProps) {
  const { t } = useTranslation();
  const { fitView } = useReactFlow();
  const [direction, setDirection] = useState<LayoutDirection>("LR");
  const canvasWrapRef = useRef<HTMLDivElement | null>(null);
  const [isCompactCanvas, setIsCompactCanvas] = useState(false);

  useEffect(() => {
    const el = canvasWrapRef.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const updateSize = () => {
      const rect = el.getBoundingClientRect();
      setIsCompactCanvas(rect.width < 540 || rect.height < 300);
    };
    updateSize();
    const ro = new ResizeObserver(updateSize);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const [localGraph, setLocalGraph] = useState<BranchGraph | null>(null);
  const effectiveGraph = localGraph ?? graph;
  const [viewMode, setViewMode] = useState<"symbol" | "semantic">("symbol");
  const [historyStack, setHistoryStack] = useState<BranchHistoryEntry[]>([]);
  const [historyIndex, setHistoryIndex] = useState<number>(-1);
  const historyIndexRef = useRef(historyIndex);
  historyIndexRef.current = historyIndex;
  const historyStackRef = useRef(historyStack);
  historyStackRef.current = historyStack;

  const pushHistoryEntry = useCallback((entry: BranchHistoryEntry) => {
    setHistoryStack((prev) => {
      const currentIdx = historyIndexRef.current;
      const current = prev[currentIdx];
      if (
        current &&
        current.path === entry.path &&
        current.symbol === entry.symbol &&
        current.depth === entry.depth &&
        current.includeDocs === entry.includeDocs
      ) {
        return prev;
      }
      const trimmed = prev.slice(0, currentIdx + 1);
      trimmed.push(entry);
      const next =
        trimmed.length > MAX_BRANCH_HISTORY
          ? trimmed.slice(trimmed.length - MAX_BRANCH_HISTORY)
          : trimmed;
      const nextIdx = next.length - 1;
      historyIndexRef.current = nextIdx;
      setHistoryIndex(nextIdx);
      return next;
    });
  }, []);

  useEffect(() => {
    if (requestedSemanticNode && requestedSemanticNode.nonce > 0) {
      setViewMode("semantic");
    }
  }, [requestedSemanticNode]);

  const [pathInput, setPathInput] = useState<string>(
    () => graph?.path ?? activeFilePath ?? "",
  );
  const [symbolInput, setSymbolInput] = useState<string>(
    () => graph?.root_symbol ?? "",
  );
  const [depthInput, setDepthInput] = useState<1 | 2>(() =>
    graph?.depth === 2 ? 2 : 1,
  );
  const [includeDocs, setIncludeDocs] = useState<boolean>(includeDocsProp);
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [queryError, setQueryError] = useState<string | null>(null);

  const [replayIndex, setReplayIndex] = useState<number | null>(null);
  const [isPlaying, setIsPlaying] = useState(false);
  const [syncCode, setSyncCode] = useState(true);

  useEffect(() => {
    setIncludeDocs(includeDocsProp);
  }, [includeDocsProp]);

  const onReplayEventRef = useRef(onReplayEvent);
  onReplayEventRef.current = onReplayEvent;
  const lastEmittedRef = useRef<TrajectoryEvent | null>(null);

  const hasTrajectory = trajectory.length > 0;
  const isReplayActive = replayIndex !== null && hasTrajectory;
  const clampedReplayIndex = isReplayActive
    ? Math.min(Math.max(0, replayIndex), trajectory.length - 1)
    : null;
  const activeStep =
    clampedReplayIndex !== null ? trajectory[clampedReplayIndex] : null;
  const readoutIndex =
    clampedReplayIndex !== null
      ? clampedReplayIndex
      : hasTrajectory
        ? trajectory.length - 1
        : null;
  const readoutStep = readoutIndex !== null ? trajectory[readoutIndex] : null;

  useEffect(() => {
    if (!hasTrajectory && (replayIndex !== null || isPlaying)) {
      setIsPlaying(false);
      setReplayIndex(null);
    }
  }, [hasTrajectory, replayIndex, isPlaying]);

  useEffect(() => {
    if (clampedReplayIndex !== null && syncCode) {
      const step = trajectory[clampedReplayIndex] ?? null;
      if (step && lastEmittedRef.current !== step) {
        lastEmittedRef.current = step;
        onReplayEventRef.current?.(step);
      }
    } else if (lastEmittedRef.current !== null) {
      lastEmittedRef.current = null;
      onReplayEventRef.current?.(null);
    }
  }, [clampedReplayIndex, syncCode, trajectory]);

  useEffect(() => {
    if (!isPlaying || !hasTrajectory) return;
    const timer = window.setInterval(() => {
      setReplayIndex((prev) => {
        if (prev === null) {
          if (trajectory.length <= 1) {
            setIsPlaying(false);
          }
          return 0;
        }
        if (prev >= trajectory.length - 1) {
          setIsPlaying(false);
          return prev;
        }
        const next = prev + 1;
        if (next >= trajectory.length - 1) {
          setIsPlaying(false);
        }
        return next;
      });
    }, 900);
    return () => window.clearInterval(timer);
  }, [isPlaying, hasTrajectory, trajectory.length]);

  useEffect(() => {
    if (graph) {
      setLocalGraph(null);
      setPathInput(graph.path);
      setSymbolInput(graph.root_symbol);
      const nextDepth: 1 | 2 = graph.depth === 2 ? 2 : 1;
      setDepthInput(nextDepth);
      pushHistoryEntry({
        path: graph.path,
        symbol: graph.root_symbol,
        depth: nextDepth,
        includeDocs: includeDocsProp,
      });
    }
  }, [graph, includeDocsProp, pushHistoryEntry]);

  useEffect(() => {
    if (!effectiveGraph || effectiveGraph.nodes.length === 0) {
      setSelectedNodeId(null);
      return;
    }
    setSelectedNodeId((prev) => {
      if (prev && effectiveGraph.nodes.some((n) => n.id === prev)) {
        return prev;
      }
      return (
        effectiveGraph.nodes.find((n) => n.is_root)?.id ??
        effectiveGraph.nodes[0]?.id ??
        null
      );
    });
  }, [effectiveGraph]);

  useEffect(() => {
    if (activeFilePath && !pathInput) {
      setPathInput(activeFilePath);
    }
  }, [activeFilePath, pathInput]);

  const nodeRelationsById = useMemo(() => {
    const map = new Map<
      string,
      { callers: BranchNode[]; callees: BranchNode[] }
    >();
    if (!effectiveGraph) return map;
    const nodeById = new Map(effectiveGraph.nodes.map((n) => [n.id, n]));
    for (const n of effectiveGraph.nodes) {
      map.set(n.id, { callers: [], callees: [] });
    }
    for (const edge of effectiveGraph.edges) {
      const src = nodeById.get(edge.source);
      const tgt = nodeById.get(edge.target);
      if (!src || !tgt) continue;
      const rel = edge.relation.toLowerCase();
      if (rel === "called_by") {
        const srcRel = map.get(src.id);
        const tgtRel = map.get(tgt.id);
        if (srcRel && !srcRel.callers.some((c) => c.id === tgt.id)) {
          srcRel.callers.push(tgt);
        }
        if (tgtRel && !tgtRel.callees.some((c) => c.id === src.id)) {
          tgtRel.callees.push(src);
        }
      } else {
        const srcRel = map.get(src.id);
        const tgtRel = map.get(tgt.id);
        if (srcRel && !srcRel.callees.some((c) => c.id === tgt.id)) {
          srcRel.callees.push(tgt);
        }
        if (tgtRel && !tgtRel.callers.some((c) => c.id === src.id)) {
          tgtRel.callers.push(src);
        }
      }
    }
    return map;
  }, [effectiveGraph]);

  const handleCopyNodeForAgent = useCallback(
    (node: BranchNode) => {
      const rel = nodeRelationsById.get(node.id) ?? {
        callers: [],
        callees: [],
      };
      const formatted = formatBranchNodeForAgent({
        node,
        callers: rel.callers,
        callees: rel.callees,
      });
      void copyToClipboardForAgent(formatted, `${node.label} (${node.kind})`);
    },
    [nodeRelationsById],
  );

  const selectedNode = useMemo(() => {
    if (!effectiveGraph || !selectedNodeId) return null;
    return effectiveGraph.nodes.find((n) => n.id === selectedNodeId) ?? null;
  }, [effectiveGraph, selectedNodeId]);

  const layouted = useMemo(() => {
    if (!effectiveGraph || effectiveGraph.nodes.length === 0) {
      return { nodes: [] as SymbolFlowNode[], edges: [] as Edge[] };
    }
    return layoutBranchGraph(effectiveGraph, direction, theme);
  }, [effectiveGraph, direction, theme]);

  const replayData = useMemo(
    () =>
      computeReplayBadges(
        effectiveGraph?.nodes ?? [],
        trajectory,
        clampedReplayIndex,
        agents,
      ),
    [effectiveGraph?.nodes, trajectory, clampedReplayIndex, agents],
  );

  const replayDataRef = useRef(replayData);
  replayDataRef.current = replayData;
  const isReplayActiveRef = useRef(isReplayActive);
  isReplayActiveRef.current = isReplayActive;
  const handleCopyNodeRef = useRef(handleCopyNodeForAgent);
  handleCopyNodeRef.current = handleCopyNodeForAgent;

  const focusedNodeIds = useMemo(() => {
    if (!selectedNodeId || isReplayActive) return null;
    const rel = nodeRelationsById.get(selectedNodeId);
    const set = new Set<string>([selectedNodeId]);
    if (rel) {
      for (const c of rel.callers) set.add(c.id);
      for (const c of rel.callees) set.add(c.id);
    }
    return set;
  }, [selectedNodeId, isReplayActive, nodeRelationsById]);

  const [nodes, setNodes, onNodesChange] = useNodesState<SymbolFlowNode>(
    layouted.nodes,
  );
  const [edges, setEdges, onEdgesChange] = useEdgesState<Edge>(layouted.edges);

  useEffect(() => {
    setNodes(
      layouted.nodes.map((node) => ({
        ...node,
        selected: node.id === selectedNodeId,
        data: {
          ...node.data,
          isReplayActive: isReplayActiveRef.current,
          replayBadge: replayDataRef.current.badgesByNodeId.get(node.id),
          isDimmed: Boolean(focusedNodeIds && !focusedNodeIds.has(node.id)),
          onCopyNode: (n) => handleCopyNodeRef.current(n),
        },
      })),
    );
    setEdges(
      layouted.edges.map((edge) => {
        if (!focusedNodeIds || !selectedNodeId) return edge;
        const isAdjacent =
          edge.source === selectedNodeId || edge.target === selectedNodeId;
        return {
          ...edge,
          label: isAdjacent ? edge.label : undefined,
          zIndex: isAdjacent ? 5 : 0,
          style: {
            ...edge.style,
            opacity: isAdjacent ? 1 : 0.18,
          },
        };
      }),
    );
  }, [
    layouted.nodes,
    layouted.edges,
    setNodes,
    setEdges,
    selectedNodeId,
    focusedNodeIds,
  ]);

  useEffect(() => {
    setNodes((prev) =>
      prev.map((node) => ({
        ...node,
        data: {
          ...node.data,
          isReplayActive,
          replayBadge: replayData.badgesByNodeId.get(node.id),
          isDimmed: Boolean(focusedNodeIds && !focusedNodeIds.has(node.id)),
        },
      })),
    );
  }, [isReplayActive, replayData, focusedNodeIds, setNodes]);

  useEffect(() => {
    if (!effectiveGraph || effectiveGraph.nodes.length === 0) return;
    const timer = window.setTimeout(() => {
      void fitView({ padding: isCompactCanvas ? 0.14 : 0.22, duration: 250 });
    }, 30);
    return () => window.clearTimeout(timer);
  }, [effectiveGraph, direction, isCompactCanvas, fitView]);

  const handleExitReplay = () => {
    setIsPlaying(false);
    setReplayIndex(null);
    lastEmittedRef.current = null;
    onReplayEventRef.current?.(null);
  };

  const handleStepPrev = () => {
    if (!hasTrajectory) return;
    setIsPlaying(false);
    setReplayIndex((prev) => {
      if (prev === null) return trajectory.length - 1;
      return Math.max(0, prev - 1);
    });
  };

  const handleStepNext = () => {
    if (!hasTrajectory) return;
    setIsPlaying(false);
    setReplayIndex((prev) => {
      if (prev === null) return 0;
      return Math.min(trajectory.length - 1, prev + 1);
    });
  };

  const handleTogglePlay = () => {
    if (!hasTrajectory) return;
    if (isPlaying) {
      setIsPlaying(false);
      return;
    }
    if (trajectory.length <= 1) {
      setReplayIndex(0);
      setIsPlaying(false);
      return;
    }
    if (
      clampedReplayIndex === null ||
      clampedReplayIndex >= trajectory.length - 1
    ) {
      setReplayIndex(0);
    }
    setIsPlaying(true);
  };

  const handleScrubChange = (nextIndex: number) => {
    if (!hasTrajectory) return;
    setIsPlaying(false);
    const bounded = Math.min(Math.max(0, nextIndex), trajectory.length - 1);
    setReplayIndex(bounded);
  };

  const runBranchQuery = useCallback(
    async (
      targetPath: string,
      targetSymbol: string,
      targetDepth: 1 | 2,
      nextIncludeDocs: boolean,
      pushHistory = true,
    ) => {
      setLoading(true);
      setQueryError(null);
      try {
        const result = await queryBranch({
          path: targetPath,
          symbol_name: targetSymbol,
          depth: targetDepth,
          includeDocs: nextIncludeDocs,
        });
        setLocalGraph(result);
        if (pushHistory) {
          pushHistoryEntry({
            path: targetPath,
            symbol: targetSymbol,
            depth: targetDepth,
            includeDocs: nextIncludeDocs,
          });
        }
      } catch (err: unknown) {
        setQueryError(err instanceof Error ? err.message : String(err));
      } finally {
        setLoading(false);
      }
    },
    [pushHistoryEntry],
  );

  const handleRecenterNode = useCallback(
    (node: BranchNode) => {
      if (isNonSymbolBranchNode(node)) {
        onSelectNode?.(node);
        return;
      }
      setPathInput(node.path);
      setSymbolInput(node.label);
      void runBranchQuery(node.path, node.label, depthInput, includeDocs, true);
    },
    [depthInput, includeDocs, onSelectNode, runBranchQuery],
  );

  const canGoBack = historyIndex > 0;
  const canGoForward =
    historyIndex >= 0 && historyIndex < historyStack.length - 1;

  const handleHistoryNavigate = useCallback(
    (delta: -1 | 1) => {
      const stack = historyStackRef.current;
      const nextIdx = historyIndexRef.current + delta;
      if (nextIdx < 0 || nextIdx >= stack.length) return;
      const entry = stack[nextIdx];
      historyIndexRef.current = nextIdx;
      setHistoryIndex(nextIdx);
      setPathInput(entry.path);
      setSymbolInput(entry.symbol);
      setDepthInput(entry.depth);
      setIncludeDocs(entry.includeDocs);
      void runBranchQuery(
        entry.path,
        entry.symbol,
        entry.depth,
        entry.includeDocs,
        false,
      );
    },
    [runBranchQuery],
  );

  useEffect(() => {
    if (viewMode !== "symbol") return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (!e.altKey || e.metaKey || e.ctrlKey) return;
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
      if (e.code === "BracketLeft" || e.key === "[") {
        if (historyIndexRef.current > 0) {
          e.preventDefault();
          handleHistoryNavigate(-1);
        }
      } else if (e.code === "BracketRight" || e.key === "]") {
        if (
          historyIndexRef.current >= 0 &&
          historyIndexRef.current < historyStackRef.current.length - 1
        ) {
          e.preventDefault();
          handleHistoryNavigate(1);
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [viewMode, handleHistoryNavigate]);

  const handleTraceSubmit = async (event: FormEvent) => {
    event.preventDefault();
    const cleanPath = pathInput.trim();
    const cleanSymbol = symbolInput.trim();
    if (!cleanPath || !cleanSymbol) {
      setQueryError("Enter both a file path and a symbol name.");
      return;
    }
    await runBranchQuery(cleanPath, cleanSymbol, depthInput, includeDocs);
  };

  const handleToggleIncludeDocs = async () => {
    const next = !includeDocs;
    setIncludeDocs(next);
    const cleanPath = (pathInput.trim() || effectiveGraph?.path || "").trim();
    const cleanSymbol = (
      symbolInput.trim() ||
      effectiveGraph?.root_symbol ||
      ""
    ).trim();
    if (cleanPath && cleanSymbol) {
      await runBranchQuery(cleanPath, cleanSymbol, depthInput, next);
    }
  };

  const hasGraph = Boolean(effectiveGraph && effectiveGraph.nodes.length > 0);
  const readoutVisuals = readoutStep
    ? resolveEventVisuals(readoutStep, agents)
    : null;
  const activeStepVisuals = activeStep
    ? resolveEventVisuals(activeStep, agents)
    : null;
  const sliderMax = Math.max(0, trajectory.length - 1);
  const sliderValue = clampedReplayIndex ?? sliderMax;
  const progressPct =
    sliderMax > 0 ? (sliderValue / sliderMax) * 100 : hasTrajectory ? 100 : 0;

  const selectedRelations = selectedNode
    ? (nodeRelationsById.get(selectedNode.id) ?? { callers: [], callees: [] })
    : { callers: [], callees: [] };
  const selectedArchMeta = selectedNode
    ? getArchStatusMeta(selectedNode.arch_status, t)
    : null;

  const catalogSymbolOptions = useMemo(() => {
    const targetPath = (pathInput.trim() || activeFilePath || "").trim();
    const matched = catalogEntries.find((e) => e.path === targetPath);
    if (matched && matched.symbols.length > 0) {
      return matched.symbols.slice(0, 40);
    }
    const all = new Set<string>();
    for (const entry of catalogEntries) {
      for (const sym of entry.symbols) {
        all.add(sym);
        if (all.size >= 40) break;
      }
      if (all.size >= 40) break;
    }
    return Array.from(all);
  }, [catalogEntries, pathInput, activeFilePath]);

  const suggestedSymbolChips = useMemo(() => {
    const chips: Array<{ path: string; symbol: string }> = [];
    const seen = new Set<string>();
    const pushFromEntry = (entry: CatalogEntry | undefined) => {
      if (!entry) return;
      for (const sym of entry.symbols) {
        const key = `${entry.path}::${sym}`;
        if (!seen.has(key)) {
          seen.add(key);
          chips.push({ path: entry.path, symbol: sym });
          if (chips.length >= 8) return;
        }
      }
    };
    if (activeFilePath) {
      pushFromEntry(catalogEntries.find((e) => e.path === activeFilePath));
    }
    for (const p of changedPaths) {
      if (chips.length >= 8) break;
      pushFromEntry(catalogEntries.find((e) => e.path === p));
    }
    for (const entry of catalogEntries) {
      if (chips.length >= 8) break;
      pushFromEntry(entry);
    }
    return chips;
  }, [catalogEntries, activeFilePath, changedPaths]);

  const viewModeToggle = (
    <div
      role="tablist"
      aria-label="Graph view mode"
      className="inline-flex shrink-0 items-center rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-0.5"
    >
      {(
        [
          ["symbol", GitBranch, t("branch.symbolMode")],
          ["semantic", Layers, t("branch.semanticMode")],
        ] as const
      ).map(([mode, Icon, label]) => (
        <button
          key={mode}
          type="button"
          role="tab"
          aria-selected={viewMode === mode}
          onClick={() => setViewMode(mode)}
          className={`inline-flex items-center gap-1 rounded-md px-2 py-0.5 text-[11px] font-medium transition-all active:scale-95 ${
            viewMode === mode
              ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
              : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
          }`}
        >
          <Icon className="h-3 w-3" />
          {label}
        </button>
      ))}
    </div>
  );

  if (viewMode === "semantic") {
    return (
      <SemanticTreeCanvas
        theme={theme}
        toolbarLead={viewModeToggle}
        focusNodeRequest={requestedSemanticNode}
        onAskNode={onAskSemanticNode}
        onOpenEvidence={(ev) =>
          onSelectNode?.({
            id: ev.symbol_id,
            label: ev.symbol_name,
            kind: "symbol",
            path: ev.path,
            start_line: ev.start_line,
            end_line: ev.end_line,
            is_root: false,
          })
        }
        onShowSymbols={(semanticBranch) => {
          setPathInput(semanticBranch.path);
          setSymbolInput(semanticBranch.root_symbol);
          setSelectedNodeId(null);
          setViewMode("symbol");
          if (semanticBranch.nodes.length <= 1) {
            // A single-symbol bundle: show its regular callers/callees trace instead.
            void runBranchQuery(
              semanticBranch.path,
              semanticBranch.root_symbol,
              depthInput,
              includeDocs,
            );
          } else {
            setLocalGraph(semanticBranch);
          }
        }}
      />
    );
  }

  return (
    <div className="relative flex h-full w-full flex-col bg-[var(--pb-bg)]">
      {/* Top search + graph metadata strip */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-[var(--pb-border)] bg-[var(--pb-surface)] px-3 py-2">
        <div className="flex shrink-0 items-center gap-1.5">
          {viewModeToggle}
          <div className="inline-flex shrink-0 items-center rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-0.5">
            <button
              type="button"
              onClick={() => handleHistoryNavigate(-1)}
              disabled={!canGoBack || loading}
              title={t("branch.historyBack")}
              aria-label={t("branch.historyBack")}
              className="rounded-md p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-35"
            >
              <ArrowLeft className="h-3 w-3" />
            </button>
            <button
              type="button"
              onClick={() => handleHistoryNavigate(1)}
              disabled={!canGoForward || loading}
              title={t("branch.historyForward")}
              aria-label={t("branch.historyForward")}
              className="rounded-md p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-35"
            >
              <ArrowRight className="h-3 w-3" />
            </button>
          </div>
        </div>
        <form
          onSubmit={(e) => void handleTraceSubmit(e)}
          className="flex min-w-[min(100%,320px)] flex-1 flex-nowrap items-center gap-1.5"
        >
          <input
            type="text"
            list="pine-graph-paths"
            value={pathInput}
            onChange={(e) => setPathInput(e.target.value)}
            placeholder="src/main.rs"
            aria-label="File path"
            className="min-w-[84px] max-w-[180px] flex-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2 py-1 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-text-muted)] focus:outline-none"
          />
          <datalist id="pine-graph-paths">
            {catalogEntries.slice(0, 60).map((entry) => (
              <option key={entry.path} value={entry.path} />
            ))}
          </datalist>
          <input
            type="text"
            list="pine-graph-symbols"
            value={symbolInput}
            onChange={(e) => setSymbolInput(e.target.value)}
            placeholder="symbol_name"
            aria-label="Symbol name"
            className="min-w-[78px] max-w-[150px] flex-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-2 py-1 font-mono text-xs text-[var(--pb-text)] placeholder:text-[var(--pb-text-faint)] focus:border-[var(--pb-text-muted)] focus:outline-none"
          />
          <datalist id="pine-graph-symbols">
            {catalogSymbolOptions.map((sym) => (
              <option key={sym} value={sym} />
            ))}
          </datalist>
          <select
            value={depthInput}
            onChange={(e) =>
              setDepthInput(Number(e.target.value) === 2 ? 2 : 1)
            }
            aria-label="Trace depth"
            className="shrink-0 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] px-1.5 py-1 font-mono text-xs text-[var(--pb-text)] focus:border-[var(--pb-text-muted)] focus:outline-none"
          >
            <option value={1}>{t("branch.depth", { depth: 1 })}</option>
            <option value={2}>{t("branch.depth", { depth: 2 })}</option>
          </select>
          <button
            type="button"
            onClick={() => void handleToggleIncludeDocs()}
            disabled={loading}
            aria-pressed={includeDocs}
            title={t("branch.includeDocs")}
            className={`inline-flex shrink-0 items-center gap-1.5 rounded-full border px-2.5 py-1 text-[11px] font-medium transition-all active:scale-95 disabled:opacity-50 ${
              includeDocs
                ? "border-[var(--pb-accent)]/40 bg-[var(--pb-accent-soft)] text-[var(--pb-accent)]"
                : "border-[var(--pb-border-strong)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
            }`}
          >
            <FileText className="h-3 w-3" />
            <span>{t("branch.includeDocs")}</span>
          </button>
          <button
            type="submit"
            disabled={loading}
            className="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-[var(--pb-primary-bg)] px-2.5 py-1 text-xs font-medium text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95 disabled:opacity-50"
          >
            {loading ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Search className="h-3.5 w-3.5" />
            )}
            <span>Trace</span>
          </button>
        </form>

        {effectiveGraph && (
          <div className="flex min-w-0 max-w-full flex-nowrap items-center gap-1.5 rounded-xl border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2.5 py-1 text-xs tabular-nums shadow-[var(--pb-shadow-sm)]">
            <div className="flex min-w-0 items-center gap-1.5">
              <GitBranch className="h-3.5 w-3.5 shrink-0 text-[var(--pb-accent)]" />
              <span className="truncate font-mono font-semibold text-[var(--pb-text)]">
                {effectiveGraph.root_symbol}
              </span>
            </div>
            <span className="shrink-0 text-[var(--pb-border-strong)]">|</span>
            <span className="shrink-0 font-mono text-[11px] text-[var(--pb-text-muted)]">
              d{effectiveGraph.depth}
            </span>
            <span
              className={`shrink-0 rounded-md border px-1.5 py-0.5 font-mono text-[10px] leading-none ${getSourceBadgeClass(
                effectiveGraph.source,
              )}`}
            >
              {effectiveGraph.source}
            </span>
            <span className="shrink-0 font-mono text-[11px] text-[var(--pb-text-muted)]">
              {effectiveGraph.nodes.length}n · {effectiveGraph.edges.length}e
            </span>
            <button
              type="button"
              onClick={() =>
                setDirection((prev) => (prev === "LR" ? "TB" : "LR"))
              }
              title={`Switch layout direction (${direction === "LR" ? "Top-Bottom" : "Left-Right"})`}
              className="inline-flex shrink-0 items-center gap-1 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            >
              <ArrowRightLeft className="h-2.5 w-2.5" />
              <span>{direction}</span>
            </button>
            <button
              type="button"
              onClick={() =>
                void fitView({
                  padding: isCompactCanvas ? 0.14 : 0.22,
                  duration: 250,
                })
              }
              title="Fit graph to view"
              aria-label="Fit graph to view"
              className="shrink-0 rounded-md border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-1 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
            >
              <Maximize2 className="h-3 w-3" />
            </button>
          </div>
        )}
      </div>

      {queryError && (
        <div className="shrink-0 border-b border-[var(--pb-danger)]/30 bg-[var(--pb-danger-soft)] px-3 py-1.5 text-[11px] text-[var(--pb-danger)]">
          {queryError}
        </div>
      )}

      <div ref={canvasWrapRef} className="relative min-h-0 flex-1">
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onNodeClick={(_event, rfNode) => {
            setSelectedNodeId(rfNode.data.branchNode.id);
            onSelectNode?.(rfNode.data.branchNode);
          }}
          onNodeDoubleClick={(_event, rfNode) => {
            handleRecenterNode(rfNode.data.branchNode);
          }}
          onPaneClick={() => setSelectedNodeId(null)}
          colorMode={theme}
          fitView
          fitViewOptions={{ padding: isCompactCanvas ? 0.14 : 0.22 }}
          minZoom={0.2}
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

          {hasGraph && (
            <>
              <Controls
                style={{ bottom: hasTrajectory ? 100 : 50 }}
                showInteractive={false}
                className={`${
                  isCompactCanvas
                    ? "!m-2 [&_button]:!h-6 [&_button]:!w-6"
                    : "!m-2.5"
                } !rounded-lg !border !border-[var(--pb-border)] !bg-[var(--pb-elevated)] !shadow-[var(--pb-shadow-md)] [&_button]:!border-[var(--pb-border)] [&_button]:!bg-[var(--pb-elevated)] [&_button]:!text-[var(--pb-text-muted)] [&_button:hover]:!bg-[var(--pb-hover)] [&_button:hover]:!text-[var(--pb-text)] [&_svg]:!fill-current`}
              />
              {!isCompactCanvas && (
                <MiniMap
                  pannable
                  zoomable
                  style={{
                    width: 112,
                    height: 72,
                    bottom: hasTrajectory ? 100 : 50,
                  }}
                  bgColor={theme === "light" ? "#F7F7F8" : "#111114"}
                  maskColor={
                    theme === "light"
                      ? "rgba(244, 244, 245, 0.72)"
                      : "rgba(10, 10, 12, 0.72)"
                  }
                  nodeColor={(n) => {
                    const data = n.data as SymbolNodeData | undefined;
                    if (data?.replayBadge) return data.replayBadge.color;
                    if (data?.branchNode?.is_root && !data?.isReplayActive) {
                      return theme === "light" ? "#059669" : "#34D399";
                    }
                    return theme === "light" ? "#D4D4D8" : "#3F3F46";
                  }}
                  className="!m-2.5 !rounded-lg !border !border-[var(--pb-border)] !bg-[var(--pb-elevated)] !shadow-[var(--pb-shadow-md)]"
                />
              )}
            </>
          )}
        </ReactFlow>

        {/* Selected Node Floating Metadata & Agent Copy Bar */}
        {hasGraph && selectedNode && (
          <div className="pb-glass pointer-events-auto absolute top-2.5 left-2.5 z-10 flex max-w-[calc(100%-20px)] flex-wrap items-center gap-2 rounded-xl px-2.5 py-1.5 text-[11px] shadow-[var(--pb-shadow-md)] backdrop-blur-sm">
            <span className="truncate font-mono font-semibold text-[var(--pb-text)]">
              {selectedNode.label}
            </span>
            <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
              {fileBasename(selectedNode.path)}:{selectedNode.start_line}
            </span>
            {selectedArchMeta && (
              <span
                className={`rounded border px-1.5 py-0.5 text-[9.5px] font-medium leading-none ${selectedArchMeta.className}`}
              >
                {selectedArchMeta.label}
              </span>
            )}
            <span className="font-mono text-[10px] tabular-nums text-[var(--pb-text-muted)]">
              {t("branch.callers")}: {selectedRelations.callers.length} ·{" "}
              {t("branch.callees")}: {selectedRelations.callees.length}
            </span>
            <div className="flex items-center gap-1">
              {!isNonSymbolBranchNode(selectedNode) && (
                <button
                  type="button"
                  disabled={loading}
                  onClick={() => handleRecenterNode(selectedNode)}
                  className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-accent)]/35 bg-[var(--pb-accent-soft)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-accent)] transition-all hover:brightness-110 active:scale-95 disabled:opacity-50"
                >
                  <Crosshair className="h-3 w-3" />
                  <span>{t("branch.traceHere")}</span>
                </button>
              )}
              <button
                type="button"
                onClick={() => handleCopyNodeForAgent(selectedNode)}
                className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border-strong)] bg-[var(--pb-surface)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text)] transition-all hover:bg-[var(--pb-hover)] active:scale-95"
              >
                <Copy className="h-3 w-3" />
                <span>{t("branch.copyNodeContext")}</span>
              </button>
              {onSelectNode && (
                <button
                  type="button"
                  onClick={() => onSelectNode(selectedNode)}
                  className="inline-flex items-center gap-1 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2 py-0.5 text-[10.5px] font-medium text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95"
                >
                  <ExternalLink className="h-3 w-3" />
                  <span>{t("branch.openInCode")}</span>
                </button>
              )}
            </div>
          </div>
        )}

        {/* Empty State */}
        {!hasGraph && (
          <div className="pointer-events-none absolute inset-0 flex items-center justify-center p-6">
            <div className="pointer-events-auto max-w-md rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-elevated)]/95 p-6 text-center shadow-[var(--pb-shadow-md)] backdrop-blur-sm">
              <div className="mx-auto mb-3 flex h-14 w-14 items-center justify-center rounded-2xl border border-[var(--pb-border)] bg-[var(--pb-surface)] shadow-[var(--pb-shadow-sm)]">
                <PineappleMascot expression="standby" size={34} />
              </div>
              <h3 className="text-sm font-semibold tracking-tight text-[var(--pb-text)]">
                {t("branch.noGraph")}
              </h3>
              <p className="mt-1.5 text-xs leading-relaxed text-[var(--pb-text-muted)]">
                {t("branch.noGraphHint")}
              </p>
              {suggestedSymbolChips.length > 0 && (
                <div className="mt-3 flex flex-wrap justify-center gap-1.5">
                  {suggestedSymbolChips.map((chip) => (
                    <button
                      key={`${chip.path}::${chip.symbol}`}
                      type="button"
                      onClick={() => {
                        setPathInput(chip.path);
                        setSymbolInput(chip.symbol);
                        void runBranchQuery(
                          chip.path,
                          chip.symbol,
                          depthInput,
                          includeDocs,
                        );
                      }}
                      title={`${chip.path} · ${chip.symbol}`}
                      className="rounded-lg border border-[var(--pb-border)] bg-[var(--pb-surface)] px-2 py-1 font-mono text-[11px] text-[var(--pb-text)] transition-colors hover:border-[var(--pb-accent)]/50 hover:bg-[var(--pb-accent-soft)] hover:text-[var(--pb-accent)]"
                    >
                      {chip.symbol}
                    </button>
                  ))}
                </div>
              )}
              <p className="mt-2 font-mono text-[10.5px] text-[var(--pb-text-faint)]">
                pine_graph
              </p>
            </div>
          </div>
        )}
      </div>

      {/* Floating replay controls keep the graph at full canvas height. */}
      <div className="pb-glass absolute right-3 bottom-3 left-3 z-20 rounded-xl px-3 py-2">
        {!hasTrajectory ? (
          <div className="flex items-center justify-between gap-2 text-[11px] text-[var(--pb-text-faint)]">
            <div className="flex items-center gap-2">
              <Clock className="h-3.5 w-3.5 text-[var(--pb-text-faint)]" />
              <span className="font-medium text-[var(--pb-text-muted)]">
                {t("branch.timelineReplay")}
              </span>
              <span className="text-[var(--pb-border-strong)]">·</span>
              <span>No agent trajectory events recorded yet</span>
            </div>
            <span className="inline-flex items-center gap-1.5 rounded-md border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2 py-0.5 text-[10px] font-medium text-[var(--pb-text-muted)]">
              <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-accent)]" />
              Live
            </span>
          </div>
        ) : (
          <div className="flex flex-col gap-2">
            <div className="flex flex-wrap items-center gap-2">
              {/* Segmented Live / Replay Indicator */}
              <div className="inline-flex items-center rounded-lg border border-[var(--pb-border)] bg-[var(--pb-subtle)] p-0.5">
                <button
                  type="button"
                  onClick={handleExitReplay}
                  className={`inline-flex items-center gap-1.5 rounded-md px-2 py-1 text-[11px] font-medium transition-all active:scale-95 ${
                    !isReplayActive
                      ? "bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                      : "text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                  }`}
                  title="Switch to Live mode"
                >
                  <span
                    className={`h-1.5 w-1.5 rounded-full ${
                      !isReplayActive
                        ? "bg-[var(--pb-accent)]"
                        : "bg-[var(--pb-text-faint)]"
                    }`}
                  />
                  <span>Live</span>
                </button>

                {isReplayActive && (
                  <div className="inline-flex items-center gap-1 rounded-md bg-[var(--pb-elevated)] px-2 py-1 text-[11px] font-medium text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]">
                    <span className="h-1.5 w-1.5 rounded-full bg-[var(--pb-warning)]" />
                    <span>Replay</span>
                    <button
                      type="button"
                      onClick={handleExitReplay}
                      className="ml-0.5 inline-flex items-center gap-0.5 rounded px-1 py-0.5 text-[10px] text-[var(--pb-text-muted)] transition-colors hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)]"
                      title="Exit Replay and return to Live mode"
                    >
                      <X className="h-2.5 w-2.5" />
                      <span>Exit</span>
                    </button>
                  </div>
                )}
              </div>

              {/* Playback Controls */}
              <div className="flex items-center gap-1">
                <button
                  type="button"
                  onClick={handleStepPrev}
                  disabled={clampedReplayIndex === 0}
                  aria-label="Previous step"
                  title="Previous step"
                  className="rounded-md p-1.5 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-35"
                >
                  <SkipBack className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={handleTogglePlay}
                  aria-label={isPlaying ? t("branch.pause") : t("branch.play")}
                  title={isPlaying ? t("branch.pause") : t("branch.play")}
                  className="rounded-md bg-[var(--pb-primary-bg)] p-1.5 text-[var(--pb-primary-text)] shadow-[var(--pb-shadow-sm)] transition-all hover:bg-[var(--pb-primary-hover)] active:scale-95"
                >
                  {isPlaying ? (
                    <Pause className="h-3.5 w-3.5" />
                  ) : (
                    <Play className="h-3.5 w-3.5" />
                  )}
                </button>
                <button
                  type="button"
                  onClick={handleStepNext}
                  disabled={clampedReplayIndex === trajectory.length - 1}
                  aria-label="Next step"
                  title="Next step"
                  className="rounded-md p-1.5 text-[var(--pb-text-muted)] transition-all hover:bg-[var(--pb-hover)] hover:text-[var(--pb-text)] active:scale-95 disabled:cursor-not-allowed disabled:opacity-35"
                >
                  <SkipForward className="h-3.5 w-3.5" />
                </button>
              </div>

              {/* Interactive Scrubber Slider with per-agent pastel color ticks */}
              <div className="relative flex h-6 min-w-[140px] flex-1 items-center px-1.5">
                <div className="pointer-events-none absolute inset-x-1.5 top-1/2 h-1 -translate-y-1/2 overflow-hidden rounded-full bg-[var(--pb-border-strong)]">
                  <div
                    className="h-full rounded-full transition-all duration-150"
                    style={{
                      width: `${progressPct}%`,
                      backgroundColor: isReplayActive
                        ? (activeStepVisuals?.color ?? "var(--pb-accent)")
                        : "var(--pb-accent)",
                      opacity: isReplayActive ? 0.75 : 0.45,
                    }}
                  />
                </div>

                {/* Per-agent pastel tick markers */}
                <div className="pointer-events-none absolute inset-x-1.5 top-1/2 h-4 -translate-y-1/2">
                  {trajectory.map((ev, idx) => {
                    const visuals = resolveEventVisuals(ev, agents);
                    const pct =
                      trajectory.length > 1
                        ? (idx / (trajectory.length - 1)) * 100
                        : 50;
                    const isTickCurrent = clampedReplayIndex === idx;
                    return (
                      <span
                        key={ev.id}
                        className={`absolute top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-full transition-all ${
                          isTickCurrent
                            ? "z-10 h-3 w-1.5 opacity-100 ring-1 ring-[var(--pb-elevated)]"
                            : "h-2 w-1 opacity-80"
                        }`}
                        style={{
                          left: `${pct}%`,
                          backgroundColor: visuals.color,
                        }}
                      />
                    );
                  })}
                </div>

                <input
                  type="range"
                  min={0}
                  max={sliderMax}
                  value={sliderValue}
                  onChange={(e) => handleScrubChange(Number(e.target.value))}
                  aria-label={t("branch.timelineReplay")}
                  style={{ background: "transparent" }}
                  className="pine-scrubber relative z-10 w-full"
                />
              </div>

              {/* Sync Code Toggle */}
              <label
                className={`inline-flex cursor-pointer select-none items-center gap-1.5 rounded-lg border px-2 py-1 text-[11px] font-medium transition-colors ${
                  syncCode
                    ? "border-[var(--pb-border-strong)] bg-[var(--pb-elevated)] text-[var(--pb-text)] shadow-[var(--pb-shadow-sm)]"
                    : "border-[var(--pb-border)] bg-[var(--pb-subtle)] text-[var(--pb-text-muted)] hover:text-[var(--pb-text)]"
                }`}
                title="Sync CodeViewer with active replay step"
              >
                <input
                  type="checkbox"
                  checked={syncCode}
                  onChange={(e) => setSyncCode(e.target.checked)}
                  className="h-3 w-3 accent-[var(--pb-accent)]"
                />
                <span>Sync Code</span>
              </label>
            </div>

            {/* Active Step Readout */}
            {readoutStep && readoutVisuals && readoutIndex !== null && (
              <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-[var(--pb-border)] bg-[var(--pb-elevated)] px-2.5 py-1.5 text-[11px]">
                <div className="flex min-w-0 flex-wrap items-center gap-2">
                  <span className="rounded bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] font-semibold tabular-nums text-[var(--pb-text-muted)]">
                    {t("branch.stepCount", {
                      current: readoutIndex + 1,
                      total: trajectory.length,
                    })}
                  </span>

                  <span className="inline-flex items-center gap-1.5">
                    <FruitAvatar
                      fruit={readoutStep.agent_avatar || readoutVisuals.fruit}
                      agentId={readoutStep.agent_id}
                      size={15}
                      expression={statusToFruitExpression(readoutStep.kind)}
                      className="shrink-0"
                    />
                    <span
                      className="inline-block h-1.5 w-1.5 shrink-0 rounded-full"
                      style={{ backgroundColor: readoutVisuals.color }}
                    />
                    <span className="font-medium text-[var(--pb-text)]">
                      {readoutVisuals.agentName}
                    </span>
                  </span>

                  <span
                    className={`rounded border px-1.5 py-0.5 font-mono text-[10px] uppercase leading-none ${getTrajectoryKindBadgeClass(
                      readoutStep.kind,
                    )}`}
                  >
                    {readoutStep.kind}
                  </span>

                  <span className="truncate font-mono tabular-nums text-[var(--pb-text)]">
                    {fileBasename(readoutStep.path)}:{readoutStep.start_line}
                  </span>

                  {readoutStep.symbol_name && (
                    <span className="truncate rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                      {readoutStep.symbol_name}
                    </span>
                  )}

                  {readoutStep.branch_name && (
                    <span className="inline-flex items-center gap-1 truncate rounded border border-[var(--pb-border)] bg-[var(--pb-subtle)] px-1.5 py-0.5 font-mono text-[10px] text-[var(--pb-text-muted)]">
                      <GitBranch className="h-2.5 w-2.5 shrink-0" />
                      <span className="truncate">
                        {readoutStep.branch_name}
                      </span>
                    </span>
                  )}
                </div>

                <span className="shrink-0 font-mono text-[10px] tabular-nums text-[var(--pb-text-faint)]">
                  {formatReplayTime(readoutStep.timestamp)}
                </span>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}

export function BranchCanvas(props: BranchCanvasProps) {
  return (
    <ReactFlowProvider>
      <BranchCanvasInner {...props} />
    </ReactFlowProvider>
  );
}
