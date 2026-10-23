<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { browser } from "$app/env";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ActorInput from "#lib/components/ui/ActorInput.svelte";
	import CircleAlert from "$icon/circle-alert";
	import { onMount } from "svelte";
	import { SvelteURL } from "svelte/reactivity";

	let { data } = $props();
	const appPath = (path: string) => resolve(path as "/");
	const auth = getAuth();
	const returnTo = $derived(page.url.searchParams.get("return_url") ?? "/");
	const banner = $derived.by(() => {
		const code = page.url.searchParams.get("error");
		if (code === "session") return "Your session expired. Sign in again.";
		if (code === "access_denied")
			return "Your account wasn't connected. Try again when you're ready.";
		if (code) return "Unable to finish signing in. Try again.";
		if (auth.state.kind === "failed") return auth.state.message;
		return null;
	});

	const canceled = $derived(page.url.searchParams.get("error") === "access_denied");

	let identifierElement = $state<HTMLInputElement>();
	let identifier = $state(page.url.searchParams.get("identifier") ?? "");
	const login = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		await auth.signIn(identifier, returnTo);
	});

	onMount(() => identifierElement?.focus());

	onMount(() => {
		if (browser && location.hostname === "localhost") {
			const url = new SvelteURL(location.href);
			url.hostname = "127.0.0.1";
			location.replace(url);
		}
	});
</script>

<Meta noindex title="Sign in" />

<section class="flex w-full max-w-compact flex-col gap-2xl">
	<div class="flex flex-col items-center">
		<a href={appPath("/")} class="flex items-center gap-xs no-underline hover:no-underline">
			<img src="/logos/logotype.svg" alt="tangled" class="h-24 w-48 dark:invert" />
		</a>
	</div>

	<form class="flex flex-col gap-xl" onsubmit={login.run}>
		<div class="flex flex-col gap-1.5">
			<label for="identifier" class="typography-paragraph-small text-foreground-default"
				>Handle</label
			>
			<ActorInput
				id="identifier"
				bobbinUrl={data.publicConfig.bobbinUrl}
				bind:value={identifier}
				bind:element={identifierElement}
				disabled={login.loading}
				type="text"
				autocomplete="username"
				autocapitalize="none"
				spellcheck="false"
				inputmode="url"
				required
				placeholder="alice.tngl.sh"
				placement="above"
				size="large"
				class="w-full"
			/>
			<p class="typography-paragraph-small text-foreground-subtle">
				Use your <span class="text-foreground-default">AT Protocol</span> handle to sign in.
				If you're unsure, this is likely your Tangled
				<code
					class="rounded-md bg-background-inset px-2xs font-mono text-[0.875em] text-foreground-default"
					>(.tngl.sh)</code
				>
				or Bluesky
				<code
					class="rounded-md bg-background-inset px-2xs font-mono text-[0.875em] text-foreground-default"
					>(.bsky.social)</code
				>
				account.
			</p>
		</div>

		{#if banner}
			<div
				role="alert"
				class="flex gap-xs rounded-md border border-border-danger bg-background-danger-subtle px-sm py-xs text-foreground-danger"
			>
				<span class="py-2xs" aria-hidden="true"><CircleAlert class="size-3.5" /></span>
				<div>
					<h5 data-testid="loginErrorHeading" class="font-medium">
						{canceled ? "Sign in canceled" : "Unable to sign in"}
					</h5>
					<p data-testid="loginErrorMessage" class="typography-paragraph-small">
						{banner}
					</p>
				</div>
			</div>
		{/if}

		<div class="flex flex-col gap-md">
			<Button
				type="submit"
				variant="primary"
				loading={login.loading}
				spinnerClass="size-4"
				aria-label={login.loading ? "Signing in" : undefined}
				class="w-full typography-paragraph-large disabled:opacity-100"
			>
				Sign in
			</Button>
			<p class="typography-paragraph-small text-foreground-subtle">
				Don't have an account?
				<a href={appPath("/signup")} class="text-foreground-default underline">Sign up</a>
			</p>
		</div>
	</form>
</section>
