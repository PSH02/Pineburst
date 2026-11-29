import type { AgentSession, CodeLocation } from "../types/pineburst";
import { hubActions, type HubFollowMode } from "../store/useHubStore";

interface HubSidebarProps {
  agents: AgentSession[];
  selectedAgentId: string | null;
  followMode: HubFollowMode;
  history: CodeLocation[];
  activeLocation: CodeLocation | null;
}

export function HubSidebar({
  agents,
  selectedAgentId,
  followMode,
  history,
  activeLocation,
}: HubSidebarProps) {
  return (
    <aside className="flex h-full w-64 shrink-0 flex-col border-r border-zinc-800 bg-zinc-900/60">
      <div className="flex items-center justify-between border-b border-zinc-800 px-3 py-2.5">
        <span className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
          Hub ({agents.length})
        </span>
        <button
          type="button"
          onClick={() =>
            hubActions.setFollowMode(followMode === "follow" ? "pin" : "follow")
          }
          className="rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-xs text-zinc-200 hover:bg-zinc-700"
        >
          {followMode === "follow" ? "Follow" : "Pin"}
        </button>
      </div>

      <div className="space-y-1 border-b border-zinc-800 p-2">
        <button
          type="button"
          onClick={() => hubActions.setSelectedAgentId(null)}
          className={`w-full rounded px-2 py-1.5 text-left text-xs ${
            selectedAgentId === null
              ? "bg-zinc-800 text-zinc-100"
              : "text-zinc-400 hover:bg-zinc-800/50"
          }`}
        >
          All Agents
        </button>
        {agents.map((agent) => (
          <button
            key={agent.id}
            type="button"
            onClick={() => hubActions.setSelectedAgentId(agent.id)}
            className={`flex w-full items-center justify-between rounded px-2 py-1.5 text-left text-xs ${
              selectedAgentId === agent.id
                ? "bg-zinc-800 text-zinc-100"
                : "text-zinc-300 hover:bg-zinc-800/50"
            }`}
          >
            <span className="flex items-center gap-2 truncate">
              <span
                className="h-2 w-2 shrink-0 rounded-full"
                style={{ backgroundColor: agent.color }}
              />
              <span className="truncate">{agent.name}</span>
            </span>
            <span className="text-[10px] uppercase text-zinc-400">
              {agent.status}
            </span>
          </button>
        ))}
      </div>

      <div className="flex-1 overflow-y-auto p-2">
        <div className="mb-1.5 px-1 text-[11px] font-medium uppercase tracking-wider text-zinc-500">
          Recent Locations
        </div>
        {history.length === 0 ? (
          <p className="px-1 text-xs text-zinc-500">No opened locations yet.</p>
        ) : (
          <ul className="space-y-1">
            {history.map((loc, idx) => (
              <li key={`${loc.path}:${loc.start_line}:${idx}`}>
                <button
                  type="button"
                  onClick={() => hubActions.selectLocation(loc)}
                  className={`w-full rounded px-2 py-1.5 text-left text-xs ${
                    activeLocation?.path === loc.path &&
                    activeLocation?.start_line === loc.start_line
                      ? "bg-zinc-800 text-zinc-100"
                      : "text-zinc-400 hover:bg-zinc-800/50"
                  }`}
                >
                  <div className="truncate font-mono text-[11px]">
                    {loc.path}:{loc.start_line}
                  </div>
                  {loc.title && (
                    <div className="truncate text-[11px] text-zinc-500">
                      {loc.title}
                    </div>
                  )}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </aside>
  );
}
