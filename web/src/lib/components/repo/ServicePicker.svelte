<script module lang="ts">
	import { hostOf } from "#lib/api/preferences.ts";

	export const OTHER_SERVICE = "@other";

	export const NO_PRIVATE_KNOTS = "None of your knots can host private repositories yet.";

	export const chosenHost = (choice: string, address: string): string =>
		choice === OTHER_SERVICE ? hostOf(address) : choice;
</script>

<script lang="ts">
	import bonesRadioLoadingRow from "#lib/bones/bones-radio--loading-row.bones.json";
	import Bones from "#lib/components/ui/Bones.svelte";
	import Checkbox from "#lib/components/ui/Checkbox.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Radio from "#lib/components/ui/Radio.svelte";

	interface Props {
		kind: "knot" | "spindle";
		hosts: Promise<string[]>;
		official: string;
		none?: string;
		empty?: string;
		choice: string;
		address: string;
		remember: boolean;
	}

	let {
		kind,
		hosts,
		official,
		none,
		empty,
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
	{#await hosts}
		<div class="flex min-h-8 items-center">
			<Bones capture={bonesRadioLoadingRow} class="w-36.25" />
		</div>
	{:then list}
		{#if list.length === 0 && empty}
			<p class="typography-paragraph-small text-foreground-muted">{empty}</p>
		{/if}
		{#each list as host (host)}
			<div class="flex min-h-8 flex-wrap items-center gap-x-xs pl-6">
				<Radio value={host} data-value={host} bind:group={choice} name={kind} class="-ml-6">
					{#if host === official}
						Hosted by Tangled <span class="sr-only">({host})</span>
					{:else}
						{host}
					{/if}
				</Radio>
				{#if host === official}
					<a
						href="https://docs.tangled.org/{kind}s"
						target="_blank"
						rel="external noopener noreferrer"
						class="typography-paragraph-regular whitespace-nowrap text-foreground-subtle transition-colors hover:text-foreground-default"
					>
						Learn more
					</a>
				{/if}
			</div>
		{/each}
	{/await}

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
