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
	import Plus from "$icon/plus";
	import { createAction } from "$lib/action.svelte";
	import bonesRadioLoadingRow from "$lib/bones/bones-radio--loading-row.bones.json";
	import { getAuth, type AuthAccount } from "$lib/auth.svelte";
	import { listDelegatedAccounts } from "$lib/api/delegation";
	import { getOrCreateDelegatedSession } from "$lib/api/actAs";
	import { createBobbinClient } from "$lib/api/client";
	import { availableKnots, availableSpindles } from "$lib/api/repoCreationTargets";
	import AccountSelector from "$lib/components/auth/AccountSelector.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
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
		delegationDid?: string;
		bobbinUrl?: string;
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
		delegationDid,
		bobbinUrl,
		class: className
	}: Props = $props();

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	let organizations = $state<AuthAccount[]>([]);
	let selectedOwnerDid = $state("");
	let ownersLoading = $state(false);
	let ownersError = $state<string | null>(null);
	const owners = $derived([
		...auth.accounts,
		...organizations.filter((org) => !auth.accounts.some((account) => account.did === org.did))
	]);
	const owner = $derived(owners.find((account) => account.did === selectedOwnerDid) ?? user);
	$effect(() => {
		const did = user?.did;
		const serviceDid = delegationDid;
		let current = true;
		selectedOwnerDid = did ?? "";
		organizations = [];
		ownersError = null;
		ownersLoading = Boolean(did && serviceDid);
		if (did && serviceDid) {
			void auth
				.agentFor(did, { relogin: false })
				.then((agent) => listDelegatedAccounts(agent, serviceDid))
				.then((accounts) => {
					if (current)
						organizations = accounts.map((account) => ({
							did: account.did,
							handle: account.handle ?? account.did,
							addedAt: Date.parse(account.grantedAt) / 1000
						}));
				})
				.catch((cause) => {
					if (current)
						ownersError = `Could not load organizations: ${cause instanceof Error ? cause.message : String(cause)}`;
				})
				.finally(() => {
					if (current) ownersLoading = false;
				});
		}
		return () => {
			current = false;
		};
	});
	const showDefaultBranch = untrack(() => initial.defaultBranch !== undefined);
	let name = $state(untrack(() => initial.name));
	let description = $state(untrack(() => initial.description));
	let defaultBranch = $state(untrack(() => initial.defaultBranch ?? "main"));
	let knotOptions = $state<readonly string[] | null>(null);
	let selectedKnot = $state("");
	let selectedSpindle = $state("");
	let spindleOptions = $state<Promise<readonly string[]>>(Promise.resolve([]));
	let targetsError = $state<string | null>(null);
	$effect(() => {
		const did = owner?.did;
		let current = true;
		targetsError = null;
		selectedKnot = "";
		selectedSpindle = "";
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;
		const nextKnots = ctx && did ? availableKnots(ctx, did) : knots;
		spindleOptions = (ctx && did ? availableSpindles(ctx, did) : spindles).catch((cause) => {
			if (current)
				targetsError = `Could not load hosting options: ${cause instanceof Error ? cause.message : String(cause)}`;
			return [];
		});
		knotOptions = null;
		void nextKnots
			.then((options) => {
				if (!current) return;
				knotOptions = options;
				selectedKnot = options[0] ?? "";
			})
			.catch((cause) => {
				if (current) {
					knotOptions = [];
					targetsError = `Could not load hosting options: ${cause instanceof Error ? cause.message : String(cause)}`;
				}
			});
		return () => {
			current = false;
		};
	});

	const action = createAction(async () => {
		if (!user) throw new Error("Sign in to continue.");
		const controller = user;
		const selectedOwner = owner;
		if (!selectedOwner) throw new Error("Select a repository owner.");
		const agent = auth.accounts.some((account) => account.did === selectedOwner.did)
			? await auth.agentFor(selectedOwner.did)
			: await getOrCreateDelegatedSession(await auth.agentFor(controller.did), selectedOwner.did);
		if (auth.currentUser?.did !== controller.did)
			throw new Error("The active account changed. Try again.");
		const repo = await submit(
			{
				name,
				description,
				knot: selectedKnot,
				...(showDefaultBranch ? { defaultBranch: defaultBranch.trim() || "main" } : {}),
				...(selectedSpindle ? { spindle: selectedSpindle } : {})
			},
			{ user: selectedOwner, agent }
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
	<div class="relative flex gap-4 border-l border-border-default pb-10 pl-6">
		<div
			class="absolute top-0 -left-3 flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted"
		>
			1
		</div>
		<div class="flex-1">
			<h2 class="typography-paragraph-large font-medium text-foreground-default">Details</h2>
			<p class="mb-4 typography-paragraph-small text-foreground-subtle">
				Basic repository information.
			</p>
			<div class="space-y-4">
				<div>
					<label
						for="repo_name"
						class="mb-1 block typography-paragraph-small font-bold text-foreground-default"
					>
						Repository name
					</label>
					<div class="flex w-full flex-col gap-2 md:flex-row md:items-center md:gap-0">
						{#if bobbinUrl && owners.length > 1}
							<AccountSelector
								accounts={owners}
								bind:value={() => owner?.did ?? "", (did) => (selectedOwnerDid = did)}
								label="Repository owner"
								disabled={!user || action.loading}
								group="repo-creation"
								class="min-w-0 md:mr-2 md:max-w-[55%]"
							/>
						{:else}
							<div
								class="hidden shrink-0 items-center gap-1 p-2 typography-paragraph-small text-foreground-muted md:flex md:rounded-l md:border md:border-r-0 md:border-border-default md:bg-background-inset"
							>
								<Avatar did={user?.did} handle={user?.handle} size="regular" />
								<span>{user?.handle ?? "…"}</span>
							</div>
						{/if}
						<Input
							id="repo_name"
							name="repo_name"
							placeholder="repository-name"
							maxlength={100}
							bind:value={name}
							required
							class={bobbinUrl && owners.length > 1
								? "flex-1"
								: "flex-1 md:rounded-l-none md:rounded-r"}
						/>
					</div>
					{#if ownersLoading}<p class="mt-1 typography-paragraph-small text-foreground-subtle">
							Loading organizations…
						</p>{/if}
					<ErrorAlert label={ownersError ?? undefined} class="mt-2" />
					<p class="mt-1 typography-paragraph-small text-foreground-subtle">
						Choose a unique, descriptive name. Use letters, numbers, periods, underscores, and
						hyphens.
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
		</div>
	</div>

	<div class="relative flex gap-4 border-l border-border-default pb-10 pl-6">
		<div
			class="absolute top-0 -left-3 flex size-6 items-center justify-center rounded-full bg-background-inset typography-paragraph-small font-medium text-foreground-muted"
		>
			2
		</div>
		<div class="flex-1">
			<h2 class="typography-paragraph-large font-medium text-foreground-default">Configuration</h2>
			<p class="mb-4 typography-paragraph-small text-foreground-subtle">
				Repository settings and hosting.
			</p>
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
							The primary branch where development happens. Common choices are "main" or "master".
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
						<a href={resolve("/settings/knots")} class="underline">register your own knot</a>.
					</p>
				</div>
			</div>
		</div>
	</div>

	<details class="group/advanced">
		<summary
			class="relative flex cursor-pointer list-none items-center gap-4 border-l border-border-default pl-6"
		>
			<div class="absolute top-1/2 -left-3 -translate-y-1/2">
				<div
					class="flex size-6 items-center justify-center rounded-full bg-background-inset text-foreground-muted"
				>
					<Plus class="size-4" aria-hidden="true" />
				</div>
			</div>
			<div class="flex-1">
				<h2 class="typography-paragraph-large font-medium text-foreground-default">Advanced</h2>
			</div>
		</summary>

		<div class="relative flex gap-4 border-l border-border-default pl-6">
			<div class="flex-1 pt-4">
				<div class="mb-1 typography-paragraph-small font-bold text-foreground-default">
					Select a spindle
				</div>
				<div class="space-y-2">
					<div>
						<Radio value="" bind:group={selectedSpindle} name="spindle">No spindle</Radio>
					</div>
					{#await spindleOptions}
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
			</div>
		</div>
	</details>

	<ErrorAlert label={targetsError ?? undefined} class="mt-6" />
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
