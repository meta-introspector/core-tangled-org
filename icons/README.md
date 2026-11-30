# @tangled/icons

Tangled's icon set: 230 icons drawn on a 16 px grid, shipped as one SVG file per icon in `svg/`. Every icon is a filled outline. The strokes are converted to shapes before export, so an icon looks the same at any size and needs no stroke settings. Each file uses `fill="currentColor"`, so an icon takes the text colour of its parent.

`manifest.json` lists every icon with its file name, its Figma name, its search tags, `"brand": true` for logos and `"alternative": true` for alternative drawings kept for later use.

## Source of truth

The drawings live in the Figma file "Icons", in the board "Fitted 16 px, 14 px live" inside the "Prod 14 px" section (node `53:2`). Alternative drawings live in the board "Fitted alternatives 16 px, 14 px live" (node `53:1375`). The artwork fills a 14 px square inside the 16 px frame, which leaves 1 px of padding. Each icon is a 16 × 16 frame named after its concept, such as "Pull request".

`icons.json` maps each Figma name to a file name and search tags. The build stops with an error if the Figma export and `icons.json` disagree. The same happens when an export is not 16 × 16, still contains a mask, a group or a clip path, or when two icons share a file name.

## Add or change an icon

1. Draw the icon in the "Fitted 16 px, 14 px live" board, or in the alternatives board for an alternative drawing. Masks are allowed: the export turns a luminance mask into a cut or a crop.
2. For a new icon, add an entry to `icons.json`: the Figma name as the key, then `name` (the file name, in kebab case, named after what the icon shows) and `tags`, plus `"alternative": true` for an alternative drawing.
3. Run `figma-export.js` in the Figma file through the Figma plugin API (for example, through the Figma MCP server's `use_figma` tool). Set `SLICE` on its first line to export about 20 icons per run, because Figma limits the size of a returned value. Each run returns `{ total, dupes, count, errors, result }`, where `result` maps Figma names to SVG strings.
4. Merge the `result` objects of all runs into one JSON file.
5. Run `pnpm build <that file>`. The build rewrites `svg/` and `manifest.json`.
