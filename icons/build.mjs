import fs from "node:fs";
import path from "node:path";

const root = path.dirname(new URL(import.meta.url).pathname);
const exportPath = process.argv[2];
if (!exportPath) {
  console.error("usage: pnpm build <figma-export.json>");
  process.exit(1);
}

const exported = JSON.parse(fs.readFileSync(exportPath, "utf8"));
const icons = JSON.parse(
  fs.readFileSync(path.join(root, "icons.json"), "utf8"),
);

const round = (number) => {
  const value = Math.round(Number(number) * 100) / 100;
  return Object.is(value, -0) ? "0" : String(value);
};

function clean(svg) {
  if (!svg.startsWith('<svg width="16" height="16" viewBox="0 0 16 16"'))
    throw new Error("not a 16 px frame");
  if (/<(mask|clipPath|g|defs|use|image|filter)\b/.test(svg))
    throw new Error("contains a mask, group or clip path");
  const paths = [...svg.matchAll(/<path\b([^>]*?)\/>/g)].map(
    ([, attributes]) => {
      const d = attributes.match(/\bd="([^"]+)"/)?.[1];
      if (!d) throw new Error("path without data");
      const evenodd = /fill-rule="evenodd"/.test(attributes);
      const data = d
        .replace(/-?\d*\.?\d+(?:e-?\d+)?/gi, round)
        .replace(/\s+/g, " ")
        .trim();
      return `<path${evenodd ? ' fill-rule="evenodd"' : ""} d="${data}"/>`;
    },
  );
  if (paths.length === 0) throw new Error("no paths");
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="currentColor">${paths.join("")}</svg>\n`;
}

const problems = [];
const missing = Object.keys(icons).filter(
  (figmaName) => !(figmaName in exported),
);
const unnamed = Object.keys(exported).filter(
  (figmaName) => !(figmaName in icons),
);
for (const figmaName of missing)
  problems.push(`${figmaName}: in icons.json but not in the export`);
for (const figmaName of unnamed)
  problems.push(`${figmaName}: in the export but not in icons.json`);
const names = Object.values(icons).map((icon) => icon.name);
for (const name of names.filter((name, index) => names.indexOf(name) !== index))
  problems.push(`${name}: file name used twice`);

const output = {};
for (const [figmaName, icon] of Object.entries(icons)) {
  if (!(figmaName in exported)) continue;
  try {
    output[icon.name] = clean(exported[figmaName]);
  } catch (error) {
    problems.push(`${figmaName}: ${error.message}`);
  }
}

if (problems.length > 0) {
  console.error(problems.join("\n"));
  process.exit(1);
}

const svgDir = path.join(root, "svg");
fs.rmSync(svgDir, { recursive: true, force: true });
fs.mkdirSync(svgDir);
for (const [name, svg] of Object.entries(output))
  fs.writeFileSync(path.join(svgDir, `${name}.svg`), svg);

const manifest = Object.entries(icons)
  .map(([figmaName, icon]) => ({
    name: icon.name,
    title: figmaName,
    tags: icon.tags,
    ...(icon.brand ? { brand: true } : {}),
    ...(icon.alternative ? { alternative: true } : {}),
  }))
  .sort((a, b) => a.name.localeCompare(b.name));
fs.writeFileSync(
  path.join(root, "manifest.json"),
  `${JSON.stringify(manifest, null, 2)}\n`,
);

console.log(`${manifest.length} icons written to svg/`);
