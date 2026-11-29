interface McpAppSandboxProps {
  uri: string;
  html?: string | null;
  height?: number;
}

export function McpAppSandbox({ uri, html, height = 280 }: McpAppSandboxProps) {
  return (
    <div className="overflow-hidden rounded border border-zinc-800 bg-zinc-950">
      <div className="border-b border-zinc-800 px-2 py-1 text-[10px] font-mono text-zinc-500">
        {uri}
      </div>
      <iframe
        title={uri}
        sandbox="allow-scripts"
        srcDoc={html ?? `<p style="color:#a1a1aa;font-family:sans-serif;font-size:12px;">UI Resource: ${uri}</p>`}
        style={{ height: `${height}px` }}
        className="w-full border-0 bg-zinc-950"
      />
    </div>
  );
}
