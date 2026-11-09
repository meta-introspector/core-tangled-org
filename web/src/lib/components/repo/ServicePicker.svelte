<script module lang="ts">
	import { hostOf } from "#lib/api/preferences.ts";

	export const OTHER_SERVICE = "@other";

	export const chosenHost = (choice: string, address: string): string =>
		choice === OTHER_SERVICE ? hostOf(address) : choice;
</script>

<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Radio from "#lib/components/ui/Radio.svelte";

	interface Props {
		kind: "knot" | "spindle";
		hosts: Promise<string[]>;
		official: string;
		none?: string;
		choice: string;
		address: string;
		remember: boolean;
	}

	let {
		kind,
		hosts,
		official,
		none,
		choice = $bindable(),
		address = $bindable(),
		remember = $bindable()
	}: Props = $props();
</script>

<div class="flex flex-col gap-2xs">
	{#if none !== undefined}
		<div class="flex min-h-8 items-center">
			<Radio value="" data-value="" bind:group={choice} name={kind}>{none}</Radio>
		</div>
	{/if}
	<Skeleton id="service-picker:{kind}" data={hosts} sample={[official]}>
		{#snippet children(list: string[])}
			<div class="flex flex-col gap-2xs">
				{#each list as host (host)}
					<div class="flex min-h-8 flex-wrap items-center gap-x-xs pl-6">
						<Radio
							value={host}
							data-value={host}
							bind:group={choice}
							name={kind}
							class="-ml-6"
						>
							{#if host === official}
								Hosted by Tangled <span class="sr-only">({host})</span>
							{:else}
								{host}
							{/if}
						</Radio>
						{#if host === official}
							<Button
								href="https://docs.tangled.org/{kind}s"
								variant="ghost"
								size="small"
								class="whitespace-nowrap"
							>
								Learn more
							</Button>
						{/if}
					</div>
				{/each}
			</div>
		{/snippet}
	</Skeleton>

	<div class="flex min-h-8 items-center gap-xs">
		<Radio
			value={OTHER_SERVICE}
			data-value={OTHER_SERVICE}
			bind:group={choice}
			name={kind}
			aria-label="Another {kind}"
		/>
		<Input
			bind:value={address}
			placeholder="{kind}.example.com"
			aria-label="{kind === 'knot' ? 'Knot' : 'Spindle'} address"
			onfocus={() => (choice = OTHER_SERVICE)}
			class="w-full"
		/>
	</div>
	{#if choice === OTHER_SERVICE}
		<Checkbox bind:checked={remember} class="mt-2xs ml-xl">Remember this {kind}</Checkbox>
	{/if}
</div>
