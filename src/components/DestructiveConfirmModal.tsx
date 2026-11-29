import type { RunCommandRequest } from "../types/pineburst";

interface DestructiveConfirmModalProps {
  pendingRequest: RunCommandRequest | null;
  onCancel: () => void;
  onConfirm: (req: RunCommandRequest) => void;
}

export function DestructiveConfirmModal({
  pendingRequest,
  onCancel,
  onConfirm,
}: DestructiveConfirmModalProps) {
  if (!pendingRequest) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
      <div className="w-full max-w-md rounded-lg border border-red-900/70 bg-zinc-900 p-4 shadow-xl">
        <h2 className="mb-2 text-sm font-semibold text-red-400">
          Confirm Destructive Command
        </h2>
        <p className="mb-3 text-xs text-zinc-300">
          This command is marked as destructive. Confirm before executing:
        </p>
        <pre className="mb-4 overflow-x-auto rounded bg-zinc-950 p-2.5 font-mono text-xs text-red-200">
          {pendingRequest.command}
        </pre>
        <div className="flex justify-end gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="rounded border border-zinc-700 px-3 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => onConfirm({ ...pendingRequest, confirmed: true })}
            className="rounded bg-red-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-red-500"
          >
            Run Command
          </button>
        </div>
      </div>
    </div>
  );
}
