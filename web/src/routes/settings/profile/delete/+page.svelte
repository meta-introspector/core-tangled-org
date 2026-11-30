<script lang="ts">
	import { createAction } from "#lib/action.svelte.ts";
	import { deleteAccount, requestAccountDeletion } from "#lib/api/account.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import AccountFarewell from "#lib/components/settings/AccountFarewell.svelte";
	import Envelope from "$icon/envelope";
	import Trash from "$icon/trash";
	import Cross from "$icon/cross";

	const CONFIRMATION = "delete my account";

	const auth = getAuth();

	let password = $state("");
	let token = $state("");
	let confirmation = $state("");
	let codeSent = $state(false);
	let deleted = $state<{ handle: string }>();

	const canSend = $derived(password.length > 0);
	const canDelete = $derived(
		password.length > 0 && token.trim().length > 0 && confirmation === CONFIRMATION
	);

	const send = createAction(async () => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await requestAccountDeletion(agent, password);
		codeSent = true;
	});

	const remove = createAction(async () => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const handle = auth.currentUser?.handle ?? agent.sub;
		const did = await deleteAccount(agent, { password, token });
		await auth.removeAccount(did);
		deleted = { handle };
	});
</script>

<DrillDown
	backLabel="Profile"
	backHref="/settings"
	title="Delete account"
	description="This permanently deletes your account and all associated data. This cannot be undone."
>
	<form
		class="flex flex-col gap-md"
		onsubmit={(event) => {
			event.preventDefault();
			if (!codeSent) {
				if (canSend && !send.loading) void send.run();
			} else if (canDelete && !remove.loading) {
				void remove.run();
			}
		}}
	>
		<SettingsList padding="small">
			<FormRow
				label="Password"
				description="Confirm your identity to proceed."
				for="delete-password"
			>
				<Input
					id="delete-password"
					type="password"
					autocomplete="current-password"
					bind:value={password}
				/>
			</FormRow>
			{#if codeSent}
				<FormRow
					label="Deletion code"
					description="Check your email for the code. It expires in 15 minutes."
					for="delete-token"
				>
					<Input
						id="delete-token"
						autocomplete="one-time-code"
						autocapitalize="none"
						spellcheck="false"
						bind:value={token}
					/>
				</FormRow>
				<FormRow
					label="Confirmation"
					description={`Type "${CONFIRMATION}" to confirm.`}
					for="delete-confirmation"
				>
					<Input
						id="delete-confirmation"
						autocomplete="off"
						autocapitalize="none"
						spellcheck="false"
						placeholder={CONFIRMATION}
						bind:value={confirmation}
					/>
				</FormRow>
			{/if}
		</SettingsList>

		<ErrorAlert label={send.error ?? remove.error} />

		<FormActions>
			<Button href="/settings" icon={Cross}>Cancel</Button>
			{#if codeSent}
				<Button
					type="button"
					icon={Envelope}
					disabled={!canSend}
					loading={send.loading}
					onclick={send.run}>Resend code</Button
				>
				<Button
					data-testid="deleteAccountButton"
					type="submit"
					variant="destructive"
					icon={Trash}
					disabled={!canDelete}
					loading={remove.loading}>Delete account</Button
				>
			{:else}
				<Button
					data-testid="sendDeletionCodeButton"
					type="submit"
					variant="destructive"
					icon={Envelope}
					disabled={!canSend}
					loading={send.loading}>Send deletion code</Button
				>
			{/if}
		</FormActions>
	</form>
</DrillDown>

{#if deleted}
	<AccountFarewell title="Account deleted" testid="accountDeletedHeading">
		<span class="font-medium wrap-anywhere text-foreground-default">{deleted.handle}</span>
		and all of its data have been permanently deleted.
	</AccountFarewell>
{/if}
