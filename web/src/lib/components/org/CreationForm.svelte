<script module lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import type { CurrentUser } from "$lib/auth.svelte";
	import type { CreatedOrg } from "$lib/api/orgCreate";

	export interface OrgCreationValues {
		handle: string;
		description: string;
		website: string;
		avatarFile?: File;
		members: { did: Did; handle: string }[];
	}

	export interface OrgCreationContext {
		user: CurrentUser;
		agent: OAuthUserAgent;
		existingOrg?: CreatedOrg;
	}

	export type OrgCreationSubmit = (
		values: OrgCreationValues,
		context: OrgCreationContext
	) => Promise<CreatedOrg>;
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import ArrowRight from "$icon/arrow-right";
	import TriangleAlert from "$icon/triangle-alert";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import AvatarPicker from "$lib/components/ui/AvatarPicker.svelte";
	import MemberListInput from "$lib/components/ui/MemberListInput.svelte";
	import type { InputTag } from "$lib/components/ui/inputField";
	import DetailsFields from "$lib/components/org/DetailsFields.svelte";

	interface Props {
		bobbinUrl: string;
		submitLabel: string;
		pendingLabel: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		submit: OrgCreationSubmit;
		class?: string;
	}

	let { bobbinUrl, submitLabel, pendingLabel, icon, submit, class: className }: Props = $props();

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	let handle = $state("");
	let description = $state("");
	let website = $state("");
	let avatarFile = $state<File>();
	let members = $state<InputTag[]>([]);
	let incompleteOrg = $state<CreatedOrg>();

	const proceed = async () => {
		if (incompleteOrg) await goto(resolve(`/${incompleteOrg.handle}` as "/"));
	};

	const action = createAction(async () => {
		if (!user) throw new Error("Sign in to continue.");
		const agent = await auth.agentFor(user.did);
		const org = await submit(
			{
				handle,
				description,
				website,
				avatarFile,
				members: members
					.filter((tag) => tag.field)
					.map((tag) => ({ did: tag.field as Did, handle: tag.value }))
			},
			{ user, agent, existingOrg: incompleteOrg }
		);
		if (org.warnings.length > 0) {
			incompleteOrg = org;
			return;
		}
		await goto(resolve(`/${org.handle}` as "/"));
	});
</script>

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (!action.loading) void action.run();
	}}
>
	<div class="relative flex gap-4 border-l border-border-default pb-10 pl-6">
		<div
			class="absolute top-0 -left-3 flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted"
		>
			1
		</div>
		<div class="flex-1">
			<h2 class="typography-paragraph-large font-medium text-foreground-default">Details</h2>
			<p class="mb-4 typography-paragraph-small text-foreground-subtle">
				Basic organization information.
			</p>
			<div class="grid gap-4 sm:grid-cols-3">
				<AvatarPicker bind:file={avatarFile} class="sm:col-span-1" />
				<DetailsFields class="sm:col-span-2" bind:handle bind:description bind:website />
			</div>
		</div>
	</div>

	<div class="relative flex gap-4 pl-6">
		<div
			class="absolute top-0 -left-3 flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted"
		>
			2
		</div>
		<div class="flex-1">
			<h2 class="typography-paragraph-large font-medium text-foreground-default">Members</h2>
			<p class="mb-4 typography-paragraph-small text-foreground-subtle">
				Add members who can manage this organization's repositories. You're added automatically as
				the owner.
			</p>
			<MemberListInput {bobbinUrl} bind:tags={members} class="w-full" />
		</div>
	</div>

	{#if incompleteOrg}
		<div
			class="mt-6 rounded-sm border border-border-default bg-background-warning-subtle px-3 py-2 typography-paragraph-small text-foreground-warning-strong"
			role="status"
		>
			<div class="flex items-start gap-2">
				<TriangleAlert class="mt-0.5 size-4 shrink-0 text-foreground-warning" aria-hidden="true" />
				<div class="min-w-0">
					<p>
						Organization {incompleteOrg.handle} was created, but some setup steps could not be completed:
					</p>
					<ul class="mt-1 list-disc pl-5">
						{#each incompleteOrg.warnings as warning, index (index)}
							<li>{warning}</li>
						{/each}
					</ul>
				</div>
			</div>
		</div>
	{/if}
	<ErrorAlert label={action.error} class="mt-6" />
	<div class="mt-8 flex justify-end gap-3">
		{#if incompleteOrg}
			<Button variant="default" type="button" onclick={proceed} disabled={action.loading}
				>Continue to organization</Button
			>
		{/if}
		<Button
			variant="primary"
			type="submit"
			icon={incompleteOrg ? ArrowRight : action.loading ? undefined : icon}
			iconSide={incompleteOrg ? "right" : "left"}
			aria-busy={action.loading}
			disabled={action.loading || (!incompleteOrg && (!user || !handle))}
		>
			{#if action.loading}
				<Spinner class="size-4" />
				{pendingLabel}
			{:else}
				{incompleteOrg ? "Retry setup" : submitLabel}
			{/if}
		</Button>
	</div>
</form>
