// `$icon/<name>` is a vite alias for unplugin-icons' `~icons/lucide/<name>`
// virtual module (see vite.config.ts). This file writes the same ambient type, so tsc and
// svelte-check can resolve the aliased imports. It must stay a global .d.ts file, with no
// export statement.
declare module "$icon/*" {
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";

	const component: Component<SvelteHTMLElements["svg"]>;

	export default component;
}
