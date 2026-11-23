<script lang="ts">
	import RotateCcw from "$icon/rotate-ccw";
	import UserKey from "$icon/user-key";
	import Button from "#lib/components/ui/Button.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import StatusText from "#lib/components/ui/StatusText.svelte";

	interface Props {
		number: number;
		authorized: boolean;
		// the migrator refused a grant it had, so it has to be given a new one
		again?: boolean;
		handle?: string;
		disabled?: boolean;
		pending?: boolean;
		auto?: boolean;
		failure?: string | null;
		onAuthorize: () => void;
	}

	let {
		number,
		authorized,
		again = false,
		handle,
		disabled = false,
		pending = false,
		auto = false,
		failure = null,
		onAuthorize
	}: Props = $props();

	const description = $derived(
		auto
			? `The migrator is authorized for ${handle} through your access to it.`
			: handle
				? `The migrator needs permission to create the imported repositories in ${handle}.`
				: "The migrator needs your permission to create the imported repositories in your account."
	);
	const gated = $derived(auto ? !failure : disabled && !authorized);
</script>

<FormStep step={number} title="Authorize the migrator" {description} disabled={gated}>
	{#if auto && failure}
		<p class="mb-sm typography-paragraph-small text-foreground-danger">{failure}</p>
		<Button variant="ghost" icon={RotateCcw} onclick={onAuthorize}>Try again</Button>
	{:else if auto}
		<StatusText state={authorized ? "done" : "pending"}>
			{authorized ? "Migrator authorized" : "Authorizing the migrator…"}
		</StatusText>
	{:else}
		{#if again}
			<p class="mb-sm typography-paragraph-small text-foreground-danger">
				The migrator lost access to {handle ?? "your account"}. Authorize it again to keep
				migrating.
			</p>
		{/if}
		<div class="flex flex-wrap items-center gap-md" aria-disabled={gated}>
			<Button
				disabled={disabled || authorized}
				loading={pending}
				onclick={onAuthorize}
				icon={UserKey}
			>
				Authorize the migrator
			</Button>
			{#if authorized}
				<StatusText state="done">Migrator authorized</StatusText>
			{/if}
		</div>
	{/if}
</FormStep>
