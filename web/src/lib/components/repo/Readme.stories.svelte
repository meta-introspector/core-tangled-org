<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import Readme from "#lib/components/repo/Readme.svelte";
	import type { PlayContext } from "#storybook/play.ts";

	const contents = `# tangled

social code collaboration for the at protocol.

## getting started

\`pnpm install\`\n\n\`pnpm dev\``;

	const fence = (title: string, source: string) =>
		`## ${title}\n\n\`\`\`mermaid\n${source}\n\`\`\`\n`;

	const mermaid = [
		fence(
			"flowchart",
			"flowchart LR\n  push[git push] --> knot{knot}\n  knot -->|event| spindle[spindle]\n  spindle --> pass([pipeline passes])\n  spindle -.-> fail([pipeline fails])\n  subgraph appview\n    pass\n    fail\n  end"
		),
		fence(
			"sequence",
			"sequenceDiagram\n  participant U as user\n  participant A as appview\n  participant P as pds\n  U->>A: open pull\n  A->>P: write record\n  P-->>A: ok\n  Note over A,P: firehose\n  A-->>U: redirect"
		),
		fence(
			"pie",
			'pie title languages\n  "go" : 61\n  "svelte" : 18\n  "typescript" : 12\n  "nix" : 5\n  "css" : 4'
		),
		fence(
			"gantt",
			"gantt\n  dateFormat YYYY-MM-DD\n  section web\n    readme      :done, a1, 2026-10-01, 5d\n    diagrams    :crit, active, a2, after a1, 4d\n    math        :a3, after a2, 3d"
		),
		fence("invalid", "not a diagram --> at all")
	].join("\n");

	const origin = globalThis.location?.origin ?? "http://localhost:6006";
	const images = `<img src="${origin}/logos/dolly.svg" alt="Dolly" height="128">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="${origin}/logos/logotype.svg">
  <img src="${origin}/logos/logotype.svg" alt="Tangled" height="22">
</picture>`;

	const { Story } = defineMeta({
		title: "Repo/Readme",
		component: Readme,
		tags: ["autodocs"],
		args: {
			filename: "README.md",
			contents,
			markup: { repo: "alice/tangled", ref: "main", host: "tangled.org" }
		}
	});
</script>

<Story name="Raw contents" args={{ filename: "README" }} />
<Story name="Rendered markdown" />
<Story name="Mermaid diagrams" args={{ contents: mermaid }} />
<Story
	name="Image heights"
	args={{ contents: images }}
	play={async ({ canvas }: PlayContext) => {
		const logo = await canvas.findByRole<HTMLImageElement>("img", { name: "Dolly" });
		const picture = await canvas.findByRole<HTMLImageElement>("img", { name: "Tangled" });
		await Promise.all([logo.decode(), picture.decode()]);
		await expect(logo).toHaveStyle({ width: "128px", height: "128px" });
		await expect(picture).toHaveStyle({ height: "22px" });
	}}
/>
