<script module lang="ts">
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import type { OrgAccount } from "$lib/api/orgCreate";

	export type OrgCreationSubmit = (handle: string, agent: OAuthUserAgent) => Promise<OrgAccount>;
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Building2 from "$icon/building-2";
	import { createAction } from "$lib/action.svelte";
	import { ORG_HANDLE_SUFFIX, OrgSetupError } from "$lib/api/orgCreate";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import { SUBDOMAIN_MAX_LENGTH, SUBDOMAIN_MIN_LENGTH, SUBDOMAIN_PATTERN } from "$lib/subdomain";

	interface Props {
		submit: OrgCreationSubmit;
		class?: string;
	}

	let { submit, class: className }: Props = $props();

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	let handle = $state("");
	// the account exists but its first sign-in failed; block a second submit
	// (it would spend another quota slot) and offer the org page instead
	let created = $state<OrgAccount>();

	const orgPath = (org: OrgAccount) => resolve(`/${org.handle}` as "/");

	const action = createAction(async () => {
		if (!user) throw new Error("Sign in to continue.");
		const agent = await auth.agentFor(user.did);
		try {
			const org = await submit(handle, agent);
			await goto(orgPath(org));
		} catch (cause) {
			if (cause instanceof OrgSetupError) created = cause.org;
			throw cause;
		}
	});
</script>

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (!action.loading) void action.run();
	}}
>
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
		disabled={action.loading || created !== undefined}
		suffix={ORG_HANDLE_SUFFIX}
		class="w-full"
	/>
	<p class="mt-1 typography-paragraph-small text-foreground-subtle">
		Lowercase letters, digits, and hyphens; 4-63 characters. You are added as the owner.
	</p>

	<ErrorAlert label={action.error} class="mt-6" />
	<div class="mt-8 flex justify-end gap-3">
		{#if created}
			<Button variant="primary" href={orgPath(created)} icon={ArrowRight} iconSide="right">
				Continue to organization
			</Button>
		{:else}
			<Button
				variant="primary"
				type="submit"
				icon={action.loading ? undefined : Building2}
				aria-busy={action.loading}
				disabled={action.loading || !user || !handle}
			>
				{#if action.loading}
					<Spinner class="size-4" />
					Creating organization…
				{:else}
					Create organization
				{/if}
			</Button>
		{/if}
	</div>
</form>
