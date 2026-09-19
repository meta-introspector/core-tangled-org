<script lang="ts">
	import { page } from "$app/state";
	import { VerificationError, verifyEmailByToken } from "$lib/api/emails";
	import Button from "$lib/components/ui/Button.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import MailCheck from "$icon/mail-check";
	import TriangleAlert from "$icon/triangle-alert";
	import Settings from "$icon/settings";

	const deliberiUrl = $derived(page.data.publicConfig?.deliberiUrl as string | undefined);

	let state = $state<
		{ kind: "verifying" } | { kind: "done"; email: string } | { kind: "error"; message: string }
	>({ kind: "verifying" });

	let fired = false;
	$effect(() => {
		if (fired || state.kind !== "verifying") return;
		fired = true;
		const url = deliberiUrl;
		const token = page.url.searchParams.get("token") ?? "";
		if (!url || !token) {
			state = { kind: "error", message: "This verification link is missing its token." };
			return;
		}
		verifyEmailByToken(url, token)
			.then(({ email }) => {
				state = { kind: "done", email };
			})
			.catch((cause: unknown) => {
				const message =
					cause instanceof VerificationError
						? cause.message
						: "Could not reach the verification service. Please try again.";
				state = { kind: "error", message };
			});
	});
</script>

<div class="flex min-h-[70svh] w-full items-center justify-center px-md py-2xl">
	<Card
		padding="none"
		class="flex w-full max-w-compact flex-col items-center gap-md p-2xl text-center"
	>
		{#if state.kind === "verifying"}
			<span class="typography-paragraph-regular text-foreground-muted"
				>Verifying your email address…</span
			>
		{:else if state.kind === "done"}
			<MailCheck class="size-8 text-foreground-success" aria-hidden="true" />
			<h1 class="typography-heading-2 text-foreground-default">Email verified</h1>
			<p class="typography-paragraph-regular text-foreground-muted">
				<span class="font-medium text-foreground-default">{state.email}</span> is now verified
				on your account.
			</p>
			<Button variant="primary" icon={Settings} href="/settings/emails"
				>Go to email settings</Button
			>
		{:else}
			<TriangleAlert class="size-8 text-foreground-danger" aria-hidden="true" />
			<h1 class="typography-heading-2 text-foreground-default">Verification failed</h1>
			<p class="typography-paragraph-regular text-foreground-muted">{state.message}</p>
			<Button icon={Settings} href="/settings/emails">Go to email settings</Button>
		{/if}
	</Card>
</div>
