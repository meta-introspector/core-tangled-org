<script lang="ts">
	import type { GitHubAccount } from "$lib/github";
	import ConnectAccount from "./ConnectAccount.svelte";
	import Step from "./Step.svelte";

	interface Props {
		number: number;
		account: GitHubAccount | null;
		accountLoading: boolean;
		connectUrl: string;
		onDisconnect: () => void;
	}

	let { number, account, accountLoading, connectUrl, onDisconnect }: Props = $props();
</script>

<Step {number} title="Connect your account">
	<ConnectAccount
		connected={!!account}
		connectHref={connectUrl as `/${string}`}
		{onDisconnect}
		pending={accountLoading}
	/>
</Step>
