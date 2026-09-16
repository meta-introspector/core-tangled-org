<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const repositoryRow = tv({
		slots: {
			root: "flex items-center gap-3 rounded-sm border border-border-default p-3",
			name: "typography-paragraph-regular text-foreground-default",
			body: "typography-paragraph-small text-foreground-muted"
		}
	});

	export type RepositoryRowVariants = VariantProps<typeof repositoryRow>;

	export interface RepositorySuggestion {
		name: string;
		description: string;
	}
</script>

<script lang="ts">
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import BookPlus from "$icon/book-plus";
	import Check from "$icon/check";
	import Download from "$icon/download";
	import FolderInput from "$icon/folder-input";
	import Button from "$lib/components/ui/Button.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import StepHeader from "$lib/components/welcome/StepHeader.svelte";

	interface Props {
		suggestions: readonly RepositorySuggestion[];
		queued: string[];
	}

	let { suggestions, queued = $bindable() }: Props = $props();

	const slot = repositoryRow();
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
			<div class={slot.root()}>
				<div class="flex min-w-0 flex-1 flex-col">
					<span class={slot.name()}>{suggestion.name}</span>
					<span class={slot.body()}>{suggestion.description}</span>
				</div>
				<Button
					variant={selected ? "primary" : "default"}
					icon={selected ? Check : FolderInput}
					onclick={() => toggle(suggestion.name)}
				>
					{selected ? "Queued" : "Move"}
				</Button>
			</div>
		{/each}
	</div>

	<Field label="Import from a URL" labelCase="normal" subtitle="Any public Git remote.">
		{#snippet children({ id })}
			<div class="flex items-center gap-2">
				<Input
					{id}
					placeholder="https://github.com/owner/repository.git"
					bind:value={importUrl}
					class="flex-1"
				/>
				<Button
					icon={Download}
					disabled={importUrl.trim() === ""}
					onclick={importRepository}
				>
					Import
				</Button>
			</div>
		{/snippet}
	</Field>

	<div class={slot.root()}>
		<BookPlus class="size-4 shrink-0 text-foreground-muted" aria-hidden="true" />
		<div class="flex min-w-0 flex-1 flex-col">
			<span class={slot.name()}>Start a new repository</span>
			<span class={slot.body()}>Create an empty repository under this organization.</span>
		</div>
		<a
			href={newRepoHref}
			class="flex w-fit items-center gap-1 typography-paragraph-small text-foreground-default no-underline hover:underline"
		>
			Create
			<ArrowRight class="size-4 shrink-0" aria-hidden="true" />
		</a>
	</div>
</div>
