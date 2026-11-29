import type { CodeLocation, FilePayload, PulseCursor } from "../types/pineburst";

interface CodeViewerProps {
  file: FilePayload | null;
  location: CodeLocation | null;
  pulses: PulseCursor[];
}

export function CodeViewer({ file, location, pulses }: CodeViewerProps) {
  if (!file && !location) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-zinc-500">
        Waiting for an agent to open a file via <code className="mx-1 text-emerald-400">pine_open</code> or <code className="mx-1 text-emerald-400">/pulse</code>.
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col bg-zinc-950">
      <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-2 text-xs text-zinc-400">
        <span className="font-mono text-zinc-200">
          {file?.path ?? location?.path}
        </span>
        <span>
          {pulses.length} active pulse{pulses.length === 1 ? "" : "s"}
        </span>
      </div>
      <pre className="flex-1 overflow-auto p-4 font-mono text-xs leading-6 text-zinc-300">
        {file?.content ?? "Loading file..."}
      </pre>
    </div>
  );
}
