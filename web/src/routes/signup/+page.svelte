<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { beginSignup, resendSignup, SignupError } from "#lib/api/signup.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Turnstile from "#lib/components/ui/Turnstile.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import type { ResolvedPathname } from "$app/types";
	import GmailLogo from "~icons/thesvg-color/gmail";
	import OutlookLogo from "~icons/thesvg-color/microsoft-outlook";

	const appPath = (path: string) => resolve(path as "/");
	const deliberiUrl = $derived(page.data.publicConfig?.deliberiUrl as string | undefined);
	const turnstileSiteKey = $derived(
		page.data.publicConfig?.turnstileSiteKey as string | undefined
	);

	// prefilled from the landing page's join forms, which send it here as ?email=
	let email = $state(page.url.searchParams.get("email") ?? "");
	// check the raw value: native type=email rejects padded input too, so the
	// gate cannot trim where the browser won't
	const valid = $derived(/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email));
	let emailElement = $state<HTMLInputElement>();
	onMount(() => emailElement?.focus());
	let turnstileToken = $state("");
	const blockedReason = $derived(
		!turnstileSiteKey
			? "Signing up is unavailable right now."
			: !email
				? "Enter your email address."
				: !valid
					? "Enter a valid email address, like you@example.com."
					: !turnstileToken
						? "Wait for the verification check to finish."
						: null
	);
	let sent = $state(false);
	let resent = $state(false);
	const RESEND_COOLDOWN_MS = 60_000;
	let resendAt = $state(0);
	let now = $state(Date.now());
	const cooldown = $derived(Math.max(0, Math.ceil((resendAt - now) / 1000)));
	// snapshot at submit: the field can change while the request is in flight
	let sentEmail = $state("");

	const submit = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		const url = deliberiUrl;
		const token = turnstileToken;
		if (!url) throw new Error("Signing up is unavailable right now. Try again later.");
		if (!token) throw new Error("Wait for the verification check to finish.");
		const target = email.trim();
		await beginSignup(url, target, token);
		sentEmail = target;
		sent = true;
		startCooldown();
	});

	const resend = createAction(async () => {
		const url = deliberiUrl;
		if (!url) throw new Error("Signing up is unavailable right now. Try again later.");
		await resendSignup(url, sentEmail);
		resent = true;
		startCooldown();
	});

	const GMAIL_URL = `https://mail.google.com/mail/u/0/#search/${encodeURIComponent(
		"from:noreply@notifs.tangled.org in:anywhere"
	)}`;
	const OUTLOOK_URL = "https://outlook.live.com/mail/0/";

	const changeEmail = () => {
		sent = false;
		resent = false;
		turnstileToken = "";
		email = sentEmail;
	};

	const startCooldown = () => {
		now = Date.now();
		resendAt = now + RESEND_COOLDOWN_MS;
	};

	$effect(() => {
		if (resendAt <= Date.now()) return;
		const timer = setInterval(() => {
			now = Date.now();
			if (now >= resendAt) clearInterval(timer);
		}, 1000);
		return () => clearInterval(timer);
	});
</script>

<Meta noindex title="Sign up" />

<section class="w-full max-w-compact min-w-0">
	<div class="mb-md flex flex-col items-center">
		<a href={appPath("/")} class="flex items-center gap-xs no-underline hover:no-underline">
			<img src="/logos/logotype.svg" alt="tangled" class="h-24 w-48 dark:invert" />
		</a>
		<p class="text-center typography-heading-4 font-normal text-foreground-default italic">
			your code forge for the next decade.
		</p>
	</div>

	{#if sent}
		<div class="mt-md flex flex-col gap-xs" role="status">
			<h1 data-testid="checkEmailTitle" class="typography-heading-2 text-foreground-default">
				Check your email
			</h1>
			<p class="typography-paragraph-regular text-foreground-default">
				We sent a link to <span class="font-medium">{sentEmail}</span>.
			</p>
			<p class="typography-paragraph-regular text-foreground-muted">
				Open it to choose your username and password.
			</p>

			{#if resent && !resend.loading && !resend.error}
				<p class="typography-paragraph-regular text-foreground-success">
					Email sent again.
				</p>
			{/if}
			<ErrorAlert label={resend.error} class="mt-xs" />
			<button
				type="button"
				class="mt-2xs self-start text-foreground-default underline disabled:cursor-not-allowed disabled:text-foreground-subtle"
				disabled={resend.loading || cooldown > 0}
				onclick={resend.run}
			>
				{#if resend.loading}
					Resending…
				{:else if cooldown > 0}
					Didn't get it? You can resend in {cooldown}s
				{:else}
					Didn't get it? Resend the email
				{/if}
			</button>

			<button
				type="button"
				class="self-start text-foreground-default underline"
				onclick={changeEmail}
			>
				Use a different email
			</button>

			<div class="mt-md flex gap-xs">
				<Button
					href={GMAIL_URL as ResolvedPathname}
					target="_blank"
					rel="external noopener noreferrer"
					icon={GmailLogo}
					class="flex-1"
				>
					Open Gmail
				</Button>
				<Button
					href={OUTLOOK_URL as ResolvedPathname}
					target="_blank"
					rel="external noopener noreferrer"
					icon={OutlookLogo}
					class="flex-1"
				>
					Open Outlook
				</Button>
			</div>
		</div>
	{:else}
		<form class="mt-md" onsubmit={submit.run}>
			<div class="flex flex-col">
				<label
					for="signup-email"
					class="py-xs typography-paragraph-small text-foreground-default"
				>
					Email
				</label>
				<Input
					id="signup-email"
					type="email"
					size="large"
					bind:value={email}
					bind:element={emailElement}
					placeholder="you@example.com"
					autocomplete="email"
					required
					disabled={submit.loading}
					error={!!submit.error}
					class="w-full"
				/>
				<p class="mt-2xs typography-paragraph-small text-foreground-subtle">
					We'll email you a link to pick your username and password.
				</p>
			</div>

			{#if turnstileSiteKey}
				<div class="mt-md">
					<Turnstile
						siteKey={turnstileSiteKey}
						onToken={(token) => (turnstileToken = token)}
						onExpire={() => (turnstileToken = "")}
					/>
				</div>
			{:else}
				<p
					data-testid="signupUnavailable"
					class="mt-md typography-paragraph-small text-foreground-danger"
					role="alert"
				>
					Signing up is unavailable right now. Try again later.
				</p>
			{/if}

			{#if submit.error}
				<ErrorAlert label={submit.error} class="mt-md">
					{#snippet action()}
						{#if submit.cause instanceof SignupError && submit.cause.code === "EmailAlreadyRegistered"}
							<a href={appPath("/login")} class="font-medium text-inherit underline">
								Sign in instead
							</a>
						{/if}
					{/snippet}
				</ErrorAlert>
			{/if}

			<Tooltip
				content={blockedReason ?? ""}
				disabled={!blockedReason}
				class="my-xs mt-xl w-full"
			>
				<Button
					type="submit"
					variant="primary"
					loading={submit.loading}
					disabled={blockedReason !== null}
					spinnerClass="size-4"
					aria-label={submit.loading ? "Signing up" : undefined}
					class="w-full typography-paragraph-large {submit.loading
						? 'disabled:opacity-100'
						: ''}"
				>
					Sign up
				</Button>
			</Tooltip>
		</form>

		<p class="typography-paragraph-small text-foreground-subtle">
			Already have an account?
			<a href={appPath("/login")} class="text-foreground-default underline">Sign in</a>
		</p>
	{/if}
</section>
