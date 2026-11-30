<script lang="ts">
	import Button from "#lib/components/ui/Button.svelte";
	import EnvelopeCheck from "$icon/envelope-check";
	import Gear from "$icon/gear";
	import TriangleAlert from "$icon/triangle-alert";

	type VerifyEmailState =
		| { kind: "verifying" }
		| { kind: "done"; email: string }
		| { kind: "error"; message: string };

	interface Props {
		state: VerifyEmailState;
	}

	let { state }: Props = $props();
</script>

<div
	class="flex w-full flex-col items-center gap-4 rounded-md border border-border-default bg-background-default p-8 text-center"
>
	{#if state.kind === "verifying"}
		<span class="typography-paragraph-regular text-foreground-muted"
			>Verifying your email address…</span
		>
	{:else if state.kind === "done"}
		<EnvelopeCheck class="size-8 text-foreground-success" aria-hidden="true" />
		<h1 class="typography-heading-2 text-foreground-default">Email verified</h1>
		<p class="typography-paragraph-regular text-foreground-muted">
			<span class="font-medium wrap-anywhere text-foreground-default">{state.email}</span> is now
			verified on your account.
		</p>
		<p class="typography-paragraph-small text-foreground-muted">
			Return to the tab you started in to continue.
		</p>
	{:else}
		<TriangleAlert class="size-8 text-foreground-danger" aria-hidden="true" />
		<h1
			data-testid="verificationFailedHeading"
			class="typography-heading-2 text-foreground-default"
		>
			Verification failed
		</h1>
		<p
			data-testid="verificationErrorMessage"
			class="typography-paragraph-regular text-foreground-muted"
		>
			{state.message}
		</p>
		<Button icon={Gear} href="/settings/emails">Go to email settings</Button>
	{/if}
</div>
