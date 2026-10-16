<script lang="ts">
	import { page } from "$app/state";
	import { afterNavigate, goto, refreshAll } from "$app/navigation";
	import { endNavigation } from "#lib/api/load.ts";
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import { AuthorizationError } from "@atcute/oauth-browser-client";
	import { createAuth, resumeSignIn, AUTH_KEY } from "#lib/auth.svelte.ts";
	import { createNotifications, NOTIFICATIONS_KEY } from "#lib/notifications.svelte.ts";
	import Footer from "#lib/components/shell/Footer.svelte";
	import Topbar from "#lib/components/shell/Topbar.svelte";
	import AttestationBanner from "#lib/components/attestations/AttestationBanner.svelte";
	import MigrationLanding from "#lib/components/migration/MigrationLanding.svelte";
	import Lightbox from "#lib/components/ui/Lightbox.svelte";
	import { lightbox, zoomMarkupImages } from "#lib/lightbox.svelte.ts";
	import { onMount, setContext, untrack } from "svelte";
	import "../app.css";

	let { children, data } = $props();

	const auth = untrack(() => createAuth(data.publicConfig.bobbinUrl, data.auth));
	setContext(AUTH_KEY, auth);

	const notifications = untrack(() =>
		createNotifications(auth, data.publicConfig.deliberiUrl, data.publicConfig.bobbinUrl)
	);
	setContext(NOTIFICATIONS_KEY, notifications);

	const resumed = untrack(() => resumeSignIn(auth, page.url.pathname));

	// closing the window on commit gives the next navigation its own
	afterNavigate(endNavigation);

	onMount(zoomMarkupImages);

	onMount(() => {
		if (page.url.pathname === "/oauth/callback") return;
		if (!resumed) {
			void auth.refresh();
			return;
		}
		void resumed.done.catch(async (cause) => {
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
			page.url.pathname.startsWith("/signup")
	);
	// email verification lands mid-onboarding without app chrome
	const isWelcomeShell = $derived(
		page.url.pathname === "/welcome" || page.url.pathname === "/verify/email"
	);
	const isMarketingShell = $derived(
		!signedIn && (page.url.pathname === "/about" || page.url.pathname === "/")
	);
	const topbarVariant = $derived(isMarketingShell ? "marketing" : "app");
	const migrating = $derived(data.migrationPending && !isBareShell);
	const isShowcaseShell = $derived(page.url.pathname.startsWith("/dev/components"));
</script>

<svelte:head>
	<title>Tangled</title>
	<meta property="og:site_name" content="Tangled" />
	<meta name="twitter:card" content="summary" />
	{#each data.publicConfig.googleSiteVerification as token (token)}
		<meta name="google-site-verification" content={token} />
	{/each}
</svelte:head>

{#if isShowcaseShell}
	{@render children()}
{:else}
	<div
		class={isBareShell
			? "flex min-h-screen flex-col bg-background-default text-foreground-default dark:bg-background-canvas"
			: isMarketingShell
				? "relative flex min-h-screen flex-col overflow-clip bg-background-canvas text-foreground-default"
				: "flex min-h-screen flex-col bg-background-canvas text-foreground-default"}
	>
		{#if !isBareShell && !isWelcomeShell && !migrating}
			<header
				class={isMarketingShell
					? "absolute inset-x-0 top-0 z-30 px-sm pt-[calc(env(safe-area-inset-top)+0.75rem)] md:px-xl"
					: "top-0 z-20 w-full bg-background-default pt-[env(safe-area-inset-top)]"}
			>
				<Topbar
					user={auth.currentUser}
					accounts={auth.accounts}
					loginHref={`/login?return_url=${encodeURIComponent(page.url.pathname)}`}
					variant={topbarVariant}
					loading={auth.resolving}
					onSignOut={signOut}
					onSwitchAccount={switchAccount}
				/>
			</header>
		{/if}
		{#if !migrating}
			<AttestationBanner />
		{/if}

		<main class={isBareShell ? "flex grow items-center justify-center px-7" : "grow"}>
			{#if migrating}
				<MigrationLanding config={data.publicConfig} onSignOut={signOut} />
			{:else}
				{@render children()}
			{/if}
		</main>

		{#if !isBareShell && !isWelcomeShell && !migrating}
			<Footer variant={isMarketingShell ? "full" : "minimal"} />
		{/if}
	</div>
{/if}

{#if lightbox.images.length > 0}
	<Lightbox
		open={lightbox.open}
		images={lightbox.images}
		bind:index={lightbox.index}
		onClose={() => lightbox.close()}
		onExited={() => lightbox.clear()}
	/>
{/if}
