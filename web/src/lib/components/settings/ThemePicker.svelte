<script lang="ts">
	import Radio from "$lib/components/ui/Radio.svelte";
	import ThemePreview from "$lib/components/settings/ThemePreview.svelte";
	import SunMoon from "$icon/sun-moon";

	interface Props {
		value?: "auto" | "light" | "dark";
	}

	let { value = $bindable("light") }: Props = $props();

	const name = $props.id();
</script>

<div class="flex w-full flex-wrap gap-md sm:w-auto">
	<label class="flex w-33.75 cursor-pointer flex-col gap-xs">
		<span
			class="flex aspect-135/84 w-full items-center justify-center rounded-sm border border-border-default bg-background-default"
			aria-hidden="true"
		>
			<SunMoon class="size-6 text-foreground-muted" />
		</span>
		<Radio value="auto" bind:group={value} {name}>Auto</Radio>
	</label>

	<label class="flex w-33.75 cursor-pointer flex-col gap-xs">
		<ThemePreview palette="light" />
		<Radio value="light" bind:group={value} {name}>Light</Radio>
	</label>

	<label class="flex w-33.75 cursor-pointer flex-col gap-xs">
		<ThemePreview palette="dark" />
		<Radio value="dark" bind:group={value} {name}>Dark</Radio>
	</label>
</div>
