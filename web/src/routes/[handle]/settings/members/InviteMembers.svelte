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
	import { didOf } from "#lib/api/syntax.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import OrganizationRepoTable from "#lib/components/organization/OrganizationRepoTable.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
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
	import RefreshCw from "$icon/refresh-cw";
	import X from "$icon/x";

	interface Props {
		handle: Handle;
		did: Did;
	}

	let { handle, did }: Props = $props();

	const auth = getAuth();
	const bobbin = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
	const backHref = $derived(`/${profileIdentifier(handle, did)}?tab=settings&section=members`);

	let tags = $state<InputTag[]>([]);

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
		if (invitee === self) return "You're already a member";
		return true;
	};

	const invite = createAction(async () => {
		const agent = auth.agent;
		if (!agent || tags.length === 0) return;
		const invitees = await Promise.all(
			tags.map(async (tag) => {
				const invitee = normalizeHandle(tag.value);
				return dids[invitee] ?? didOf((await resolveMiniDoc(bobbin, invitee)).did);
			})
		);
		if (invitees.includes(didOf(agent.sub))) throw new Error("You're already a member.");
		const failed = await inviteOrganizationMembers(agent, did, invitees, repos.data ?? []);
		if (failed.length > 0) {
			tags = [];
			throw new Error(
				`Members were invited, but couldn't be added as collaborators on ${failed.map((repo) => repo.name).join(", ")}. If that's a problem, please try to add them again from the access settings of each git repository.`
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
	description="Invite people to act on behalf of this organization. Each new member of the org will also be added as collaborators on the org's git repositories."
>
	<FormRow label="Handles" for="handles">
		<Input
			id="handles"
			rich
			bind:tags
			{suggestions}
			{onSearch}
			{validate}
			loading={searching}
			label="Handles"
			placeholder="user.tngl.sh"
			hint="Type a handle and press Enter, or pick a suggestion"
			emptyLabel="No matching handles"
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
	</FormRow>

	<Field label="Repositories" group class="mt-lg">
		{#if repos.loading}
			<p class="flex items-center gap-xs typography-paragraph-small text-foreground-muted">
				<Spinner class="size-4" />
				Loading this organization's repositories...
			</p>
		{:else if repos.error}
			<ErrorAlert label="Couldn't load this organization's repositories. Please try again.">
				{#snippet action()}
					<Button
						size="small"
						variant="ghost"
						icon={RefreshCw}
						onclick={() => repos.run()}
					>
						Retry
					</Button>
				{/snippet}
			</ErrorAlert>
		{:else if (repos.data ?? []).length === 0}
			<p class="typography-paragraph-small text-foreground-muted">
				This organization hasn't got any repositories yet.
			</p>
		{:else}
			<p class="typography-paragraph-small text-foreground-muted">
				The invited members will be added as collaborators on this organization's
				{(repos.data ?? []).length} repositories:
			</p>
			<OrganizationRepoTable repos={repos.data ?? []} />
		{/if}
	</Field>

	<ErrorAlert label={invite.error} />

	<FormActions>
		<Button href={resolve(backHref as "/")} icon={X}>Cancel</Button>
		<Button
			variant="primary"
			icon={Plus}
			disabled={tags.length === 0 || repos.loading || repos.error !== undefined}
			loading={invite.loading}
			onclick={invite.run}
		>
			Invite {tags.length}
			{plural(tags.length, "member", "members")}
		</Button>
	</FormActions>
</DrillDown>
