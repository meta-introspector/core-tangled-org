<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import BookPlus from "$icon/book-plus";
	import Check from "$icon/check";
	import Download from "$icon/download";
	import BookArrowRight from "$lib/components/icons/BookArrowRight.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonCard from "$lib/components/ui/ButtonCard.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import StepHeader from "$lib/components/welcome/StepHeader.svelte";

	interface Props {
		suggestions: readonly RepoCardData[];
		queued: string[];
	}

	let { suggestions, queued = $bindable() }: Props = $props();

	const newRepoHref = resolve("/repo/new");
	let importUrl = $state("");

	const toggle = (name: string) => {
		queued = queued.includes(name) ? queued.filter((item) => item !== name) : [...queued, name];
	};

	const importRepository = () => {
		const source = importUrl.trim();
		if (!source || queued.includes(source)) return;
		queued = [...queued, source];
		importUrl = "";
	};
</script>

<div class="flex flex-col gap-6">
	<StepHeader
		title="Add a repository"
		subtitle="Move work you already have, import it from elsewhere, or start fresh."
	/>

	<div class="flex flex-col gap-3">
		<h3 class="typography-paragraph-regular font-medium text-foreground-default">
			Move a repository you own
		</h3>
		{#each suggestions as suggestion (suggestion.name)}
			{@const selected = queued.includes(suggestion.name)}
			<RepoCard repo={suggestion} starButton={false} showOwner={false}>
				{#snippet action()}
					<Button
						variant={selected ? "primary" : "default"}
						icon={selected ? Check : BookArrowRight}
						onclick={() => toggle(suggestion.name)}
					>
						{selected ? "Queued" : "Move"}
					</Button>
				{/snippet}
			</RepoCard>
		{/each}
	</div>

	<Field label="Import from a URL" labelCase="normal">
		{#snippet children({ id })}
			<div class="flex flex-col gap-2">
				<Input
					{id}
					placeholder="https://github.com/owner/repository.git"
					bind:value={importUrl}
					class="w-full"
				/>
				<Button
					class="self-end"
					icon={Download}
					disabled={importUrl.trim() === ""}
					onclick={importRepository}
				>
					Import
				</Button>
			</div>
		{/snippet}
	</Field>

	<ButtonCard href={newRepoHref} class="h-auto w-full items-center justify-between">
		<span class="flex min-w-0 items-center gap-2">
			<BookPlus class="size-4 shrink-0 text-foreground-muted" aria-hidden="true" />
			<span class="typography-paragraph-regular text-foreground-default">
				Start a new repository
			</span>
		</span>
		<ArrowRight class="size-4 shrink-0 text-foreground-muted" aria-hidden="true" />
	</ButtonCard>
</div>
