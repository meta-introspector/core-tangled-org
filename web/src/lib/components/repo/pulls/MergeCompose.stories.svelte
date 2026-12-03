<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { ComponentProps } from "svelte";
	import GitMerge from "$icon/git-merge";
	import { didOf } from "#lib/api/syntax.ts";
	import MergeCompose from "#lib/components/repo/pulls/MergeCompose.svelte";
	import MergeDialog from "#lib/components/repo/pulls/MergeDialog.svelte";
	import { MergeDraft, type MergeStyle } from "#lib/components/repo/pulls/mergeDraft.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";

	const draftFor = (style: MergeStyle) => {
		const draft = new MergeDraft(
			didOf("did:plc:merge-dialog-preview"),
			"Merge pull request #42\n\nUpdate the repository overview",
			() => undefined
		);
		draft.style = style;
		return draft;
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/Merge dialog",
		component: MergeCompose,
		parameters: { layout: "centered" },
		args: { targetBranch: "main", pullId: "42", draft: draftFor("rebase") }
	});
</script>

<script lang="ts">
	let open = $state(true);
	const close = () => (open = false);
</script>

{#snippet dialog(args: ComponentProps<typeof MergeCompose>)}
	{@const draft = draftFor(args.draft.style)}
	<Button variant="primary" icon={GitMerge} onclick={() => (open = true)}>Merge</Button>
	<MergeDialog {...args} {draft} bind:open onMerge={close} onMarkMerged={close} />
{/snippet}

<Story name="Merge commit" args={{ draft: draftFor("merge") }} template={dialog} />
<Story name="Rebase" template={dialog} />
<Story name="Squash" args={{ draft: draftFor("squash") }} template={dialog} />
<Story name="Manual" args={{ draft: draftFor("manual") }} template={dialog} />
