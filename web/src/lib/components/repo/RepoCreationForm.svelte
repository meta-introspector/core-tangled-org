<script module lang="ts">
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import type { CurrentUser } from "$lib/auth.svelte";
	import type { CreatedRepo } from "$lib/api/repoCreate";

	export interface RepoCreationValues {
		name: string;
		description: string;
		defaultBranch?: string;
		knot: string;
		spindle?: string;
	}

	export interface RepoCreationContext {
		user: CurrentUser;
		agent: OAuthUserAgent;
	}

	export type RepoCreationSubmit = (
		values: RepoCreationValues,
		context: RepoCreationContext
	) => Promise<CreatedRepo>;
</script>

<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Component } from "svelte";
	import { untrack } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { createAction } from "$lib/action.svelte";
	import bonesRadioLoadingRow from "$lib/bones/bones-radio--loading-row.bones.json";
	import { getAuth } from "$lib/auth.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import FormStep from "$lib/components/ui/FormStep.svelte";
	import FormStepDisclosure from "$lib/components/ui/FormStepDisclosure.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";

	interface Props {
		initial: Omit<RepoCreationValues, "knot" | "spindle">;
		knots: Promise<readonly string[]>;
		spindles: Promise<readonly string[]>;
		submitLabel: string;
		pendingLabel: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		submit: RepoCreationSubmit;
		class?: string;
	}

	let {
		initial,
		knots,
		spindles,
		submitLabel,
		pendingLabel,
		icon,
		submit,
		class: className
	}: Props = $props();

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	const showDefaultBranch = untrack(() => initial.defaultBranch !== undefined);
	let name = $state(untrack(() => initial.name));
	let description = $state(untrack(() => initial.description));
	let defaultBranch = $state(untrack(() => initial.defaultBranch ?? "main"));
	let knotOptions = $state<readonly string[] | null>(null);
	let selectedKnot = $state("");
	let selectedSpindle = $state("");
	$effect(() => {
		let current = true;
		knotOptions = null;
		void knots.then((options) => {
			if (!current) return;
			knotOptions = options;
			if (!options.includes(selectedKnot)) selectedKnot = options[0] ?? "";
		});
		return () => {
			current = false;
		};
	});

	const action = createAction(async () => {
		if (!user) throw new Error("Sign in to continue.");
		const agent = await auth.agentFor(user.did);
		const repo = await submit(
			{
				name,
				description,
				knot: selectedKnot,
				...(showDefaultBranch ? { defaultBranch: defaultBranch.trim() || "main" } : {}),
				...(selectedSpindle ? { spindle: selectedSpindle } : {})
			},
			{ user, agent }
		);
		await goto(resolve(`/${repo.ownerHandle}/${repo.name}` as "/"));
	});
</script>

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (!action.loading) void action.run();
	}}
>
	<FormStep step={1} title="Details" description="Basic repository information.">
		<div class="space-y-4">
			<div>
				<label
					for="repo_name"
					class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
				>
					Repository name
				</label>
				<div class="flex w-full flex-col gap-2 md:flex-row md:items-center md:gap-0">
					<div
						class="hidden shrink-0 items-center gap-1 p-2 typography-paragraph-small text-foreground-muted md:flex md:rounded-l md:border md:border-r-0 md:border-border-default md:bg-background-inset"
					>
						<Avatar did={user?.did} handle={user?.handle} size="regular" />
						<span>{user?.handle ?? "…"}</span>
					</div>
					<Input
						id="repo_name"
						name="repo_name"
						placeholder="repository-name"
						maxlength={100}
						bind:value={name}
						required
						class="flex-1 md:rounded-l-none md:rounded-r"
					/>
				</div>
				<p class="mt-1 typography-paragraph-small text-foreground-subtle">
					Choose a unique, descriptive name. Use letters, numbers, periods, underscores,
					and hyphens.
				</p>
			</div>

			<div>
				<label
					for="repo_description"
					class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
				>
					Description
				</label>
				<Input
					id="repo_description"
					name="description"
					placeholder="A brief description of your project..."
					maxlength={140}
					bind:value={description}
				/>
				<p class="mt-1 typography-paragraph-small text-foreground-subtle">
					{[...description].length}/140 characters
				</p>
			</div>
		</div>
	</FormStep>

	<FormStep step={2} title="Configuration" description="Repository settings and hosting.">
		<div class="space-y-4">
			{#if showDefaultBranch}
				<div>
					<label
						for="default_branch"
						class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
					>
						Default branch
					</label>
					<Input id="default_branch" name="branch" bind:value={defaultBranch} required />
					<p class="mt-1 typography-paragraph-small text-foreground-subtle">
						The primary branch where development happens. Common choices are "main" or
						"master".
					</p>
				</div>
			{/if}

			<div>
				<div class="mb-1 typography-paragraph-small font-bold text-foreground-default">
					Select a knot
				</div>
				<div class="space-y-2">
					{#if knotOptions === null}
						<Bones capture={bonesRadioLoadingRow} class="w-36.25" />
					{:else}
						{#each knotOptions as knot (knot)}
							<div>
								<Radio value={knot} bind:group={selectedKnot} name="knot">
									{knot}
								</Radio>
							</div>
						{:else}
							<EmptyState
								size="inline"
								message="No knots are available for repository creation."
							/>
						{/each}
					{/if}
				</div>
				<p class="mt-2 typography-paragraph-small text-foreground-subtle">
					A knot hosts repository data and handles Git operations. You can also
					<a href={resolve("/settings/knots")} class="underline">register your own knot</a
					>.
				</p>
			</div>
		</div>
	</FormStep>

	<FormStepDisclosure title="Advanced">
		<div class="mb-1 typography-paragraph-small font-bold text-foreground-default">
			Select a spindle
		</div>
		<div class="space-y-2">
			<div>
				<Radio value="" bind:group={selectedSpindle} name="spindle">No spindle</Radio>
			</div>
			{#await spindles}
				<Bones capture={bonesRadioLoadingRow} class="w-36.25" />
			{:then options}
				{#each options as spindle (spindle)}
					<div>
						<Radio value={spindle} bind:group={selectedSpindle} name="spindle">
							{spindle}
						</Radio>
					</div>
				{/each}
			{/await}
		</div>
		<p class="mt-2 typography-paragraph-small text-foreground-subtle">
			A spindle runs your CI workflows. You can also
			<a href={resolve("/settings/spindles")} class="underline">register your own spindle</a>.
		</p>
	</FormStepDisclosure>

	<ErrorAlert label={action.error} class="mt-6" />
	<div class="mt-8 flex justify-end">
		<Button
			variant="primary"
			type="submit"
			icon={action.loading ? undefined : icon}
			aria-busy={action.loading}
			disabled={!user || !selectedKnot || action.loading}
		>
			{#if action.loading}
				<Spinner class="size-4" />
				{pendingLabel}
			{:else}
				{submitLabel}
			{/if}
		</Button>
	</div>
</form>
