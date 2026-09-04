<script lang="ts">
	import { ORG_HANDLE_SUFFIX } from "$lib/api/orgCreate";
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
	<div>
		<label
			for="org_handle"
			class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
		>
			Organization handle
		</label>
		<Input
			id="org_handle"
			name="org_handle"
			placeholder="organization-name"
			minlength={SUBDOMAIN_MIN_LENGTH}
			maxlength={SUBDOMAIN_MAX_LENGTH}
			pattern={SUBDOMAIN_PATTERN.source}
			title="Lowercase letters, digits, and hyphens; 4-63 characters; cannot start or end with a hyphen"
			bind:value={handle}
			required
			suffix={ORG_HANDLE_SUFFIX}
			class="w-full"
		/>
		<p class="mt-1 typography-paragraph-small text-foreground-subtle">
			Lowercase letters, digits, and hyphens; 4-63 characters.
		</p>
	</div>

	<div>
		<label
			for="org_description"
			class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
		>
			Description
		</label>
		<Input
			id="org_description"
			name="description"
			placeholder="A brief description of your organization..."
			bind:value={description}
			class="w-full"
		/>
	</div>

	<div>
		<label
			for="org_website"
			class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
		>
			Website
		</label>
		<Input
			id="org_website"
			name="website"
			placeholder="https://example.com"
			bind:value={website}
			class="w-full"
		/>
	</div>
</div>
