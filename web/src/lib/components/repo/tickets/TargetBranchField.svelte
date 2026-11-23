<script lang="ts">
	import { branchOptions } from "#lib/components/repo/branchOptions.ts";
	import Field from "#lib/components/ui/Field.svelte";
	import Select from "#lib/components/ui/Select.svelte";

	interface Props {
		value?: string;
		branches: string[];
		defaultBranch: string;
		disabled?: boolean;
		label?: string;
		subtitle?: string;
		class?: string;
	}

	let {
		value = $bindable(),
		branches,
		defaultBranch,
		disabled = false,
		label = "Target branch",
		subtitle,
		class: className
	}: Props = $props();

	const options = $derived(
		branchOptions(
			value && !branches.includes(value) ? [value, ...branches] : branches,
			defaultBranch
		)
	);
</script>

<Field {label} {subtitle} class={className}>
	{#snippet children({ id })}
		<Select
			{id}
			testid="targetBranch"
			rich
			{options}
			{disabled}
			value={value ?? ""}
			onSelect={(picked) => (value = picked)}
			{label}
			placeholder="Select a branch"
			searchPlaceholder="Find a branch…"
			emptyLabel="No matching branch"
		/>
	{/snippet}
</Field>
