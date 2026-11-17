<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import { createLoad } from "#lib/action.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { fetchPage } from "#lib/api/pagination.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";

	interface Props {
		did: Did;
	}

	let { did }: Props = $props();

	const MAX_AVATARS = 160;

	const auth = getAuth();

	const members = createLoad(async () => {
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		const page = await fetchPage(ctx, "org.tangled.graph.listMembers", {
			subject: did,
			limit: MAX_AVATARS
		});
		return page.items.map((item) => item.subject);
	});
</script>

{#if members.data?.length}
	<div
		class="pointer-events-none absolute inset-0 grid auto-rows-5.25 grid-cols-[repeat(auto-fill,minmax(27px,1fr))] place-items-center content-between gap-2xs overflow-hidden mask-[radial-gradient(92%_473%_at_91%_100%,rgb(0_0_0/0.3),black)] p-sm"
		aria-hidden="true"
		data-testid="memberGrid"
	>
		{#each members.data as member (member)}
			<Avatar did={member} />
		{/each}
	</div>
{/if}
