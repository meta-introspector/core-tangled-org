export function fitFontSize(
  text: string,
  width: number,
  max: number,
  min: number,
  charWidth = 0.51,
): number {
  return Math.min(max, Math.max(min, Math.floor(width / (text.length * charWidth))));
}

export function shrinkToFit(
  text: string,
  base: number,
  maxChars: number,
  min: number,
): number {
  return text.length > maxChars
    ? Math.max(min, Math.floor((base * maxChars) / text.length))
    : base;
}
