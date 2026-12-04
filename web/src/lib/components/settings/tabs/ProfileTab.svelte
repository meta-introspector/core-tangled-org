<script lang="ts">
	import { browser } from "$app/env";
	import { resolve } from "$app/paths";
	import { onMount } from "svelte";
	import { isHandle } from "@atcute/lexicons/syntax";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { loadProfile, writeProfile } from "#lib/api/profileSettings.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import ThemePicker from "#lib/components/settings/ThemePicker.svelte";
	import {
		readInstalledTheme,
		restoreTheme,
		setCustomThemeEnabled,
		watchThemeStorage
	} from "#lib/customThemeClient.ts";
	import {
		applyTheme,
		DEFAULT_THEME,
		readTheme,
		serializeTheme,
		type Theme
	} from "#lib/theme.ts";
	import Key from "$icon/key";
	import PaintRoller from "$icon/paint-roller";
	import Trash from "$icon/trash-2";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	const ctx = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
	const profile = createLoad(async () => (user?.did ? loadProfile(ctx, user.did) : null));

	const save = async (record: ProfileRecord) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await writeProfile(ctx, agent, record);
		profile.update(() => record);
	};

	const storedTheme: Theme = browser ? readTheme() : DEFAULT_THEME;
	let savedTheme = $state(storedTheme);
	let theme = $state(storedTheme);
	let hasCustomTheme = $state(false);
	let customThemeEnabled = $state(false);
	let customThemeError = $state("");
	const customThemeDescriptionId = $props.id();
	const customThemeErrorId = `${customThemeDescriptionId}-error`;
	const customThemeDescription = $derived(
		customThemeEnabled ? "Turn off to use built-in themes." : "Applies only in this browser."
	);

	onMount(() => {
		const syncCustomTheme = () => {
			hasCustomTheme = !!readInstalledTheme()?.css;
			customThemeEnabled = restoreTheme();
			customThemeError = "";
		};
		syncCustomTheme();
		return watchThemeStorage(syncCustomTheme);
	});

	function toggleCustomTheme(event: Event & { currentTarget: HTMLInputElement }) {
		const input = event.currentTarget;
		try {
			customThemeEnabled = setCustomThemeEnabled(input.checked);
			customThemeError = "";
		} catch (error) {
			const name = error instanceof DOMException ? error.name : "";
			if (name === "QuotaExceededError") {
				customThemeError =
					"Couldn’t save the theme setting. Free up browser storage and try again.";
			} else if (name === "SecurityError") {
				customThemeError =
					"Couldn’t save the theme setting. Allow this site to store data in your browser and try again.";
			} else {
				customThemeError =
					error instanceof Error
						? error.message
						: "Couldn’t change the theme. Try again.";
			}
		}
		input.checked = customThemeEnabled;
	}

	const themeDraft = $derived({
		dirty: serializeTheme(theme) !== serializeTheme(savedTheme),
		save: () => {
			applyTheme(theme);
			restoreTheme();
			savedTheme = theme;
		},
		reset: () => (theme = savedTheme)
	});
</script>

<ProfileSettingsForm
	did={user?.did}
	handle={isHandle(user?.handle) ? user.handle : undefined}
	profile={profile.data ?? null}
	avatarHref="/settings/profile/avatar"
	error={profile.error}
	onsave={save}
	extra={themeDraft}
>
	{#snippet handleAction()}
		<Button variant="ghost" href="/settings/profile/handle">Change</Button>
	{/snippet}

	<SettingsSection title="Interface">
		{#if hasCustomTheme}
			<SettingsRow title="Use custom theme">
				{#snippet meta()}
					<span
						id={customThemeDescriptionId}
						class="typography-paragraph-regular wrap-anywhere text-foreground-muted"
						>{customThemeDescription}</span
					>
				{/snippet}
				<Toggle
					checked={customThemeEnabled}
					onchange={toggleCustomTheme}
					aria-label="Use custom theme"
					aria-describedby={customThemeError
						? `${customThemeDescriptionId} ${customThemeErrorId}`
						: customThemeDescriptionId}
				/>
			</SettingsRow>
			{#if customThemeError}
				<ErrorAlert id={customThemeErrorId} label={customThemeError} />
			{/if}
			<SettingsRow>
				{#snippet label()}
					<span
						class="min-w-0 grow typography-paragraph-regular wrap-anywhere text-foreground-default"
						>Theme editor</span
					>
				{/snippet}
				<Button icon={PaintRoller} href={resolve("/settings/appearance")}
					>Edit custom theme</Button
				>
			</SettingsRow>
		{:else}
			<SettingsRow
				title="Custom theme"
				description="Customize the interface with your own styles."
			>
				<Button icon={PaintRoller} href={resolve("/settings/appearance")}
					>Open theme editor</Button
				>
			</SettingsRow>
		{/if}
		<ThemePicker bind:value={theme} disabled={customThemeEnabled} />
	</SettingsSection>

	<Separator />

	<SettingsSection title="Danger zone">
		<SettingsRow title="Password">
			<Button icon={Key} href="/settings/profile/password">Change password</Button>
		</SettingsRow>
		<SettingsRow title="Delete">
			<Button variant="danger" icon={Trash} href="/settings/profile/delete"
				>Delete account</Button
			>
		</SettingsRow>
	</SettingsSection>
</ProfileSettingsForm>
