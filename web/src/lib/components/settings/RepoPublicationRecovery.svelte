<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { resolveMiniDoc } from "#lib/api/identity.ts";
	import {
		findRepoPublication,
		pendingRepoPublications,
		resumeRepoPublication
	} from "#lib/api/repoPublication.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import type { Did } from "@atcute/lexicons/syntax";

	interface Props {
		ownerDid?: Did;
		identifier?: string;
		bobbinUrl: string;
		name?: string;
	}

	let { ownerDid, identifier, bobbinUrl, name }: Props = $props();
	const auth = getAuth();
	const pending = createLoad(async () => {
		const agent = auth.agent;
		const [owner, handle, slug, serviceUrl] = [ownerDid, identifier, name, bobbinUrl];
		if (!agent || auth.currentDid !== agent.sub) return [];
		const did =
			owner ??
			(handle && (await resolveMiniDoc(createBobbinClient({ serviceUrl }), handle)).did);
		if (did !== agent.sub) return [];
		const names = slug ? [slug] : pendingRepoPublications(did);
		return (
			await Promise.all(
				names.map(async (slug) => {
					try {
						const manifest = await findRepoPublication(agent, serviceUrl, slug);
						return manifest ? { did, slug, manifest } : null;
					} catch {
						return null;
					}
				})
			)
		).filter((item) => item !== null);
	});
	const finish = createAction(async (name: string, did: Did, uri: string) => {
		const agent = auth.agent;
		if (agent?.sub !== did || auth.currentDid !== did) return;
		await resumeRepoPublication(agent, bobbinUrl, name, uri);
		pending.update((rows) => rows.filter((row) => row.slug !== name));
		await refreshAll();
	});
</script>

{#if pending.data?.length && pending.data[0].did === auth.currentDid}
	<div class="mb-md flex flex-col gap-xs">
		{#each pending.data as { did, slug, manifest } (slug)}
			<div class="flex flex-wrap items-center justify-between gap-xs">
				<p class="text-foreground-default">
					{manifest.value.declaration.name} is public. Finish adding it to your public repositories.
				</p>
				<Button
					disabled={finish.loading}
					loading={finish.args?.[0] === slug}
					onclick={() => finish.run(slug, did, manifest.uri)}
				>
					Finish publishing
				</Button>
			</div>
		{/each}
		<Error label={finish.error} />
	</div>
{/if}
