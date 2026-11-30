<script lang="ts">
	import { createAction } from "#lib/action.svelte.ts";
	import { requestPasswordReset, resetPassword } from "#lib/api/account.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Check from "$icon/check";
	import Key from "$icon/key";
	import Envelope from "$icon/envelope";
	import Cross from "$icon/cross";

	const auth = getAuth();

	let password = $state("");
	let token = $state("");
	let newPassword = $state("");
	let confirmPassword = $state("");
	let codeSent = $state(false);
	let changed = $state(false);

	const canSend = $derived(password.length > 0);
	const mismatch = $derived(confirmPassword.length > 0 && newPassword !== confirmPassword);
	const canReset = $derived(
		token.trim().length > 0 && newPassword.length > 0 && newPassword === confirmPassword
	);

	const send = createAction(async () => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await requestPasswordReset(agent, password);
		codeSent = true;
	});

	const reset = createAction(async () => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await resetPassword(agent, { token, password: newPassword });
		changed = true;
	});
</script>

<DrillDown backLabel="Profile" backHref="/settings" title="Change password">
	{#if changed}
		<SettingsBlock
			title="Password changed"
			description="Use your new password the next time you sign in."
		>
			<Button data-testid="passwordChangedDone" href="/settings" icon={Check}>Done</Button>
		</SettingsBlock>
	{:else}
		<form
			class="flex flex-col gap-md"
			onsubmit={(event) => {
				event.preventDefault();
				if (!codeSent) {
					if (canSend && !send.loading) void send.run();
				} else if (canReset && !reset.loading) {
					void reset.run();
				}
			}}
		>
			<SettingsList padding="small">
				<FormRow
					label="Current password"
					description="Confirm your identity to proceed."
					for="current-password"
				>
					<Input
						id="current-password"
						type="password"
						autocomplete="current-password"
						bind:value={password}
					/>
				</FormRow>
				{#if codeSent}
					<FormRow
						label="Reset code"
						description="Check your email for the code."
						for="reset-token"
					>
						<Input
							id="reset-token"
							autocomplete="one-time-code"
							autocapitalize="none"
							spellcheck="false"
							bind:value={token}
						/>
					</FormRow>
					<FormRow
						label="New password"
						description="At least 8 characters, with an uppercase letter, a lowercase letter, and a number."
						for="new-password"
					>
						<Input
							id="new-password"
							type="password"
							autocomplete="new-password"
							bind:value={newPassword}
						/>
					</FormRow>
					<FormRow label="Confirm new password" for="confirm-password">
						<Input
							id="confirm-password"
							type="password"
							autocomplete="new-password"
							error={mismatch}
							bind:value={confirmPassword}
						/>
					</FormRow>
				{/if}
			</SettingsList>

			{#if mismatch}
				<p class="typography-paragraph-small text-foreground-danger" role="alert">
					The passwords do not match.
				</p>
			{/if}

			<ErrorAlert label={send.error ?? reset.error} />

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
						data-testid="changePasswordButton"
						type="submit"
						variant="primary"
						icon={Key}
						disabled={!canReset}
						loading={reset.loading}>Change password</Button
					>
				{:else}
					<Button
						data-testid="sendResetCodeButton"
						type="submit"
						variant="primary"
						icon={Key}
						disabled={!canSend}
						loading={send.loading}>Send reset code</Button
					>
				{/if}
			</FormActions>
		</form>
	{/if}
</DrillDown>
