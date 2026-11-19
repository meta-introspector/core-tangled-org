<script lang="ts">
	import { page } from "$app/state";
	import { afterNavigate, goto, refreshAll } from "$app/navigation";
	import { endNavigation } from "#lib/api/load.ts";
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import { AuthorizationError } from "@atcute/oauth-browser-client";
	import { oauthLoginScope } from "#lib/oauth-client-metadata.ts";
	import { authFor, resumeSignIn, AUTH_KEY } from "#lib/auth.svelte.ts";
	import { createNotifications, NOTIFICATIONS_KEY } from "#lib/notifications.svelte.ts";
	import { registerRefreshWorker } from "#lib/auth/registerRefreshWorker.ts";
	import { whenShown } from "#lib/visibility.ts";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import NavigationProgress from "#lib/components/shell/NavigationProgress.svelte";
	import AttestationBanner from "#lib/components/attestations/AttestationBanner.svelte";
	import MigrationLanding from "#lib/components/migration/MigrationLanding.svelte";
	import { lightbox, zoomMarkupImages } from "#lib/lightbox.svelte.ts";
	import { restoreAvatarVersions } from "#lib/avatar.ts";
	import { keepLeases, stopLeases } from "#lib/api/leases.ts";
	import { getPreferences } from "#lib/api/preferences.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { setBlobUrl } from "#lib/markup/paths.ts";
	import { setSsrBudget } from "#lib/ssr/render.ts";
	import { fillsViewport } from "#lib/components/repo/pipelines/fillViewport.ts";
	import { onMount, setContext, untrack } from "svelte";
	import "../app.css";

	let { children, data } = $props();

	untrack(() => setBlobUrl(data.publicConfig.blobUrl));
	setSsrBudget();

	const auth = untrack(() =>
		authFor(data.publicConfig.bobbinUrl, data.auth, {
			...data.publicConfig,
			oauthLoginScope: () => oauthLoginScope(data.publicConfig),
			initialViewer: data.viewer
		})
	);
	setContext(AUTH_KEY, auth);

	const notifications = untrack(() =>
		createNotifications(auth, data.publicConfig.deliberiUrl, data.publicConfig.bobbinUrl)
	);
	setContext(NOTIFICATIONS_KEY, notifications);

	const resumed = untrack(() => resumeSignIn(auth, page.url.pathname));

	onMount(() => {
		if (import.meta.env.PROD) void registerRefreshWorker();
	});
	onMount(() => notifications.start());

	// closing the window on commit gives the next navigation its own
	afterNavigate(endNavigation);

	onMount(zoomMarkupImages);
	onMount(restoreAvatarVersions);

	$effect(() => {
		const agent = auth.agent;
		if (!agent) return stopLeases();
		const { bobbinUrl, primaryKnotHostname } = untrack(() => data.publicConfig);
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl, agent });
		void getPreferences(ctx).then(
			(saved) =>
				keepLeases(agent, [primaryKnotHostname, ...saved.knots], {
					ctx,
					stored: saved.privateKnots,
					keep: [primaryKnotHostname, ...saved.knots]
				}),
			() => keepLeases(agent, [primaryKnotHostname])
		);
	});

	onMount(() => {
		if (page.url.pathname === "/oauth/callback") return;
		if (!resumed) {
			// a prerender or background tab can be dropped mid-refresh after spending the token
			void whenShown().then(() => auth.refresh(() => void refreshAll()));
			return;
		}
		// the page rendered before the viewer cookies existed
		void resumed.done.then(refreshAll, async (cause) => {
			// a previous account may still be live, recover it first
			await auth.refresh();
			await loginErrorRedirect(
				cause instanceof AuthorizationError ? "access_denied" : "exchange",
				resumed.handle,
				resumed.returnTo
			);
		});
	});

	const loginErrorRedirect = (error: string, identifier: string, returnTo: string) => {
		const query = new URLSearchParams({ error, identifier, return_url: returnTo });
		return goto(resolve(`/login?${query}` as "/login"));
	};

	const switchAccount = async (did: Did) => {
		const returnTo = page.url.pathname + page.url.search;
		const handle = auth.accounts.find((account) => account.did === did)?.handle ?? did;
		try {
			if (await auth.switchAccount(did, returnTo)) await refreshAll();
		} catch {
			await loginErrorRedirect("session", handle, returnTo);
		}
	};

	const signOut = async () => {
		await auth.signOut();
		await refreshAll();
	};

	const signedIn = $derived(Boolean(auth.currentUser));
	const isBareShell = $derived(
		page.url.pathname === "/login" ||
			page.url.pathname === "/oauth/callback" ||
			page.url.pathname === "/_internal/busy" ||
			page.url.pathname.startsWith("/signup")
	);
	// email verification lands mid-onboarding without app chrome
	const isWelcomeShell = $derived(
		page.url.pathname === "/welcome" || page.url.pathname === "/verify/email"
	);
	// the landing page draws its own navbar and footer. keyed off the load's data, not the
	// client auth, so the shell and the page agree while a sign-out's refresh is in flight
	const isLandingShell = $derived(
		(page.url.pathname === "/" && page.data.landing === true) ||
			page.url.pathname === "/home" ||
			page.url.pathname === "/company" ||
			page.url.pathname === "/compare" ||
			page.url.pathname === "/terms" ||
			page.url.pathname === "/privacy"
	);
	// signed out, the 404 is drawn like the landing, navbar and all (NotFound.svelte)
	const isNotFoundShell = $derived(!signedIn && page.status === 404);
	const migrating = $derived(data.migrationPending && !isBareShell);
	const isShowcaseShell = $derived(page.url.pathname.startsWith("/dev/components"));
	// a viewport-tall page measures against the visible area, not the window a phone hides
	// its url bar inside
	const viewportPage = $derived(fillsViewport(page.route.id));
</script>

<svelte:head>
	<title>Tangled</title>
	{#each data.publicConfig.googleSiteVerification as token (token)}
		<meta name="google-site-verification" content={token} />
	{/each}
</svelte:head>

<NavigationProgress />

{#if isShowcaseShell || isLandingShell || isNotFoundShell}
	{@render children()}
{:else}
	<div
		class={isBareShell
			? "flex min-h-screen flex-col bg-background-default text-foreground-default dark:bg-background-canvas"
			: [
					"flex flex-col bg-background-canvas text-foreground-default",
					viewportPage ? "h-dvh" : "min-h-screen"
				]}
	>
		{#if !isBareShell && !isWelcomeShell && !migrating}
			<header
				data-topbar
				class="top-0 z-20 w-full shrink-0 bg-background-default pt-[env(safe-area-inset-top)]"
			>
				<Topbar
					user={auth.currentUser}
					accounts={auth.accounts}
					loginHref={`/login?return_url=${encodeURIComponent(page.url.pathname)}`}
					variant="app"
					loading={auth.resolving}
					onSignOut={signOut}
					onSwitchAccount={switchAccount}
				/>
			</header>
		{/if}
		{#if !migrating}
			<AttestationBanner />
		{/if}

		<!-- isolate keeps page z-indexes below the topbar and its search dropdown -->
		<main
			class={[
				"isolate",
				isBareShell
					? "flex grow justify-center px-7 py-5xl"
					: page.status === 404
						? "flex grow flex-col"
						: "grow pb-2xl has-data-fill-viewport:flex has-data-fill-viewport:min-h-0 has-data-fill-viewport:flex-col has-data-flush-bottom:pb-none"
			]}
		>
			{#if migrating}
				<MigrationLanding config={data.publicConfig} onSignOut={signOut} />
			{:else}
				{@render children()}
			{/if}
		</main>
	</div>
{/if}

<!-- loaded on first zoom: it only ever opens on a click, and every page would otherwise
     ship its chunk and render-blocking css -->
{#if lightbox.images.length > 0}
	{#await import("#lib/components/ui/Lightbox.svelte") then { default: Lightbox }}
		<Lightbox
			open={lightbox.open}
			images={lightbox.images}
			bind:index={lightbox.index}
			onClose={() => lightbox.close()}
			onExited={() => lightbox.clear()}
		/>
	{/await}
{/if}
