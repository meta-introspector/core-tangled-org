<script lang="ts">
	import ShieldCheck from "$icon/shield-check";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		/** ssh key fingerprint the commit was verified against */
		fingerprint?: string;
		/** the committer, shown in the popover */
		committerDid?: string;
		committerHandle?: string;
		class?: string;
	}

	let { fingerprint, committerDid, committerHandle, class: className }: Props = $props();
</script>

{#if fingerprint}
	<Hovercard
		align="bottom-left"
		cardClass="w-80 max-w-[calc(100vw-2rem)] p-md select-text"
		openDelay={50}
		closeDelay={200}
		class={className}
	>
		<ShieldCheck
			data-testid="commitSignature"
			data-verified="true"
			class="size-4 shrink-0 cursor-pointer text-foreground-success-strong"
			role="img"
			aria-label="Verified signature"
		/>

		{#snippet content()}
			<div class="flex flex-col gap-xs">
				<p class="typography-paragraph-regular">
					This commit was signed with the committer's
					<span class="font-medium text-foreground-success-strong">known signature</span>.
				</p>
				{#if committerDid || committerHandle}
					<User did={committerDid} handle={committerHandle} link />
				{/if}
				<div class="flex flex-col gap-2xs border-t border-border-default pt-xs">
					<div class="typography-paragraph-small text-foreground-muted">
						SSH Key Fingerprint
					</div>
					<div class="typography-monospace-small break-all">{fingerprint}</div>
				</div>
			</div>
		{/snippet}
	</Hovercard>
{/if}
