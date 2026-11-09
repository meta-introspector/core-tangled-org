<script lang="ts">
	import { page } from "$app/state";
	import { guardUnsavedChanges } from "#lib/unsavedChanges.ts";
	import { LiveSettings, liveSettings } from "#lib/live/settings.svelte.ts";
	import { liveStream } from "#lib/live/stream.svelte.ts";
	import Input from "#lib/components/ui/Input.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import SettingsSaveBar from "#lib/components/settings/SettingsSaveBar.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";

	const defaultUrl = $derived(
		(page.data.publicConfig?.liveStreamUrl as string | undefined) ?? ""
	);

	let enabled = $state(liveSettings.enabled);
	let url = $state(liveSettings.url);

	const urlProblem = $derived(LiveSettings.problemWith(url));
	const dirty = $derived(enabled !== liveSettings.enabled || url.trim() !== liveSettings.url);
	guardUnsavedChanges(() => dirty);

	const reset = () => {
		enabled = liveSettings.enabled;
		url = liveSettings.url;
	};

	const save = () => {
		if (urlProblem) return;
		liveSettings.save({ enabled, url });
		url = liveSettings.url;
	};

	const statusLabel = $derived.by(() => {
		if (!liveSettings.enabled) return "Off";
		switch (liveStream.status) {
			case "live":
				return `Connected to ${liveStream.url}`;
			case "connecting":
				return `Connecting to ${liveStream.url}`;
			case "retrying":
				return `Reconnecting to ${liveStream.url}`;
			case "idle":
				return "Connects when you open a repository";
		}
	});
</script>

<SettingsHeader title="Advanced" description="Don't touch this unless you know what you are doing!">
	{#snippet action()}
		<SettingsSaveBar {dirty} onreset={reset} onsave={save} />
	{/snippet}
</SettingsHeader>

<SettingsSection title="Live updates" headingGap="4" framed={false}>
	<SettingsList>
		<SettingsRow
			title="Live updates"
			description="Show new issues, pull requests, comments and reactions on repository pages as they happen."
		>
			<Toggle data-testid="liveToggle" bind:checked={enabled} aria-label="Live updates" />
		</SettingsRow>
		<SettingsRow
			title="Stream URL"
			description={[
				"The jetstream to follow for live repository events. Leave empty to use the default.",
				statusLabel
			]}
			stack
		>
			<div class="flex w-full flex-col gap-2xs sm:w-80">
				<Input
					data-testid="liveStreamUrl"
					bind:value={url}
					placeholder={defaultUrl}
					disabled={!enabled}
					error={urlProblem !== null}
					autocomplete="off"
					spellcheck="false"
					class="w-full"
				/>
				{#if urlProblem}
					<span class="typography-paragraph-small text-foreground-danger"
						>{urlProblem}</span
					>
				{/if}
			</div>
		</SettingsRow>
	</SettingsList>
</SettingsSection>
