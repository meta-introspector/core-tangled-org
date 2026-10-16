<script lang="ts">
	import type { GitHubAccount } from "#lib/github.ts";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import ConnectAccount from "#lib/components/import/ConnectAccount.svelte";

	interface Props {
		number: number;
		account: GitHubAccount | null;
		accountLoading: boolean;
		connectUrl: string;
		onDisconnect: () => void;
	}

	let { number, account, accountLoading, connectUrl, onDisconnect }: Props = $props();
</script>

<FormStep
	step={number}
	title="Connect your account"
	description="Sign in to GitHub so the migrator can list your repositories."
>
	<ConnectAccount
		connected={!!account}
		connectHref={connectUrl as `/${string}`}
		{onDisconnect}
		pending={accountLoading}
	/>
</FormStep>
