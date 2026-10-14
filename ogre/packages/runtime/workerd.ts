/**
 * Cloudflare Workers runtime implementation
 * Uses ?module suffix for WASM imports as required by Wrangler
 */
import type { FontData, SatoriFn, ResvgClass } from "./types";

import inter500 from "@fontsource/inter/files/inter-latin-500-normal.woff";
import timeless400 from "../../fonts/TimelessSans-GroteskRegular.otf";
import timeless500 from "../../fonts/TimelessSans-GroteskMedium.otf";

let satoriFn: SatoriFn | null = null;
let resvgInitialized = false;
let Resvg: ResvgClass | null = null;

export async function initSatori(): Promise<SatoriFn> {
  if (satoriFn) return satoriFn;

  const { default: satori, init } = await import("satori/standalone");
  const wasmModule = (await import("satori/yoga.wasm?module")).default;
  await init(wasmModule);
  satoriFn = satori;

  return satoriFn;
}

export async function initResvg(): Promise<ResvgClass> {
  if (resvgInitialized) return Resvg!;

  const { Resvg: ResvgClass, initWasm } = await import("@resvg/resvg-wasm");
  const wasmModule = (await import("@resvg/resvg-wasm/index_bg.wasm?module"))
    .default;
  await initWasm(wasmModule);

  Resvg = ResvgClass;
  resvgInitialized = true;
  return Resvg;
}

export async function loadFonts(): Promise<FontData[]> {
  return [
    { name: "Inter", data: inter500 as ArrayBuffer, weight: 500, style: "normal" },
    {
      name: "Timeless Grotesk",
      data: timeless400 as ArrayBuffer,
      weight: 400,
      style: "normal",
    },
    {
      name: "Timeless Grotesk",
      data: timeless500 as ArrayBuffer,
      weight: 500,
      style: "normal",
    },
  ];
}
