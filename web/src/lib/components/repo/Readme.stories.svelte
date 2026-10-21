<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Readme from "#lib/components/repo/Readme.svelte";

	const contents = `# tangled

social code collaboration for the at protocol.

## getting started

\`pnpm install\`\n\n\`pnpm dev\``;

	const mermaid = [
		"<h2>flowchart</h2>",
		'<pre class="mermaid">flowchart LR\n  push[git push] --&gt; knot{knot}\n  knot --&gt;|event| spindle[spindle]\n  spindle --&gt; pass([pipeline passes])\n  spindle -.-&gt; fail([pipeline fails])\n  subgraph appview\n    pass\n    fail\n  end\n</pre>',
		"<h2>sequence</h2>",
		'<pre class="mermaid">sequenceDiagram\n  participant U as user\n  participant A as appview\n  participant P as pds\n  U-&gt;&gt;A: open pull\n  A-&gt;&gt;P: write record\n  P--&gt;&gt;A: ok\n  Note over A,P: firehose\n  A--&gt;&gt;U: redirect\n</pre>',
		"<h2>pie</h2>",
		'<pre class="mermaid">pie title languages\n  "go" : 61\n  "svelte" : 18\n  "typescript" : 12\n  "nix" : 5\n  "css" : 4\n</pre>',
		"<h2>gantt</h2>",
		'<pre class="mermaid">gantt\n  dateFormat YYYY-MM-DD\n  section web\n    readme      :done, a1, 2026-10-01, 5d\n    diagrams    :crit, active, a2, after a1, 4d\n    math        :a3, after a2, 3d\n</pre>',
		"<h2>invalid</h2>",
		'<pre class="mermaid">not a diagram --&gt; at all\n</pre>'
	].join("");

	const { Story } = defineMeta({
		title: "Repo/Readme",
		component: Readme,
		tags: ["autodocs"],
		args: { filename: "README.md", contents }
	});
</script>

<Story name="Raw contents" />
<Story
	name="Rendered sanitized HTML"
	args={{
		html: "<h1>tangled</h1><p>social code collaboration for the at protocol.</p><h2>getting started</h2>"
	}}
/>
<Story name="Mermaid diagrams" args={{ html: mermaid }} />
