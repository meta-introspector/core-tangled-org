<script lang="ts">
	// agentation ships as a react component, so this code gives it a throwaway react root.
	// it portals its toolbar into <body>, so this host div stays empty.
	// this code dynamically imports everything and gates it on dev, so production never sees
	// react.
	import { onMount } from "svelte";
	import type { Root } from "react-dom/client";

	let host: HTMLDivElement;

	onMount(() => {
		let disposed = false;
		let root: Root | undefined;

		void (async () => {
			const [react, client, agentation] = await Promise.all([
				import("react"),
				import("react-dom/client"),
				import("agentation")
			]);
			if (disposed) return;
			root = client.createRoot(host);
			root.render(react.createElement(agentation.Agentation));
		})();

		return () => {
			disposed = true;
			// react gives an error if this code unmounts it while it still renders, so let it finish
			queueMicrotask(() => root?.unmount());
		};
	});
</script>

<div bind:this={host}></div>
