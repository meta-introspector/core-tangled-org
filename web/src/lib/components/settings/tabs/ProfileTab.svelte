<script lang="ts">
	import { browser } from "$app/env";
	import { isHandle } from "@atcute/lexicons/syntax";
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
	import {
		applyTheme,
		DEFAULT_THEME,
		readTheme,
		serializeTheme,
		type Theme
	} from "#lib/theme.ts";
	import Key from "$icon/key";
	import Trash from "$icon/trash-2";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	const ctx = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
	const profile = createLoad(async () => (user?.did ? loadProfile(ctx, user.did) : null));

	const save = async (record: ProfileRecord) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		if (profile.data === undefined)
			throw new Error("Reload your profile before saving changes.");
		await writeProfile(ctx, agent, record);
		profile.update(() => record);
	};

	const storedTheme: Theme = browser ? readTheme() : DEFAULT_THEME;
	let savedTheme = $state(storedTheme);
	let theme = $state(storedTheme);
	const themeDraft = $derived({
		dirty: serializeTheme(theme) !== serializeTheme(savedTheme),
		save: () => {
			applyTheme(theme);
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
		<ThemePicker bind:value={theme} />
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
