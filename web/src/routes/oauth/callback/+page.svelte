<script lang="ts">
	import Meta from "#lib/components/seo/Meta.svelte";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { persistActive } from "#lib/auth/accounts.ts";
	import {
		clearPendingLogin,
		readPendingLogin,
		stashPendingCallback
	} from "#lib/auth/pending.ts";
	import { onMount } from "svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";

	const auth = getAuth();
	const appPath = (path: string) => resolve(path as "/");

	onMount(() => {
		// seed before bouncing so the destination renders signed-in, the
		// exchange finishes there
		const params = new URLSearchParams(location.hash.slice(1));
		const pending = readPendingLogin();
		const error = params.get("error");
		if (pending && params.get("state") && error) {
			clearPendingLogin();
			const query = new URLSearchParams({
				error: error === "access_denied" ? "access_denied" : "exchange",
				identifier: pending.handle,
				return_url: pending.returnTo
			});
			location.replace(appPath(`/login?${query}`));
			return;
		}
		if (pending && params.get("state") && params.get("code")) {
			persistActive(pending.did, pending.handle);
			stashPendingCallback({ hash: location.hash, login: pending });
			clearPendingLogin();
			location.replace(appPath(pending.returnTo));
			return;
		}

		void (async () => {
			try {
				const target = await auth.completeSignIn();
				// goto would wait for the target route's load, and repo routes sit
				// on knotmirror reads for seconds
				location.replace(appPath(target));
			} catch (e) {
				console.error(e);
			}
		})();
	});
</script>

<Meta noindex title="Signing in" />

{#if auth.state.kind === "failed"}
	<section class="mx-auto flex max-w-compact flex-col items-center gap-md text-center">
		<p class="typography-paragraph-large text-foreground-danger">{auth.state.message}</p>
		<Button size="small" href={appPath("/login")}>Sign in again</Button>
	</section>
{:else}
	<section
		class="mx-auto flex max-w-compact flex-col items-center gap-md text-center"
		role="status"
	>
		<Spinner class="size-5 text-foreground-muted" />
		<p class="typography-paragraph-large text-foreground-muted">Signing you in&hellip;</p>
	</section>
{/if}
