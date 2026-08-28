<script module lang="ts">
	import type { ResourceUri } from "@atcute/lexicons";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor, within } from "storybook/test";
	import { createBlame } from "$lib/components/repo/blame/request.svelte";

	const { Story } = defineMeta({ title: "Repo/Blame request" });
	const emptyBlame = (): Response =>
		new Response(JSON.stringify({ commit: "abc123", commits: [], runs: [] }), {
			status: 200,
			headers: { "content-type": "application/json" }
		});
</script>

<script lang="ts">
	let enabled = $state(false);
	const request = createBlame({
		enabled: () => enabled,
		source: () => ({
			bobbinUrl: "https://bobbin.example",
			repo: "at://did:plc:dawn/sh.tangled.repo/core" as ResourceUri
		}),
		ref: () => "main",
		path: () => "README.md"
	});
</script>

<Story
	name="Retries failures and retains empty results"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const originalFetch = globalThis.fetch;
		const fetchMock = fn<typeof globalThis.fetch>()
			.mockRejectedValueOnce(new Error("offline"))
			.mockResolvedValue(emptyBlame());
		globalThis.fetch = fetchMock;
		try {
			const toggle = canvas.getByRole("button");
			await userEvent.click(toggle);
			await waitFor(() =>
				expect(canvas.getByRole("status")).toHaveTextContent("Could not load")
			);

			await userEvent.click(toggle);
			await userEvent.click(toggle);
			await waitFor(() => expect(canvas.getByRole("status")).toHaveTextContent("loaded:0"));
			expect(fetchMock).toHaveBeenCalledTimes(2);

			await userEvent.click(toggle);
			await userEvent.click(toggle);
			await waitFor(() => expect(toggle).toHaveTextContent("Disable"));
			expect(fetchMock).toHaveBeenCalledTimes(2);
		} finally {
			globalThis.fetch = originalFetch;
		}
	}}
>
	<button type="button" onclick={() => (enabled = !enabled)}>
		{enabled ? "Disable" : "Enable"}
	</button>
	<p role="status">
		{request.loading
			? "loading"
			: (request.error ??
				(request.runs === undefined ? "idle" : `loaded:${request.runs.length}`))}
	</p>
</Story>
