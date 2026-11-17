<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import { deps, diff, emptyDiff, skeletonDiff } from "#fixtures/diff.ts";
	import { isMac } from "#lib/components/ui/keyLabels.ts";
	import { installFetch } from "#storybook/installFetch.ts";

	const { Story } = defineMeta({
		title: "Repo/DiffView",
		component: DiffView,
		tags: ["autodocs"],
		args: { deps, diff }
	});
</script>

<Story name="Mixed file kinds" />

<!-- the widest the toolbar gets: the download dropdown only renders with urls -->
<Story
	name="With downloads"
	args={{ downloadUrls: { patch: "/patch", diff: "/diff" } }}
	beforeEach={() =>
		installFetch((url) =>
			url.pathname === "/diff" ? new Response(null, { status: 404 }) : undefined
		)}
/>

<Story name="No change between two revisions" args={{ diff: emptyDiff }} />

<Story name="Skeleton fixture" args={{ deps, diff: skeletonDiff }} />

<Story name="Skeleton fixture collapsed" args={{ deps, diff: skeletonDiff, treeCollapsed: true }} />

<Story
	name="Failed to load"
	args={{ diff: undefined, error: "Failed to load diff: knotmirror returned 500." }}
/>

<Story name="Loading" args={{ deps, diff: undefined, loading: true }} />

<Story
	name="Find in diff"
	play={async ({ canvas, userEvent: user }) => {
		await waitFor(() => expect(CSS.highlights.has("line-search")).toBe(false));
		const mod = isMac() ? "Meta" : "Control";
		await user.keyboard(`{${mod}>}f{/${mod}}`);
		const input = await canvas.findByRole("searchbox", { name: "Find in diff" });
		await waitFor(() => expect(input).toHaveFocus());
		await user.type(input, "$state");
		await waitFor(() => expect(canvas.getAllByText("1/2")[0]).toBeVisible());
		await waitFor(() => expect(CSS.highlights.get("line-search")?.size).toBe(2));
		await waitFor(() => expect(CSS.highlights.get("line-search-current")?.size).toBe(1));
		await user.keyboard("{Enter}");
		await waitFor(() => expect(canvas.getAllByText("2/2")[0]).toBeVisible());
		await user.keyboard("{Escape}");
		await waitFor(() => expect(canvas.queryByRole("searchbox")).toBeNull());
		await waitFor(() => expect(CSS.highlights.has("line-search")).toBe(false));
	}}
/>
