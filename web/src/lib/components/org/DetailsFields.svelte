<script lang="ts">
	import { ORG_HANDLE_SUFFIX } from "$lib/api/orgCreate";
	import Field from "$lib/components/ui/Field.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import { SUBDOMAIN_MAX_LENGTH, SUBDOMAIN_MIN_LENGTH, SUBDOMAIN_PATTERN } from "$lib/subdomain";

	interface Props {
		handle?: string;
		description?: string;
		website?: string;
		class?: string;
	}

	let {
		handle = $bindable(""),
		description = $bindable(""),
		website = $bindable(""),
		class: className
	}: Props = $props();
</script>

<div class={["space-y-4", className]}>
	<Field
		for="org_handle"
		label="Organization handle"
		subtitle="Lowercase letters, digits, and hyphens; 4-63 characters."
	>
		{#snippet children({ id })}
			<Input
				{id}
				name="org_handle"
				placeholder="organization-name"
				minlength={SUBDOMAIN_MIN_LENGTH}
				maxlength={SUBDOMAIN_MAX_LENGTH}
				pattern={SUBDOMAIN_PATTERN.source}
				title="Lowercase letters, digits, and hyphens; 4-63 characters; cannot start or end with a hyphen"
				bind:value={handle}
				required
				suffix={ORG_HANDLE_SUFFIX}
				suffixInline
				suffixClass="-ml-2 text-foreground-muted"
				class="w-full"
			/>
		{/snippet}
	</Field>

	<Field for="org_description" label="Description">
		{#snippet children({ id })}
			<Input
				{id}
				name="description"
				placeholder="A brief description of your organization..."
				bind:value={description}
				class="w-full"
			/>
		{/snippet}
	</Field>

	<Field for="org_website" label="Website">
		{#snippet children({ id })}
			<Input
				{id}
				name="website"
				placeholder="https://example.com"
				bind:value={website}
				class="w-full"
			/>
		{/snippet}
	</Field>
</div>
