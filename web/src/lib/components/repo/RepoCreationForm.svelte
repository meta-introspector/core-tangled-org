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
	import { page } from "$app/state";
	import type { Did } from "@atcute/lexicons/syntax";
	import type { Component } from "svelte";
	import { untrack } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { createAction } from "$lib/action.svelte";
	import { getOrCreateDelegatedSession } from "$lib/api/actAs";
	import { createBobbinClient } from "$lib/api/client";
	import { listDelegatedAccounts } from "$lib/api/delegation";
	import {
		editSavedServices,
		getPreferences,
		type Preferences,
		type ServiceKind
	} from "$lib/api/preferences";
	import { getAuth, type AuthAccount } from "$lib/auth.svelte";
	import AccountSelector from "$lib/components/auth/AccountSelector.svelte";
	import ServicePicker, {
		OTHER_SERVICE,
		chosenHost
	} from "$lib/components/repo/ServicePicker.svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button, { buttonIcon } from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import FormStep from "$lib/components/ui/FormStep.svelte";
	import FormStepDisclosure from "$lib/components/ui/FormStepDisclosure.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";

	interface Props {
		initial: Omit<RepoCreationValues, "knot" | "spindle">;
		submitLabel: string;
		pendingLabel: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		submit: RepoCreationSubmit;
		delegationDid?: string;
		class?: string;
	}

	let {
		initial,
		submitLabel,
		pendingLabel,
		icon,
		submit,
		delegationDid,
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
	const agentForOwner = async (ownerDid: Did, options?: { relogin?: boolean }) => {
		if (!user) throw new Error("Sign in to continue.");
		if (auth.accounts.some((account) => account.did === ownerDid))
			return auth.agentFor(ownerDid, options);
		return getOrCreateDelegatedSession(await auth.agentFor(user.did, options), ownerDid);
	};
	const showDefaultBranch = untrack(() => initial.defaultBranch !== undefined);
	let name = $state(untrack(() => initial.name));
	let description = $state(untrack(() => initial.description));
	let defaultBranch = $state(untrack(() => initial.defaultBranch ?? "main"));

	const NOTHING_SAVED: Preferences = { knots: [], spindles: [] };

	let preferences = $state<Promise<Preferences>>(Promise.resolve(NOTHING_SAVED));
	let knotChoice = $state("");
	let knotAddress = $state("");
	let rememberKnot = $state(false);
	let spindleChoice = $state("");
	let spindleAddress = $state("");
	let rememberSpindle = $state(false);
	const selectedKnot = $derived(chosenHost(knotChoice, knotAddress));
	const selectedSpindle = $derived(chosenHost(spindleChoice, spindleAddress));
	$effect(() => {
		const did = owner?.did;
		let current = true;
		const loading: Promise<Preferences> = did
			? agentForOwner(did, { relogin: false })
					.then((agent) =>
						getPreferences(createBobbinClient({ serviceUrl: auth.bobbinUrl, agent }))
					)
					.catch(() => NOTHING_SAVED)
			: Promise.resolve(NOTHING_SAVED);
		preferences = loading;
		void loading.then((saved) => {
			if (!current) return;
			const knots = makeKnotList(saved.knots);
			if (knotChoice !== OTHER_SERVICE && !knots.includes(knotChoice))
				knotChoice = knots[0] ?? "";
			if (
				spindleChoice !== OTHER_SERVICE &&
				!makeSpindleList(saved.spindles).includes(spindleChoice)
			)
				spindleChoice = "";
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
		const agent = await agentForOwner(selectedOwner.did);
		if (auth.currentUser?.did !== controller.did)
			throw new Error("The active account changed. Try again.");
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl, agent });
		const remember = (kind: ServiceKind, host: string) =>
			editSavedServices(ctx, kind, (hosts) =>
				hosts.includes(host) ? hosts : [...hosts, host]
			);
		if (knotChoice === OTHER_SERVICE && rememberKnot) await remember("knots", selectedKnot);
		if (spindleChoice === OTHER_SERVICE && rememberSpindle && selectedSpindle)
			await remember("spindles", selectedSpindle);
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

	const makeKnotList = (knots: string[] = []): string[] => [
		...new Set([page.data.publicConfig?.primaryKnotHostname ?? "", ...knots].filter(Boolean))
	];
	const makeSpindleList = (spindles: string[] = []): string[] => [
		...new Set(
			[page.data.publicConfig?.primarySpindleHostname ?? "", ...spindles].filter(Boolean)
		)
	];
</script>

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (!action.loading) void action.run();
	}}
>
	<FormStep step={1} title="Details" description="Basic repository information.">
		<div class="space-y-md">
			<div>
				<label
					for="repo_name"
					class="mb-2xs block typography-paragraph-small font-bold text-foreground-default"
				>
					Repository name
				</label>
				<div class="flex w-full flex-col gap-xs md:flex-row md:items-center md:gap-none">
					{#if owners.length > 1}
						<AccountSelector
							accounts={owners}
							bind:value={() => owner?.did ?? "", (did) => (selectedOwnerDid = did)}
							label="Repository owner"
							disabled={!user || action.loading}
							group="repo-creation"
							class="min-w-0 md:mr-xs md:max-w-[55%]"
						/>
					{:else}
						<div
							class="hidden shrink-0 items-center gap-2xs p-xs typography-paragraph-small text-foreground-muted md:flex md:rounded-l md:border md:border-r-0 md:border-border-default md:bg-background-inset"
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
						class={owners.length > 1
							? "flex-1"
							: "flex-1 md:rounded-l-none md:rounded-r"}
					/>
				</div>
				{#if ownersLoading}<p
						class="mt-2xs typography-paragraph-small text-foreground-muted"
					>
						Loading organizations…
					</p>{/if}
				<ErrorAlert label={ownersError ?? undefined} class="mt-xs" />
				<p class="mt-2xs typography-paragraph-small text-foreground-muted">
					Choose a unique, descriptive name. Use letters, numbers, periods, underscores,
					and hyphens.
				</p>
			</div>

			<div>
				<label
					for="repo_description"
					class="mb-2xs block typography-paragraph-small font-bold text-foreground-default"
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
				<p class="mt-2xs typography-paragraph-small text-foreground-muted">
					{[...description].length}/140 characters
				</p>
			</div>
		</div>
	</FormStep>

	<FormStep step={2} title="Configuration" description="Repository settings and hosting.">
		<div class="space-y-md">
			{#if showDefaultBranch}
				<div>
					<label
						for="default_branch"
						class="mb-2xs block typography-paragraph-small font-bold text-foreground-default"
					>
						Default branch
					</label>
					<Input id="default_branch" name="branch" bind:value={defaultBranch} required />
					<p class="mt-2xs typography-paragraph-small text-foreground-muted">
						The primary branch where development happens. Common choices are "main" or
						"master".
					</p>
				</div>
			{/if}

			<div>
				<div class="mb-2xs typography-paragraph-small font-bold text-foreground-default">
					Select a knot
				</div>
				<ServicePicker
					kind="knot"
					hosts={preferences.then((saved) => makeKnotList(saved.knots))}
					official={page.data.publicConfig?.primaryKnotHostname ?? ""}
					bind:choice={knotChoice}
					bind:address={knotAddress}
					bind:remember={rememberKnot}
				/>
				<p class="mt-xs typography-paragraph-small text-foreground-muted">
					A knot hosts repository data and handles Git operations. You can also
					<a href={resolve("/settings/knots")} class="underline">register your own knot</a
					>.
				</p>
			</div>
		</div>
	</FormStep>

	<FormStepDisclosure title="Advanced">
		<div class="mb-2xs typography-paragraph-small font-bold text-foreground-default">
			Select a spindle
		</div>
		<ServicePicker
			kind="spindle"
			hosts={preferences.then((saved) => makeSpindleList(saved.spindles))}
			official={page.data.publicConfig?.primarySpindleHostname ?? ""}
			none="No spindle"
			bind:choice={spindleChoice}
			bind:address={spindleAddress}
			bind:remember={rememberSpindle}
		/>
		<p class="mt-xs typography-paragraph-small text-foreground-muted">
			A spindle runs your CI workflows. You can also
			<a href={resolve("/settings/spindles")} class="underline">register your own spindle</a>.
		</p>
	</FormStepDisclosure>

	<ErrorAlert label={action.error} class="mt-xl" />
	<div class="mt-2xl flex justify-end">
		<Button
			variant="primary"
			type="submit"
			icon={action.loading ? undefined : icon}
			aria-busy={action.loading}
			disabled={!user || !selectedKnot || action.loading}
		>
			{#if action.loading}
				<Spinner class={buttonIcon()} />
				{pendingLabel}
			{:else}
				{submitLabel}
			{/if}
		</Button>
	</div>
</form>
