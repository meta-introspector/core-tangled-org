<script lang="ts">
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import { goto, invalidateAll } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import { AuthorizationError } from "@atcute/oauth-browser-client";
	import { createAuth, AUTH_KEY } from "$lib/auth.svelte";
	import { createNotifications, NOTIFICATIONS_KEY } from "$lib/notifications.svelte";
	import { consumePendingCallback } from "$lib/auth/pending";
	import Agentation from "$lib/components/dev/Agentation.svelte";
	import Footer from "$lib/components/shell/Footer.svelte";
	import Topbar from "$lib/components/shell/Topbar.svelte";
	import { onMount, setContext, untrack } from "svelte";
	import "../app.css";

	let { children, data } = $props();

	const auth = untrack(() => createAuth(data.publicConfig.bobbinUrl, data.auth));
	setContext(AUTH_KEY, auth);

	const notifications = untrack(() =>
		createNotifications(auth, data.publicConfig.deliberiUrl, data.publicConfig.bobbinUrl)
	);
	setContext(NOTIFICATIONS_KEY, notifications);

	onMount(() => {
		if (page.url.pathname === "/oauth/callback") return;
		const pending = consumePendingCallback();
		if (!pending) {
			void auth.refresh();
			return;
		}
		void (async () => {
			try {
				await auth.completePendingSignIn(pending.hash);
			} catch (cause) {
				// a previous account may still be live, recover it first
				await auth.refresh();
				await loginErrorRedirect(
					cause instanceof AuthorizationError ? "access_denied" : "exchange",
					pending.login.handle,
					pending.login.returnTo
				);
			}
		})();
	});

	const loginErrorRedirect = (error: string, identifier: string, returnTo: string) => {
		const query = new URLSearchParams({ error, identifier, return_url: returnTo });
		return goto(resolve(`/login?${query}` as "/login"));
	};

	const switchAccount = async (did: Did) => {
		const returnTo = page.url.pathname + page.url.search;
		const handle = auth.accounts.find((account) => account.did === did)?.handle ?? did;
		try {
			if (await auth.switchAccount(did, returnTo)) await invalidateAll();
		} catch {
			await loginErrorRedirect("session", handle, returnTo);
		}
	};

	const signOut = async () => {
		await auth.signOut();
		await invalidateAll();
	};

	const signedIn = $derived(Boolean(auth.currentUser));
	const isAuthShell = $derived(
		page.url.pathname === "/login" || page.url.pathname.startsWith("/signup")
	);
	// the welcome flow runs its own steps chrome, so the bar and footer step aside
	const isWelcomeShell = $derived(page.url.pathname === "/welcome");
	const isMarketingShell = $derived(
		!signedIn && (page.url.pathname === "/about" || page.url.pathname === "/")
	);
	const topbarVariant = $derived(isMarketingShell ? "marketing" : "app");
</script>

<svelte:head>
	<title>Tangled</title>
</svelte:head>

<div
	class={isAuthShell
		? "flex min-h-screen flex-col bg-background-default text-foreground-default dark:bg-background-canvas"
		: isMarketingShell
			? "flex min-h-screen flex-col bg-linear-to-b from-background-canvas to-background-default text-foreground-default"
			: "flex min-h-screen flex-col bg-background-canvas text-foreground-default"}
>
	{#if !isAuthShell && !isWelcomeShell}
		<header
			class={isMarketingShell
				? "z-20 w-full bg-transparent pt-[env(safe-area-inset-top)]"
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

	<main class={isAuthShell ? "flex grow items-center justify-center px-7" : "grow"}>
		{@render children()}
	</main>

	{#if !isAuthShell && !isWelcomeShell}
		<Footer variant={isMarketingShell ? "full" : "minimal"} />
	{/if}
</div>

{#if dev}
	<Agentation />
{/if}
