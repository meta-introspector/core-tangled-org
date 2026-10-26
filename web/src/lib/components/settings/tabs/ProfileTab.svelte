<script lang="ts">
	import { browser } from "$app/env";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { loadProfile, writeProfile } from "#lib/api/profileSettings.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import ThemePicker from "#lib/components/settings/ThemePicker.svelte";
	import { applyTheme, readTheme, type Theme } from "#lib/theme.ts";
	import Key from "$icon/key";
	import Pause from "$icon/pause";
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

	let savedTheme = $state<Theme>(browser ? readTheme() : "auto");
	let theme = $state(savedTheme);
	const themeDraft = $derived({
		dirty: theme !== savedTheme,
		save: () => {
			applyTheme(theme);
			savedTheme = theme;
		},
		reset: () => (theme = savedTheme)
	});
</script>

<ProfileSettingsForm
	did={user?.did}
	handle={user?.handle}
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
		<SettingsRow title="Theme" align="start" stack>
			<ThemePicker bind:value={theme} />
		</SettingsRow>
	</SettingsSection>

	<Separator />

	<SettingsSection title="Danger zone">
		<SettingsRow title="Password">
			<Button icon={Key} href="/settings/profile/password">Change password</Button>
		</SettingsRow>
		<SettingsRow title="Deactivate">
			<Button variant="warning" icon={Pause} href="/settings/profile/deactivate">
				Deactivate account
			</Button>
		</SettingsRow>
		<SettingsRow title="Delete">
			<Button variant="danger" icon={Trash} href="/settings/profile/delete"
				>Delete account</Button
			>
		</SettingsRow>
	</SettingsSection>
</ProfileSettingsForm>
