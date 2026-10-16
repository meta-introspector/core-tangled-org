<script lang="ts">
	import { branchOptions } from "#lib/components/repo/branchOptions.ts";
	import Field from "#lib/components/ui/Field.svelte";
	import Select from "#lib/components/ui/Select.svelte";

	interface Props {
		value?: string;
		branches: string[];
		defaultBranch: string;
		disabled?: boolean;
		class?: string;
	}

	let {
		value = $bindable(),
		branches,
		defaultBranch,
		disabled = false,
		class: className
	}: Props = $props();

	const options = $derived(
		branchOptions(
			value && !branches.includes(value) ? [value, ...branches] : branches,
			defaultBranch
		)
	);
</script>

<Field label="Target branch" class={className}>
	{#snippet children({ id })}
		<Select
			{id}
			rich
			{options}
			{disabled}
			value={value ?? ""}
			onSelect={(picked) => (value = picked)}
			label="Target branch"
			placeholder="Select a target branch"
			searchPlaceholder="Find a branch…"
			emptyLabel="No branch matches"
		/>
	{/snippet}
</Field>
