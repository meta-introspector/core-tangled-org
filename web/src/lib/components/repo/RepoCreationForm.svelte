<script module lang="ts">
	import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
	import type { CurrentUser } from "#lib/auth.svelte.ts";
	import type { CreatedRepo } from "#lib/api/repoCreate.ts";

	export interface RepoCreationValues {
		name: string;
		description: string;
		defaultBranch?: string;
		knot: string;
		spindle?: string;
		private?: boolean;
	}

	export interface RepoCreationContext {
		user: CurrentUser;
		agent: OAuthUserAgent;
		controller: CurrentUser;
		retryImport: boolean;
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
	import { createAction } from "#lib/action.svelte.ts";
	import { tryHostForKnot } from "#lib/api/_request.ts";
	import { getOrCreateDelegatedSession } from "#lib/api/actAs.ts";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { listDelegatedAccounts } from "#lib/api/delegation.ts";
	import { offeredKnots, requirePrivateRepos } from "#lib/api/knot.ts";
	import { keepLeaseOn } from "#lib/api/leases.ts";
	import {
		addCollaborators,
		listOrganizationMembers,
		type OrganizationMember
	} from "#lib/api/orgMembers.ts";
	import {
		BRANCH_NAME_MAX_BYTES,
		awaitRepoShown,
		branchNameProblem,
		isCrossKnotFork,
		validateRepoName
	} from "#lib/api/repoCreate.ts";
	import {
		editSavedServices,
		getPreferences,
		type Preferences,
		type ServiceKind
	} from "#lib/api/preferences.ts";
	import { getAuth, type AuthAccount } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import OrganizationMemberTable from "#lib/components/organization/OrganizationMemberTable.svelte";
	import ServicePicker, {
		NO_PRIVATE_KNOTS,
		OTHER_SERVICE,
		chosenHost
	} from "#lib/components/repo/ServicePicker.svelte";
	import { avatarSizeClass } from "#lib/components/ui/Avatar.svelte";
	import User from "#lib/components/ui/User.svelte";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import FormStepDisclosure from "#lib/components/ui/FormStepDisclosure.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Radio from "#lib/components/ui/Radio.svelte";
	import Globe from "$icon/globe";
	import Lock from "$icon/lock";
	import Spinner from "#lib/components/ui/Spinner.svelte";

	interface Props {
		initial: Omit<RepoCreationValues, "knot" | "spindle" | "private">;
		submitLabel: string;
		pendingLabel: string;
		icon: Component<SvelteHTMLElements["svg"]>;
		submit: RepoCreationSubmit;
		canBePrivate?: boolean;
		privateSourceKnot?: string;
		delegationDid?: string;
		ownerHandle?: string;
		class?: string;
	}

	let {
		initial,
		submitLabel,
		pendingLabel,
		icon,
		submit,
		canBePrivate = false,
		privateSourceKnot,
		delegationDid,
		ownerHandle,
		class: className
	}: Props = $props();

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	let organizations = $state<AuthAccount[]>([]);
	let selectedOwnerDid = $state("");
	let ownersLoading = $state(untrack(() => Boolean(auth.currentUser && delegationDid)));
	let ownersError = $state<string | null>(null);
	const owners = $derived([
		...auth.accounts,
		...organizations.filter((org) => !auth.accounts.some((account) => account.did === org.did))
	]);
	const showOwnerSelector = $derived(owners.length > 1 || ownersLoading);
	const owner = $derived(owners.find((account) => account.did === selectedOwnerDid) ?? user);
	const requestedOwnerDid = (accounts: AuthAccount[]) =>
		ownerHandle ? accounts.find((account) => account.handle === ownerHandle)?.did : undefined;
	$effect(() => {
		const did = user?.did;
		const serviceDid = delegationDid;
		let current = true;
		selectedOwnerDid = untrack(() => requestedOwnerDid(auth.accounts)) ?? did ?? "";
		organizations = [];
		ownersError = null;
		ownersLoading = Boolean(did && serviceDid);
		if (did && serviceDid) {
			void auth
				.agentFor(did, { relogin: false })
				.then((agent) => listDelegatedAccounts(agent, serviceDid))
				.then((accounts) => {
					if (!current) return;
					organizations = accounts.map((account) => ({
						did: account.did,
						handle: account.handle ?? account.did,
						addedAt: Date.parse(account.grantedAt) / 1000
					}));
					selectedOwnerDid = requestedOwnerDid(organizations) ?? selectedOwnerDid;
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
	const ownerIsOrganization = $derived(organizations.some((org) => org.did === owner?.did));
	let members = $state<OrganizationMember[]>([]);
	let selectedMembers = $state<string[]>([]);
	let membersLoading = $state(false);
	let membersError = $state<string | null>(null);
	$effect(() => {
		const orgDid = ownerIsOrganization ? owner?.did : undefined;
		const controllerDid = user?.did;
		const preselectMembers = privateSourceKnot === undefined;
		let current = true;
		members = [];
		selectedMembers = [];
		membersError = null;
		membersLoading = Boolean(orgDid && controllerDid);
		if (orgDid && controllerDid) {
			void auth
				.agentFor(controllerDid, { relogin: false })
				.then((agent) => listOrganizationMembers(agent, orgDid as Did))
				.then((list) => {
					if (!current) return;
					members = list;
					if (preselectMembers) selectedMembers = list.map((member) => member.did);
				})
				.catch((cause) => {
					if (current)
						membersError = `Could not load members: ${cause instanceof Error ? cause.message : String(cause)}`;
				})
				.finally(() => {
					if (current) membersLoading = false;
				});
		}
		return () => {
			current = false;
		};
	});
	const agentForOwner = async (ownerDid: Did, options?: { relogin?: boolean }) => {
		if (!user) throw new Error("Sign in to continue.");
		if (ownerDid === user.did || auth.hasAccount(ownerDid))
			return auth.agentFor(ownerDid, options);
		return getOrCreateDelegatedSession(await auth.agentFor(user.did, options), ownerDid);
	};
	const showDefaultBranch = untrack(() => initial.defaultBranch !== undefined);
	let name = $state(untrack(() => initial.name));
	let description = $state(untrack(() => initial.description));
	let defaultBranch = $state(untrack(() => initial.defaultBranch ?? "main"));
	let visibility = $state<"public" | "private">("public");
	const visibilityId = $props.id();
	const visibilityOptions = [
		{ value: "public", label: "Public", icon: Globe, hint: "Anyone can see it." },
		{
			value: "private",
			label: "Private",
			icon: Lock,
			hint: "Only you and the collaborators you add can see it."
		}
	] as const;
	const nameLength = $derived([...name].length);
	const nameError = $derived.by(() => {
		if (!name) return undefined;
		try {
			validateRepoName(name);
			return undefined;
		} catch (cause) {
			return cause instanceof Error ? cause.message : String(cause);
		}
	});
	const branchError = $derived(
		showDefaultBranch ? branchNameProblem(defaultBranch.trim()) : undefined
	);

	const NOTHING_SAVED: Preferences = { knots: [], spindles: [], privateKnots: [] };
	const primarySpindle = $derived(page.data.publicConfig?.primarySpindleHostname ?? "");

	let preferences = $state<Promise<Preferences>>(Promise.resolve(NOTHING_SAVED));
	let knotChoice = $state(untrack(() => privateSourceKnot ?? ""));
	let knotAddress = $state("");
	let rememberKnot = $state(true);
	let spindleChoice = $state(untrack(() => primarySpindle));
	let spindleAddress = $state("");
	let rememberSpindle = $state(true);
	const selectedKnot = $derived(chosenHost(knotChoice, knotAddress));
	const canRetryImport = $derived(
		privateSourceKnot !== undefined && isCrossKnotFork(privateSourceKnot, selectedKnot)
	);
	const selectedSpindle = $derived(chosenHost(spindleChoice, spindleAddress));
	const makePrivate = $derived(
		privateSourceKnot !== undefined || (canBePrivate && visibility === "private")
	);
	const knotHosts = $derived(
		offeredKnots(
			preferences.then((saved) => makeKnotList(saved.knots)),
			makePrivate
		)
	);
	$effect(() => {
		let current = true;
		void knotHosts.then((knots) => {
			if (current && knotChoice !== OTHER_SERVICE && !knots.includes(knotChoice))
				knotChoice = knots[0] ?? "";
		});
		return () => {
			current = false;
		};
	});
	$effect(() => {
		const did = owner?.did;
		let current = true;
		const loading: Promise<Preferences> = did
			? agentForOwner(did, { relogin: false })
					.then((agent) => getPreferences(createAuthenticatedBobbinClient(auth, agent)))
					.catch(() => NOTHING_SAVED)
			: Promise.resolve(NOTHING_SAVED);
		preferences = loading;
		void loading.then((saved) => {
			if (!current) return;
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

	const action = createAction(async (retryImport: boolean) => {
		if (!user) throw new Error("Sign in to continue.");
		const controller = user;
		const selectedOwner = owner;
		const knot = selectedKnot;
		if (!selectedOwner) throw new Error("Select a repository owner.");
		const hidden = makePrivate;
		if (hidden) await requirePrivateRepos(knot);
		const agent = await agentForOwner(selectedOwner.did);
		if (auth.currentUser?.did !== controller.did)
			throw new Error("The active account changed. Try again.");
		const ctx = createAuthenticatedBobbinClient(auth, agent);
		const remember = (kind: ServiceKind, host: string) =>
			editSavedServices(ctx, kind, (hosts) =>
				hosts.includes(host) ? hosts : [...hosts, host]
			);
		if (knotChoice === OTHER_SERVICE && rememberKnot) await remember("knots", knot);
		const spindleHost = tryHostForKnot(selectedSpindle);
		if (spindleChoice === OTHER_SERVICE && rememberSpindle && spindleHost)
			await remember("spindles", spindleHost);
		const repo = await submit(
			{
				name,
				description,
				knot,
				...(showDefaultBranch ? { defaultBranch: defaultBranch.trim() } : {}),
				...(selectedSpindle ? { spindle: selectedSpindle } : {}),
				...(hidden ? { private: true } : {})
			},
			{ user: selectedOwner, agent, controller, retryImport }
		);
		const home = `/${repo.ownerHandle}/${repo.name.toLowerCase()}`;
		const ownedByOrganization = organizations.some((org) => org.did === selectedOwner.did);
		const collaborators = ownedByOrganization && !retryImport ? (selectedMembers as Did[]) : [];
		// the repo exists by now, so a failed grant goes to access settings instead of failing the form
		const destination =
			collaborators.length > 0
				? await addCollaborators(agent, knot, repo.repoDid, collaborators).then(
						(failed) => (failed.length === 0 ? home : `${home}/settings/access`),
						() => `${home}/settings/access`
					)
				: home;
		// org repos wait for the grants above before bobbin shows them to the controller
		if (hidden && destination === home) {
			keepLeaseOn(await auth.agentFor(controller.did), {
				repoDid: repo.repoDid,
				knot,
				private: true
			});
			await awaitRepoShown(auth.bobbinUrl, repo.repoDid);
		}
		if (destination === home && repo.spindleError !== undefined) {
			await goto(resolve(`${home}/settings/pipelines` as "/"), {
				state: {
					spindleDeclarationError: { repoDid: repo.repoDid, message: repo.spindleError }
				}
			});
		} else {
			await goto(resolve(destination as "/"));
		}
	});

	const makeKnotList = (knots: string[] = []): string[] => [
		...new Set(
			[
				privateSourceKnot ?? "",
				page.data.publicConfig?.primaryKnotHostname ?? "",
				...knots
			].filter(Boolean)
		)
	];
	const makeSpindleList = (spindles: string[] = []): string[] => [
		...new Set([primarySpindle, ...spindles].filter(Boolean))
	];
	const retrying = $derived(action.loading && action.args?.[0] === true);
	const creating = $derived(action.loading && !retrying);
	const submitDisabled = $derived(
		!user || !selectedKnot || !!nameError || !!branchError || membersLoading || action.loading
	);
</script>

<form
	class={className}
	onsubmit={(event) => {
		event.preventDefault();
		if (submitDisabled) return;
		const retryImport = event.submitter?.getAttribute("value") === "retry-import";
		if (!retryImport || canRetryImport) void action.run(retryImport);
	}}
>
	<FormStep step={1} title="Details" description="Basic repository information.">
		<div class="space-y-md">
			<Field
				label="Repository name"
				subtitle="Choose a unique, descriptive name. Use letters, numbers, periods, underscores, and hyphens. {nameLength}/100 characters"
			>
				{#snippet children({ id })}
					<div
						class="flex w-full flex-col gap-xs md:flex-row md:items-center md:gap-none"
					>
						{#if showOwnerSelector}
							<AccountSelector
								accounts={owners}
								bind:value={
									() => owner?.did ?? "", (did) => (selectedOwnerDid = did)
								}
								label="Repository owner"
								disabled={!user || action.loading}
								loading={ownersLoading}
								group="repo-creation"
								class="min-w-0 md:me-xs md:max-w-[55%]"
							/>
						{:else}
							<div
								class="hidden min-w-0 items-center gap-2xs self-stretch px-xs text-foreground-muted md:flex md:max-w-[55%] md:rounded-s-md md:border md:border-e-0 md:border-border-default md:bg-background-inset"
							>
								<User
									did={user?.did}
									handle={user?.handle}
									avatarClass={avatarSizeClass.small}
									handleClass="pointer-coarse:text-[1rem]"
								/>
							</div>
						{/if}
						<Input
							{id}
							name="repo_name"
							placeholder="repository-name"
							maxlength={100}
							error={!!nameError}
							aria-describedby={nameError ? `${id}-error` : undefined}
							bind:value={name}
							required
							class={showOwnerSelector ? "flex-1" : "flex-1 md:rounded-s-none"}
						/>
					</div>
					{#if nameError}
						<p
							id={`${id}-error`}
							class="typography-paragraph-small text-foreground-danger"
						>
							{nameError}
						</p>
					{/if}
					<ErrorAlert label={ownersError ?? undefined} />
				{/snippet}
			</Field>

			<Field label="Description" subtitle="{[...description].length}/140 characters">
				{#snippet children({ id })}
					<Input
						{id}
						name="description"
						placeholder="A brief description of your project..."
						maxlength={140}
						bind:value={description}
					/>
				{/snippet}
			</Field>
		</div>
	</FormStep>

	<FormStep step={2} title="Configuration" description="Repository settings and hosting.">
		<div class="space-y-md">
			{#if showDefaultBranch}
				<Field
					label="Default branch"
					subtitle="The primary branch where development happens. Common choices are &quot;main&quot; or &quot;master&quot;."
				>
					{#snippet children({ id })}
						<Input
							{id}
							name="branch"
							maxlength={BRANCH_NAME_MAX_BYTES}
							error={!!branchError}
							aria-describedby={branchError ? `${id}-error` : undefined}
							bind:value={defaultBranch}
							required
						/>
						{#if branchError}
							<p
								id={`${id}-error`}
								class="typography-paragraph-small text-foreground-danger"
							>
								{branchError}
							</p>
						{/if}
					{/snippet}
				</Field>
			{/if}

			{#if privateSourceKnot !== undefined}
				<Field label="Visibility" group>
					<p
						class="flex items-center gap-2xs typography-paragraph-small text-foreground-muted"
					>
						<Lock class="size-3.5 shrink-0 text-foreground-subtle" aria-hidden="true" />
						Forks of private repositories are private.
					</p>
				</Field>
			{:else if canBePrivate}
				<Field label="Visibility" group>
					<div class="flex flex-col gap-2xs">
						{#each visibilityOptions as option (option.value)}
							<div class="flex min-h-8 flex-wrap items-center gap-x-xs pl-6">
								<Radio
									value={option.value}
									bind:group={visibility}
									name="visibility"
									aria-describedby="{visibilityId}-{option.value}"
									class="-ml-6"
								>
									<span class="inline-flex items-center gap-2xs">
										<option.icon
											class="size-3.5 shrink-0 text-foreground-subtle"
											aria-hidden="true"
										/>
										{option.label}
									</span>
								</Radio>
								<span
									id="{visibilityId}-{option.value}"
									class="typography-paragraph-regular text-foreground-subtle"
								>
									{option.hint}
								</span>
							</div>
						{/each}
					</div>
				</Field>
			{/if}

			<Field label="Select a knot" group>
				<ServicePicker
					kind="knot"
					hosts={knotHosts}
					official={page.data.publicConfig?.primaryKnotHostname ?? ""}
					empty={makePrivate ? NO_PRIVATE_KNOTS : undefined}
					bind:choice={knotChoice}
					bind:address={knotAddress}
					bind:remember={rememberKnot}
				/>
				{#snippet subtitle()}
					A knot hosts repository data and handles Git operations. You can also
					<a href={resolve("/settings/knots")} class="underline">register your own knot</a
					>.
				{/snippet}
			</Field>
		</div>
	</FormStep>

	{#if ownerIsOrganization}
		<FormStep
			step={3}
			title="Collaborators"
			description="Members of the organization to add as collaborators on this repository."
		>
			{#if membersLoading}
				<p
					class="flex items-center gap-xs typography-paragraph-small text-foreground-muted"
				>
					<Spinner class="size-4" />
					Loading members…
				</p>
			{:else}
				<OrganizationMemberTable
					{members}
					bind:selected={selectedMembers}
					disabled={action.loading}
				/>
			{/if}
			<ErrorAlert label={membersError ?? undefined} />
		</FormStep>
	{/if}

	<FormStepDisclosure title="Advanced" last>
		<Field label="Select a spindle" group>
			<ServicePicker
				kind="spindle"
				hosts={preferences.then((saved) => makeSpindleList(saved.spindles))}
				official={primarySpindle}
				none="No spindle"
				bind:choice={spindleChoice}
				bind:address={spindleAddress}
				bind:remember={rememberSpindle}
			/>
			{#snippet subtitle()}
				A spindle runs your CI workflows. You can also
				<a href={resolve("/settings/spindles")} class="underline"
					>register your own spindle</a
				>.
			{/snippet}
		</Field>
	</FormStepDisclosure>

	<div class="mt-3xl flex flex-col items-end gap-md">
		<ErrorAlert label={action.error} class="self-stretch" />
		{#if canRetryImport}
			<p class="typography-paragraph-small text-foreground-muted">
				To retry a failed import, use the same owner, name, and knot.
			</p>
		{/if}
		<div class="flex flex-wrap justify-end gap-xs">
			<Button
				variant="primary"
				type="submit"
				icon={creating ? undefined : icon}
				aria-busy={creating}
				disabled={submitDisabled}
			>
				{#if creating}
					<Spinner class={buttonIcon()} />
					{pendingLabel}
				{:else}
					{submitLabel}
				{/if}
			</Button>
			{#if canRetryImport}
				<Button
					type="submit"
					value="retry-import"
					disabled={submitDisabled}
					loading={retrying}
				>
					Retry import
				</Button>
			{/if}
		</div>
	</div>
</form>
