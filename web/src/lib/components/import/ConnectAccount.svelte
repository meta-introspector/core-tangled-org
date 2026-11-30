<script lang="ts">
	import Github from "$icon/github";
	import SignOut from "$icon/sign-out";
	import Button from "#lib/components/ui/Button.svelte";
	import StatusText from "#lib/components/ui/StatusText.svelte";

	interface Props {
		connected: boolean;
		connectHref: string;
		onDisconnect: () => void;
		pending?: boolean;
	}

	let { connected, connectHref, onDisconnect, pending = false }: Props = $props();
</script>

<div class="flex flex-wrap items-center gap-md">
	<div class="flex items-center gap-md">
		<Button
			data-testid="connectGithub"
			href={connected ? undefined : (connectHref as `/${string}`)}
			icon={Github}
			disabled={connected || pending}
		>
			Connect to your GitHub account
		</Button>
		{#if pending}
			<StatusText state="pending">Loading…</StatusText>
		{:else if connected}
			<StatusText state="done" data-testid="githubConnectedStatus">Connected</StatusText>
		{/if}
	</div>
	{#if connected}
		<Button variant="ghost" icon={SignOut} onclick={onDisconnect}>Disconnect account</Button>
	{/if}
</div>
