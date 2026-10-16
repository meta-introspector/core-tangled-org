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

	const auth = getAuth();
	const appPath = (path: string) => resolve(path as "/");

	onMount(() => {
		// seed before bouncing so the destination renders signed-in, the
		// exchange finishes there
		const params = new URLSearchParams(location.hash.slice(1));
		const pending = readPendingLogin();
		if (pending && params.get("state") && (params.get("code") || params.get("error"))) {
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
	<section
		class="mx-auto flex max-w-compact flex-col items-center gap-md px-7 py-5xl text-center"
	>
		<p class="typography-paragraph-large text-foreground-danger">{auth.state.message}</p>
		<a href={appPath("/login")} class="inline-flex underline">Try again</a>
	</section>
{:else}
	<p class="sr-only" role="status">Signing you in&hellip;</p>
{/if}
