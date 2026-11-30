export const FRUIT_KINDS = [
  "orange",
  "peach",
  "lemon",
  "cherry",
  "apple",
  "grape",
  "strawberry",
  "blueberry",
] as const;

export type FruitKind = (typeof FRUIT_KINDS)[number];

export type FruitExpression =
  "neutral" | "standby" | "running" | "verifying" | "verified" | "exhausted";

export function statusToFruitExpression(
  status?: string | null,
): FruitExpression {
  const normalized = status?.trim().toLowerCase();
  switch (normalized) {
    case "reading":
    case "editing":
    case "running":
      return "running";
    case "verifying":
      return "verifying";
    case "verified":
      return "verified";
    case "exhausted":
    case "failed":
      return "exhausted";
    case "idle":
    case "standby":
      return "standby";
    default:
      return "neutral";
  }
}

/**
 * Synced pastel accent colors matching Rust `HubState::AGENT_PALETTE` in exact index order.
 */
export const FRUIT_PASTEL_COLORS: Record<FruitKind, string> = {
  orange: "#FFB36B",
  peach: "#FF9EBB",
  lemon: "#FFE066",
  cherry: "#FF7A8A",
  apple: "#FF8A80",
  grape: "#C49BFF",
  strawberry: "#FF8FA3",
  blueberry: "#7EC8FF",
};

const MASK_64 = 0xffffffffffffffffn;
const utf8Encoder =
  typeof TextEncoder !== "undefined" ? new TextEncoder() : null;

function encodeUtf8Bytes(input: string): Uint8Array {
  if (utf8Encoder) {
    return utf8Encoder.encode(input);
  }
  const encoded = unescape(encodeURIComponent(input));
  const bytes = new Uint8Array(encoded.length);
  for (let i = 0; i < encoded.length; i += 1) {
    bytes[i] = encoded.charCodeAt(i);
  }
  return bytes;
}

/**
 * Computes the deterministic palette index using 64-bit DJB2 hashing,
 * matching Rust `HubState::palette_index` (`hash = 5381; hash = hash.wrapping_mul(33).wrapping_add(byte)`).
 */
export function paletteIndexForAgent(agentId: string): number {
  const bytes = encodeUtf8Bytes(agentId);
  let hash = 5381n;
  for (let i = 0; i < bytes.length; i += 1) {
    hash = (hash * 33n + BigInt(bytes[i])) & MASK_64;
  }
  return Number(hash % BigInt(FRUIT_KINDS.length));
}

export function isFruitKind(
  value: string | null | undefined,
): value is FruitKind {
  if (!value) return false;
  return (FRUIT_KINDS as readonly string[]).includes(value);
}

/**
 * Resolves an agent's fruit avatar from an optional hint or deterministic DJB2 hash of `agentId`.
 */
export function resolveAgentFruit(
  agentId: string,
  avatarHint?: string | null,
): FruitKind {
  if (avatarHint) {
    const normalized = avatarHint.trim().toLowerCase();
    if (isFruitKind(normalized)) {
      return normalized;
    }
  }
  return FRUIT_KINDS[paletteIndexForAgent(agentId)];
}

export function getFruitPastelColor(fruit: FruitKind): string {
  return FRUIT_PASTEL_COLORS[fruit];
}

export const PINEAPPLE_SVG_INNER = [
  '<path d="M11.1 8.9C8.8 8.2 6.4 6.6 5.2 4.6C7.5 4.7 9.9 6.0 11.4 8.3Z" fill="#059669" stroke="#047857" stroke-width="0.9" stroke-linejoin="round"/>',
  '<path d="M12.9 8.9C15.2 8.2 17.6 6.6 18.8 4.6C16.5 4.7 14.1 6.0 12.6 8.3Z" fill="#059669" stroke="#047857" stroke-width="0.9" stroke-linejoin="round"/>',
  '<path d="M11.5 8.8C9.4 7.4 8.0 5.2 7.7 2.8C9.8 3.6 11.3 5.6 11.9 8.3Z" fill="#10B981" stroke="#047857" stroke-width="0.95" stroke-linejoin="round"/>',
  '<path d="M12.5 8.8C14.6 7.4 16.0 5.2 16.3 2.8C14.2 3.6 12.7 5.6 12.1 8.3Z" fill="#10B981" stroke="#047857" stroke-width="0.95" stroke-linejoin="round"/>',
  '<path d="M12 1.6C10.2 3.9 10.3 6.9 12 9.0C13.7 6.9 13.8 3.9 12 1.6Z" fill="#34D399" stroke="#047857" stroke-width="1.0" stroke-linejoin="round"/>',
  '<path d="M12 8.2C16.0 8.2 18.5 11.1 18.5 15.2C18.5 19.6 15.9 22.4 12 22.4C8.1 22.4 5.5 19.6 5.5 15.2C5.5 11.1 8.0 8.2 12 8.2Z" fill="#FDE047" stroke="#B45309" stroke-width="1.25" stroke-linejoin="round"/>',
  '<path d="M7.6 11.7C8.2 10.3 9.4 9.5 10.9 9.2" stroke="#FEF9C3" stroke-width="1.2" stroke-linecap="round"/>',
  '<ellipse cx="8.7" cy="16.4" rx="1.1" ry="0.65" fill="#FB7185" opacity="0.38"/>',
  '<ellipse cx="15.3" cy="16.4" rx="1.1" ry="0.65" fill="#FB7185" opacity="0.38"/>',
  '<circle cx="9.9" cy="15.0" r="1.05" fill="#2A211C"/>',
  '<circle cx="9.55" cy="14.65" r="0.35" fill="#FFFFFF"/>',
  '<circle cx="14.1" cy="15.0" r="1.05" fill="#2A211C"/>',
  '<circle cx="13.75" cy="14.65" r="0.35" fill="#FFFFFF"/>',
  '<path d="M11.35 16.2Q12 16.95 12.65 16.2" stroke="#2A211C" stroke-width="1.0" stroke-linecap="round" fill="none"/>',
].join("");

export const PINEAPPLE_FAVICON_DATA_URI = `data:image/svg+xml,${encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">${PINEAPPLE_SVG_INNER}</svg>`,
)}`;

export interface PineappleLogoProps {
  size?: number;
  className?: string;
}
export function PineappleLogo({ size = 20, className }: PineappleLogoProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      className={className}
      aria-label="Pineburst"
      dangerouslySetInnerHTML={{ __html: PINEAPPLE_SVG_INNER }}
    />
  );
}
export interface PineappleMascotProps extends PineappleLogoProps {
  expression?: FruitExpression;
}
export function PineappleMascot({
  size = 40,
  className,
}: PineappleMascotProps) {
  return <PineappleLogo size={size} className={className} />;
}
export interface FruitAvatarProps {
  fruit?: FruitKind | string | null;
  agentId?: string;
  size?: number;
  className?: string;
  expression?: FruitExpression;
}
export function FruitAvatar({
  fruit,
  agentId,
  size = 16,
  className,
  expression,
}: FruitAvatarProps) {
  const color = FRUIT_PASTEL_COLORS[resolveAgentFruit(agentId ?? "", fruit)];
  return (
    <span
      role="img"
      aria-label={agentId ?? "Agent"}
      className={`inline-flex shrink-0 items-center justify-center ${className ?? ""}`}
      style={{ width: size, height: size }}
    >
      <span
        className={`rounded-full ${expression === "running" || expression === "verifying" ? "animate-pulse" : ""}`}
        style={{
          width: Math.max(6, size * 0.46),
          height: Math.max(6, size * 0.46),
          background: color,
        }}
      />
    </span>
  );
}
export function getFruitSvgMarkup(fruit: FruitKind, size = 16): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 16 16"><circle cx="8" cy="8" r="3.5" fill="${FRUIT_PASTEL_COLORS[fruit]}"/></svg>`;
}
