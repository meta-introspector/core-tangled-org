<script lang="ts">
	import { isHandle, type Did, type Handle } from "@atcute/lexicons/syntax";
	import { onDestroy } from "svelte";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { profileIdentifier, resolveMiniDoc } from "#lib/api/identity.ts";
	import { inviteOrganizationMembers, listOrganizationRepos } from "#lib/api/orgMembers.ts";
	import { searchActorsTypeahead } from "#lib/api/search.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import OrganizationRepoTable from "#lib/components/organization/OrganizationRepoTable.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import type { InputTag } from "#lib/components/ui/inputField.ts";
	import User from "#lib/components/ui/User.svelte";
	import { plural } from "#lib/format.ts";
	import { normalizeHandle } from "#lib/handle.ts";
	import Plus from "$icon/plus";
	import Cross from "$icon/cross";

	interface Props {
		handle: Handle;
		did: Did;
	}

	let { handle, did }: Props = $props();

	const auth = getAuth();
	const bobbin = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
	const backHref = $derived(`/${profileIdentifier(handle, did)}?tab=settings&section=members`);

	let tags = $state<InputTag[]>([]);
	let selectedRepos = $state<string[]>([]);

	const repos = createLoad(() => listOrganizationRepos(bobbin, did, handle));
	let suggestions = $state<InputTag[]>([]);
	let searching = $state(false);
	let dids = $state<Record<string, Did>>({});
	let timer: ReturnType<typeof setTimeout> | undefined;
	let request: AbortController | undefined;

	const self = $derived(auth.currentUser?.handle.toLowerCase());

	const search = async (query: string) => {
		const controller = new AbortController();
		request = controller;
		try {
			const result = await searchActorsTypeahead(
				bobbin,
				{ q: query, limit: 8 },
				{ signal: controller.signal }
			);
			if (controller.signal.aborted) return;
			const others = result.actors.filter((actor) => actor.did !== auth.currentDid);
			for (const actor of others) dids[actor.handle] = actor.did;
			suggestions = others.map((actor) => ({ value: actor.handle }));
		} catch {
			if (!controller.signal.aborted) suggestions = [];
		} finally {
			if (!controller.signal.aborted) searching = false;
		}
	};

	const onSearch = (query: string) => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
		const q = normalizeHandle(query);
		if (q === "") {
			suggestions = [];
			searching = false;
			return;
		}
		searching = true;
		timer = setTimeout(() => void search(q), 150);
	};

	const validate = (value: string) => {
		const invitee = normalizeHandle(value);
		if (!isHandle(invitee)) return "Not a valid handle";
		if (invitee === self) return "You are already a member";
		return true;
	};

	const invite = createAction(async () => {
		const agent = auth.agent;
		if (!agent || tags.length === 0) return;
		const invitees = await Promise.all(
			tags.map(async (tag) => {
				const invitee = normalizeHandle(tag.value);
				return dids[invitee] ?? ((await resolveMiniDoc(bobbin, invitee)).did as Did);
			})
		);
		if (invitees.includes(agent.sub as Did)) throw new Error("You are already a member.");
		const chosen = new Set(selectedRepos);
		const failed = await inviteOrganizationMembers(
			agent,
			did as Did,
			invitees,
			(repos.data ?? []).filter((repo) => chosen.has(repo.repoDid))
		);
		if (failed.length > 0) {
			tags = [];
			selectedRepos = [];
			throw new Error(
				`Members were invited, but could not be added as collaborators on ${failed.map((repo) => repo.name).join(", ")}. Add them in the access settings of each repository.`
			);
		}
		await goto(resolve(backHref as "/"));
	});

	onDestroy(() => {
		if (timer !== undefined) clearTimeout(timer);
		request?.abort();
	});
</script>

<DrillDown
	backLabel="Members"
	{backHref}
	title="Add members"
	description="Invite people to act on behalf of this organization."
>
	<Input
		rich
		bind:tags
		{suggestions}
		{onSearch}
		{validate}
		loading={searching}
		label="Handles"
		placeholder="user.tngl.sh"
		hint="Type a handle and press Enter, or pick a suggestion"
		emptyLabel="No one found"
	>
		{#snippet tag(t)}
			<User
				handle={normalizeHandle(t.value)}
				did={dids[normalizeHandle(t.value)]}
				size="small"
				avatarClass="size-4"
			/>
		{/snippet}
		{#snippet suggestion(t)}
			<User handle={t.value} did={dids[t.value]} size="regular" />
		{/snippet}
	</Input>

	<Field label="Repositories" group class="mt-lg">
		<p class="typography-paragraph-small text-foreground-muted">
			Add the new members as collaborators on these repositories.
		</p>
		{#if repos.loading}
			<p class="flex items-center gap-xs typography-paragraph-small text-foreground-muted">
				<Spinner class="size-4" />
				Loading the repositories of this organization…
			</p>
		{:else}
			<OrganizationRepoTable
				repos={repos.data ?? []}
				bind:selected={selectedRepos}
				disabled={invite.loading}
			/>
		{/if}
		<ErrorAlert label={repos.error} />
	</Field>

	<ErrorAlert label={invite.error} />

	<FormActions>
		<Button href={resolve(backHref as "/")} icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={tags.length === 0}
			loading={invite.loading}
			onclick={invite.run}
		>
			Invite {tags.length}
			{plural(tags.length, "member", "members")}
		</Button>
	</FormActions>
</DrillDown>
