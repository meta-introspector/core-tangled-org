<script lang="ts">
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import { createAuthenticatedBobbinClient } from "#lib/api/client.ts";
	import { redeemInviteCode, REDEEM_NSID } from "#lib/api/invite.ts";
	import { editSavedServices, hostOf } from "#lib/api/preferences.ts";
	import { missingPermissions, type Permission } from "#lib/auth/scopes.ts";
	import { PREFERENCES_LXMS } from "#lib/api/client.ts";
	import { DEFAULT_POCKET_DID, serviceAudience } from "#lib/auth/services.ts";
	import { serviceDidForHost } from "#lib/auth/agent.ts";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Check from "$icon/check";
	import TriangleAlert from "$icon/triangle-alert";
	import Settings from "$icon/settings";
	import type { Did, Nsid } from "@atcute/lexicons/syntax";
	import Card from "#lib/components/ui/Card.svelte";

	const auth = getAuth();

	const knot = $derived(hostOf(page.url.searchParams.get("knot") ?? ""));
	const code = $derived((page.url.searchParams.get("code") ?? "").trim());
	const usable = $derived(knot.length > 0 && code.length > 0);

	const agent = $derived(auth.agent);

	const wanted = $derived<readonly Permission[]>([
		{ resource: "rpc", lxm: REDEEM_NSID as Nsid, aud: serviceDidForHost(knot) as Did },
		...PREFERENCES_LXMS.map((lxm): Permission => ({
			resource: "rpc",
			aud: serviceAudience("pocket", auth.pocketServiceDid ?? DEFAULT_POCKET_DID),
			lxm
		}))
	]);
	const ungranted = $derived(
		agent && usable ? missingPermissions(agent.session.token.scope, wanted) : []
	);

	const join = createAction(async () => {
		const current = auth.agent;
		if (!current || !usable) return;
		await redeemInviteCode(current, knot, code);
		const ctx = createAuthenticatedBobbinClient(auth, current);
		// joined reads this action's data, so it has to answer with something
		return editSavedServices(ctx, "knots", (hosts) =>
			hosts.includes(knot) ? hosts : [...hosts, knot]
		);
	});

	const reauthorize = createAction(async () => {
		const did = auth.currentDid;
		if (!did) return;
		await auth.signIn(did, page.url.pathname + page.url.search);
	});

	const joined = $derived(join.data !== undefined);
</script>

<Meta noindex title="Join a knot" />

<div class="my-5xl flex w-full items-center justify-center">
	<Card
		class="flex max-w-compact flex-col items-center gap-md rounded-md border border-border-default p-2xl"
	>
		{#if !usable}
			<TriangleAlert class="size-8 text-foreground-danger" aria-hidden="true" />
			<h1 class="typography-heading-2 text-foreground-default">Invalid invite link</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				The invite code or target knot is invalid.
			</p>
		{:else if joined}
			<Check class="size-8 text-foreground-success" aria-hidden="true" />
			<h1 data-testid="youreInHeading" class="typography-heading-2 text-foreground-default">
				You're in
			</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				You're a member of
				<span class="font-medium text-foreground-default">{knot}</span>, and it's saved to
				your knots.
			</p>
			<Button variant="primary" icon={Settings} href="/settings/knots">Your knots</Button>
		{:else}
			<h1
				data-testid="joinHeading"
				data-knot={knot}
				class="typography-heading-2 text-foreground-default"
			>
				Join {knot}
			</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				You've been invited to this knot. Joining adds you to its member list and saves it
				to your knots, so it's on hand when you create a repository.
			</p>
			<ErrorAlert label={join.error ?? reauthorize.error} />
			{#if ungranted.length > 0}
				<p class="typography-paragraph-small text-foreground-muted">
					Joining a knot by link arrived after you signed in.
				</p>
				<Button loading={reauthorize.loading} onclick={reauthorize.run}>
					Sign in again to join
				</Button>
			{:else}
				<Button
					variant={join.error ? "danger" : "primary"}
					loading={join.loading}
					disabled={!agent}
					onclick={join.run}
				>
					{join.error ? "Try again" : `Join ${knot}`}
				</Button>
			{/if}
		{/if}
	</Card>
</div>
