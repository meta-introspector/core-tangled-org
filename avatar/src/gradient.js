// Deterministic, atmospheric multicolor gradients for placeholder avatars.
//
// Everything is derived from the actor string alone, so the same actor always
// gets the same gradient and nothing needs to be stored anywhere. The colors
// are intentionally light and hue-harmonious (analogous stops plus a soft light
// source) so the result reads as a calm atmosphere rather than random noise.

// 32-bit FNV-1a. The old placeholder used a rolling hash to pick a flat color;
// this keeps the same "same actor, same result" property while giving the PRNG
// below a well-distributed seed.
export const hashString = (str) => {
  let hash = 2166136261;
  for (let i = 0; i < str.length; i++) {
    hash ^= str.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
};

// mulberry32: tiny, fast, and more than good enough for picking pretty colors.
const mulberry32 = (seed) => {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
};

const clamp = (n, min, max) => Math.min(max, Math.max(min, n));
const round = (n, places = 1) => Number(n.toFixed(places));

const hsl = (h, s, l) => {
  const hue = ((h % 360) + 360) % 360;
  return `hsl(${round(hue)}, ${round(s)}%, ${round(l)}%)`;
};

const pick = (rand, values) => values[Math.floor(rand() * values.length)];

// Hue travels that stay multicolor without turning muddy.
const HUE_SPREADS = [32, 48, 64, 82, 104, 128, 156];

/**
 * Pick all the parameters for an actor's gradient.
 * @returns {{ angle: number, stops: {offset: number, color: string}[],
 *             glow: {x: number, y: number, r: number, opacity: number, color: string} }}
 */
export const gradientFor = (actor) => {
  const rand = mulberry32(hashString(actor));

  const baseHue = rand() * 360;
  const direction = rand() < 0.5 ? -1 : 1;
  const spread = pick(rand, HUE_SPREADS) * direction;
  const stopCount = 3 + Math.floor(rand() * 3); // 3..5 stops
  const angle = Math.round(rand() * 360);
  const saturation = 58 + rand() * 24; // 58..82%
  const lightness = 76 + rand() * 10; // 76..86%, deliberately light

  const stops = [];
  for (let i = 0; i < stopCount; i++) {
    const t = stopCount === 1 ? 0 : i / (stopCount - 1);
    // ease the hue so the ends stay calm while the middle carries the color
    const hue = baseHue + spread * (0.35 + 0.65 * t);
    // lift and desaturate the middle a touch so the gradient has a soft glow
    const lift = Math.sin(t * Math.PI) * 6;
    const sat = saturation - Math.sin(t * Math.PI) * 6;
    stops.push({
      offset: t,
      color: hsl(hue, clamp(sat, 40, 90), clamp(lightness + lift, 70, 92)),
    });
  }

  // A soft light source for atmosphere.
  const glowHue = baseHue + spread * 0.5;
  const glow = {
    x: round(0.2 + rand() * 0.6, 2),
    y: round(0.15 + rand() * 0.5, 2),
    r: round(0.55 + rand() * 0.35, 2),
    opacity: round(0.28 + rand() * 0.22, 2),
    color: hsl(glowHue, 90, 93),
  };

  return { angle, stops, glow };
};

/**
 * Render an actor's placeholder as a self-contained SVG string.
 */
export const gradientSvg = (actor, size = 128) => {
  const { angle, stops, glow } = gradientFor(actor);
  const id = hashString(actor).toString(36);
  const stopMarkup = stops
    .map(
      (s) =>
        `<stop offset="${round(s.offset * 100)}%" stop-color="${s.color}"/>`
    )
    .join("");

  return (
    `<svg width="${size}" height="${size}" viewBox="0 0 100 100" ` +
    `preserveAspectRatio="xMidYMid slice" xmlns="http://www.w3.org/2000/svg">` +
    `<defs>` +
    `<linearGradient id="g${id}" x1="0" y1="0" x2="1" y2="1" ` +
    `gradientTransform="rotate(${angle} 0.5 0.5)">${stopMarkup}</linearGradient>` +
    `<radialGradient id="l${id}" cx="${glow.x}" cy="${glow.y}" r="${glow.r}">` +
    `<stop offset="0%" stop-color="${glow.color}" stop-opacity="${glow.opacity}"/>` +
    `<stop offset="100%" stop-color="${glow.color}" stop-opacity="0"/>` +
    `</radialGradient>` +
    `</defs>` +
    `<rect width="100" height="100" fill="url(#g${id})"/>` +
    `<rect width="100" height="100" fill="url(#l${id})"/>` +
    `</svg>`
  );
};
