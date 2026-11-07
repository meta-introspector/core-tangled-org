<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import HomeLink from "#lib/components/shell/HomeLink.svelte";
	import { onMount } from "svelte";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import {
		completeSignup,
		getSignup,
		SignupError,
		type CompletedSignup
	} from "#lib/api/signup.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Logo from "#lib/components/ui/Logo.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import LogIn from "$icon/log-in";
	import UserPlus from "$icon/user-plus";
	import Link from "$icon/link";
	import { pingIndexNow } from "#lib/api/indexnow.ts";
	import { getAuth, handleResolver } from "#lib/auth.svelte.ts";
	import { DidNotFoundError } from "@atcute/identity-resolver";
	import type { Handle } from "@atcute/lexicons/syntax";
	import {
		isValidSubdomain,
		SUBDOMAIN_MAX_LENGTH,
		SUBDOMAIN_MIN_LENGTH,
		SUBDOMAIN_PATTERN
	} from "#lib/subdomain.ts";

	const appPath = (path: string) => resolve(path as "/");
	const auth = getAuth();
	const WELCOME = "/welcome";

	const deliberiUrl = $derived(page.data.publicConfig?.deliberiUrl as string | undefined);

	const missingToken = $derived(!page.url.searchParams.get("token"));

	const PASSWORD_MIN_LENGTH = 8;
	const HANDLE_SUFFIX = ".tngl.sh";
	const AVAILABILITY_DELAY_MS = 400;
	const USERNAME_TAKEN = "This username is taken. Choose another one.";

	let username = $state("");
	let password = $state("");
	let usernameElement = $state<HTMLInputElement>();
	let passwordElement = $state<HTMLInputElement>();
	let usernameTouched = $state(false);
	let passwordTouched = $state(false);
	onMount(() => usernameElement?.focus());

	const usernameProblem = $derived.by(() => {
		if (!username) return "Choose a username.";
		if (/[^a-z0-9-]/.test(username)) return "Use only lowercase letters, digits, and hyphens.";
		if (username.startsWith("-") || username.endsWith("-"))
			return "Start and end with a letter or digit.";
		if (username.length < SUBDOMAIN_MIN_LENGTH)
			return `Use at least ${SUBDOMAIN_MIN_LENGTH} characters.`;
		if (!isValidSubdomain(username)) return `Use at most ${SUBDOMAIN_MAX_LENGTH} characters.`;
		return null;
	});
	const passwordProblem = $derived(
		password.length < PASSWORD_MIN_LENGTH
			? `Use at least ${PASSWORD_MIN_LENGTH} characters.`
			: null
	);
	let rejected = $state<{ field: "username" | "password"; value: string; message: string }>();
	const rejectionFor = (field: "username" | "password", value: string) =>
		rejected?.field === field && rejected.value === value ? rejected.message : null;
	let availability = $state<{ username: string; taken: boolean }>();
	const usernameTaken = $derived(availability?.username === username && availability.taken);
	$effect(() => {
		const candidate = username;
		if (usernameProblem) return;
		const controller = new AbortController();
		const timer = setTimeout(() => {
			handleResolver
				.resolve(`${candidate}${HANDLE_SUFFIX}` as Handle, { signal: controller.signal })
				.then(
					() => (availability = { username: candidate, taken: true }),
					(cause: unknown) => {
						if (cause instanceof DidNotFoundError) {
							availability = { username: candidate, taken: false };
						}
					}
				);
		}, AVAILABILITY_DELAY_MS);
		return () => {
			clearTimeout(timer);
			controller.abort();
		};
	});

	const usernameError = $derived(
		rejectionFor("username", username) ??
			(usernameTaken ? USERNAME_TAKEN : null) ??
			(usernameTouched ? usernameProblem : null)
	);
	const passwordError = $derived(
		rejectionFor("password", password) ?? (passwordTouched ? passwordProblem : null)
	);

	const FIELD_REJECTIONS: Record<string, { field: "username" | "password"; message: string }> = {
		UsernameNotAvailable: { field: "username", message: USERNAME_TAKEN },
		InvalidUsername: {
			field: "username",
			message: "This username isn't allowed. Choose another one."
		},
		InvalidPassword: {
			field: "password",
			message: "This password isn't allowed. Choose another one."
		}
	};

	let done = $state<CompletedSignup | null>(null);

	const signIn = createAction(async (account: CompletedSignup) => {
		if (account.authorization) {
			try {
				await auth.completeAuthorization(account.did, account.authorization);
				// a full load, so the layout reads the account from the cookies the session just set
				location.replace(appPath(WELCOME));
				return;
			} catch (cause) {
				console.error(cause);
			}
		}
		await auth.signIn(account.did, WELCOME);
	});

	// same-route SPA navigation across links must not carry an old result
	const token = $derived(page.url.searchParams.get("token") ?? "");
	let seenToken: string | null = null;
	$effect(() => {
		if (seenToken !== null && token !== seenToken) done = null;
		seenToken = token;
	});

	let link = $state<{ token: string; email?: string; pds?: string; dead: boolean }>();
	const linkEmail = $derived(link?.token === token ? link.email : undefined);
	const linkPds = $derived(link?.token === token ? link.pds : undefined);
	const linkDead = $derived(link?.token === token && link.dead);
	const differentEmailHref = $derived(
		appPath(linkEmail ? `/signup?email=${encodeURIComponent(linkEmail)}` : "/signup")
	);

	$effect(() => {
		const url = deliberiUrl;
		const checking = token;
		if (!url || !checking) return;
		getSignup(url, checking).then(
			({ email, pds }) => {
				if (token === checking) link = { token: checking, email, pds, dead: false };
			},
			(cause: unknown) => {
				if (token !== checking) return;
				if (cause instanceof SignupError && cause.code === "InvalidCode") {
					link = { token: checking, dead: true };
				}
			}
		);
	});

	const submit = createAction(async () => {
		const url = deliberiUrl;
		const submitted = page.url.searchParams.get("token") ?? "";
		if (!url) throw new Error("Signing up is unavailable right now. Try again later.");
		// a same-route navigation to another token mid-request must not let
		// this response render on (or error) the new token's page
		const publishing = () => page.url.searchParams.get("token") === submitted;
		const submittedUsername = username;
		const submittedPassword = password;
		// if this fails the signup still works and the pds signs the user in
		const requestUri = linkPds
			? await auth.startAuthorization(linkPds, WELCOME).catch(() => undefined)
			: undefined;
		try {
			const result = await completeSignup(url, {
				token: submitted,
				username: submittedUsername,
				password: submittedPassword,
				requestUri
			});
			if (publishing()) {
				done = result;
				// TODO: indexnow send needs to happen after awaitRecord
				pingIndexNow(`https://tangled.org/${result.handle}`);
				void signIn.run(result);
			}
		} catch (cause) {
			if (!publishing()) return;
			if (cause instanceof SignupError && cause.code === "InvalidCode") {
				link = { token: submitted, dead: true };
				return;
			}
			const rejection =
				cause instanceof SignupError && cause.code
					? FIELD_REJECTIONS[cause.code]
					: undefined;
			if (!rejection) throw cause;
			rejected = {
				...rejection,
				value: rejection.field === "username" ? submittedUsername : submittedPassword
			};
			(rejection.field === "username" ? usernameElement : passwordElement)?.focus();
		}
	});

	const lowercaseUsername = (event: Event & { currentTarget: HTMLInputElement }) => {
		const input = event.currentTarget;
		const lowered = input.value.toLowerCase();
		if (input.value !== lowered) {
			const { selectionStart, selectionEnd } = input;
			input.value = lowered;
			input.setSelectionRange(selectionStart, selectionEnd);
		}
		username = lowered;
	};

	const onsubmit = (event: SubmitEvent) => {
		event.preventDefault();
		usernameTouched = true;
		passwordTouched = true;
		if (usernameProblem || usernameTaken) return usernameElement?.focus();
		if (passwordProblem) return passwordElement?.focus();
		void submit.run();
	};
</script>

<Meta noindex title="Create your account" />

<section class="flex w-full max-w-compact min-w-0 flex-col gap-2xl">
	<HomeLink class="max-w-[95%] translate-x-[5%] self-center">
		<Logo wordmark class="text-foreground block h-auto w-48 max-w-full" />
	</HomeLink>

	{#if done}
		<div class="flex flex-col gap-xl" role="status">
			<div class="flex flex-col gap-md">
				<h1 class="typography-heading-2 text-foreground-default">Account created</h1>
				<div class="flex flex-col gap-2xs">
					<p class="typography-paragraph-regular text-foreground-muted">
						Your handle is <span class="font-medium text-foreground-default"
							>{done.handle}</span
						>.
					</p>
					<p class="typography-paragraph-regular text-foreground-muted">
						{signIn.error ? "Sign in to get started." : "Signing you in to Tangled…"}
					</p>
				</div>
			</div>
			{#if signIn.error}
				<ErrorAlert label={signIn.error} />
				<Button
					onclick={() => done && signIn.run({ did: done.did, handle: done.handle })}
					icon={LogIn}
					loading={signIn.loading}
					class="w-full typography-paragraph-large"
				>
					Sign in
				</Button>
			{/if}
		</div>
	{:else if missingToken || linkDead}
		<div class="flex flex-col gap-xl">
			<div class="flex flex-col gap-md">
				<h1 class="typography-heading-2 text-foreground-default">
					{missingToken ? "Invalid link" : "Link expired"}
				</h1>
				<p class="typography-paragraph-regular text-foreground-muted">
					{missingToken
						? "This link is incomplete. Open it from your email again, or get a new one."
						: "This link has expired or was already used."}
				</p>
			</div>
			<Button
				href={appPath("/signup")}
				variant="primary"
				icon={Link}
				class="w-full typography-paragraph-large"
			>
				Get a new link
			</Button>
		</div>
	{:else}
		<form class="flex flex-col gap-xl" novalidate {onsubmit}>
			<Field label="Username" for="signup-username">
				<Input
					id="signup-username"
					type="text"
					size="large"
					value={username}
					oninput={lowercaseUsername}
					bind:element={usernameElement}
					onblur={() => (usernameTouched ||= Boolean(username))}
					placeholder="username"
					autocapitalize="none"
					spellcheck="false"
					required
					minlength={SUBDOMAIN_MIN_LENGTH}
					maxlength={SUBDOMAIN_MAX_LENGTH}
					autocomplete="username"
					pattern={SUBDOMAIN_PATTERN.source}
					title="Lowercase letters, digits, and hyphens; 4-63 characters; cannot start or end with a hyphen"
					error={!!usernameError}
					aria-describedby="signup-username-hint"
					class="w-full"
					suffix={HANDLE_SUFFIX}
					suffixInline
					suffixClass="-ml-2.5 text-foreground-muted"
				/>
				<p id="signup-username-hint" class="grid typography-paragraph-small">
					<span
						class="col-start-1 row-start-1 text-foreground-subtle"
						class:invisible={usernameError}
					>
						Lowercase letters, digits, and hyphens; 4-63 characters.
					</span>
					<span
						class="col-start-1 row-start-1 text-foreground-danger"
						class:invisible={!usernameError}
					>
						{usernameError}
					</span>
				</p>
			</Field>

			<Field label="Password" for="signup-password">
				<Input
					id="signup-password"
					type="password"
					placeholder="Choose a password"
					size="large"
					bind:value={password}
					bind:element={passwordElement}
					onblur={() => (passwordTouched ||= Boolean(password))}
					autocomplete="new-password"
					required
					minlength={PASSWORD_MIN_LENGTH}
					error={!!passwordError}
					aria-describedby="signup-password-hint"
					class="w-full"
				/>
				<p
					id="signup-password-hint"
					class="typography-paragraph-small {passwordError
						? 'text-foreground-danger'
						: 'text-foreground-subtle'}"
				>
					{passwordError ?? `Use at least ${PASSWORD_MIN_LENGTH} characters.`}
				</p>
			</Field>

			<input type="hidden" name="token" value={page.url.searchParams.get("token") ?? ""} />

			{#if submit.error}
				<ErrorAlert label={submit.error} />
			{/if}

			<div class="flex flex-col gap-md">
				<Button
					type="submit"
					variant="primary"
					icon={UserPlus}
					loading={submit.loading}
					spinnerClass="size-4"
					aria-label={submit.loading ? "Creating account" : undefined}
					class="w-full typography-paragraph-large disabled:opacity-100"
				>
					Create account
				</Button>
				<p class="typography-paragraph-small text-foreground-subtle">
					<a href={differentEmailHref} class="text-foreground-default underline"
						>Use a different email</a
					>
				</p>
			</div>
		</form>
	{/if}
</section>
