<script module lang="ts">
	import { hostOf } from "$lib/api/preferences";

	export const OTHER_SERVICE = "@other";

	export const chosenHost = (choice: string, address: string): string =>
		choice === OTHER_SERVICE ? hostOf(address) : choice;
</script>

<script lang="ts">
	import bonesRadioLoadingRow from "$lib/bones/bones-radio--loading-row.bones.json";
	import OfficialTangledService from "$lib/components/icons/OfficialTangledService.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import Checkbox from "$lib/components/ui/Checkbox.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Radio from "$lib/components/ui/Radio.svelte";
	import Tooltip from "$lib/components/ui/Tooltip.svelte";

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

<div class="space-y-xs">
	{#if none !== undefined}
		<div>
			<Radio value="" bind:group={choice} name={kind}>{none}</Radio>
		</div>
	{/if}
	{#await hosts}
		<Bones capture={bonesRadioLoadingRow} class="w-36.25" />
	{:then list}
		{#each list as host (host)}
			<div>
				<Radio value={host} bind:group={choice} name={kind}>
					{#if host === official}
						<span class="inline-flex items-center gap-xs">
							Hosted by Tangled <span class="sr-only">({host})</span>
							<Tooltip content={host}>
								<OfficialTangledService
									class="size-4 text-foreground-placeholder transition-colors hover:text-foreground-default"
								/>
							</Tooltip>
						</span>
					{:else}
						{host}
					{/if}
				</Radio>
			</div>
		{/each}
	{/await}
	<div class="flex items-center gap-xs">
		<Radio value={OTHER_SERVICE} bind:group={choice} name={kind} aria-label="Another {kind}" />
		<Input
			size="small"
			bind:value={address}
			placeholder="{kind}.example.com"
			aria-label="{kind === 'knot' ? 'Knot' : 'Spindle'} address"
			onfocus={() => (choice = OTHER_SERVICE)}
			class="w-full sm:w-80"
		/>
	</div>
	{#if choice === OTHER_SERVICE}
		<Checkbox bind:checked={remember} class="pl-lg">Remember this {kind}</Checkbox>
	{/if}
</div>
