/**
 * Bun/Node.js runtime implementation
 * Uses filesystem APIs to load WASM and fonts
 */
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import type { FontData, SatoriFn, ResvgClass } from "./types";

const require = createRequire(import.meta.url);

let satoriFn: SatoriFn | null = null;
let resvgInitialized = false;
let Resvg: ResvgClass | null = null;

export async function initSatori(): Promise<SatoriFn> {
  if (satoriFn) return satoriFn;

  const { default: satori } = await import("satori");
  satoriFn = satori;

  return satoriFn;
}

export async function initResvg(): Promise<ResvgClass> {
  if (resvgInitialized) return Resvg!;

  const { Resvg: ResvgClass, initWasm } = await import("@resvg/resvg-wasm");
  const wasmPath = require.resolve("@resvg/resvg-wasm/index_bg.wasm");
  const wasmBuffer = await readFile(wasmPath);
  await initWasm(wasmBuffer);

  Resvg = ResvgClass;
  resvgInitialized = true;
  return Resvg;
}

async function readFont(module: unknown): Promise<ArrayBuffer> {
  const buf = await readFile((module as { default: string }).default);
  return buf.buffer.slice(buf.byteOffset, buf.byteOffset + buf.byteLength);
}

export async function loadFonts(): Promise<FontData[]> {
  // In Bun, .woff imports return a Module object with `default` being the file path
  const [inter500, timeless400, timeless500] =
    await Promise.all([
      import("@fontsource/inter/files/inter-latin-500-normal.woff").then(readFont),
      import("../../fonts/TimelessSans-GroteskRegular.otf").then(readFont),
      import("../../fonts/TimelessSans-GroteskMedium.otf").then(readFont),
    ]);

  return [
    { name: "Inter", data: inter500, weight: 500, style: "normal" },
    { name: "Timeless Grotesk", data: timeless400, weight: 400, style: "normal" },
    { name: "Timeless Grotesk", data: timeless500, weight: 500, style: "normal" },
  ];
}
