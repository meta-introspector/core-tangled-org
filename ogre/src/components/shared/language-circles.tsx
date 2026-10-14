import type { Language } from "../../validation";

function mix(hex: string, target: number, amount: number): string {
  const channels = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  const mixed = channels.map((c) => Math.round(c + (target - c) * amount));
  return `#${mixed.map((c) => c.toString(16).padStart(2, "0")).join("")}`;
}

const BLEED = 200;

interface LanguageCirclesProps {
  languages?: Language[];
  width: number;
}

export function LanguageCircles({ languages, width }: LanguageCirclesProps) {
  if (!languages || languages.length === 0) {
    return null;
  }

  const MAX_RADIUS = width || 100;

  const sortedLanguages = [...languages]
    .sort((a, b) => b.percentage - a.percentage)
    .slice(0, 5);

  let cumulativePercentage = 0;
  const circles: { color: string; radius: number }[] = [];

  for (const lang of sortedLanguages) {
    const remaining = Math.max(0, 1 - cumulativePercentage / 100);
    const radius = Math.max(
      1,
      Math.round(MAX_RADIUS * Math.sqrt(remaining) * 100) / 100,
    );
    circles.push({ color: lang.color, radius });
    cumulativePercentage += lang.percentage;
  }

  return (
    <svg
      width={MAX_RADIUS + BLEED}
      height={MAX_RADIUS + BLEED}
      viewBox={`${-BLEED} ${-BLEED} ${(MAX_RADIUS + BLEED) * 2} ${(MAX_RADIUS + BLEED) * 2}`}
      style={{ margin: -BLEED / 2 }}>
      <defs>
        <filter id="glow" x="-20%" y="-20%" width="140%" height="140%">
          <feGaussianBlur stdDeviation="60" />
        </filter>
        <filter id="lift" x="-20%" y="-20%" width="140%" height="140%">
          <feDropShadow
            dx="0"
            dy="0"
            stdDeviation="14"
            flood-color="#414349"
            flood-opacity="0.18"
          />
        </filter>
        {circles.map((circle, i) => (
          <linearGradient
            key={i}
            id={`fill-${i}`}
            gradientUnits="userSpaceOnUse"
            x1="0"
            y1={MAX_RADIUS}
            x2="0"
            y2={MAX_RADIUS * 2}>
            <stop offset="0" stop-color={mix(circle.color, 255, 0.1)} />
            <stop offset="0.5" stop-color={circle.color} />
            <stop offset="1" stop-color={mix(circle.color, 0, 0.08)} />
          </linearGradient>
        ))}
      </defs>
      <circle
        cx={MAX_RADIUS}
        cy={MAX_RADIUS}
        r={circles[0].radius}
        fill={circles[0].color}
        opacity="0.2"
        filter="url(#glow)"
      />
      {circles.map((circle, i) => (
        <circle
          key={i}
          cx={MAX_RADIUS}
          cy={MAX_RADIUS}
          r={circle.radius}
          fill={`url(#fill-${i})`}
          filter="url(#lift)"
        />
      ))}
    </svg>
  );
}
