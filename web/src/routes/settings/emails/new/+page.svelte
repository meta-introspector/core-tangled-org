<script lang="ts">
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createDeliberiClient } from "#lib/api/deliberi.ts";
	import { addEmail } from "#lib/api/emails.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Send from "$icon/send";
	import Cross from "$icon/cross";
	import Check from "$icon/check";

	const auth = getAuth();
	const deliberiUrl = $derived(page.data.publicConfig?.deliberiUrl as string | undefined);

	let email = $state("");
	const valid = $derived(/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim()));
	let sentTo = $state<string | null>(null);

	const send = createAction(async () => {
		const agent = auth.agent;
		const url = deliberiUrl;
		if (!agent || !url) throw new Error("You need to be signed in to add an email address.");
		const ctx = createDeliberiClient({ deliberiUrl: url, agent });
		await addEmail(ctx, email.trim());
		sentTo = email.trim();
	});
</script>

<DrillDown
	backLabel="Emails"
	backHref="/settings/emails"
	title="Add email"
	description="Commits using this email will be associated with your profile."
>
	{#if sentTo}
		<SettingsList padding="small">
			<div class="flex flex-col gap-xs">
				<p class="typography-paragraph-regular text-foreground-default">
					A verification email was sent to <span class="font-medium">{sentTo}</span>.
				</p>
				<p class="typography-paragraph-regular text-foreground-muted">
					Open the email and click the verification link.
				</p>
			</div>
		</SettingsList>
		<FormActions>
			<Button href="/settings/emails" icon={Check}>Back to emails</Button>
		</FormActions>
	{:else}
		<SettingsList padding="small">
			<FormRow label="Email" for="email-address">
				<Input
					id="email-address"
					type="email"
					bind:value={email}
					placeholder="you@example.com"
					error={!!send.error}
				/>
			</FormRow>
		</SettingsList>

		<ErrorAlert label={send.error} />

		<FormActions>
			<Button href="/settings/emails" icon={Cross}>Cancel</Button>
			<Button
				variant="primary"
				icon={Send}
				disabled={!valid || send.loading}
				onclick={send.run}
			>
				Send verification
			</Button>
		</FormActions>
	{/if}
</DrillDown>
