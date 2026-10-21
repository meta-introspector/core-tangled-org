import { describe, expect, test } from "bun:test";
import { COLORS, TYPOGRAPHY } from "../components/shared/constants";

type Rgba = [number, number, number, number];

function parse(color: string): Rgba {
  if (color.startsWith("#")) {
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
    return [r, g, b, 1];
  }
  const [r, g, b, a = 1] = color.match(/[\d.]+/g)!.map(Number);
  return [r, g, b, a];
}

function over(top: string, base: string): string {
  const [r, g, b, a] = parse(top);
  const [br, bg, bb] = parse(base);
  const mix = (c: number, bc: number) => Math.round(c * a + bc * (1 - a));
  return `rgb(${mix(r, br)}, ${mix(g, bg)}, ${mix(b, bb)})`;
}

function luminance(color: string): number {
  const [r, g, b] = parse(color)
    .slice(0, 3)
    .map((c) => {
      const s = c / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(fg: string, bg: string): number {
  const [hi, lo] = [luminance(fg), luminance(bg)].sort((a, b) => b - a);
  return (hi + 0.05) / (lo + 0.05);
}

function textMinimum(style: { fontSize: number; fontWeight: number }): number {
  const large =
    style.fontSize >= 24 || (style.fontSize >= 18.66 && style.fontWeight >= 700);
  return large ? 3 : 4.5;
}

const NON_TEXT_MINIMUM = 3;

const STATUSES = [
  "open",
  "closed",
  "merged",
  "success",
  "failed",
  "running",
  "pending",
  "timeout",
  "cancelled",
] as const;

const card = COLORS.background;
const chip = COLORS.chip.background;

const textPairs: Array<[string, string, string, { fontSize: number; fontWeight: number }]> = [
  ["title", COLORS.text, card, TYPOGRAPHY.title],
  ["repo name", COLORS.text, card, TYPOGRAPHY.repoName],
  ["owner handle", COLORS.text, card, TYPOGRAPHY.ownerHandle],
  ["card header owner", COLORS.textSecondary, card, TYPOGRAPHY.cardHeader],
  ["card header separator", COLORS.textMuted, card, TYPOGRAPHY.cardHeader],
  ["card header repo", COLORS.text, card, TYPOGRAPHY.cardHeader],
  ["metric value", COLORS.text, card, TYPOGRAPHY.metricValue],
  ["metric label", COLORS.textLabel, card, TYPOGRAPHY.metricLabel],
  ["footer author", COLORS.text, card, TYPOGRAPHY.body],
  ["footer stat", COLORS.textSecondary, card, TYPOGRAPHY.body],
  ["profile activity axis", COLORS.textMuted, card, TYPOGRAPHY.metricLabel],
  ["file directory", COLORS.textMuted, card, TYPOGRAPHY.title],
  ["code line number", COLORS.textMuted, chip, TYPOGRAPHY.body],
  ["chip text", COLORS.text, chip, TYPOGRAPHY.body],
  [
    "diff additions",
    COLORS.diff.additions.text,
    over(COLORS.diff.additions.bg, chip),
    TYPOGRAPHY.body,
  ],
  [
    "diff deletions",
    COLORS.diff.deletions.text,
    over(COLORS.diff.deletions.bg, chip),
    TYPOGRAPHY.body,
  ],
  ...STATUSES.map(
    (status): [string, string, string, { fontSize: number; fontWeight: number }] => [
      `${status} status`,
      COLORS.status.text,
      COLORS.status[status].bg,
      TYPOGRAPHY.status,
    ],
  ),
];

const nonTextPairs: Array<[string, string, string]> = [
  ["icon on card", COLORS.icon, card],
  ["icon on chip", COLORS.icon, chip],
  ["logo", COLORS.text, card],
  ...STATUSES.flatMap((status): Array<[string, string, string]> => [
    [`${status} status icon`, COLORS.status.text, COLORS.status[status].bg],
    [`${status} status fill`, COLORS.status[status].bg, card],
  ]),
];

describe("WCAG AA contrast", () => {
  for (const [name, fg, bg, style] of textPairs) {
    test(`${name} text`, () => {
      expect(contrast(fg, bg)).toBeGreaterThanOrEqual(textMinimum(style));
    });
  }

  for (const [name, fg, bg] of nonTextPairs) {
    test(name, () => {
      expect(contrast(fg, bg)).toBeGreaterThanOrEqual(NON_TEXT_MINIMUM);
    });
  }
});
