<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import TagCard from "#lib/components/repo/TagCard.svelte";
	import type { TagSummary } from "#lib/components/repo/types.ts";
	import { annotated } from "#lib/components/repo/TagCard.samples.ts";

	const lightweight: TagSummary = {
		name: "nightly",
		commitHash: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
	};

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const annotatedLayout = async ({ canvas }: PlayContext) => {
		const nameLinks = canvas.getAllByRole("link", { name: /v1\.2\.0/ });
		await expect(nameLinks[0]).toHaveAttribute("href", "/alice/tangled/tags/v1.2.0");
		// the tag name is the card's one link, the commit is plain text
		await expect(canvas.queryByRole("link", { name: /01234567/ })).toBeNull();
		await expect(canvas.getByText(/01234567/)).toBeInTheDocument();
		await expect(canvas.getByText("release v1.2.0")).toBeInTheDocument();
		await expect(canvas.getByText("ships the mobile fixes")).toBeInTheDocument();
	};

	const lightweightLayout = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("No message")).toBeInTheDocument();
	};

	const { Story } = defineMeta({
		title: "Repo/TagCard",
		component: TagCard,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			tag: annotated
		}
	});
</script>

<Story name="Annotated" play={annotatedLayout} />
<Story name="Lightweight" args={{ tag: lightweight }} play={lightweightLayout} />
