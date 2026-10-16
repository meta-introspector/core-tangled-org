<script lang="ts">
	import Radio from "#lib/components/ui/Radio.svelte";
	import ThemePreview from "#lib/components/settings/ThemePreview.svelte";
	import SunMoon from "$icon/sun-moon";
	import type { Theme } from "#lib/theme.ts";

	interface Props {
		value?: Theme;
	}

	let { value = $bindable("auto") }: Props = $props();

	const name = $props.id();
</script>

<div class="grid w-full grid-cols-1 gap-md min-[24rem]:grid-cols-3 sm:flex sm:w-auto sm:flex-wrap">
	<label class="flex w-full cursor-pointer flex-col gap-xs sm:w-33.75">
		<span
			class="flex aspect-135/84 w-full items-center justify-center rounded-md border border-border-default bg-background-default"
			aria-hidden="true"
		>
			<SunMoon class="size-6 text-foreground-muted" />
		</span>
		<Radio value="auto" bind:group={value} {name}>Auto</Radio>
	</label>

	<label class="flex w-full cursor-pointer flex-col gap-xs sm:w-33.75">
		<ThemePreview palette="light" />
		<Radio value="light" bind:group={value} {name}>Light</Radio>
	</label>

	<label class="flex w-full cursor-pointer flex-col gap-xs sm:w-33.75">
		<ThemePreview palette="dark" />
		<Radio value="dark" bind:group={value} {name}>Dark</Radio>
	</label>
</div>
