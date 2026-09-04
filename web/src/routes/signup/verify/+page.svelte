<script lang="ts">
	import Meta from "$lib/components/seo/Meta.svelte";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { completeSignup } from "$lib/api/signup";
	import { createAction } from "$lib/action.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import { pingIndexNow } from "$lib/api/indexnow";
	import {
		isValidSubdomain,
		SUBDOMAIN_MAX_LENGTH,
		SUBDOMAIN_MIN_LENGTH,
		SUBDOMAIN_PATTERN
	} from "$lib/subdomain";

	const appPath = (path: string) => resolve(path as "/");

	const deliberiUrl = $derived(page.data.publicConfig?.deliberiUrl as string | undefined);

	const missingToken = $derived(!page.url.searchParams.get("token"));

	let username = $state("");
	let password = $state("");
	const valid = $derived(isValidSubdomain(username) && password.length >= 8);

	let done = $state<{ handle: string } | null>(null);

	// same-route SPA navigation across links must not carry an old result
	const token = $derived(page.url.searchParams.get("token") ?? "");
	let seenToken: string | null = null;
	$effect(() => {
		if (seenToken !== null && token !== seenToken) done = null;
		seenToken = token;
	});

	const submit = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const url = deliberiUrl;
		const submitted = page.url.searchParams.get("token") ?? "";
		if (!url) throw new Error("Signup is not available right now.");
		// a same-route navigation to another token mid-request must not let
		// this response render on (or error) the new token's page
		const publishing = () => page.url.searchParams.get("token") === submitted;
		try {
			const result = await completeSignup(url, submitted, username, password);
			if (publishing()) {
				done = { handle: result.handle };
				// TODO: indexnow send needs to happen after awaitRecord
				pingIndexNow(`https://tangled.org/${result.handle}`);
			}
		} catch (cause) {
			if (publishing()) throw cause;
		}
	});
</script>

<Meta noindex title="Complete signup" />

<section class="w-full max-w-md">
	<div class="mb-4 flex flex-col items-center">
		<a href={appPath("/")} class="flex items-center gap-2 no-underline hover:no-underline">
			<img src="/logos/logotype.svg" alt="tangled" class="h-24 w-48 dark:invert" />
		</a>
		<p class="text-center typography-heading-4 font-normal text-foreground-default italic">
			tightly-knit social coding.
		</p>
	</div>

	{#if done}
		<div class="mt-4 flex flex-col gap-2" role="status">
			<h1 class="typography-heading-2 text-foreground-default">Account created</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				Your handle is <span class="font-medium text-foreground-default">{done.handle}</span
				>.
			</p>
			<p class="typography-paragraph-regular text-foreground-muted">
				Sign in to get started — you'll just need to enter your password once more.
			</p>
			<Button href={appPath("/login")} class="my-2 mt-6 w-full typography-paragraph-large">
				Sign in
			</Button>
		</div>
	{:else if missingToken}
		<div class="mt-4 flex flex-col gap-2">
			<h1 class="typography-heading-2 text-foreground-default">Invalid link</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				This signup link is missing its verification token.
			</p>
			<Button href={appPath("/signup")} class="my-2 mt-6 w-full typography-paragraph-large">
				Get a new link
			</Button>
		</div>
	{:else}
		<form class="mt-4" onsubmit={submit.run}>
			<div class="flex flex-col">
				<label
					for="signup-username"
					class="py-2 typography-paragraph-small text-foreground-default"
				>
					Username
				</label>
				<!-- flush chip: the negative margins cancel the field's gap-2.5 / px-3 / py-1
				     (size large), so the suffix reads as the box's right segment -->
				<Input
					id="signup-username"
					type="text"
					size="large"
					bind:value={username}
					placeholder="username"
					autocapitalize="none"
					spellcheck="false"
					required
					minlength={SUBDOMAIN_MIN_LENGTH}
					maxlength={SUBDOMAIN_MAX_LENGTH}
					autocomplete="username"
					pattern={SUBDOMAIN_PATTERN.source}
					title="Lowercase letters, digits, and hyphens; 4-63 characters; cannot start or end with a hyphen"
					error={!!submit.error}
					class="w-full"
					suffix=".tngl.sh"
					suffixClass="flex items-center self-stretch -my-1 -mr-3 -ml-2.5 rounded-r-sm bg-background-inset px-2 typography-monospace-small text-foreground-subtle"
				/>
				<p class="mt-1 typography-paragraph-small text-foreground-subtle">
					Lowercase letters, digits, and hyphens; 4-63 characters.
				</p>
			</div>

			<div class="mt-4 flex flex-col">
				<label
					for="signup-password"
					class="py-2 typography-paragraph-small text-foreground-default"
				>
					Password
				</label>
				<Input
					id="signup-password"
					type="password"
					size="large"
					bind:value={password}
					placeholder="at least 8 characters"
					autocomplete="new-password"
					required
					minlength={8}
					error={!!submit.error}
					class="w-full"
				/>
			</div>

			<input type="hidden" name="token" value={page.url.searchParams.get("token") ?? ""} />

			{#if submit.error}
				<ErrorAlert label={submit.error} class="mt-4" />
				<a
					href={appPath("/signup")}
					class="mt-2 self-start text-foreground-default underline">Get a new link</a
				>
			{/if}

			<Button
				type="submit"
				loading={submit.loading}
				disabled={!valid}
				spinnerClass="size-4"
				aria-label={submit.loading ? "Creating account" : undefined}
				class="my-2 mt-6 w-full typography-paragraph-large disabled:opacity-100"
			>
				Create account
			</Button>
		</form>

		<p class="typography-paragraph-small text-foreground-subtle">
			Changed your mind?
			<a href={appPath("/signup")} class="text-foreground-default underline">Sign up again</a>
		</p>
	{/if}
</section>
