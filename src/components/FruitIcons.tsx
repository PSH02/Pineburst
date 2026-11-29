import type { ReactNode } from "react";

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
  | "neutral"
  | "standby"
  | "running"
  | "verifying"
  | "verified"
  | "exhausted";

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
const utf8Encoder = typeof TextEncoder !== "undefined" ? new TextEncoder() : null;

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
  '<path d="M7.2 4.3C7.4 6.7 9.1 8.1 11.2 8.4C10.6 6.3 9.2 4.8 7.2 4.3Z" fill="#10B981" stroke="#059669" stroke-width="1.25" stroke-linejoin="round"/>',
  '<path d="M16.8 4.3C16.6 6.7 14.9 8.1 12.8 8.4C13.4 6.3 14.8 4.8 16.8 4.3Z" fill="#10B981" stroke="#059669" stroke-width="1.25" stroke-linejoin="round"/>',
  '<path d="M12 2.2C10.3 4.4 10.3 7.1 12 8.4C13.7 7.1 13.7 4.4 12 2.2Z" fill="#34D399" stroke="#059669" stroke-width="1.25" stroke-linejoin="round"/>',
  '<rect x="6.5" y="7.8" width="11" height="13.8" rx="5.5" fill="#FCD34D" stroke="#D97706" stroke-width="1.4"/>',
  '<path d="M9.2 10.8L14.8 16.4M14.8 10.8L9.2 16.4M8.4 14.4L12.2 18.2M15.6 14.4L11.8 18.2" stroke="#F59E0B" stroke-width="1.15" stroke-linecap="round" opacity="0.72"/>',
  '<path d="M8.8 11.2A3.2 3.2 0 0 1 11.1 9.3" stroke="#FEF3C7" stroke-width="1.25" stroke-linecap="round"/>',
].join("");

export const PINEAPPLE_FAVICON_DATA_URI = `data:image/svg+xml,${encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">${PINEAPPLE_SVG_INNER}</svg>`,
)}`;

/**
 * Strictly static SVG inner markup keyed off `FruitKind` for safe DOM insertion (e.g. CodeMirror widgets).
 */
const FRUIT_SVG_INNER_MARKUP: Record<FruitKind, string> = {
  orange: [
    '<path d="M12 3.5V6.3" stroke="#78350F" stroke-width="1.4" stroke-linecap="round"/>',
    '<path d="M12 5.4C13.8 3.4 16.4 3.6 17 5.2C15.4 6.6 13.4 6.6 12 5.4Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<circle cx="12" cy="13.8" r="7.2" fill="#FFB36B" stroke="#D97706" stroke-width="1.4"/>',
    '<path d="M8.2 11.4A4.6 4.6 0 0 1 11.2 8.6" stroke="#FFF7ED" stroke-width="1.3" stroke-linecap="round"/>',
    '<circle cx="15.1" cy="15.3" r="0.7" fill="#C2410C" opacity="0.45"/>',
    '<circle cx="13.5" cy="17.1" r="0.6" fill="#C2410C" opacity="0.45"/>',
  ].join(""),
  peach: [
    '<path d="M12.2 5.4C14.2 3.2 16.8 3.6 17.2 5.4C15.5 6.8 13.5 6.6 12.2 5.4Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<path d="M12 7.2C9.6 5.6 5.4 7.1 5.4 11.6C5.4 16.2 9.2 19.8 12 20.8C14.8 19.8 18.6 16.2 18.6 11.6C18.6 7.1 14.4 5.6 12 7.2Z" fill="#FF9EBB" stroke="#DB2777" stroke-width="1.4" stroke-linejoin="round"/>',
    '<path d="M12 7.4C11.2 9.6 11.4 12.1 12.4 14.2" stroke="#DB2777" stroke-width="1.2" stroke-linecap="round" opacity="0.55"/>',
    '<path d="M8.1 10.6A3 3 0 0 1 10.2 8.5" stroke="#FFF1F2" stroke-width="1.3" stroke-linecap="round"/>',
  ].join(""),
  lemon: [
    '<path d="M12 6.8C13.5 4.4 16.2 4.2 17 5.8C15.6 7.3 13.6 7.5 12 6.8Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<path d="M5.6 14.6C4.4 14.2 4.4 12.8 5.4 12.1C6.2 8.8 9 6.8 12 6.8C15 6.8 17.8 8.8 18.6 12.1C19.6 12.8 19.6 14.2 18.4 14.6C17.4 17.6 14.8 19.4 12 19.4C9.2 19.4 6.6 17.6 5.6 14.6Z" fill="#FFE066" stroke="#CA8A04" stroke-width="1.4" stroke-linejoin="round"/>',
    '<path d="M8.5 10.4A4.2 3.2 0 0 1 12.2 8.7" stroke="#FEFCE8" stroke-width="1.3" stroke-linecap="round"/>',
  ].join(""),
  cherry: [
    '<path d="M8.4 14.2C9 9.5 10.8 6 13.2 4M15.6 14.2C15.2 10.2 14.4 6.8 13.2 4" stroke="#059669" stroke-width="1.4" stroke-linecap="round"/>',
    '<path d="M13.2 4C15.2 3.2 17.4 4.2 17.5 6C15.6 6.6 13.8 5.6 13.2 4Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<circle cx="8.2" cy="16.2" r="4.1" fill="#FF7A8A" stroke="#E11D48" stroke-width="1.35"/>',
    '<circle cx="15.8" cy="16.2" r="4.1" fill="#FF7A8A" stroke="#E11D48" stroke-width="1.35"/>',
    '<circle cx="6.8" cy="14.7" r="0.95" fill="#FFE4E6"/>',
    '<circle cx="14.4" cy="14.7" r="0.95" fill="#FFE4E6"/>',
  ].join(""),
  apple: [
    '<path d="M12 4.2V7.2" stroke="#78350F" stroke-width="1.4" stroke-linecap="round"/>',
    '<path d="M12.2 5.8C14 3.8 16.6 4.2 16.8 5.8C15.2 7 13.4 6.8 12.2 5.8Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<path d="M12 7.6C10.4 6.4 6.2 6.8 5.6 11.4C5 15.8 7.6 20.4 10.4 20.6C11.3 20.7 11.7 20.1 12 20.1C12.3 20.1 12.7 20.7 13.6 20.6C16.4 20.4 19 15.8 18.4 11.4C17.8 6.8 13.6 6.4 12 7.6Z" fill="#FF8A80" stroke="#DC2626" stroke-width="1.4" stroke-linejoin="round"/>',
    '<path d="M8.1 10.8A3 3 0 0 1 10 8.8" stroke="#FEF2F2" stroke-width="1.3" stroke-linecap="round"/>',
  ].join(""),
  grape: [
    '<path d="M12 3.2V6.2" stroke="#78350F" stroke-width="1.4" stroke-linecap="round"/>',
    '<path d="M12.2 5C14 3.4 16.4 3.8 16.6 5.4C15 6.4 13.4 6.2 12.2 5Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<circle cx="12" cy="18.2" r="2.6" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="9.3" cy="14.3" r="2.6" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="14.7" cy="14.3" r="2.6" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="7.4" cy="10.2" r="2.5" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="12" cy="10.2" r="2.5" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="16.6" cy="10.2" r="2.5" fill="#C49BFF" stroke="#7C3AED" stroke-width="1.25"/>',
    '<circle cx="6.6" cy="9.4" r="0.65" fill="#F5F3FF"/>',
    '<circle cx="11.2" cy="9.4" r="0.65" fill="#F5F3FF"/>',
  ].join(""),
  strawberry: [
    '<path d="M12 4.2V6.6" stroke="#059669" stroke-width="1.4" stroke-linecap="round"/>',
    '<path d="M6.6 8.4C5.4 11.4 7.8 19.8 12 20.8C16.2 19.8 18.6 11.4 17.4 8.4C15.8 7.4 13.8 7.6 12 8C10.2 7.6 8.2 7.4 6.6 8.4Z" fill="#FF8FA3" stroke="#E11D48" stroke-width="1.4" stroke-linejoin="round"/>',
    '<path d="M7.4 7.8C9 5.5 11 6.3 12 7.4C13 6.3 15 5.5 16.6 7.8C14.8 8.7 13.4 8.4 12 8C10.6 8.4 9.2 8.7 7.4 7.8Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<circle cx="9.8" cy="12" r="0.65" fill="#FFF1F2"/>',
    '<circle cx="14.2" cy="12" r="0.65" fill="#FFF1F2"/>',
    '<circle cx="12" cy="14.4" r="0.65" fill="#FFF1F2"/>',
    '<circle cx="10.4" cy="16.8" r="0.65" fill="#FFF1F2"/>',
    '<circle cx="13.6" cy="16.8" r="0.65" fill="#FFF1F2"/>',
  ].join(""),
  blueberry: [
    '<path d="M9.4 6.8L10.6 4.9L12 6.3L13.4 4.9L14.6 6.8" fill="#60A5FA" stroke="#0284C7" stroke-width="1.25" stroke-linejoin="round"/>',
    '<path d="M14.8 6.8C16.4 5 18.6 5.4 18.8 7C17.2 8 15.8 7.8 14.8 6.8Z" fill="#34D399" stroke="#059669" stroke-width="1.2" stroke-linejoin="round"/>',
    '<circle cx="12" cy="13.4" r="7.1" fill="#7EC8FF" stroke="#0284C7" stroke-width="1.4"/>',
    '<path d="M8.3 11.2A4.5 4.5 0 0 1 11.2 8.4" stroke="#F0F9FF" stroke-width="1.3" stroke-linecap="round"/>',
  ].join(""),
};

interface FaceAnchor {
  lx: number;
  ly: number;
  rx: number;
  ry: number;
  sweatX: number;
  sweatY: number;
}

const FRUIT_FACE_ANCHORS: Record<FruitKind, FaceAnchor> = {
  orange: { lx: 9.5, ly: 13.7, rx: 14.5, ry: 13.7, sweatX: 18.0, sweatY: 10.2 },
  peach: { lx: 9.4, ly: 13.9, rx: 14.6, ry: 13.9, sweatX: 17.8, sweatY: 10.2 },
  lemon: { lx: 9.5, ly: 13.4, rx: 14.5, ry: 13.4, sweatX: 17.9, sweatY: 9.9 },
  cherry: { lx: 8.2, ly: 16.2, rx: 15.8, ry: 16.2, sweatX: 19.6, sweatY: 12.6 },
  apple: { lx: 9.5, ly: 13.9, rx: 14.5, ry: 13.9, sweatX: 17.9, sweatY: 10.2 },
  grape: { lx: 9.3, ly: 14.2, rx: 14.7, ry: 14.2, sweatX: 18.4, sweatY: 10.6 },
  strawberry: {
    lx: 9.7,
    ly: 13.5,
    rx: 14.3,
    ry: 13.5,
    sweatX: 17.6,
    sweatY: 10.0,
  },
  blueberry: {
    lx: 9.5,
    ly: 13.5,
    rx: 14.5,
    ry: 13.5,
    sweatX: 17.9,
    sweatY: 10.0,
  },
};

const EYE_INK = "#2A211C";

function renderMinimalEyes(
  anchor: FaceAnchor,
  expression: FruitExpression,
  showNeutralEyes = false,
): ReactNode {
  if (expression === "neutral" && !showNeutralEyes) {
    return null;
  }

  const { lx, ly, rx, ry, sweatX, sweatY } = anchor;

  switch (expression) {
    case "standby":
      return (
        <g aria-hidden="true">
          <path
            d={`M ${lx - 1.35} ${ly - 0.15} Q ${lx} ${ly + 1.15} ${lx + 1.35} ${ly - 0.15}`}
            stroke={EYE_INK}
            strokeWidth={1.35}
            strokeLinecap="round"
            fill="none"
          />
          <path
            d={`M ${rx - 1.35} ${ry - 0.15} Q ${rx} ${ry + 1.15} ${rx + 1.35} ${ry - 0.15}`}
            stroke={EYE_INK}
            strokeWidth={1.35}
            strokeLinecap="round"
            fill="none"
          />
          <g className="pine-zzz" stroke="#8C8277" strokeWidth={1.15} strokeLinecap="round" strokeLinejoin="round" fill="none">
            <path d="M 17.4 4.2 H 19.6 L 17.4 6.5 H 19.6" />
          </g>
          <g className="pine-zzz pine-zzz-delay" stroke="#8C8277" strokeWidth={1.0} strokeLinecap="round" strokeLinejoin="round" fill="none">
            <path d="M 20.4 1.8 H 22.1 L 20.4 3.7 H 22.1" />
          </g>
        </g>
      );

    case "running":
    case "neutral":
      return (
        <g className="pine-eye-blink" aria-hidden="true">
          <circle cx={lx} cy={ly} r={1.15} fill={EYE_INK} />
          <circle cx={lx - 0.35} cy={ly - 0.35} r={0.32} fill="#FFFFFF" opacity={0.85} />
          <circle cx={rx} cy={ry} r={1.15} fill={EYE_INK} />
          <circle cx={rx - 0.35} cy={ry - 0.35} r={0.32} fill="#FFFFFF" opacity={0.85} />
        </g>
      );

    case "verifying":
      return (
        <g aria-hidden="true">
          {/* Subtle inward-focused gaze */}
          <path
            d={`M ${lx - 1.25} ${ly - 1.15} L ${lx + 0.95} ${ly - 0.55}`}
            stroke={EYE_INK}
            strokeWidth={1.15}
            strokeLinecap="round"
          />
          <path
            d={`M ${rx + 1.25} ${ry - 1.15} L ${rx - 0.95} ${ry - 0.55}`}
            stroke={EYE_INK}
            strokeWidth={1.15}
            strokeLinecap="round"
          />
          <circle cx={lx + 0.35} cy={ly + 0.35} r={1.05} fill={EYE_INK} />
          <circle cx={rx - 0.35} cy={ry + 0.35} r={1.05} fill={EYE_INK} />
          {/* Tiny verification sparkle */}
          <path
            d="M 19.6 2.8 L 20.1 4.1 L 21.4 4.6 L 20.1 5.1 L 19.6 6.4 L 19.1 5.1 L 17.8 4.6 L 19.1 4.1 Z"
            fill="#FBBF24"
          />
        </g>
      );

    case "verified":
      return (
        <g aria-hidden="true">
          <path
            d={`M ${lx - 1.35} ${ly + 0.45} Q ${lx} ${ly - 1.1} ${lx + 1.35} ${ly + 0.45}`}
            stroke={EYE_INK}
            strokeWidth={1.45}
            strokeLinecap="round"
            fill="none"
          />
          <path
            d={`M ${rx - 1.35} ${ry + 0.45} Q ${rx} ${ry - 1.1} ${rx + 1.35} ${ry + 0.45}`}
            stroke={EYE_INK}
            strokeWidth={1.45}
            strokeLinecap="round"
            fill="none"
          />
        </g>
      );

    case "exhausted":
      return (
        <g aria-hidden="true">
          <path
            d={`M ${lx - 1.05} ${ly - 1.05} L ${lx + 1.05} ${ly + 1.05} M ${lx + 1.05} ${ly - 1.05} L ${lx - 1.05} ${ly + 1.05}`}
            stroke={EYE_INK}
            strokeWidth={1.3}
            strokeLinecap="round"
          />
          <path
            d={`M ${rx - 1.05} ${ry - 1.05} L ${rx + 1.05} ${ry + 1.05} M ${rx + 1.05} ${ry - 1.05} L ${rx - 1.05} ${ry + 1.05}`}
            stroke={EYE_INK}
            strokeWidth={1.3}
            strokeLinecap="round"
          />
          <path
            d={`M ${sweatX} ${sweatY - 1.9} C ${sweatX + 1.2} ${sweatY - 0.3} ${sweatX + 1.3} ${sweatY + 1.2} ${sweatX} ${sweatY + 1.4} C ${sweatX - 1.3} ${sweatY + 1.2} ${sweatX - 1.2} ${sweatY - 0.3} ${sweatX} ${sweatY - 1.9} Z`}
            fill="#93C5FD"
            stroke="#0284C7"
            strokeWidth={0.85}
            strokeLinejoin="round"
          />
        </g>
      );
  }
}

function renderFruitShapes(
  fruit: FruitKind,
  expression: FruitExpression = "neutral",
): ReactNode {
  const expressive = expression !== "neutral";
  switch (fruit) {
    case "orange":
      return (
        <>
          <path d="M12 3.5V6.3" stroke="#78350F" strokeWidth={1.4} strokeLinecap="round" />
          <path
            d="M12 5.4C13.8 3.4 16.4 3.6 17 5.2C15.4 6.6 13.4 6.6 12 5.4Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <circle cx={12} cy={13.8} r={7.2} fill="#FFB36B" stroke="#D97706" strokeWidth={1.4} />
          <path d="M8.2 11.4A4.6 4.6 0 0 1 11.2 8.6" stroke="#FFF7ED" strokeWidth={1.3} strokeLinecap="round" />
          {!expressive && (
            <>
              <circle cx={15.1} cy={15.3} r={0.7} fill="#C2410C" opacity={0.45} />
              <circle cx={13.5} cy={17.1} r={0.6} fill="#C2410C" opacity={0.45} />
            </>
          )}
        </>
      );
    case "peach":
      return (
        <>
          <path
            d="M12.2 5.4C14.2 3.2 16.8 3.6 17.2 5.4C15.5 6.8 13.5 6.6 12.2 5.4Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <path
            d="M12 7.2C9.6 5.6 5.4 7.1 5.4 11.6C5.4 16.2 9.2 19.8 12 20.8C14.8 19.8 18.6 16.2 18.6 11.6C18.6 7.1 14.4 5.6 12 7.2Z"
            fill="#FF9EBB"
            stroke="#DB2777"
            strokeWidth={1.4}
            strokeLinejoin="round"
          />
          <path
            d="M12 7.4C11.2 9.6 11.4 12.1 12.4 14.2"
            stroke="#DB2777"
            strokeWidth={1.2}
            strokeLinecap="round"
            opacity={expressive ? 0.35 : 0.55}
          />
          <path d="M8.1 10.6A3 3 0 0 1 10.2 8.5" stroke="#FFF1F2" strokeWidth={1.3} strokeLinecap="round" />
        </>
      );
    case "lemon":
      return (
        <>
          <path
            d="M12 6.8C13.5 4.4 16.2 4.2 17 5.8C15.6 7.3 13.6 7.5 12 6.8Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <path
            d="M5.6 14.6C4.4 14.2 4.4 12.8 5.4 12.1C6.2 8.8 9 6.8 12 6.8C15 6.8 17.8 8.8 18.6 12.1C19.6 12.8 19.6 14.2 18.4 14.6C17.4 17.6 14.8 19.4 12 19.4C9.2 19.4 6.6 17.6 5.6 14.6Z"
            fill="#FFE066"
            stroke="#CA8A04"
            strokeWidth={1.4}
            strokeLinejoin="round"
          />
          <path d="M8.5 10.4A4.2 3.2 0 0 1 12.2 8.7" stroke="#FEFCE8" strokeWidth={1.3} strokeLinecap="round" />
        </>
      );
    case "cherry":
      return (
        <>
          <path
            d="M8.4 14.2C9 9.5 10.8 6 13.2 4M15.6 14.2C15.2 10.2 14.4 6.8 13.2 4"
            stroke="#059669"
            strokeWidth={1.4}
            strokeLinecap="round"
          />
          <path
            d="M13.2 4C15.2 3.2 17.4 4.2 17.5 6C15.6 6.6 13.8 5.6 13.2 4Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <circle cx={8.2} cy={16.2} r={4.1} fill="#FF7A8A" stroke="#E11D48" strokeWidth={1.35} />
          <circle cx={15.8} cy={16.2} r={4.1} fill="#FF7A8A" stroke="#E11D48" strokeWidth={1.35} />
          {!expressive && (
            <>
              <circle cx={6.8} cy={14.7} r={0.95} fill="#FFE4E6" />
              <circle cx={14.4} cy={14.7} r={0.95} fill="#FFE4E6" />
            </>
          )}
        </>
      );
    case "apple":
      return (
        <>
          <path d="M12 4.2V7.2" stroke="#78350F" strokeWidth={1.4} strokeLinecap="round" />
          <path
            d="M12.2 5.8C14 3.8 16.6 4.2 16.8 5.8C15.2 7 13.4 6.8 12.2 5.8Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <path
            d="M12 7.6C10.4 6.4 6.2 6.8 5.6 11.4C5 15.8 7.6 20.4 10.4 20.6C11.3 20.7 11.7 20.1 12 20.1C12.3 20.1 12.7 20.7 13.6 20.6C16.4 20.4 19 15.8 18.4 11.4C17.8 6.8 13.6 6.4 12 7.6Z"
            fill="#FF8A80"
            stroke="#DC2626"
            strokeWidth={1.4}
            strokeLinejoin="round"
          />
          <path d="M8.1 10.8A3 3 0 0 1 10 8.8" stroke="#FEF2F2" strokeWidth={1.3} strokeLinecap="round" />
        </>
      );
    case "grape":
      return (
        <>
          <path d="M12 3.2V6.2" stroke="#78350F" strokeWidth={1.4} strokeLinecap="round" />
          <path
            d="M12.2 5C14 3.4 16.4 3.8 16.6 5.4C15 6.4 13.4 6.2 12.2 5Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <circle cx={12} cy={18.2} r={2.6} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={9.3} cy={14.3} r={2.6} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={14.7} cy={14.3} r={2.6} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={7.4} cy={10.2} r={2.5} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={12} cy={10.2} r={2.5} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={16.6} cy={10.2} r={2.5} fill="#C49BFF" stroke="#7C3AED" strokeWidth={1.25} />
          <circle cx={6.6} cy={9.4} r={0.65} fill="#F5F3FF" />
          <circle cx={11.2} cy={9.4} r={0.65} fill="#F5F3FF" />
        </>
      );
    case "strawberry":
      return (
        <>
          <path d="M12 4.2V6.6" stroke="#059669" strokeWidth={1.4} strokeLinecap="round" />
          <path
            d="M6.6 8.4C5.4 11.4 7.8 19.8 12 20.8C16.2 19.8 18.6 11.4 17.4 8.4C15.8 7.4 13.8 7.6 12 8C10.2 7.6 8.2 7.4 6.6 8.4Z"
            fill="#FF8FA3"
            stroke="#E11D48"
            strokeWidth={1.4}
            strokeLinejoin="round"
          />
          <path
            d="M7.4 7.8C9 5.5 11 6.3 12 7.4C13 6.3 15 5.5 16.6 7.8C14.8 8.7 13.4 8.4 12 8C10.6 8.4 9.2 8.7 7.4 7.8Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          {!expressive && (
            <>
              <circle cx={9.8} cy={12} r={0.65} fill="#FFF1F2" />
              <circle cx={14.2} cy={12} r={0.65} fill="#FFF1F2" />
              <circle cx={12} cy={14.4} r={0.65} fill="#FFF1F2" />
            </>
          )}
          <circle cx={10.4} cy={16.8} r={0.65} fill="#FFF1F2" />
          <circle cx={13.6} cy={16.8} r={0.65} fill="#FFF1F2" />
        </>
      );
    case "blueberry":
      return (
        <>
          <path
            d="M9.4 6.8L10.6 4.9L12 6.3L13.4 4.9L14.6 6.8"
            fill="#60A5FA"
            stroke="#0284C7"
            strokeWidth={1.25}
            strokeLinejoin="round"
          />
          <path
            d="M14.8 6.8C16.4 5 18.6 5.4 18.8 7C17.2 8 15.8 7.8 14.8 6.8Z"
            fill="#34D399"
            stroke="#059669"
            strokeWidth={1.2}
            strokeLinejoin="round"
          />
          <circle cx={12} cy={13.4} r={7.1} fill="#7EC8FF" stroke="#0284C7" strokeWidth={1.4} />
          <path d="M8.3 11.2A4.5 4.5 0 0 1 11.2 8.4" stroke="#F0F9FF" strokeWidth={1.3} strokeLinecap="round" />
        </>
      );
  }
}

export interface PineappleLogoProps {
  size?: number;
  className?: string;
}

export function PineappleLogo({ size = 20, className }: PineappleLogoProps) {
  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      className={className}
      aria-label="Pineburst Pineapple Logo"
    >
      <path
        d="M7.2 4.3C7.4 6.7 9.1 8.1 11.2 8.4C10.6 6.3 9.2 4.8 7.2 4.3Z"
        fill="#10B981"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <path
        d="M16.8 4.3C16.6 6.7 14.9 8.1 12.8 8.4C13.4 6.3 14.8 4.8 16.8 4.3Z"
        fill="#10B981"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <path
        d="M12 2.2C10.3 4.4 10.3 7.1 12 8.4C13.7 7.1 13.7 4.4 12 2.2Z"
        fill="#34D399"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <rect x={6.5} y={7.8} width={11} height={13.8} rx={5.5} fill="#FCD34D" stroke="#D97706" strokeWidth={1.4} />
      <path
        d="M9.2 10.8L14.8 16.4M14.8 10.8L9.2 16.4M8.4 14.4L12.2 18.2M15.6 14.4L11.8 18.2"
        stroke="#F59E0B"
        strokeWidth={1.15}
        strokeLinecap="round"
        opacity={0.72}
      />
      <path d="M8.8 11.2A3.2 3.2 0 0 1 11.1 9.3" stroke="#FEF3C7" strokeWidth={1.25} strokeLinecap="round" />
    </svg>
  );
}

export interface PineappleMascotProps {
  expression?: FruitExpression;
  size?: number;
  className?: string;
}

const PINEAPPLE_FACE_ANCHOR: FaceAnchor = {
  lx: 9.8,
  ly: 14.2,
  rx: 14.2,
  ry: 14.2,
  sweatX: 17.6,
  sweatY: 10.2,
};

/**
 * Friendly pineapple mascot with minimal eyes for Empty States and status cards.
 */
export function PineappleMascot({
  expression = "neutral",
  size = 48,
  className,
}: PineappleMascotProps) {
  const animClass =
    expression === "running"
      ? "pine-avatar-bounce"
      : expression === "standby"
        ? "opacity-80"
        : "";
  const mergedClassName = [animClass, className].filter(Boolean).join(" ") || undefined;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      className={mergedClassName}
      style={{ overflow: "visible" }}
      aria-label={`Pineburst mascot (${expression})`}
    >
      {expression === "verifying" && (
        <circle
          cx={12}
          cy={14.5}
          r={10.2}
          stroke="#FBBF24"
          strokeWidth={1.2}
          className="pine-verify-ring"
        />
      )}
      <path
        d="M7.2 4.3C7.4 6.7 9.1 8.1 11.2 8.4C10.6 6.3 9.2 4.8 7.2 4.3Z"
        fill="#10B981"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <path
        d="M16.8 4.3C16.6 6.7 14.9 8.1 12.8 8.4C13.4 6.3 14.8 4.8 16.8 4.3Z"
        fill="#10B981"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <path
        d="M12 2.2C10.3 4.4 10.3 7.1 12 8.4C13.7 7.1 13.7 4.4 12 2.2Z"
        fill="#34D399"
        stroke="#059669"
        strokeWidth={1.25}
        strokeLinejoin="round"
      />
      <rect
        x={6.5}
        y={7.8}
        width={11}
        height={13.8}
        rx={5.5}
        fill="#FCD34D"
        stroke="#D97706"
        strokeWidth={1.4}
      />
      <path
        d="M8.6 17.5L15.4 17.5M9.2 19.3L14.8 19.3M9.5 11.1L14.5 11.1"
        stroke="#F59E0B"
        strokeWidth={0.95}
        strokeLinecap="round"
        opacity={0.42}
      />
      <path
        d="M8.8 11.2A3.2 3.2 0 0 1 11.1 9.3"
        stroke="#FEF3C7"
        strokeWidth={1.25}
        strokeLinecap="round"
      />
      {renderMinimalEyes(PINEAPPLE_FACE_ANCHOR, expression, true)}
    </svg>
  );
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
  size = 18,
  className,
  expression = "neutral",
}: FruitAvatarProps) {
  const resolvedFruit: FruitKind = isFruitKind(fruit)
    ? fruit
    : resolveAgentFruit(agentId ?? "", fruit);

  const animClass =
    expression === "running"
      ? "pine-avatar-bounce"
      : expression === "standby"
        ? "opacity-75"
        : "";
  const mergedClassName =
    [animClass, className].filter(Boolean).join(" ") || undefined;

  return (
    <svg
      xmlns="http://www.w3.org/2000/svg"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      className={mergedClassName}
      style={expression !== "neutral" ? { overflow: "visible" } : undefined}
      aria-label={`${resolvedFruit} avatar`}
    >
      {expression === "verifying" && (
        <circle
          cx={12}
          cy={13.6}
          r={10.2}
          stroke={FRUIT_PASTEL_COLORS[resolvedFruit]}
          strokeWidth={1.3}
          className="pine-verify-ring"
        />
      )}
      {renderFruitShapes(resolvedFruit, expression)}
      {renderMinimalEyes(FRUIT_FACE_ANCHORS[resolvedFruit], expression, false)}
    </svg>
  );
}

/**
 * Returns a clean static inline `<svg>` string for CodeMirror DOM widgets.
 * Strictly keyed off `FruitKind` with numeric size clamping; never interpolates untrusted strings.
 */
export function getFruitSvgMarkup(fruit: FruitKind, size = 16): string {
  const safeFruit: FruitKind = isFruitKind(fruit) ? fruit : "orange";
  const safeSize = Number.isFinite(size)
    ? Math.max(8, Math.min(128, Math.round(size)))
    : 16;
  const inner = FRUIT_SVG_INNER_MARKUP[safeFruit];
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${safeSize}" height="${safeSize}" viewBox="0 0 24 24" fill="none" aria-hidden="true">${inner}</svg>`;
}
