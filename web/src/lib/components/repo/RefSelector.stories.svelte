<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { PlayContext } from "#storybook/play.ts";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import RefSelector from "#lib/components/repo/RefSelector.svelte";

	const navigated = fn(async (_target: string) => {});

	const opensOnKeyboard = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		navigated.mockClear();
		const trigger = canvas.getByRole("button", { name: "Switch branch or tag" });
		await expect(canvasElement.querySelector('[role="option"]')).toBeNull();
		await expect(canvas.queryByText("No branch or tag matches")).toBeNull();
		trigger.focus();
		await userEvent.keyboard("{ArrowDown}");
		const filter = await canvas.findByRole("combobox", { name: "Switch branch or tag filter" });
		await waitFor(() => expect(filter).toHaveFocus());
		await userEvent.type(filter, "feature");
		await expect(canvas.getAllByRole("option")).toHaveLength(1);
		await userEvent.keyboard("{Enter}");
		await waitFor(() =>
			expect(navigated).toHaveBeenCalledWith("/alice/tangled/tree/feature%2Fstorybook")
		);
		await waitFor(() => expect(trigger).toHaveFocus());
	};

	const { Story } = defineMeta({
		title: "Repo/RefSelector",
		component: RefSelector,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			current: "main",
			branches: ["main", "feature/storybook"],
			tags: ["v1.0.0", "v0.9.0"],
			defaultBranch: "main"
		}
	});
</script>

<Story name="Branch selected" />
<Story
	name="Defers branch and tag options until opened"
	parameters={{ sveltekit_experimental: { navigation: { goto: navigated } } }}
	play={opensOnKeyboard}
/>
<Story name="Tag selected" args={{ current: "v1.0.0" }} />
<Story name="Detached commit ref" args={{ current: "0123456789abcdef" }} />
<Story name="Repository has no tags" args={{ tags: [] }} />
