<script lang="ts">
	import { MediaQuery } from "svelte/reactivity";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import ThemeChip from "#lib/components/settings/ThemeChip.svelte";
	import ThemeOption from "#lib/components/settings/ThemeOption.svelte";
	import ChevronDown from "$icon/chevron-down";
	import {
		DEFAULT_THEME,
		presetMode,
		presetsFor,
		themeLabel,
		type Preset,
		type Theme
	} from "#lib/theme.ts";

	interface Props {
		value?: Theme;
		disabled?: boolean;
	}

	let { value = $bindable(DEFAULT_THEME), disabled = false }: Props = $props();

	const systemDark = new MediaQuery("(prefers-color-scheme: dark)");

	const setSystem = (system: boolean) => {
		if (system === value.system) return;
		if (value.system) {
			value = { system: false, preset: systemDark.current ? value.dark : value.light };
		} else {
			value = { ...DEFAULT_THEME, [presetMode(value.preset)]: value.preset };
		}
	};
</script>

{#snippet picker(
	label: string,
	selected: Preset,
	options: Preset[],
	onselect: (preset: Preset) => void
)}
	{#key disabled}
		<Dropdown variant="button" align="right" group="theme" {label} {disabled} menuClass="w-56">
			{#snippet trigger()}
				<ThemeChip theme={selected} />
				<span>{themeLabel(selected)}</span>
				<ChevronDown class="size-3.5 text-foreground-subtle" aria-hidden="true" />
			{/snippet}
			{#each options as theme (theme)}
				<ThemeOption {theme} selected={selected === theme} {onselect} />
			{/each}
		</Dropdown>
	{/key}
{/snippet}

<SettingsRow title="Sync with system" description="Match your device's light or dark mode.">
	<Toggle bind:checked={() => value.system, setSystem} {disabled} aria-label="Sync with system" />
</SettingsRow>

{#if value.system}
	{@const system = value}
	<SettingsRow
		title="Built-in theme"
		description="Select a color scheme for each mode."
		align="start"
	>
		<div class="grid grid-cols-[auto_auto] items-center justify-end gap-x-sm gap-y-xs">
			<span class="typography-paragraph-regular text-foreground-muted">Light</span>
			{@render picker(
				"Light theme",
				value.light,
				presetsFor("light"),
				(light) => (value = { ...system, light })
			)}
			<span class="typography-paragraph-regular text-foreground-muted">Dark</span>
			{@render picker(
				"Dark theme",
				value.dark,
				presetsFor("dark"),
				(dark) => (value = { ...system, dark })
			)}
		</div>
	</SettingsRow>
{:else}
	<SettingsRow title="Built-in theme" description="Select a color scheme for the interface.">
		{@render picker(
			"Built-in theme",
			value.preset,
			[...presetsFor("light"), ...presetsFor("dark")],
			(preset) => (value = { system: false, preset })
		)}
	</SettingsRow>
{/if}
