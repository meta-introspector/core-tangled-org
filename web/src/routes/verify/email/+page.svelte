<script lang="ts">
	import { page } from "$app/state";
	import { VerificationError, verifyEmailByToken } from "#lib/api/emails.ts";
	import Logo from "#lib/components/ui/Logo.svelte";
	import VerifyEmailCard from "#lib/components/settings/VerifyEmailCard.svelte";
	import { announceEmailVerified } from "#lib/components/settings/tabs/emailRecheck.ts";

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
				announceEmailVerified(email);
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

<div class="flex min-h-screen w-full items-start justify-center px-4 pt-16 pb-8">
	<main class="w-full max-w-wide">
		<h1 class="mb-8 flex place-content-center">
			<Logo wordmark class="h-10" />
		</h1>

		<div class="mx-auto w-full max-w-compact">
			<VerifyEmailCard {state} />
		</div>
	</main>
</div>
