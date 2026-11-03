<script lang="ts">
	import ShieldCheck from "$icon/shield-check";
	import UserRoundCheck from "$icon/user-round-check";
	import type { SignOff } from "#lib/api/repo.ts";
	import Hovercard from "#lib/components/ui/Hovercard.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		/** ssh key fingerprint the commit was verified against */
		fingerprint?: string;
		/** the committer, shown in the popover */
		committerDid?: string;
		committerHandle?: string;
		signOffs?: SignOff[];
		class?: string;
	}

	let {
		fingerprint,
		committerDid,
		committerHandle,
		signOffs = [],
		class: className
	}: Props = $props();
</script>

{#if fingerprint || signOffs.length > 0}
	<Hovercard
		align="bottom-left"
		cardClass="w-80 max-w-[calc(100vw-2rem)] p-md select-text"
		openDelay={50}
		closeDelay={200}
		class={className}
	>
		{#if fingerprint}
			<ShieldCheck
				data-testid="commitSignature"
				data-verified="true"
				class="size-4 shrink-0 cursor-pointer text-foreground-success-strong"
				role="img"
				aria-label={signOffs.length > 0
					? "Verified signature, signed off"
					: "Verified signature"}
			/>
		{:else}
			<UserRoundCheck
				class="size-4 shrink-0 cursor-pointer text-foreground-muted hover:text-foreground-default"
				role="img"
				aria-label={signOffs.length > 1 ? "Signed off by several people" : "Signed off"}
			/>
		{/if}

		{#snippet content()}
			<div
				class="flex max-h-[calc(50dvh-var(--spacing-md)*2-0.375rem)] flex-col gap-xs overflow-y-auto"
			>
				{#if fingerprint}
					<div class="flex flex-col gap-xs">
						<p class="typography-paragraph-regular">
							This commit was signed with the committer's
							<span class="font-medium text-foreground-success-strong"
								>known signature</span
							>.
						</p>
						{#if committerDid || committerHandle}
							<User did={committerDid} handle={committerHandle} link />
						{/if}
					</div>
					<div class="flex flex-col gap-2xs border-t border-border-default pt-xs">
						<div class="typography-paragraph-small text-foreground-muted">
							SSH Key Fingerprint
						</div>
						<div class="typography-monospace-small break-all">{fingerprint}</div>
					</div>
				{/if}
				{#if signOffs.length > 0}
					<div
						class={[
							"flex flex-col gap-2xs",
							fingerprint && "border-t border-border-default pt-xs"
						]}
					>
						<div class="typography-paragraph-small text-foreground-muted">
							Developer Certificate of Origin
						</div>
						<ul class="flex flex-col gap-2xs">
							{#each signOffs as signOff (signOff.line)}
								<li class="typography-monospace-small wrap-anywhere">
									{signOff.name} &lt;{signOff.email}&gt;
								</li>
							{/each}
						</ul>
					</div>
				{/if}
			</div>
		{/snippet}
	</Hovercard>
{/if}
