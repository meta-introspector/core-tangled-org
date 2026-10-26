<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import {
		importFromLiar,
		MigrationScopeError,
		unmarkLiarAccount,
		type ImportProgress
	} from "#lib/migration/import.ts";
	import { waitForMigration, type MigrationConfig } from "#lib/migration/status.ts";

	interface Props {
		config: MigrationConfig & { bobbinUrl: string };
		onSignOut: () => void;
	}

	let { config, onSignOut }: Props = $props();

	const auth = getAuth();

	let progress = $state<ImportProgress | null>(null);
	let waiting = $state(false);
	let needsGrant = $state(false);
	let confirmSkip = $state(false);
	// a retry skips whatever already went through
	let imported = false;
	let unmarked = false;

	const migrate = createAction(async (skip: boolean = false) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Still signing you in, try again in a moment.");
		needsGrant = false;
		confirmSkip = false;

		try {
			const fetch = config.liarMock
				? (await import("#lib/migration/mock.ts")).mockLiarFetch
				: undefined;
			if (!imported && !skip) {
				await importFromLiar(agent, {
					liarPdsUrl: config.liarPdsUrl,
					bobbinUrl: config.bobbinUrl,
					fetch,
					onProgress: (next) => (progress = next)
				});
				imported = true;
			}
			if (!unmarked) {
				progress = { phase: "finalizing", done: 0, total: 0 };
				await unmarkLiarAccount(agent, config.bobbinUrl, { fetch });
				unmarked = true;
			}

			progress = null;
			waiting = true;
			const settled = await waitForMigration(
				createBobbinClient({ serviceUrl: config.bobbinUrl }),
				agent.sub,
				config
			);
			if (!settled) {
				throw new Error(
					"Your data is migrated, but Tangled hasn't switched you over yet. Try again in a minute."
				);
			}
			await refreshAll();
		} catch (cause) {
			needsGrant = cause instanceof MigrationScopeError;
			throw cause;
		} finally {
			progress = null;
			waiting = false;
		}
	});

	const reauthorize = createAction(async () => {
		const did = auth.currentDid;
		if (!did) return;
		await auth.signIn(did, page.url.pathname + page.url.search);
	});

	const status = $derived.by(() => {
		if (waiting) return "Waiting for Tangled to switch you over…";
		if (progress?.phase === "reading") return "Reading your records…";
		if (progress?.phase === "blobs") {
			return `Copying your files (${progress.done} of ${progress.total})`;
		}
		if (progress?.phase === "importing") {
			return `Migrating your records (${progress.done} of ${progress.total})`;
		}
		if (progress?.phase === "finalizing") return "Finishing up…";
		return null;
	});
</script>

<Meta noindex title="Migrating your data" />

<section class="mx-auto flex w-full max-w-compact flex-col gap-md px-7 py-5xl">
	<h1 class="typography-heading-2 text-foreground-default">Migrating your data</h1>
	<p class="typography-paragraph-regular text-foreground-muted">
		Tangled has a new record format, so your data needs to be migrated before you can keep using
		Tangled
		{#if auth.currentUser}as <span class="font-medium text-foreground-default"
				>{auth.currentUser.handle}</span
			>{/if}. It's safe to try again if something goes wrong.
	</p>

	<ErrorAlert label={reauthorize.error ?? migrate.error} />

	{#if status}
		<div class="flex flex-col gap-xs" role="status">
			<p class="typography-paragraph-small text-foreground-muted">{status}</p>
			{#if progress?.phase === "blobs" || progress?.phase === "importing"}
				<progress class="h-2 w-full" value={progress.done} max={progress.total}></progress>
			{/if}
		</div>
	{/if}

	<div class="flex items-center gap-sm">
		{#if needsGrant}
			<Button variant="primary" loading={reauthorize.loading} onclick={reauthorize.run}>
				Sign in again to allow it
			</Button>
		{:else}
			<Button
				variant={migrate.error ? "danger" : "primary"}
				loading={migrate.loading}
				disabled={!auth.agent}
				onclick={() => migrate.run()}
			>
				{migrate.error ? "Try again" : "Migrate my data"}
			</Button>
		{/if}
		<Button
			variant="ghost"
			disabled={!auth.agent || migrate.loading}
			onclick={() => (confirmSkip = true)}
		>
			Skip migration
		</Button>
		<Button variant="ghost" disabled={migrate.loading} onclick={onSignOut}>Sign out</Button>
	</div>
</section>

<ConfirmModal
	bind:open={confirmSkip}
	title="Skip migration?"
	description="Your existing Tangled data (sh.tangled.* records) won't be copied to the new format. It will stay in your PDS, but Tangled will no longer read it, so none of it will show up on Tangled."
	confirmLabel="Skip and continue"
	loading={migrate.loading}
	onconfirm={() => migrate.run(true)}
/>
