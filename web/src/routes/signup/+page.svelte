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
	import RefreshCw from "$icon/refresh-cw";
	import Pencil from "$icon/pencil";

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
	let turnstile = $state<Turnstile>();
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
		try {
			await beginSignup(url, target, token);
		} catch (cause) {
			turnstileToken = "";
			turnstile?.reset();
			throw cause;
		}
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

<section class="flex w-full max-w-compact min-w-0 flex-col gap-2xl">
	<div class="flex flex-col items-center">
		<a href={appPath("/")} class="flex items-center gap-xs no-underline hover:no-underline">
			<img src="/logos/logotype.svg" alt="tangled" class="h-24 w-48 dark:invert" />
		</a>
	</div>

	{#if sent}
		<div class="flex flex-col gap-xl">
			<div class="flex flex-col gap-md" role="status">
				<h1
					data-testid="checkEmailTitle"
					class="typography-heading-2 text-foreground-default"
				>
					Check your email
				</h1>
				<div class="flex flex-col gap-2xs">
					<p class="typography-paragraph-regular text-foreground-muted">
						We sent a link to <span class="font-medium text-foreground-default"
							>{sentEmail}</span
						>.
					</p>
					<p class="typography-paragraph-regular text-foreground-muted">
						Open it to choose your username and password.
					</p>
				</div>
			</div>

			<div class="flex flex-col gap-sm">
				{#if resent && !resend.loading && !resend.error}
					<p class="typography-paragraph-regular text-foreground-success" role="status">
						Email sent again.
					</p>
				{/if}
				<ErrorAlert label={resend.error} />
				<div class="flex flex-col gap-xs sm:flex-row">
					<Button
						icon={RefreshCw}
						loading={resend.loading}
						disabled={cooldown > 0}
						aria-label={resend.loading ? "Resending" : undefined}
						onclick={resend.run}
						class="flex-1 tabular-nums"
					>
						{#if cooldown > 0}
							Resend in {cooldown}s
						{:else}
							Resend email
						{/if}
					</Button>
					<Button icon={Pencil} onclick={changeEmail} class="flex-1">
						Use a different email
					</Button>
				</div>
			</div>
		</div>
	{:else}
		<form class="flex flex-col gap-xl" onsubmit={submit.run}>
			<div class="flex flex-col gap-1.5">
				<label
					for="signup-email"
					class="typography-paragraph-small text-foreground-default"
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
				<p class="typography-paragraph-small text-foreground-subtle">
					We'll email you a link to pick your username and password.
				</p>
			</div>

			{#if turnstileSiteKey}
				<Turnstile
					bind:this={turnstile}
					siteKey={turnstileSiteKey}
					onToken={(token) => (turnstileToken = token)}
					onExpire={() => (turnstileToken = "")}
				/>
			{:else}
				<p
					data-testid="signupUnavailable"
					class="typography-paragraph-small text-foreground-danger"
					role="alert"
				>
					Signing up is unavailable right now. Try again later.
				</p>
			{/if}

			{#if submit.error}
				<ErrorAlert label={submit.error}>
					{#snippet action()}
						{#if submit.cause instanceof SignupError && submit.cause.code === "EmailAlreadyRegistered"}
							<a href={appPath("/login")} class="font-medium text-inherit underline">
								Sign in instead
							</a>
						{/if}
					{/snippet}
				</ErrorAlert>
			{/if}

			<div class="flex flex-col gap-md">
				<Tooltip content={blockedReason ?? ""} disabled={!blockedReason} class="w-full">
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
				<p class="typography-paragraph-small text-foreground-subtle">
					Already have an account?
					<a href={appPath("/login")} class="text-foreground-default underline">Sign in</a
					>
				</p>
			</div>
		</form>
	{/if}
</section>
