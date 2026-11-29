import type { BurstPreset } from "../types/pineburst";

interface PresetModalProps {
  open: boolean;
  presets: BurstPreset[];
  onClose: () => void;
  onApplyPreset: (presetId: string) => void;
  onDeletePreset: (presetId: string) => void;
}

export function PresetModal({
  open,
  presets,
  onClose,
  onApplyPreset,
  onDeletePreset,
}: PresetModalProps) {
  if (!open) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4">
      <div className="w-full max-w-md rounded-lg border border-zinc-800 bg-zinc-900 p-4 shadow-xl">
        <div className="mb-3 flex items-center justify-between">
          <h2 className="text-sm font-semibold text-zinc-100">
            Burst Presets (.pineburst.json)
          </h2>
          <button
            type="button"
            onClick={onClose}
            className="text-xs text-zinc-400 hover:text-zinc-100"
          >
            Close
          </button>
        </div>
        {presets.length === 0 ? (
          <p className="text-xs text-zinc-500">No saved presets.</p>
        ) : (
          <ul className="space-y-2">
            {presets.map((preset) => (
              <li
                key={preset.id}
                className="flex items-center justify-between rounded border border-zinc-800 bg-zinc-950 px-3 py-2 text-xs"
              >
                <span className="font-medium text-zinc-200">{preset.name}</span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => onApplyPreset(preset.id)}
                    className="rounded bg-emerald-600 px-2 py-1 text-white hover:bg-emerald-500"
                  >
                    Apply
                  </button>
                  <button
                    type="button"
                    onClick={() => onDeletePreset(preset.id)}
                    className="text-zinc-500 hover:text-red-400"
                  >
                    Delete
                  </button>
                </div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}
