<script lang="ts">
	import { onDestroy, type Snippet } from "svelte";

	interface Props {
		respond: (url: URL, init?: RequestInit) => Response | Promise<Response> | undefined;
		children: Snippet;
	}

	let { respond, children }: Props = $props();

	const original = window.fetch;
	window.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = new URL(input instanceof Request ? input.url : String(input), location.href);
		return (await respond(url, init)) ?? original(input, init);
	}) as typeof fetch;

	onDestroy(() => {
		window.fetch = original;
	});
</script>

{@render children()}
