<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import ServicePicker from "#lib/components/repo/ServicePicker.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";

	interface Props {
		name: string;
		description: string;
		knots: Promise<string[]>;
		emptyKnots?: string;
		knotChoice: string;
		knotAddress: string;
		rememberKnot: boolean;
		onName: (v: string) => void;
		onDescription: (v: string) => void;
		disabled?: boolean;
	}

	let {
		name,
		description,
		knots,
		emptyKnots,
		knotChoice = $bindable(),
		knotAddress = $bindable(),
		rememberKnot = $bindable(),
		onName,
		onDescription,
		disabled = false
	}: Props = $props();
</script>

<div class="flex flex-col gap-md" class:opacity-50={disabled} inert={disabled}>
	<Field label="Name">
		{#snippet children({ id })}
			<Input
				data-testid="repoConfigName"
				{id}
				value={name}
				maxlength={100}
				{disabled}
				oninput={(event) => onName(event.currentTarget.value)}
			/>
		{/snippet}
	</Field>
	<Field label="Description">
		{#snippet children({ id })}
			<Input
				{id}
				value={description}
				maxlength={140}
				{disabled}
				oninput={(event) => onDescription(event.currentTarget.value)}
			/>
		{/snippet}
	</Field>
	<Field label="Select a knot" group>
		<ServicePicker
			kind="knot"
			hosts={knots}
			empty={emptyKnots}
			official={page.data.publicConfig?.primaryKnotHostname ?? ""}
			bind:choice={knotChoice}
			bind:address={knotAddress}
			bind:remember={rememberKnot}
		/>
		{#snippet subtitle()}
			A knot hosts repository data and handles Git operations. You can also
			<a href={resolve("/settings/knots")} class="underline">register your own knot</a>.
		{/snippet}
	</Field>
</div>
