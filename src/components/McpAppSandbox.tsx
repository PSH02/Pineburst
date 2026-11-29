import { useEffect, useMemo, useRef, useState } from "react";
import { ShieldCheck } from "lucide-react";
import type { RunCommandRequest } from "../types/pineburst";

export interface McpAppSandboxProps {
  uri: string;
  html?: string | null;
  height?: number;
  widgetId?: string;
  onRunCommand?: (req: RunCommandRequest) => void;
  theme?: "dark" | "light";
}

const MIN_HEIGHT = 80;
const MAX_HEIGHT = 720;
const DEFAULT_HEIGHT = 280;

function escapeHtml(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function clampHeight(h: number): number {
  if (!Number.isFinite(h)) return DEFAULT_HEIGHT;
  return Math.max(MIN_HEIGHT, Math.min(MAX_HEIGHT, Math.ceil(h)));
}

function buildThemeStyle(theme: "dark" | "light"): string {
  const isLight = theme === "light";
  const vars = isLight
    ? `
  --pb-bg: #FFFFFF;
  --pb-surface: #F7F7F8;
  --pb-elevated: #FFFFFF;
  --pb-subtle: #F1F1F3;
  --pb-hover: #ECECEF;
  --pb-border: rgba(15, 15, 18, 0.08);
  --pb-border-strong: rgba(15, 15, 18, 0.15);
  --pb-text: #111113;
  --pb-text-muted: #52525B;
  --pb-text-faint: #8E8E93;
  --pb-primary-bg: #18181B;
  --pb-primary-text: #FAFAFA;
  --pb-primary-hover: #27272A;
  --pb-accent: #059669;
  --pb-accent-soft: rgba(5, 150, 105, 0.10);`
    : `
  --pb-bg: #0A0A0C;
  --pb-surface: #111114;
  --pb-elevated: #18181C;
  --pb-subtle: #151519;
  --pb-hover: #1F1F25;
  --pb-border: rgba(255, 255, 255, 0.08);
  --pb-border-strong: rgba(255, 255, 255, 0.14);
  --pb-text: #F4F4F5;
  --pb-text-muted: #A1A1AA;
  --pb-text-faint: #71717A;
  --pb-primary-bg: #F4F4F5;
  --pb-primary-text: #09090B;
  --pb-primary-hover: #FFFFFF;
  --pb-accent: #34D399;
  --pb-accent-soft: rgba(52, 211, 153, 0.12);`;

  return `<style id="pineburst-theme">
:root, [data-theme="${theme}"] {
  color-scheme: ${theme};${vars}
}
html, body {
  background-color: var(--pb-bg);
  color: var(--pb-text);
  font-family: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
  -webkit-font-smoothing: antialiased;
}
</style>`;
}

function buildBridgeScript(uri: string, theme: "dark" | "light"): string {
  const safeUriJson = JSON.stringify(uri).replace(/</g, "\\u003c");
  const safeThemeJson = JSON.stringify(theme);
  return `<script>
(function () {
  var rootEl = document.documentElement;
  if (rootEl) {
    rootEl.setAttribute("data-theme", ${safeThemeJson});
    rootEl.style.colorScheme = ${safeThemeJson};
  }
  var appUri = ${safeUriJson};
  if (!window.pineburst) {
    window.pineburst = {
      uri: appUri,
      theme: ${safeThemeJson},
      runCommand: function (command, opts) {
        var o = opts || {};
        window.parent.postMessage({
          type: "pineburst:run_command",
          uri: appUri,
          label: typeof o.label === "string" && o.label ? o.label : String(command || ""),
          command: String(command || ""),
          cwd: typeof o.cwd === "string" ? o.cwd : undefined,
          inputs: o.inputs && typeof o.inputs === "object" ? o.inputs : undefined,
          destructive: Boolean(o.destructive)
        }, "*");
      },
      resize: function (height) {
        window.parent.postMessage({
          type: "pineburst:resize",
          uri: appUri,
          height: Number(height)
        }, "*");
      }
    };
  }
  function notifyHeight() {
    var root = document.documentElement;
    var body = document.body;
    var h = Math.max(
      body ? body.scrollHeight : 0,
      root ? root.scrollHeight : 0
    );
    if (h > 0) {
      window.parent.postMessage({
        type: "pineburst:resize",
        uri: appUri,
        height: h
      }, "*");
    }
  }
  if (typeof ResizeObserver !== "undefined") {
    window.addEventListener("DOMContentLoaded", function () {
      var target = document.body || document.documentElement;
      if (!target) return;
      var ro = new ResizeObserver(function () {
        notifyHeight();
      });
      ro.observe(target);
      notifyHeight();
    });
  } else {
    window.addEventListener("load", notifyHeight);
  }
})();
</script>`;
}

function buildSandboxedSrcDoc(
  uri: string,
  html?: string | null,
  theme: "dark" | "light" = "dark",
): string {
  const themeStyle = buildThemeStyle(theme);
  const bridge = buildBridgeScript(uri, theme);

  if (!html || html.trim().length === 0) {
    const safeUri = escapeHtml(uri);
    return `<!DOCTYPE html>
<html data-theme="${theme}">
<head>
<meta charset="utf-8" />
${themeStyle}
<style>
  html, body {
    margin: 0;
    padding: 12px;
    font-size: 12px;
    color: var(--pb-text-muted);
  }
  code {
    color: var(--pb-text);
    background: var(--pb-subtle);
    border: 1px solid var(--pb-border);
    border-radius: 4px;
    padding: 1px 5px;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  }
</style>
${bridge}
</head>
<body>
  <div>MCP App Resource: <code>${safeUri}</code></div>
</body>
</html>`;
  }

  const trimmed = html.trim();
  const injection = `${themeStyle}\n${bridge}`;
  const headMatch = trimmed.match(/<head[^>]*>/i);
  if (headMatch && headMatch.index !== undefined) {
    const insertAt = headMatch.index + headMatch[0].length;
    return `${trimmed.slice(0, insertAt)}\n${injection}\n${trimmed.slice(insertAt)}`;
  }

  const htmlMatch = trimmed.match(/<html[^>]*>/i);
  if (htmlMatch && htmlMatch.index !== undefined) {
    const insertAt = htmlMatch.index + htmlMatch[0].length;
    return `${trimmed.slice(0, insertAt)}\n<head>${injection}</head>\n${trimmed.slice(insertAt)}`;
  }

  return `<!DOCTYPE html>
<html data-theme="${theme}">
<head>
<meta charset="utf-8" />
${themeStyle}
<style>
  html, body {
    margin: 0;
    padding: 10px;
    font-size: 12px;
  }
  button {
    cursor: pointer;
    background: var(--pb-primary-bg);
    color: var(--pb-primary-text);
    border: 1px solid var(--pb-border-strong);
    border-radius: 6px;
    padding: 5px 10px;
    font-size: 12px;
    font-weight: 500;
  }
  button:hover {
    background: var(--pb-primary-hover);
  }
</style>
${bridge}
</head>
<body>${trimmed}</body>
</html>`;
}

export function McpAppSandbox({
  uri,
  html,
  height = DEFAULT_HEIGHT,
  widgetId,
  onRunCommand,
  theme = "dark",
}: McpAppSandboxProps) {
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const onRunCommandRef = useRef(onRunCommand);
  onRunCommandRef.current = onRunCommand;

  const [frameHeight, setFrameHeight] = useState<number>(() =>
    clampHeight(height ?? DEFAULT_HEIGHT),
  );

  useEffect(() => {
    setFrameHeight(clampHeight(height ?? DEFAULT_HEIGHT));
  }, [height, uri]);

  const srcDoc = useMemo(
    () => buildSandboxedSrcDoc(uri, html, theme),
    [uri, html, theme],
  );

  useEffect(() => {
    const handleMessage = (event: MessageEvent) => {
      const iframeWindow = iframeRef.current?.contentWindow;
      if (!iframeWindow || event.source !== iframeWindow) {
        return;
      }

      const raw = event.data as Record<string, unknown> | null;
      if (!raw || typeof raw !== "object") {
        return;
      }

      if (raw.type === "pineburst:resize") {
        const nextHeight = Number(raw.height);
        if (Number.isFinite(nextHeight) && nextHeight > 0) {
          setFrameHeight(clampHeight(nextHeight));
        }
        return;
      }

      if (raw.type === "pineburst:run_command") {
        const payload =
          raw.payload && typeof raw.payload === "object"
            ? (raw.payload as Record<string, unknown>)
            : raw;

        const command =
          typeof payload.command === "string" ? payload.command.trim() : "";
        if (!command) return;

        const label =
          typeof payload.label === "string" && payload.label.trim().length > 0
            ? payload.label.trim()
            : command;
        const cwd =
          typeof payload.cwd === "string" && payload.cwd.trim().length > 0
            ? payload.cwd
            : undefined;
        const inputs =
          payload.inputs &&
          typeof payload.inputs === "object" &&
          !Array.isArray(payload.inputs)
            ? (payload.inputs as Record<string, unknown>)
            : undefined;
        const destructive = Boolean(payload.destructive);

        onRunCommandRef.current?.({
          widget_id: widgetId ?? null,
          label,
          command,
          cwd,
          inputs,
          destructive,
        });
      }
    };

    window.addEventListener("message", handleMessage);
    return () => {
      window.removeEventListener("message", handleMessage);
    };
  }, [widgetId]);

  return (
    <div className="overflow-hidden rounded-lg border border-[var(--pb-border)] bg-[var(--pb-bg)]">
      <div className="flex items-center justify-between border-b border-[var(--pb-border)] bg-[var(--pb-subtle)] px-2.5 py-1.5">
        <span
          className="truncate font-mono text-[10px] text-[var(--pb-text-muted)]"
          title={uri}
        >
          {uri}
        </span>
        <span className="ml-2 inline-flex shrink-0 items-center gap-1 rounded-md bg-[var(--pb-accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--pb-accent)]">
          <ShieldCheck className="h-3 w-3" />
          Sandboxed
        </span>
      </div>
      <iframe
        ref={iframeRef}
        title={`MCP App ${uri}`}
        sandbox="allow-scripts"
        srcDoc={srcDoc}
        style={{ height: `${frameHeight}px` }}
        className="block w-full border-0 bg-[var(--pb-bg)]"
      />
    </div>
  );
}
