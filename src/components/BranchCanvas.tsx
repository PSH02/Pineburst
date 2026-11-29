import type { BranchGraph, BranchNode } from "../types/pineburst";

interface BranchCanvasProps {
  graph: BranchGraph | null;
  onSelectNode?: (node: BranchNode) => void;
}

export function BranchCanvas({ graph, onSelectNode }: BranchCanvasProps) {
  if (!graph) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-zinc-500">
        No active Branch symbol graph. Invoke <code className="mx-1 text-emerald-400">pine_branch</code> to explore references.
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col bg-zinc-950 p-4">
      <div className="mb-3 flex items-center justify-between text-xs text-zinc-400">
        <span>
          Root: <strong className="text-zinc-100">{graph.root_symbol}</strong> (depth {graph.depth})
        </span>
        <span>Source: {graph.source}</span>
      </div>
      <div className="flex flex-wrap gap-2">
        {graph.nodes.map((node) => (
          <button
            key={node.id}
            type="button"
            onClick={() => onSelectNode?.(node)}
            className="rounded border border-zinc-800 bg-zinc-900 px-3 py-1.5 text-left text-xs hover:border-emerald-500/60"
          >
            <div className="font-mono text-zinc-100">{node.label}</div>
            <div className="text-[10px] text-zinc-500">
              {node.path}:{node.start_line}
            </div>
          </button>
        ))}
      </div>
    </div>
  );
}
